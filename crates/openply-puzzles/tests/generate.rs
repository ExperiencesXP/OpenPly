use openply_core::{Game, GameAnalysis, GameEvals};
use openply_puzzles::csv::{play, position};
use openply_puzzles::generate::{NotAPuzzle, generate_from_analysis, puzzle_for_move};
use openply_puzzles::model::{PuzzleConvention, PuzzleSource};
use serde_json::json;
use shakmaty::EnPassantMode;
use shakmaty::fen::Fen;

const SAMPLE: &str = "q3k1nr/1pp1nQpp/3p4/1P2p3/4P3/B1PP1b2/B5PP/5K2 b k - 0 17";

fn fen_after(fen: &str, uci: &str) -> String {
    let board = play(&position(fen).unwrap(), uci).unwrap();
    Fen::from_position(&board, EnPassantMode::Legal).to_string()
}

fn game(fen: &str, actual: &str) -> Game {
    serde_json::from_value(json!({
        "id": "lichess:fixture", "alternate_ids": [], "source": "lichess", "platform": "lichess",
        "external_id": "fixture", "url": "https://lichess.org/fixture",
        "white": {"name":"solver","rating":1740,"title":null},
        "black": {"name":"opponent","rating":1750,"title":null}, "user_color":"w",
        "result":"*", "termination":null,
        "time_control": {"raw":"600+0","initial_ms":600000,"increment_ms":0,"delay_ms":0,"delay_kind":"none","periods":[],"daily_seconds_per_move":null,"speed":"rapid","speed_origin":"platform"},
        "rated":true, "started_at":null, "initial_fen":fen,
        "moves": [{"ply":1,"san":"Bb3","uci":actual,"fen_after":"","clock_ms":null,"think_ms":null}],
        "opening":null, "pgn":"", "tags":[], "favourite":false, "imported_at":0, "updated_at":0
    })).unwrap()
}

fn analysis(score: serde_json::Value, pv: Vec<&str>) -> GameAnalysis {
    serde_json::from_value(json!({
        "game_id":"lichess:fixture",
        "profile":{"id":"sf","version":"1","weightsHash":"x","backend":"desktop","threads":1,"hashMb":16,"skillLimit":null,"epCurveVersion":"1","protocolVersion":1},
        "grading":{"white_rating":1740,"black_rating":1750,"rules_version":"test"},
        "status":"complete","depth":24,
        "plies":[{
            "ply":1,"color":"w","san":"Bb3","uci":"a2b3","phase":"middlegame",
            "score_before":score,"score_after":{"kind":"cp","value":0},
            "ep_before":1.0,"ep_after":0.2,"ep_loss":0.8,"class":"blunder","overridden_band":null,
            "turning_point":false,"best_uci":pv[0],"best_pv":pv,"ep_if_best":1.0,"think_ms":null,
            "pressure":null,"motifs":[],"blunder_cause":"mate","sacrificed_material":0,"best_class":"brilliant","move_accuracy":0.0
        }],
        "accuracy":{"method":"lichess","white":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null},"black":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null}},
        "alt_accuracy":{"method":"chess_com_style","white":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null},"black":{"overall":50.0,"opening":null,"middlegame":null,"endgame":null}},
        "ratings":{"white":null,"black":null,"method":"test"},"phase_starts":[null,null],"created_at":0
    })).unwrap()
}

fn evals(fen: &str, alternatives: Vec<serde_json::Value>) -> GameEvals {
    serde_json::from_value(json!({
        "game_id":"lichess:fixture",
        "profile":{"id":"sf","version":"1","weightsHash":"x","backend":"desktop","threads":1,"hashMb":16,"skillLimit":null,"epCurveVersion":"1","protocolVersion":1},
        "positions":[{"fen":fen,"depth":24,"lines":alternatives}]
    })).unwrap()
}

#[test]
fn generates_the_forced_line_theme_and_game_origin_from_stored_analysis() {
    let fen = fen_after(SAMPLE, "e8d7");
    let game = game(&fen, "a2b3");
    let analysis = analysis(
        json!({"kind":"mate","value":2}),
        vec!["a2e6", "d7d8", "f7f8", "d8e8"],
    );
    let evals = evals(
        &fen,
        vec![
            json!({"uci":"a2e6","score":{"kind":"mate","value":2},"pv":["a2e6","d7d8","f7f8"],"depth":24,"nodes":null}),
            json!({"uci":"a2b1","score":{"kind":"cp","value":20},"pv":["a2b1"],"depth":24,"nodes":null}),
        ],
    );
    let puzzles = generate_from_analysis(&game, &analysis, Some(&evals), false);
    assert_eq!(puzzles.len(), 1);
    let puzzle = &puzzles[0];
    assert_eq!(
        puzzle.moves,
        ["a2e6", "d7d8", "f7f8"],
        "nothing after mate is retained"
    );
    assert_eq!(puzzle.convention, PuzzleConvention::SolverFirst);
    assert_eq!(puzzle.source, PuzzleSource::Game);
    assert!(puzzle.accepted_moves.is_empty());
    assert!(puzzle.themes.iter().any(|theme| theme == "mateIn2"));
    assert!(puzzle.themes.iter().any(|theme| theme == "brilliant"));
    let origin = puzzle.origin.as_ref().unwrap();
    assert_eq!(origin.game_id, "lichess:fixture");
    assert_eq!(origin.ply, 1);
    assert_eq!(origin.opponent, "opponent");
    assert_eq!(puzzle.rating, 1740);
}

