use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use openply_analysis::{GradeOptions, grade_game};
use openply_app::commands::Backend;
use openply_app::engine::{EngineState, HASH_MB, PositionAnalyser, default_threads};
use openply_app::practice::PracticeBackend;
use openply_app::queue::{AnalyseRequest, EventSink, Runner};
use openply_app::review_tools::{
    ExportNote, ExportPgnOptions, ExportVariation, ExportVariationNode,
    check_tablebase_eligibility, classify_tablebase_report, null_move_fen,
};
use openply_coach::{ArrowColor, CoachLanguage, coach_notes};
use openply_core::archive::Archive;
use openply_core::{
    Backend as EvalBackend, Color, EngineProfile, GameEvals, GradingContext, Line, MoveClass,
    Platform, PositionEval, Score,
};
use openply_engine::EngineError;
use openply_engine::analyze::Progress;
use openply_import::pgn::parse_pgn;
use openply_practice::store::PracticeStore;
use openply_practice::tablebase::{TablebaseMove, TablebaseResponse};
use tokio::sync::{mpsc, watch};

struct IdleRunner;
impl Runner for IdleRunner {
    fn analyse<'a>(
        &'a self,
        _request: AnalyseRequest<'a>,
        _progress: mpsc::UnboundedSender<Progress>,
        _cancel: watch::Receiver<bool>,
    ) -> openply_app::queue::BoxFuture<'a, Result<GameEvals, EngineError>> {
        Box::pin(async { Err(EngineError::Cancelled) })
    }
}

struct Silent;
impl EventSink for Silent {
    fn analysis_progress(&self, _progress: &openply_app::queue::AnalysisProgress) {}
}

struct FakePositionAnalyser {
    evals: HashMap<String, PositionEval>,
}

impl PositionAnalyser for FakePositionAnalyser {
    fn analyse_position<'a>(
        &'a self,
        fen: &'a str,
        _depth: u16,
    ) -> openply_engine::analyze::SearchFuture<'a, openply_engine::Result<PositionEval>> {
        let found = self.evals.get(fen).cloned();
        Box::pin(async move {
            found.ok_or_else(|| EngineError::Protocol(format!("missing fake eval for {fen}")))
        })
    }
}

fn db(dir: &Path) -> PathBuf {
    dir.join("openply.sqlite")
}

fn backend_with_fake(path: &Path, evals: HashMap<String, PositionEval>) -> Backend {
    Backend::open(
        path,
        Arc::new(EngineState::new()),
        Box::new(IdleRunner),
        default_threads(),
        HASH_MB,
        Arc::new(Silent),
    )
    .unwrap()
    .with_position_analyser(Arc::new(FakePositionAnalyser { evals }))
}

fn line(uci: &str, score: Score, pv: &[&str]) -> Line {
    Line {
        uci: uci.to_string(),
        score,
        pv: pv.iter().map(|m| (*m).to_string()).collect(),
        depth: 12,
        nodes: Some(1000),
    }
}

#[tokio::test]
async fn why_not_uses_blacks_archived_rating_for_a_black_candidate() {
    let dir = tempfile::tempdir().unwrap();
    let path = db(dir.path());
    let pgn = r#"[Event "Candidate"]
[White "Alice"]
[Black "Bob"]
[WhiteElo "2300"]
[BlackElo "800"]
[Result "*"]

1. e4 c5 *"#;
    let game = parse_pgn(pgn, None, 100).remove(0).unwrap();
    Archive::open(&path).unwrap().upsert_game(&game).unwrap();
    let before = &game.moves[0].fen_after;
    let after = &game.moves[1].fen_after;
    let position = |fen: &str, lines| PositionEval {
        fen: fen.to_owned(),
        depth: 12,
        lines,
        source: Some(EvalBackend::Desktop),
        search_ms: None,
    };
    let backend = backend_with_fake(
        &path,
        HashMap::from([
            (
                before.clone(),
                position(before, vec![line("e7e5", Score::Cp(0), &["e7e5"])]),
            ),
            (
                after.clone(),
                position(after, vec![line("g1f3", Score::Cp(60), &["g1f3"])]),
            ),
        ]),
    );
    // The reply is +60 for White. Keep the same scores when the rating is unavailable.
    for (id, expected) in [
        (Some(game.id.as_str()), MoveClass::Good),
        (None, MoveClass::Inaccuracy),
    ] {
        let report = backend
            .explain_candidate_move(
                before,
                None,
                "c7c5",
                Some(12),
                id,
                Some(2),
                CoachLanguage::En,
            )
            .await
            .unwrap();
        assert_eq!(report.candidate.score, Some(Score::Cp(-60)));
        assert_eq!(report.class, expected);
    }
}

