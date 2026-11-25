#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use openply_core::archive::Archive;
    use openply_core::{Color, GameEvals};
    use openply_engine::EngineError;
    use openply_engine::analyze::Progress;
    use openply_practice::session::PracticeGameInput;
    use openply_practice::store::PracticeStore;
    use openply_practice::tablebase::TablebaseResponse;
    use tokio::sync::{mpsc, watch};

    use crate::commands::Backend;
    use crate::engine::{EngineState, HASH_MB, default_threads};
    use crate::practice::PracticeBackend;
    use crate::queue::{AnalyseRequest, BoxFuture, EventSink, Runner};
    use crate::testing;

    struct IdleRunner;
    impl Runner for IdleRunner {
        fn analyse<'a>(
            &'a mut self,
            _request: AnalyseRequest<'a>,
            _progress: mpsc::UnboundedSender<Progress>,
            _cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            Box::pin(async { Err(EngineError::Cancelled) })
        }
    }

    struct Silent;
    impl EventSink for Silent {
        fn analysis_progress(&self, _progress: &crate::queue::AnalysisProgress) {}
    }

    fn archive_in(dir: &Path) -> PathBuf {
        dir.join("openply.sqlite")
    }

    fn backend_at(path: &Path) -> Backend {
        Backend::open(
            path,
            Arc::new(EngineState::new()),
            Box::new(IdleRunner),
            default_threads(),
            HASH_MB,
            Arc::new(Silent),
        )
        .unwrap()
    }

    #[tokio::test]
    async fn tablebase_network_is_opt_in_and_cached_results_work_offline() {
        let dir = tempfile::tempdir().unwrap();
        let practice = PracticeBackend::open(&archive_in(dir.path())).unwrap();
        assert!(practice.tablebase("any fen").await.is_err());
        let response: TablebaseResponse = serde_json::from_str(include_str!(
            "../../../../crates/openply-practice/fixtures/tablebase-kr.json"
        ))
        .unwrap();
        PracticeStore::open(&archive_in(dir.path()))
            .unwrap()
            .cache_tablebase("cached fen", &response, 0)
            .unwrap();
        let cached = practice.tablebase("cached fen").await.unwrap();
        assert_eq!(cached.dtm, Some(25));
        assert!(!practice.set_tablebase_enabled(false).unwrap());
        assert!(practice.set_tablebase_enabled(true).unwrap());
    }

    #[test]
    fn repertoire_mining_reads_the_owners_real_archive_games() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        let mut game = openply_import::pgn::parse_pgn(
            "[Event \"x\"]\n[White \"Me\"]\n[Black \"A\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0",
            None,
            10,
        )
        .remove(0)
        .unwrap();
        game.user_color = Some(Color::White);
        Archive::open(&path).unwrap().upsert_game(&game).unwrap();
        let practice = PracticeBackend::open(&path).unwrap();
        let repertoire = practice.mine_repertoire("My lines", Color::White, 12).unwrap();
        let start = repertoire.positions.iter().find(|position| position.fen.starts_with("rnbqkbnr")).unwrap();
        assert_eq!(start.moves[0].uci, "e2e4");
        assert_eq!(start.moves[0].games, 1);
        assert_eq!(practice.repertoires().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn finishing_a_practice_game_saves_tagged_game_evals_and_analysis() {
        let dir = tempfile::tempdir().unwrap();
        let backend = backend_at(&archive_in(dir.path()));
        let practice = PracticeBackend::open(&archive_in(dir.path())).unwrap();
        let (game, evals) = testing::analysed_fixture();
        let input = PracticeGameInput {
            initial_fen: game.initial_fen.clone(),
            user_color: Color::Black,
            result: game.result,
            started_at: 1_700_000_000_000,
            moves: game.moves.clone(),
        };
        let review = practice
            .finish_practice(&backend, input, evals.positions)
            .await
            .unwrap();
        assert!(review.accuracy.is_some());
        let stored = backend.get_game(&review.game_id).unwrap();
        assert_eq!(stored.tags, vec!["practice"]);
        let archive = backend.archive();
        let archive = archive.lock().unwrap();
        assert!(archive.get_evals(&stored.id, None).unwrap().is_some());
        assert!(archive.get_analysis(&stored.id, None).unwrap().is_some());
    }
}
