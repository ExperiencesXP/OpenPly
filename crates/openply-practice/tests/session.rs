use openply_core::{Color, GameEvals, GameResult, Line, MoveRecord, PositionEval, Score};
use openply_practice::session::{
    PracticeGameInput, build_practice_game, game_fens, grade_practice, mini_review, practice_evals,
};

fn fixture() -> (PracticeGameInput, Vec<PositionEval>) {
    let parsed = openply_import::pgn::parse_pgn(
        "[Event \"mate\"]\n[White \"A\"]\n[Black \"Me\"]\n[Result \"0-1\"]\n\n1. f3 e5 2. g4 Qh4# 0-1",
        None,
        0,
    )
    .remove(0)
    .unwrap();
    let input = PracticeGameInput {
        initial_fen: parsed.initial_fen.clone(),
        user_color: Color::Black,
        result: GameResult::BlackWins,
        started_at: 100,
        moves: parsed.moves.clone(),
        origin: None,
        time_control: None,
        opponent_name: None,
        opponent_rating: None,
    };
    let game = build_practice_game(&input, 1_000).unwrap();
    let fens = game_fens(&game).unwrap();
    let evaluations = fens
        .iter()
        .enumerate()
        .map(|(index, fen)| PositionEval {
            source: None,
            search_ms: None,
            fen: fen.clone(),
            depth: 12,
            lines: if index + 1 == fens.len() {
                Vec::new()
            } else {
                let uci = game.moves[index].uci.clone();
                vec![Line {
                    uci: uci.clone(),
                    score: Score::Cp(20),
                    pv: vec![uci],
                    depth: 12,
                    nodes: None,
                }]
            },
        })
        .collect();
    (input, evaluations)
}

#[test]
fn a_practice_game_is_legal_tagged_and_graded_by_the_existing_pipeline() {
    let (input, evaluations) = fixture();
    let game = build_practice_game(&input, 1_000).unwrap();
    assert!(game.id.as_str().starts_with("practice:"));
    assert_eq!(game.tags, vec!["practice"]);
    assert_eq!(game.platform, openply_core::Platform::Practice);
    assert_eq!(game.user_color, Some(Color::Black));
    assert_eq!(game.result, GameResult::BlackWins);
    assert_eq!(game.moves.len(), 4);
    let evals: GameEvals = practice_evals(&game, evaluations).unwrap();
    let analysis = grade_practice(&game, &evals, 2_000).unwrap();
    assert_eq!(analysis.plies.len(), 4);
    assert_eq!(analysis.plies.last().unwrap().score_after, Score::Mate(1));
    let review = mini_review(&game, &analysis);
    assert_eq!(review.game_id, game.id.as_str());
    assert!(review.accuracy.is_some());
    assert_eq!(review.mistakes.len(), 0);
}

#[test]
fn missing_evaluations_are_rejected_instead_of_faking_a_review() {
    let (input, mut evaluations) = fixture();
    evaluations.pop();
    let game = build_practice_game(&input, 1_000).unwrap();
    assert!(practice_evals(&game, evaluations).is_err());
}

#[test]
fn move_records_can_be_derived_from_uci_for_play_from_position() {
    let (mut input, _) = fixture();
    input.moves = input
        .moves
        .iter()
        .map(|mv| MoveRecord {
            ply: mv.ply,
            san: String::new(),
            uci: mv.uci.clone(),
            fen_after: String::new(),
            clock_ms: None,
            think_ms: None,
        })
        .collect();
    let game = build_practice_game(&input, 1_000).unwrap();
    assert_eq!(game.moves[0].san, "f3");
    assert_eq!(game.moves[3].san, "Qh4#");
    assert!(game.moves.iter().all(|mv| !mv.fen_after.is_empty()));
}

#[test]
fn a_game_that_starts_with_black_to_move_is_numbered_from_there() {
    let (mut input, _) = fixture();
    let parsed = openply_import::pgn::parse_pgn(
        "[White \"A\"]\n[Black \"Me\"]\n[Result \"*\"]\n[SetUp \"1\"]\n[FEN \"4k3/8/8/8/8/8/4P3/4K3 b - - 0 12\"]\n\n12... Kd7 13. e4 Kd6 *",
        None,
        0,
    )
    .remove(0)
    .unwrap();
    input.initial_fen = parsed.initial_fen;
    input.moves = parsed.moves;
    let game = build_practice_game(&input, 1_000).unwrap();
    assert!(game.pgn.contains("\n12... Kd7 13. e4 Kd6 "), "{}", game.pgn);
}