#[tokio::test]
async fn threat_report_demonstrates_null_move_threat_punishment_and_supported_defence() {
    let dir = tempfile::tempdir().unwrap();
    // 1. e4 e5 2. Qh5 (attacking e5 and f7). Black plays 2... g6?? allowing Qxe5+ or Black plays 2... Nc6.
    // Position before Black's 2nd move:
    let fen_before = "rnbqkbnr/pppp1ppp/8/4p2Q/4P3/8/PPPP1PPP/RNB1KBNR b KQkq - 1 2";
    let fen_after_bad = "rnbqkbnr/pppp1p1p/6p1/4p2Q/4P3/8/PPPP1PPP/RNB1KBNR w KQkq - 0 3";
    let null_fen = null_move_fen(fen_before).expect("not in check");
    assert!(null_fen.contains(" w "));

    let mut evals = HashMap::new();
    evals.insert(
        fen_before.to_string(),
        PositionEval {
            fen: fen_before.to_string(),
            depth: 12,
            lines: vec![line("b8c6", Score::Cp(10), &["b8c6", "f1c4"])],
            source: Some(EvalBackend::Desktop),
            search_ms: None,
        },
    );
    evals.insert(
        fen_after_bad.to_string(),
        PositionEval {
            fen: fen_after_bad.to_string(),
            depth: 12,
            lines: vec![line("h5e5", Score::Cp(520), &["h5e5", "f8e7", "e5h8"])],
            source: Some(EvalBackend::Desktop),
            search_ms: None,
        },
    );
    evals.insert(
        null_fen.clone(),
        PositionEval {
            fen: null_fen,
            depth: 12,
            lines: vec![line("h5e5", Score::Cp(500), &["h5e5", "f8e7"])],
            source: Some(EvalBackend::Desktop),
            search_ms: None,
        },
    );

    let backend = backend_with_fake(&db(dir.path()), evals.clone());
    let report = backend
        .review_threat(
            None,
            None,
            fen_before,
            fen_after_bad,
            Some("g7g6"),
            Some(12),
            CoachLanguage::En,
        )
        .await
        .unwrap();

    let threat = report.threat.expect("null-move threat");
    assert_eq!(threat.sans.first().map(String::as_str), Some("Qxe5+"));
    assert_eq!(threat.arrows[0].color, ArrowColor::Red);

    let punishment = report.punishment.expect("punishment after g6");
    assert_eq!(punishment.sans.first().map(String::as_str), Some("Qxe5+"));
    assert_eq!(punishment.arrows[0].color, ArrowColor::Blue);

    assert!(report.defence_supported);
    let defence = report.defence.expect("Nc6 defends e5");
    assert_eq!(defence.sans.first().map(String::as_str), Some("Nc6"));
    assert_eq!(defence.arrows[0].color, ArrowColor::Green);

    // When the user already played the engine's best defence (Nc6), no separate alternative defence is invented.
    let fen_after_good = "r1bqkbnr/pppp1ppp/2n5/4p2Q/4P3/8/PPPP1PPP/RNB1KBNR w KQkq - 2 3";
    evals.insert(
        fen_after_good.to_string(),
        PositionEval {
            fen: fen_after_good.to_string(),
            depth: 12,
            lines: vec![line("f1c4", Score::Cp(-10), &["f1c4"])],
            source: Some(EvalBackend::Desktop),
            search_ms: None,
        },
    );
    let backend2 = backend_with_fake(&dir.path().join("second.sqlite"), evals);
    let good_report = backend2
        .review_threat(
            None,
            None,
            fen_before,
            fen_after_good,
            Some("b8c6"),
            Some(12),
            CoachLanguage::En,
        )
        .await
        .unwrap();
    assert!(!good_report.defence_supported);
    assert!(good_report.defence.is_none());
}