#[test]
fn errors_for_the_selected_side_become_puzzles_even_without_a_clear_win() {
    let fen = fen_after(SAMPLE, "e8d7");
    let game = game(&fen, "a2b3");
    let quiet = analysis(json!({"kind":"cp","value":80}), vec!["a2e6"]);
    assert_eq!(generate_from_analysis(&game, &quiet, None, false).len(), 1);
    let mut defensive = analysis(json!({"kind":"cp","value":-90}), vec!["a2e6"]);
    defensive.plies[0].class = openply_core::MoveClass::Inaccuracy;
    assert_eq!(
        generate_from_analysis(&game, &defensive, None, false).len(),
        1
    );
    defensive.plies[0].class = openply_core::MoveClass::Good;
    assert!(generate_from_analysis(&game, &defensive, None, false).is_empty());

    let mut opponent_game = game.clone();
    opponent_game.user_color = Some(openply_core::Color::Black);
    let winning = analysis(
        json!({"kind":"mate","value":2}),
        vec!["a2e6", "d7d8", "f7f8"],
    );
    assert!(generate_from_analysis(&opponent_game, &winning, None, false).is_empty());
    assert_eq!(
        generate_from_analysis(&opponent_game, &winning, None, true).len(),
        1
    );
}

#[test]
fn a_back_rank_mate_is_tagged_from_the_existing_motif_detector() {
    let fen = "6k1/5ppp/8/8/8/8/8/R5K1 w - - 0 1";
    let game = game(fen, "a1a2");
    let analysis = analysis(json!({"kind":"mate","value":1}), vec!["a1a8"]);
    let puzzles = generate_from_analysis(&game, &analysis, None, false);
    assert_eq!(puzzles.len(), 1);
    assert_eq!(puzzles[0].moves, ["a1a8"]);
    assert!(puzzles[0].themes.iter().any(|theme| theme == "mateIn1"));
    assert!(
        puzzles[0]
            .themes
            .iter()
            .any(|theme| theme == "backRankMate")
    );
}

#[test]
fn a_picked_error_from_a_level_position_is_a_single_move_drill() {
    let fen = fen_after(SAMPLE, "e8d7");
    let game = game(&fen, "a2b3");
    let level = analysis(
        json!({"kind":"cp","value":80}),
        vec!["a2e6", "d7d8", "f7f8"],
    );
    assert_eq!(
        generate_from_analysis(&game, &level, None, false)[0].moves,
        ["a2e6"]
    );
    let evals = evals(
        &fen,
        vec![
            json!({"uci":"a2e6","score":{"kind":"cp","value":80},"pv":["a2e6"],"depth":24,"nodes":null}),
            json!({"uci":"a2b1","score":{"kind":"cp","value":45},"pv":["a2b1"],"depth":24,"nodes":null}),
            json!({"uci":"a3c1","score":{"kind":"cp","value":-60},"pv":["a3c1"],"depth":24,"nodes":null}),
        ],
    );
    let puzzle = puzzle_for_move(&game, &level, Some(&evals), 1).unwrap();
    assert_eq!(
        puzzle.moves,
        ["a2e6"],
        "the follow-up is not forcing, so only the move"
    );
    assert_eq!(puzzle.accepted_moves, ["a2b1"], "within 50cp of the best");
    assert_eq!(
        puzzle.id, "game:lichess:fixture:1",
        "the same id the generator would use"
    );
}

#[test]
fn a_picked_winning_error_keeps_the_forcing_line() {
    let fen = fen_after(SAMPLE, "e8d7");
    let game = game(&fen, "a2b3");
    let winning = analysis(
        json!({"kind":"mate","value":2}),
        vec!["a2e6", "d7d8", "f7f8", "d8e8"],
    );
    let puzzle = puzzle_for_move(&game, &winning, None, 1).unwrap();
    assert_eq!(puzzle.moves, ["a2e6", "d7d8", "f7f8"]);
}

