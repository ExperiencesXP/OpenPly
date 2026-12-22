//! Blunder causes on game puzzles. Every game and analysis here is synthetic.

use openply_core::{BlunderCause, Game, GameAnalysis, MoveClass, START_FEN};
use openply_puzzles::csv::{play, position};
use openply_puzzles::generate::{generate_from_analysis, puzzle_for_move};
use openply_puzzles::model::{Puzzle, PuzzleOrigin};
use serde_json::{Value, json};
use shakmaty::EnPassantMode;
use shakmaty::fen::Fen;

/// 3.Nxe5 gives the knight away to Nxe5.
const MOVES: [&str; 6] = ["e2e4", "e7e5", "g1f3", "b8c6", "f3e5", "c6e5"];

fn game() -> Game {
    let mut fen = START_FEN.to_string();
    let moves: Vec<Value> = MOVES
        .iter()
        .enumerate()
        .map(|(index, uci)| {
            let board = play(&position(&fen).unwrap(), uci).unwrap();
            fen = Fen::from_position(&board, EnPassantMode::Legal).to_string();
            json!({"ply":index + 1,"san":uci,"uci":uci,"fen_after":fen,"clock_ms":null,"think_ms":null})
        })
        .collect();
    serde_json::from_value(json!({
        "id": "lichess:fixture", "alternate_ids": [], "source": "lichess", "platform": "lichess",
        "external_id": "fixture", "url": "https://lichess.org/fixture",
        "white": {"name":"solver","rating":1500,"title":null},
        "black": {"name":"opponent","rating":1500,"title":null}, "user_color":"w",
        "result":"*", "termination":null,
        "time_control": {"raw":"600+0","initial_ms":600000,"increment_ms":0,"delay_ms":0,"delay_kind":"none","periods":[],"daily_seconds_per_move":null,"speed":"rapid","speed_origin":"platform"},
        "rated":true, "started_at":null, "initial_fen":START_FEN, "moves":moves,
        "opening":null, "pgn":"", "tags":[], "favourite":false, "imported_at":0, "updated_at":0
    }))
    .unwrap()
}

/// White's three moves are errors with different causes: a synthetic `hung_piece` on ply 1, a
/// synthetic `allowed_fork` on ply 3 and, on ply 5, an `other` stored before the finer causes.
/// Black's ply 2 carries a cause too, to check that the opponent's is never selected.
fn analysis() -> GameAnalysis {
    let ply = |number: usize, class: &str, cause: Value, best: &str| {
        json!({
            "ply":number,"color":if number % 2 == 1 {"w"} else {"b"},
            "san":MOVES[number - 1],"uci":MOVES[number - 1],"phase":"opening",
            "score_before":{"kind":"cp","value":20},"score_after":{"kind":"cp","value":-300},
            "ep_before":0.5,"ep_after":0.2,"ep_loss":0.3,"class":class,"overridden_band":null,
            "turning_point":false,"best_uci":best,"best_pv":[best],"ep_if_best":0.5,"think_ms":null,
            "pressure":null,"motifs":[],"blunder_cause":cause,"sacrificed_material":0,
            "best_class":null,"move_accuracy":0.0
        })
    };
    serde_json::from_value(json!({
        "game_id":"lichess:fixture",
        "profile":{"id":"sf","version":"1","weightsHash":"x","backend":"desktop","threads":1,"hashMb":16,"skillLimit":null,"epCurveVersion":"1","protocolVersion":1},
        "grading":{"white_rating":1500,"black_rating":1500,"rules_version":"test"},
        "status":"complete","depth":24,
        "plies":[
            ply(1, "blunder", json!("hung_piece"), "d2d4"),
            ply(2, "blunder", json!("hung_piece"), "c7c5"),
            ply(3, "blunder", json!("allowed_fork"), "d2d4"),
            ply(4, "good", Value::Null, "b8c6"),
            ply(5, "blunder", json!("other"), "f1c4"),
            ply(6, "good", Value::Null, "c6e5"),
        ],
        "accuracy":{"method":"lichess","white":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null},"black":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null}},
        "alt_accuracy":{"method":"chess_com_style","white":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null},"black":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null}},
        "ratings":{"white":null,"black":null,"method":"test"},"phase_starts":[null,null],"created_at":0
    }))
    .unwrap()
}