#[test]
fn null_move_fen_refuses_check_positions() {
    let in_check = "rnbqkbnr/pppp1ppp/8/4p2Q/4P3/8/PPPP1PPP/RNB1KBNR b KQkq - 1 2";
    assert!(null_move_fen(in_check).is_some());
    let checked = "4k3/8/8/8/8/8/4R3/4K3 b - - 0 1";
    assert!(null_move_fen(checked).is_none());
}

#[tokio::test]
async fn tablebase_checks_eligibility_and_applies_fifty_move_rule() {
    // >7 pieces is ineligible
    let eight_pieces = "4k3/8/8/8/8/8/PPPP4/RNBQK3 w - - 0 1";
    assert!(!check_tablebase_eligibility(eight_pieces).unwrap().eligible);

    // Castling rights is ineligible
    let with_castle = "4k3/8/8/8/8/8/8/R3K3 w Q - 0 1";
    assert!(!check_tablebase_eligibility(with_castle).unwrap().eligible);

    // Eligible KR vs K at halfmove clock 80:
    // - Non-zeroing winning move with DTZ -24 (1 + 24 = 25; 80 + 1 + 24 = 105 > 100) becomes a 50-move draw!
    // - Zeroing capture (e.g. Rxe2) resets halfmove clock to 0, so DTZ -24 stays a win.
    // - Checkmate move always stays a win even at halfmove clock 99.
    let fen_hmc80 = "8/8/8/8/8/5k2/4p3/R5K1 w - - 80 60";
    let raw = TablebaseResponse {
        category: "cursed-win".to_string(),
        dtm: Some(25),
        dtz: Some(25),
        checkmate: false,
        stalemate: false,
        insufficient_material: false,
        moves: vec![
            TablebaseMove {
                uci: "a1e1".to_string(),
                san: "Re1".to_string(),
                category: "loss".to_string(),
                dtm: Some(-24),
                dtz: Some(-24),
                checkmate: false,
                zeroing: false,
                stalemate: false,
                insufficient_material: false,
            },
            TablebaseMove {
                uci: "a1a2".to_string(),
                san: "Ra2".to_string(),
                category: "draw".to_string(),
                dtm: Some(0),
                dtz: Some(0),
                checkmate: false,
                zeroing: false,
                stalemate: false,
                insufficient_material: false,
            },
            TablebaseMove {
                uci: "g1f1".to_string(),
                san: "Kf1".to_string(),
                category: "blessed-loss".to_string(),
                dtm: Some(-30),
                dtz: Some(-30),
                checkmate: false,
                zeroing: false,
                stalemate: false,
                insufficient_material: false,
            },
        ],
    };

    let report = classify_tablebase_report(fen_hmc80, &raw, false).unwrap();
    assert!(report.eligible);
    assert_eq!(report.halfmove_clock, 80);
    assert_eq!(report.plies_to_fifty, 20);
    assert_eq!(report.outcome.as_deref(), Some("draw"));
    assert!(report.fifty_move_draw);

    let re1 = report.moves.iter().find(|m| m.uci == "a1e1").unwrap();
    assert_eq!(re1.outcome, "draw");
    assert!(re1.fifty_move_draw);

    let kf1 = report.moves.iter().find(|m| m.uci == "g1f1").unwrap();
    assert_eq!(kf1.outcome, "draw");
    assert!(kf1.fifty_move_draw);

    // At halfmove clock 99, a mate-in-1 move still wins while a non-zeroing non-mate move draws by 50-move rule.
    let mate_fen_99 = "7k/8/5KQ1/8/8/8/8/8 w - - 99 70";
    let mate_raw = TablebaseResponse {
        category: "win".to_string(),
        dtm: Some(1),
        dtz: Some(1),
        checkmate: false,
        stalemate: false,
        insufficient_material: false,
        moves: vec![
            TablebaseMove {
                uci: "g6g7".to_string(),
                san: "Qg7#".to_string(),
                category: "loss".to_string(),
                dtm: None,
                dtz: Some(-1),
                checkmate: true,
                zeroing: false,
                stalemate: false,
                insufficient_material: false,
            },
            TablebaseMove {
                uci: "g6h5".to_string(),
                san: "Qh5+".to_string(),
                category: "loss".to_string(),
                dtm: Some(-2),
                dtz: Some(-2),
                checkmate: false,
                zeroing: false,
                stalemate: false,
                insufficient_material: false,
            },
        ],
    };
    let mate_report = classify_tablebase_report(mate_fen_99, &mate_raw, true).unwrap();
    assert_eq!(mate_report.outcome.as_deref(), Some("win"));
    let qg7 = mate_report.moves.iter().find(|m| m.uci == "g6g7").unwrap();
    assert_eq!(qg7.outcome, "win");
    assert!(!qg7.fifty_move_draw);
    let qh5 = mate_report.moves.iter().find(|m| m.uci == "g6h5").unwrap();
    assert_eq!(qh5.outcome, "draw");
    assert!(qh5.fifty_move_draw);

    // Cached lookup works offline via PracticeBackend::review_tablebase
    let dir = tempfile::tempdir().unwrap();
    let path = db(dir.path());
    PracticeStore::open(&path)
        .unwrap()
        .cache_tablebase(fen_hmc80, &raw, 10)
        .unwrap();
    let practice = PracticeBackend::open(&path).unwrap();
    let cached = practice.review_tablebase(fen_hmc80, None).await.unwrap();
    assert!(cached.eligible);
    assert!(cached.fifty_move_draw);
}

