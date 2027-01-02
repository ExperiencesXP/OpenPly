//! `openply-mcp` and the app read one archive and must say the same about a game: the exported
//! PGN, the grades, the accuracy, the coach notes and the summary. Only this test links the two;
//! the app itself does not know the server.

use std::path::Path;
use std::sync::Arc;

use openply_analysis::{GradeOptions, grade_context, grade_game};
use openply_app::commands::Backend;
use openply_app::engine::{EngineRunner, EngineState, HASH_MB, default_threads};
use openply_app::queue::EventSink;
use openply_app::review_tools::ExportPgnOptions;
use openply_coach::CoachLanguage;
use openply_core::archive::Archive;
use openply_core::{Backend as Source, EngineProfile, Game, GameEvals, Line, PositionEval, Score};
use openply_engine::analyze::game_positions;
use openply_import::annotate::spans_text;
use openply_mcp::annotate::{Moves, annotate};
use openply_mcp::app::{Library, Preferences};
use serde_json::json;

const PGN: &str = "[Event \"Invented evening\"]\n[Date \"2026.03.01\"]\n[White \"Rook Lifter\"]\n\
    [Black \"Pawn Storm\"]\n[Result \"0-1\"]\n\n\
    1. e4 {[%clk 0:04:58]} e5 {[%clk 0:04:57]} 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxe5+ Nxe5 5. Bb3 Bc5 0-1\n";

struct Silent;

impl EventSink for Silent {
    fn analysis_progress(&self, _progress: &openply_app::queue::AnalysisProgress) {}
}

/// White is fine until 4. Qxe5+, which loses the queen.
fn evals(game: &Game) -> GameEvals {
    let positions = game_positions(game)
        .unwrap()
        .into_iter()
        .enumerate()
        .map(|(index, fen)| {
            let best = match game.moves.get(index) {
                _ if index == 6 => "h5f3",
                Some(played) => played.uci.as_str(),
                None => "d2d3",
            };
            let cp = if index > 6 { -900 } else { 20 };
            let line = Line {
                uci: best.to_string(),
                score: Score::Cp(if index % 2 == 0 { cp } else { -cp }),
                pv: vec![best.to_string()],
                depth: 12,
                nodes: None,
            };
            PositionEval {
                fen,
                depth: 12,
                lines: vec![line],
                source: None,
                search_ms: None,
            }
        })
        .collect();
    GameEvals {
        game_id: game.id.clone(),
        profile: EngineProfile {
            id: "stockfish".into(),
            version: "19".into(),
            weights_hash: "test".into(),
            backend: Source::Desktop,
            threads: 2,
            hash_mb: 512,
            skill_limit: None,
            ep_curve_version: "1".into(),
            protocol_version: 1,
        },
        positions,
    }
}

fn store(path: &Path, rules_version: Option<&str>) -> Game {
    let game = openply_import::pgn::parse_pgn(PGN, None, 10)
        .remove(0)
        .unwrap();
    let evals = evals(&game);
    let mut analysis = grade_game(
        &game,
        &evals,
        &grade_context(&game),
        &GradeOptions::default(),
        10,
    )
    .unwrap();
    if let Some(version) = rules_version {
        analysis.grading.rules_version = version.to_string();
    }
    let archive = Archive::open(path).unwrap();
    archive.upsert_game(&game).unwrap();
    archive.put_evals_and_analysis(&evals, &analysis).unwrap();
    archive
        .set_setting("coach.persona", &json!("mentor"))
        .unwrap();
    archive
        .set_setting("coach.detail", &json!("detailed"))
        .unwrap();
    archive
        .set_setting("accuracy_method", &json!("chess_com_style"))
        .unwrap();
    game
}

/// Also for an analysis from older grading rules, which both sides grade again on reading.
#[test]
fn the_mcp_server_and_the_app_say_the_same() {
    for rules_version in [None, Some("openply-grading-1")] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        let game = store(&path, rules_version);
        let id = game.id.as_str();

        // The server first: the app stores a new grading, the server must not.
        let preferences = Preferences::load(dir.path());
        let (game, analysis) = Library::open(dir.path())
            .unwrap()
            .game(id, &preferences.grading)
            .unwrap();
        let analysis = analysis.unwrap();

        let state = Arc::new(EngineState::new());
        let backend = Backend::open(
            &path,
            Arc::clone(&state),
            Box::new(EngineRunner::new(state, default_threads(), HASH_MB)),
            default_threads(),
            HASH_MB,
            Arc::new(Silent),
        )
        .unwrap();
        for language in CoachLanguage::ALL {
            let mut voice = preferences.voice;
            voice.language = language;
            let answer = annotate(&game, &analysis, voice, Moves::All, true);

            let options = ExportPgnOptions {
                game_id: id.to_string(),
                include_grades: true,
                selected_classes: Vec::new(),
                include_evals: true,
                include_clocks: true,
                include_coach_notes: true,
                variations: Vec::new(),
                notes: Vec::new(),
            };
            let exported = backend.export_annotated_pgn(&options, language).unwrap();
            assert!(exported.verified);
            assert_eq!(answer.pgn.unwrap(), exported.pgn);

            let bundle = backend.get_bundle_in(id, None, language).unwrap();
            assert_eq!(answer.summary, spans_text(&bundle.summary_line));

            let reviewed = backend.get_analysis(id).unwrap();
            assert_eq!(answer.moves.len(), reviewed.plies.len());
            for (ours, theirs) in answer.moves.iter().zip(&reviewed.plies) {
                assert_eq!(ours.grade, theirs.class.id());
            }
            let accuracy = reviewed.accuracy.white.overall.unwrap();
            assert!((answer.white.accuracy.unwrap() - accuracy).abs() <= 0.05);
            let method = serde_json::to_value(reviewed.accuracy.method).unwrap();
            assert_eq!(method, answer.analysis.accuracy_method);
            // The setting applies when a game is graded, so to the older analysis only.
            assert_eq!(method == "chess_com_style", rules_version.is_some());
        }
    }
}
