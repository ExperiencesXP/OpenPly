//! Practice services shared by the Tauri commands. Engine searches go through [`Backend`], so a
//! practice opponent uses the same single Stockfish process as review analysis.

use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use openply_core::archive::{Archive, GameQuery};
use openply_core::{Color, PositionEval};
use openply_practice::lessons::{Lesson, lessons};
use openply_practice::repertoire::{
    MoveStat, Repertoire, ReviewSchedule, position_stats, repertoire_from_pgn,
};
use openply_practice::session::{
    MiniReview, PracticeGameInput, build_practice_game, game_fens, grade_practice, mini_review,
    practice_evals,
};
use openply_practice::store::{
    CategoryMastery, LessonProgress, PracticeOverview, PracticeStore, ReviewItem,
};
use openply_practice::strength::{MoveChoice, choose_engine_move};
use openply_practice::tablebase::{TablebaseClient, TablebaseResponse};
use openply_practice::{PracticeError, repertoire};

use crate::commands::Backend;
use crate::error::AppError;

pub struct PracticeBackend {
    archive_path: PathBuf,
    store: Mutex<PracticeStore>,
    tablebase: TablebaseClient,
}

impl PracticeBackend {
    pub fn open(path: &Path) -> Result<PracticeBackend, AppError> {
        Ok(PracticeBackend {
            archive_path: path.to_path_buf(),
            store: Mutex::new(PracticeStore::open(path)?),
            tablebase: TablebaseClient::lichess()?,
        })
    }