#[test]
fn find_position_scans_archive_directly_and_returns_exact_game_and_ply() {
    let dir = tempfile::tempdir().unwrap();
    let path = db(dir.path());
    let backend = backend_with_fake(&path, HashMap::new());

    let pgn1 = "[Event \"G1\"]\n[Site \"https://lichess.org/game1111\"]\n[Date \"2026.11.01\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bb5 1-0\n";
    let pgn2 = "[Event \"G2\"]\n[Site \"https://lichess.org/game2222\"]\n[Date \"2026.11.05\"]\n[White \"Carol\"]\n[Black \"Dave\"]\n[Result \"0-1\"]\n\n1. e4 Nc6 2. Nf3 e5 3. Bc4 0-1\n";
    backend.import_pgn(pgn1, Some(Platform::Lichess)).unwrap();
    backend.import_pgn(pgn2, Some(Platform::Lichess)).unwrap();

    // Position after 1. e4 e5 2. Nf3 Nc6 (reached via transposition in G2!)
    let target_fen = "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3";
    let res = backend
        .review_find_position(target_fen, Some("lichess:game1111"), None)
        .unwrap();

    assert_eq!(res.total_matches, 2);
    assert_eq!(res.matches[0].game_id, "lichess:game2222");
    assert_eq!(res.matches[0].ply, 4);
    assert_eq!(res.matches[0].played_san.as_deref(), Some("Bc4"));
    assert!(!res.matches[0].is_current_game);

    assert_eq!(res.matches[1].game_id, "lichess:game1111");
    assert_eq!(res.matches[1].ply, 4);
    assert_eq!(res.matches[1].played_san.as_deref(), Some("Bb5"));
    assert!(res.matches[1].is_current_game);
    assert!(res.index_complete);
    assert_eq!(res.indexed_games, 2);
    assert_eq!(res.total_games, 2);
}

