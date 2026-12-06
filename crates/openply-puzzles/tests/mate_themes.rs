//! Mate themes describe what the stored puzzle line actually does.

use openply_core::{Game, GameAnalysis};
use openply_puzzles::generate::{generate_from_analysis, puzzle_for_move};
use serde_json::json;

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

fn game() -> Game {
    serde_json::from_value(json!({
        "id": "lichess:fixture", "alternate_ids": [], "source": "lichess", "platform": "lichess",
        "external_id": "fixture", "url": "https://lichess.org/fixture",
        "white": {"name":"solver","rating":1740,"title":null},
        "black": {"name":"opponent","rating":1750,"title":null}, "user_color":"w",
        "result":"*", "termination":null,
        "time_control": {"raw":"600+0","initial_ms":600000,"increment_ms":0,"delay_ms":0,"delay_kind":"none","periods":[],"daily_seconds_per_move":null,"speed":"rapid","speed_origin":"platform"},
        "rated":true, "started_at":null, "initial_fen":START,
        "moves": [{"ply":1,"san":"a3","uci":"a2a3","fen_after":"","clock_ms":null,"think_ms":null}],
        "opening":null, "pgn":"", "tags":[], "favourite":false, "imported_at":0, "updated_at":0
    }))
    .unwrap()
}

fn analysis(score: serde_json::Value, pv: Vec<&str>) -> GameAnalysis {
    serde_json::from_value(json!({
        "game_id":"lichess:fixture",
        "profile":{"id":"sf","version":"1","weightsHash":"x","backend":"desktop","threads":1,"hashMb":16,"skillLimit":null,"epCurveVersion":"1","protocolVersion":1},
        "grading":{"white_rating":1740,"black_rating":1750,"rules_version":"test"},
        "status":"complete","depth":24,
        "plies":[{
            "ply":1,"color":"w","san":"a3","uci":"a2a3","phase":"opening",
            "score_before":score,"score_after":{"kind":"cp","value":0},
            "ep_before":1.0,"ep_after":0.2,"ep_loss":0.8,"class":"blunder","overridden_band":null,
            "turning_point":false,"best_uci":pv[0],"best_pv":pv,"ep_if_best":1.0,"think_ms":null,
            "pressure":null,"motifs":[],"blunder_cause":null,"sacrificed_material":0,"best_class":null,"move_accuracy":0.0
        }],
        "accuracy":{"method":"lichess","white":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null},"black":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null}},
        "alt_accuracy":{"method":"chess_com_style","white":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null},"black":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null}},
        "ratings":{"white":null,"black":null,"method":"test"},"phase_starts":[null,null],"created_at":0
    }))
    .unwrap()
}

fn has(themes: &[String], theme: &str) -> bool {
    themes.iter().any(|candidate| candidate == theme)
}

#[test]
fn a_drill_from_a_position_where_the_solver_is_mated_is_not_a_mate_puzzle() {
    let lost = analysis(json!({"kind":"mate","value":-3}), vec!["e2e4"]);
    let puzzle = puzzle_for_move(&game(), &lost, None, 1).unwrap();
    assert_eq!(puzzle.moves, ["e2e4"]);
    assert!(!has(&puzzle.themes, "mate"), "{:?}", puzzle.themes);
    assert!(
        !puzzle
            .themes
            .iter()
            .any(|theme| theme.starts_with("mateIn")),
        "{:?}",
        puzzle.themes
    );
}

#[test]
fn a_truncated_long_mate_is_tagged_mate_without_a_wrong_mate_in_n() {
    let pv = vec![
        "e2e4", "e7e5", "g1f3", "b8c6", "f1c4", "g8f6", "b1c3", "f8c5", "d2d3", "d7d6", "c1g5",
        "h7h6", "g5h4",
    ];
    let long = analysis(json!({"kind":"mate","value":7}), pv);
    let puzzles = generate_from_analysis(&game(), &long, None, false);
    assert_eq!(puzzles.len(), 1);
    assert_eq!(puzzles[0].moves.len(), 9, "MAX_PV_PLIES");
    assert!(has(&puzzles[0].themes, "mate"));
    assert!(
        !puzzles[0]
            .themes
            .iter()
            .any(|theme| theme.starts_with("mateIn")),
        "{:?}",
        puzzles[0].themes
    );
}

#[test]
fn a_line_that_reaches_mate_keeps_its_mate_in_n() {
    // Fool's-mate pattern with colours reversed: 1. e4 f6 2. d4 g5 3. Qh5#.
    let mut game = game();
    game.moves[0].uci = "e2e4".into();
    let line = analysis(
        json!({"kind":"mate","value":3}),
        vec!["e2e4", "f7f6", "d2d4", "g7g5", "d1h5"],
    );
    let puzzles = generate_from_analysis(&game, &line, None, false);
    assert_eq!(puzzles[0].moves.len(), 5);
    assert!(has(&puzzles[0].themes, "mate"));
    assert!(
        has(&puzzles[0].themes, "mateIn3"),
        "{:?}",
        puzzles[0].themes
    );
}