    pub fn lessons() -> &'static [Lesson] {
        lessons()
    }

    fn store(&self) -> MutexGuard<'_, PracticeStore> {
        self.store.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub fn overview(&self) -> Result<PracticeOverview, AppError> {
        Ok(self.store().overview()?)
    }

    pub fn category_mastery(&self) -> Result<Vec<CategoryMastery>, AppError> {
        Ok(self.store().category_mastery()?)
    }

    pub fn set_tablebase_enabled(&self, enabled: bool) -> Result<bool, AppError> {
        self.store().set_tablebase_enabled(enabled)?;
        Ok(self.store().tablebase_enabled()?)
    }

    pub fn tablebase_enabled(&self) -> Result<bool, AppError> {
        Ok(self.store().tablebase_enabled()?)
    }

    pub async fn tablebase(&self, fen: &str) -> Result<TablebaseResponse, AppError> {
        if let Some(cached) = self.store().cached_tablebase(fen)? {
            return Ok(cached);
        }
        if !self.store().tablebase_enabled()? {
            return Err(PracticeError::Tablebase(
                "network judging is off; enable it in Practice settings to send this FEN to Lichess"
                    .to_string(),
            )
            .into());
        }
        let response = self.tablebase.fetch(fen).await?;
        self.store()
            .cache_tablebase(fen, &response, crate::now_ms())?;
        Ok(response)
    }

    pub async fn review_tablebase(
        &self,
        fen: &str,
    ) -> Result<crate::review_tools::ReviewTablebaseReport, AppError> {
        crate::review_tools::compute_review_tablebase(self, fen).await
    }

    pub fn record_lesson(
        &self,
        lesson_id: &str,
        succeeded: bool,
        plies: u16,
    ) -> Result<LessonProgress, AppError> {
        Ok(self
            .store()
            .record_lesson(lesson_id, succeeded, plies, crate::now_ms())?)
    }

    pub fn mine_repertoire(
        &self,
        name: &str,
        color: Color,
        max_plies: u16,
    ) -> Result<Repertoire, AppError> {
        let archive = Archive::open(&self.archive_path)?;
        let summaries = archive.list_games(&GameQuery {
            user_color: Some(color),
            limit: Some(2_000),
            ..GameQuery::default()
        })?;
        let mut games = Vec::new();
        for summary in summaries {
            if let Some(game) = archive.get_game(&summary.id)?
                && !game
                    .tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case("practice"))
            {
                games.push(game);
            }
        }
        let mut repertoire = repertoire::mine_repertoire(name, color, &games, max_plies.min(40));
        repertoire.updated_at = crate::now_ms();
        self.store().put_repertoire(&repertoire)?;
        Ok(repertoire)
    }

    pub fn import_repertoire(
        &self,
        name: &str,
        color: Color,
        pgn: &str,
        max_plies: u16,
    ) -> Result<Repertoire, AppError> {
        let mut repertoire = repertoire_from_pgn(name, color, pgn, max_plies.min(40))?;
        repertoire.updated_at = crate::now_ms();
        self.store().put_repertoire(&repertoire)?;
        Ok(repertoire)
    }

    pub fn repertoires(&self) -> Result<Vec<Repertoire>, AppError> {
        Ok(self.store().repertoires()?)
    }

    pub fn opening_stats(&self, repertoire_id: &str, fen: &str) -> Result<Vec<MoveStat>, AppError> {
        let repertoire = self
            .store()
            .get_repertoire(repertoire_id)?
            .ok_or_else(|| AppError::Invalid(format!("unknown repertoire {repertoire_id}")))?;
        Ok(position_stats(&repertoire, fen).unwrap_or(&[]).to_vec())
    }

    pub fn review_move(
        &self,
        repertoire_id: &str,
        fen: &str,
        uci: &str,
        correct: bool,
    ) -> Result<ReviewSchedule, AppError> {
        let now = crate::now_ms();
        let key = fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
        let store = self.store();
        let schedule = store
            .review_schedule(repertoire_id, &key, uci)?
            .unwrap_or_else(|| ReviewSchedule::new(now))
            .review(correct, now);
        store.save_review(repertoire_id, &key, uci, &schedule)?;
        Ok(schedule)
    }

    pub fn due_reviews(&self, repertoire_id: &str) -> Result<Vec<ReviewItem>, AppError> {
        Ok(self.store().due_reviews(repertoire_id, crate::now_ms())?)
    }

    pub async fn choose_engine_move(
        &self,
        backend: &Backend,
        fen: &str,
        rating: Option<u16>,
        seed: u64,
    ) -> Result<MoveChoice, AppError> {
        let depth = match rating {
            Some(0..=1_200) => 12,
            Some(1_201..=2_000) => 16,
            _ => 20,
        };
        let evaluation = backend.analyse_position(fen, depth).await?;
        choose_engine_move(&evaluation, rating, seed).ok_or_else(|| {
            AppError::Engine("the shared engine returned no legal practice move".to_string())
        })
    }

    pub fn position_from_game(
        &self,
        backend: &Backend,
        game_id: &str,
        ply: u16,
    ) -> Result<PracticeGameInput, AppError> {
        let game = backend.get_game(game_id)?;
        let fens = game_fens(&game)?;
        let initial_fen = fens
            .get(usize::from(ply))
            .ok_or_else(|| AppError::Invalid(format!("ply {ply} is outside this game")))?
            .clone();
        let user_color = game.user_color.unwrap_or_else(|| {
            if initial_fen.split_whitespace().nth(1) == Some("b") {
                Color::Black
            } else {
                Color::White
            }
        });
        Ok(PracticeGameInput {
            initial_fen,
            user_color,
            result: openply_core::GameResult::Unknown,
            started_at: crate::now_ms(),
            moves: Vec::new(),
        })
    }

    pub async fn finish_practice(
        &self,
        backend: &Backend,
        input: PracticeGameInput,
        evaluations: Vec<PositionEval>,
    ) -> Result<MiniReview, AppError> {
        let game = build_practice_game(&input, crate::now_ms())?;
        let fens = game_fens(&game)?;
        let mut remaining = evaluations;
        let mut positions: Vec<PositionEval> = Vec::with_capacity(fens.len());
        for fen in fens {
            let key = fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
            if let Some(index) = remaining.iter().position(|evaluation| {
                evaluation
                    .fen
                    .split_whitespace()
                    .take(4)
                    .collect::<Vec<_>>()
                    .join(" ")
                    == key
            }) {
                positions.push(remaining.remove(index));
            } else {
                positions.push(backend.analyse_position(&fen, 12).await?);
            }
        }
        let evals = practice_evals(&game, positions)?;
        let analysis = grade_practice(&game, &evals, crate::now_ms())?;
        {
            let archive = backend.archive();
            let archive = lock(&archive);
            archive.upsert_game(&game)?;
            archive.put_evals(&evals)?;
            archive.put_analysis(&analysis)?;
        }
        Ok(mini_review(&game, &analysis))
    }
}

impl From<PracticeError> for AppError {
    fn from(error: PracticeError) -> AppError {
        match error {
            PracticeError::Invalid(message) => AppError::Invalid(message),
            PracticeError::Tablebase(message) => AppError::Import(format!("tablebase: {message}")),
            PracticeError::Archive(error) => AppError::Archive(error.to_string()),
            PracticeError::Core(error) => AppError::from(error),
            PracticeError::Json(error) => AppError::Archive(error.to_string()),
            PracticeError::Grading(message) => AppError::Grading(message),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use openply_core::archive::Archive;
    use openply_core::{Color, GameEvals, LinkedAccount, Platform};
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
        game.platform = Platform::ChessCom;
        let archive = Archive::open(&path).unwrap();
        archive
            .upsert_account(&LinkedAccount {
                platform: Platform::ChessCom,
                username: "Me".into(),
                synced_until: None,
                last_sync_at: None,
                enabled: true,
                is_owner: true,
            })
            .unwrap();
        archive.upsert_game(&game).unwrap();
        let practice = PracticeBackend::open(&path).unwrap();
        let repertoire = practice
            .mine_repertoire("My lines", Color::White, 12)
            .unwrap();
        let start = repertoire
            .positions
            .iter()
            .find(|position| {
                position
                    .fen
                    .starts_with("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w")
            })
            .unwrap();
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