#[test]
fn find_position_respects_legal_en_passant_castling_and_ignores_move_counters() {
    let dir = tempfile::tempdir().unwrap();
    let path = db(dir.path());
    let backend = backend_with_fake(&path, HashMap::new());

    // Game A: 1. e4 d6 2. e5 d5 (d6 en passant is NOT legally possible because d5 was a 1-square push).
    let pgn_no_ep = "[Event \"NoEP\"]\n[Site \"https://lichess.org/epno1111\"]\n[Date \"2026.11.01\"]\n[White \"PlayerA\"]\n[Black \"PlayerB\"]\n[Result \"*\"]\n\n1. e4 d6 2. e5 d5 *\n";
    // Game B: starts with White pawn on e5 and Black plays 2... d5 (d6 en passant IS legally possible).
    let pgn_legal_ep = "[Event \"LegalEP\"]\n[Site \"https://lichess.org/epyes111\"]\n[Date \"2026.11.02\"]\n[White \"PlayerC\"]\n[Black \"PlayerD\"]\n[Result \"*\"]\n[SetUp \"1\"]\n[FEN \"rnbqkbnr/pppppppp/8/4P3/8/8/PPPP1PPP/RNBQKBNR b KQkq - 0 2\"]\n\n2... d5 *\n";
    backend
        .import_pgn(pgn_no_ep, Some(Platform::Lichess))
        .unwrap();
    backend
        .import_pgn(pgn_legal_ep, Some(Platform::Lichess))
        .unwrap();

    // Query WITH legal en passant (different move counters 0 9 -> should match ONLY Game B!).
    let res_ep = backend
        .review_find_position(
            "rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq d6 0 9",
            None,
            None,
        )
        .unwrap();
    assert_eq!(res_ep.total_matches, 1);
    assert_eq!(res_ep.matches[0].game_id, "lichess:epyes111");
    assert_eq!(res_ep.matches[0].ply, 1);

    // Query WITHOUT en passant (different move counters 4 12 -> should match ONLY Game A!).
    let res_no_ep = backend
        .review_find_position(
            "rnbqkbnr/ppp1pppp/8/3pP3/8/8/PPPP1PPP/RNBQKBNR w KQkq - 4 12",
            None,
            None,
        )
        .unwrap();
    assert_eq!(res_no_ep.total_matches, 1);
    assert_eq!(res_no_ep.matches[0].game_id, "lichess:epno1111");
    assert_eq!(res_no_ep.matches[0].ply, 4);

    // Query with pseudo-legal ep after 1. e4 (no adjacent black pawn!) matches 1. e4 in Game A.
    let res_pseudo = backend
        .review_find_position(
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 5 10",
            None,
            None,
        )
        .unwrap();
    assert_eq!(res_pseudo.total_matches, 1);
    assert_eq!(res_pseudo.matches[0].game_id, "lichess:epno1111");
    assert_eq!(res_pseudo.matches[0].ply, 1);
}