#[test]
fn picked_moves_that_cannot_be_drills_say_why() {
    let fen = fen_after(SAMPLE, "e8d7");
    let game = game(&fen, "a2b3");
    let level = analysis(json!({"kind":"cp","value":80}), vec!["a2e6"]);
    assert_eq!(
        puzzle_for_move(&game, &level, None, 2).unwrap_err(),
        NotAPuzzle::NoSuchMove
    );

    let mut good = level.clone();
    good.plies[0].class = openply_core::MoveClass::Good;
    assert_eq!(
        puzzle_for_move(&game, &good, None, 1).unwrap_err(),
        NotAPuzzle::NotAnError
    );

    let mut no_line = level.clone();
    no_line.plies[0].best_pv.clear();
    assert_eq!(
        puzzle_for_move(&game, &no_line, None, 1).unwrap_err(),
        NotAPuzzle::NoSolution
    );

    let illegal = analysis(json!({"kind":"cp","value":80}), vec!["e2e4"]);
    assert_eq!(
        puzzle_for_move(&game, &illegal, None, 1).unwrap_err(),
        NotAPuzzle::NoSolution
    );
}

#[test]
fn shield_requires_an_owned_error_and_a_legal_reply_after_the_trap() {
    use openply_core::{Color, MoveClass, START_FEN};
    use openply_puzzles::generate::shield_drills;
    let mut game = game(START_FEN, "f2f3");
    game.moves[0].fen_after = fen_after(START_FEN, "f2f3");
    let mut analysis = analysis(json!({"kind":"cp","value":35}), vec!["e2e4", "c7c5"]);
    let entry = &mut analysis.plies[0];
    entry.uci = "f2f3".into();
    entry.san = "f3".into();
    entry.ep_loss = 0.15;
    entry.class = MoveClass::Mistake;
    let mut reply = entry.clone();
    reply.color = Color::Black;
    reply.ply = 2;
    reply.best_uci = Some("e7e5".into());
    reply.best_pv = vec!["e7e5".into(), "g2g4".into(), "d8h4".into(), "a1a1".into()];
    analysis.plies.push(reply);
    let drills = |game: &Game, analysis: &GameAnalysis| {
        shield_drills(game, analysis, None, Default::default())
    };
    let result = drills(&game, &analysis);
    assert_eq!(result.len(), 1);
    let drill = &result[0];
    assert_eq!(drill.trap, "f2f3");
    assert_eq!(drill.safe, "e2e4");
    assert_eq!(drill.refutation, ["e7e5", "g2g4", "d8h4"]);
    assert_eq!(drill.note.ply, 1);
    for side in [None, Some(Color::Black)] {
        game.user_color = side;
        assert!(drills(&game, &analysis).is_empty());
    }
    game.user_color = Some(Color::White);
    analysis.plies[0].ep_loss = 0.149;
    assert!(drills(&game, &analysis).is_empty());
    analysis.plies[0].ep_loss = 0.3;
    analysis.plies[0].class = MoveClass::Inaccuracy;
    assert!(drills(&game, &analysis).is_empty());
    analysis.plies[0].class = MoveClass::Blunder;
    for invalid in ["f2f3", "e2e6"] {
        analysis.plies[0].best_uci = Some(invalid.into());
        assert!(drills(&game, &analysis).is_empty());
    }
    analysis.plies[0].best_uci = Some("e2e4".into());
    analysis.plies.pop();
    assert!(drills(&game, &analysis).is_empty());
    let mut stored = evals(START_FEN, vec![]);
    stored.positions.push(evals(&game.moves[0].fen_after, vec![
        json!({"uci":"e7e5","score":{"kind":"cp","value":60},"pv":["e7e5"],"depth":24,"nodes":null})
    ]).positions.remove(0));
    assert_eq!(
        shield_drills(&game, &analysis, Some(&stored), Default::default())[0].refutation,
        ["e7e5"]
    );
}

#[test]
fn a_mating_alternative_is_accepted_when_the_best_line_has_a_centipawn_score() {
    let fen = fen_after(SAMPLE, "e8d7");
    let game = game(&fen, "a2b3");
    for best in [600, 80] {
        let analysis = analysis(json!({"kind":"cp","value":best}), vec!["a2e6"]);
        let evals = evals(
            &fen,
            vec![
                json!({"uci":"a2e6","score":{"kind":"cp","value":best},"pv":["a2e6"],"depth":24,"nodes":null}),
                json!({"uci":"a2b1","score":{"kind":"mate","value":4},"pv":["a2b1"],"depth":24,"nodes":null}),
                json!({"uci":"a3c1","score":{"kind":"mate","value":-4},"pv":["a3c1"],"depth":24,"nodes":null}),
            ],
        );
        let puzzles = generate_from_analysis(&game, &analysis, Some(&evals), false);
        assert_eq!(puzzles[0].accepted_moves, ["a2b1"], "best move at {best}cp");
    }
}