fn origin(puzzle: &Puzzle) -> &PuzzleOrigin {
    puzzle.origin.as_ref().unwrap()
}

fn causes(puzzles: &[Puzzle]) -> Vec<(u16, Option<BlunderCause>)> {
    puzzles
        .iter()
        .map(|puzzle| (origin(puzzle).ply, origin(puzzle).blunder_cause))
        .collect()
}

#[test]
fn unfiltered_generation_keeps_every_error_and_records_current_causes() {
    let (game, analysis) = (game(), analysis());
    let puzzles = generate_from_analysis(&game, &analysis, None, false);
    assert_eq!(
        causes(&puzzles),
        [
            (1, Some(BlunderCause::HungPiece)),
            (3, Some(BlunderCause::AllowedFork)),
            // Read again from the reply Nxe5, as Insights does.
            (5, Some(BlunderCause::HungPiece)),
        ]
    );
    assert_eq!(
        generate_from_analysis(&game, &analysis, None, true).len(),
        4
    );
    assert_eq!(
        analysis.plies[4].blunder_cause,
        Some(BlunderCause::Other),
        "the caller's analysis is untouched"
    );
    assert_eq!(
        puzzle_for_move(&game, &analysis, None, 5).unwrap(),
        puzzles[2]
    );
}

#[test]
fn an_error_without_a_current_blunder_cause_records_none() {
    let game = game();
    let first_cause = |analysis: &GameAnalysis| {
        let puzzle = puzzle_for_move(&game, analysis, None, 3).unwrap();
        origin(&puzzle).blunder_cause
    };
    let mut missing = analysis();
    missing.plies[2].blunder_cause = None;
    assert_eq!(first_cause(&missing), None);

    let mut not_a_blunder = analysis();
    not_a_blunder.plies[2].class = MoveClass::Mistake;
    assert_eq!(first_cause(&not_a_blunder), None);

    let mut earlier_move_changed = analysis();
    earlier_move_changed.plies[0].uci = "d2d4".into();
    assert_eq!(first_cause(&earlier_move_changed), None);

    let mut another_game = analysis();
    another_game.game_id = serde_json::from_value(json!("lichess:elsewhere")).unwrap();
    assert_eq!(first_cause(&another_game), None);
}

#[test]
fn serialized_origins_stay_compatible() {
    let legacy = json!({
        "game_id":"lichess:fixture","ply":3,"opponent":"opponent",
        "player_color":"w","mistake_class":"blunder"
    });
    let read = |cause: Option<Value>| {
        let mut stored = legacy.clone();
        if let Some(cause) = cause {
            stored["blunder_cause"] = cause;
        }
        serde_json::from_value::<PuzzleOrigin>(stored).unwrap()
    };
    for stored in [
        None,
        Some(Value::Null),
        Some(json!("a_cause_from_a_newer_build")),
        Some(json!(7)),
    ] {
        let origin = read(stored);
        assert_eq!(origin.blunder_cause, None);
        let written = serde_json::to_value(&origin).unwrap();
        assert!(written.get("blunder_cause").is_none());
    }
    let tagged = read(Some(json!("allowed_fork")));
    assert_eq!(tagged.blunder_cause, Some(BlunderCause::AllowedFork));
    let written = serde_json::to_value(&tagged).unwrap();
    assert_eq!(written["blunder_cause"], "allowed_fork");
    assert_eq!(
        serde_json::from_value::<PuzzleOrigin>(written).unwrap(),
        tagged
    );
}