#[test]
fn annotated_pgn_export_includes_selected_grades_variations_notes_and_reimports() {
    let dir = tempfile::tempdir().unwrap();
    let path = db(dir.path());
    let pgn = "[Event \"Annotated\"]\n[Site \"OpenPly\"]\n[Date \"2026.11.10\"]\n[Round \"-\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bc4 Bc5 1-0\n";
    let mut game = parse_pgn(pgn, Some(Platform::Lichess), 100)
        .remove(0)
        .unwrap();
    game.user_color = Some(Color::White);
    let fens = openply_engine::analyze::game_positions(&game).unwrap();
    let positions: Vec<PositionEval> = fens
        .iter()
        .enumerate()
        .map(|(i, fen)| PositionEval {
            fen: fen.clone(),
            depth: 12,
            lines: vec![line(
                game.moves.get(i).map(|m| m.uci.as_str()).unwrap_or("a2a3"),
                Score::Cp(if i == 3 { 150 } else { 20 }),
                &[game.moves.get(i).map(|m| m.uci.as_str()).unwrap_or("a2a3")],
            )],
            source: Some(EvalBackend::Desktop),
            search_ms: None,
        })
        .collect();
    let evals = GameEvals {
        game_id: game.id.clone(),
        profile: EngineProfile {
            id: "stockfish".into(),
            version: "18".into(),
            weights_hash: String::new(),
            backend: EvalBackend::Desktop,
            threads: 2,
            hash_mb: 512,
            skill_limit: None,
            ep_curve_version: "1".into(),
            protocol_version: 1,
        },
        positions,
    };
    let mut analysis = grade_game(
        &game,
        &evals,
        &GradingContext {
            white_rating: Some(1500),
            black_rating: Some(1500),
            rules_version: openply_analysis::RULES_VERSION.to_string(),
        },
        &GradeOptions::default(),
        100,
    )
    .unwrap();
    // Mark ply 4 (Nc6) as mistake and ply 5 (Bc4) as great
    analysis.plies[3].class = MoveClass::Mistake;
    analysis.plies[4].class = MoveClass::Great;

    {
        let archive = Archive::open(&path).unwrap();
        archive.upsert_game(&game).unwrap();
        archive.put_evals(&evals).unwrap();
        archive.put_analysis(&analysis).unwrap();
    }

    let backend = backend_with_fake(&path, HashMap::new());
    let exported = backend
        .export_annotated_pgn(
            &ExportPgnOptions {
                game_id: game.id.as_str().to_string(),
                include_grades: true,
                selected_classes: vec!["mistake".to_string()],
                include_evals: true,
                include_clocks: true,
                include_coach_notes: false,
                variations: vec![ExportVariation {
                    ply: 3, // alternative to 2... Nc6
                    name: Some("Petrov".to_string()),
                    moves: vec![ExportVariationNode {
                        uci: "g8f6".to_string(),
                        san: "Nf6".to_string(),
                        note: Some("Avoids the Ruy Lopez {sharp!}".to_string()),
                        children: vec![ExportVariationNode {
                            uci: "f3e5".to_string(),
                            san: "Nxe5".to_string(),
                            note: None,
                            children: vec![],
                        }],
                    }],
                }],
                notes: vec![ExportNote {
                    ply: 4,
                    text: "Normal developing move".to_string(),
                }],
            },
            CoachLanguage::En,
        )
        .unwrap();

    assert!(exported.verified, "warning: {:?}", exported.warning);
    assert_eq!(exported.reimported_plies, game.moves.len());
    assert!(
        exported.pgn.contains("Nc6?"),
        "mistake selected: {}",
        exported.pgn
    );
    assert!(
        !exported.pgn.contains("Bc4!"),
        "great not selected: {}",
        exported.pgn
    );
    assert!(
        exported
            .pgn
            .contains("({ Petrov } 2... Nf6 { Avoids the Ruy Lopez (sharp!) } 3. Nxe5)"),
        "{}",
        exported.pgn
    );
    assert!(
        exported.pgn.contains("Normal developing move"),
        "{}",
        exported.pgn
    );

    // Re-importing the exported PGN into a fresh archive succeeds cleanly
    let import_dir = tempfile::tempdir().unwrap();
    let import_backend = backend_with_fake(&db(import_dir.path()), HashMap::new());
    let outcome = import_backend.import_pgn(&exported.pgn, None).unwrap();
    assert_eq!(outcome.inserted, 1);
    assert!(outcome.errors.is_empty());

    let _ = coach_notes(&game, &analysis);
}
