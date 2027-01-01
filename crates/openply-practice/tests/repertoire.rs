use openply_core::{Color, Game};
use openply_practice::repertoire::{
    DeviationBy, Repertoire, ReviewSchedule, expected_move, find_repertoire_deviation,
    mine_repertoire, opponent_move, repertoire_from_pgn,
};

fn games() -> Vec<Game> {
    let pgn = concat!(
        "[Event \"win\"]\n[White \"Me\"]\n[Black \"A\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0\n\n",
        "[Event \"draw\"]\n[White \"Me\"]\n[Black \"B\"]\n[Result \"1/2-1/2\"]\n\n1. e4 c5 2. Nf3 d6 1/2-1/2\n"
    );
    openply_import::pgn::parse_pgn(pgn, None, 0)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
}

#[test]
fn mining_counts_frequency_score_and_opponent_replies_per_position() {
    let repertoire = mine_repertoire("My White games", Color::White, &games(), 8);
    assert_eq!(repertoire.name, "My White games");
    let start = repertoire
        .positions
        .iter()
        .find(|position| {
            position
                .fen
                .starts_with("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w")
        })
        .unwrap();
    let e4 = start.moves.iter().find(|mv| mv.uci == "e2e4").unwrap();
    assert_eq!(e4.games, 2);
    assert_eq!(e4.wins, 1);
    assert_eq!(e4.draws, 1);
    assert_eq!(e4.losses, 0);
    assert_eq!(e4.score(), 0.75);
    assert_eq!(expected_move(&repertoire, &start.fen).unwrap().uci, "e2e4");

    let after_e4 = repertoire
        .positions
        .iter()
        .find(|position| position.moves.len() == 2)
        .unwrap();
    assert_eq!(after_e4.moves.iter().map(|mv| mv.games).sum::<u32>(), 2);
    let mut replies = std::collections::BTreeSet::new();
    for seed in 0..100 {
        replies.insert(
            opponent_move(&repertoire, &after_e4.fen, seed)
                .unwrap()
                .uci
                .clone(),
        );
    }
    assert!(replies.contains("e7e5"));
    assert!(replies.contains("c7c5"));
}

#[test]
fn pgn_import_builds_a_repertoire_per_colour() {
    let pgn = "[Event \"line\"]\n[White \"Me\"]\n[Black \"A\"]\n[Result \"0-1\"]\n\n1. d4 d5 2. c4 dxc4 0-1";
    let black = repertoire_from_pgn("Black lines", Color::Black, pgn, 4).unwrap();
    assert!(black.positions.iter().any(|position| {
        position.fen.contains(" b ")
            && position
                .moves
                .iter()
                .any(|mv| mv.uci == "d7d5" && mv.games == 1 && mv.wins == 1)
    }));
}

#[test]
fn unfinished_pgn_lines_keep_their_start_and_do_not_invent_game_results() {
    let fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
    let pgn = format!(
        "[Event \"Study\"]\n[SetUp \"1\"]\n[FEN \"{fen}\"]\n[Result \"*\"]\n\n1... c5 2. Nf3 *"
    );
    let repertoire = repertoire_from_pgn("Sicilian", Color::Black, &pgn, 8).unwrap();
    assert_eq!(repertoire.initial_fen.as_deref(), Some(fen));
    let expected = expected_move(&repertoire, fen).unwrap();
    assert_eq!(expected.uci, "c7c5");
    assert_eq!(expected.book_weight, 1);
    assert_eq!(expected.games, 0);
    assert_eq!((expected.wins, expected.draws, expected.losses), (0, 0, 0));
}

#[test]
fn spaced_repetition_requeues_mistakes_and_grows_correct_intervals() {
    let now = 1_800_000_000_000;
    let new = ReviewSchedule::new(now);
    assert_eq!(new.due_at, now);
    let wrong = new.review(false, now);
    assert_eq!(wrong.due_at, now + 10 * 60 * 1_000);
    assert_eq!(wrong.interval_days, 0);
    assert_eq!(wrong.lapses, 1);
    assert_eq!(wrong.repetitions, 0);
    assert_eq!(wrong.ease, 2.3);

    let first = new.review(true, now);
    assert_eq!(first.interval_days, 1);
    assert_eq!(first.due_at, now + 86_400_000);
    let second = first.review(true, now + 86_400_000);
    assert_eq!(second.interval_days, 3);
    assert_eq!(second.repetitions, 2);
    let third = second.review(true, now + 4 * 86_400_000);
    assert_eq!(third.interval_days, 8);
    assert!(third.ease > second.ease);
}

fn reviewed(moves: &str, color: Color) -> Game {
    let mut game = openply_import::pgn::parse_pgn(
        &format!("[Event \"Review\"]\n[Result \"*\"]\n\n{moves} *"),
        None,
        0,
    )
    .remove(0)
    .unwrap();
    game.user_color = Some(color);
    game
}

fn prepared(name: &str, moves: &str, color: Color) -> Repertoire {
    repertoire_from_pgn(name, color, &format!("[Event \"Line\"]\n\n{moves} *"), 12).unwrap()
}

#[test]
fn user_deviation_uses_the_longest_prefix_and_all_prepared_moves() {
    let game = reviewed("1. e4 e5 2. Bc4", Color::White);
    let short = prepared("Sicilian", "1. e4 c5", Color::White);
    let long = repertoire_from_pgn(
        "Open games",
        Color::White,
        "[Event \"A\"]\n\n1. e4 e5 2. Nf3 *\n\n[Event \"B\"]\n\n1. e4 e5 2. Nc3 *",
        12,
    )
    .unwrap();
    let result = find_repertoire_deviation(&game, &[short, long.clone()]).unwrap();
    assert_eq!(result.repertoire_id, long.id);
    assert_eq!(result.repertoire_name, "Open games");
    assert_eq!((result.matched_plies, result.deviation_ply), (2, 3));
    assert_eq!(result.deviation_by, DeviationBy::User);
    assert_eq!(result.played_san, "Bc4");
    assert_eq!(result.played_uci, "f1c4");
    assert_eq!(
        result
            .prepared_moves
            .iter()
            .map(|m| (m.san.as_str(), m.uci.as_str()))
            .collect::<Vec<_>>(),
        [("Nc3", "b1c3"), ("Nf3", "g1f3")]
    );
}

#[test]
fn opponent_deviation_does_not_offer_the_opponents_moves_as_prepared_replies() {
    let game = reviewed("1. e4 e5 2. Bc4", Color::Black);
    let line = prepared("Black", "1. e4 e5 2. Nf3 Nc6", Color::Black);
    let result = find_repertoire_deviation(&game, &[line]).unwrap();
    assert_eq!(result.deviation_by, DeviationBy::Opponent);
    assert_eq!(result.deviation_ply, 3);
    assert!(result.prepared_moves.is_empty());
}

#[test]
fn a_different_move_order_joins_the_same_position_despite_different_clocks() {
    let game = reviewed("1. Nf3 d5 2. d4 Nf6 3. e3", Color::White);
    let line = prepared("Queen's pawn", "1. d4 d5 2. Nf3 Nf6 3. c4", Color::White);
    let result = find_repertoire_deviation(&game, &[line]).unwrap();
    assert_eq!(result.deviation_ply, 5);
    assert_eq!(result.prepared_moves[0].san, "c4");
}

#[test]
fn full_match_or_exhausted_preparation_suppresses_shorter_deviations() {
    let game = reviewed("1. e4 e5 2. Nf3", Color::White);
    let short = prepared("Sicilian", "1. e4 c5", Color::White);
    for moves in ["1. e4 e5", "1. e4 e5 2. Nf3"] {
        let line = prepared("Main", moves, Color::White);
        assert!(find_repertoire_deviation(&game, &[short.clone(), line]).is_none());
    }
}

#[test]
fn no_repertoire_wrong_color_unrelated_opening_or_no_owner_gives_no_feedback() {
    let mut game = reviewed("1. e4 e5 2. Nf3", Color::White);
    assert!(find_repertoire_deviation(&game, &[]).is_none());
    let other = prepared("Black", "1. e4 c5", Color::Black);
    let unrelated = prepared("London", "1. d4 d5 2. Bf4", Color::White);
    assert!(find_repertoire_deviation(&game, &[other, unrelated]).is_none());
    game.user_color = None;
    assert!(
        find_repertoire_deviation(&game, &[prepared("White", "1. e4 c5", Color::White)]).is_none()
    );
}

#[test]
fn deviation_on_the_first_move_after_transposing_uses_the_side_to_move() {
    let game = reviewed("1. Nf3 d5 2. d4 e6", Color::Black);
    let line = prepared("Black", "1. d4 d5 2. Nf3 Nf6", Color::Black);
    let result = find_repertoire_deviation(&game, &[line]).unwrap();
    assert_eq!(result.deviation_ply, 4);
    assert_eq!(result.deviation_by, DeviationBy::User);
    assert_eq!(result.prepared_moves[0].uci, "g8f6");
}

#[test]
fn repertoire_lookup_handles_unsorted_slices_whitespace_and_sorted_add_reply() {
    use openply_practice::repertoire::add_repertoire_reply;

    let mut rep = prepared("Ruy", "1. e4 e5 2. Nf3 Nc6", Color::White);
    assert!(rep.positions.is_sorted_by(|a, b| a.fen <= b.fen));

    // Adding a reply keeps `positions` sorted and queryable.
    let fen_after_e4 = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
    add_repertoire_reply(&mut rep, fen_after_e4, "c7c5", "g1f3", 2).unwrap();
    assert!(rep.positions.is_sorted_by(|a, b| a.fen <= b.fen));

    // Irregular whitespace/tabs in FEN still resolve identically.
    assert_eq!(
        expected_move(
            &rep,
            "  rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR\tw   KQkq   -  0  1 "
        )
        .unwrap()
        .uci,
        "e2e4"
    );

    // Manually reversed (unsorted) repertoire still finds every position without false misses.
    let mut unsorted = rep.clone();
    unsorted.positions.reverse();
    assert!(!unsorted.positions.is_sorted_by(|a, b| a.fen <= b.fen));
    assert_eq!(
        expected_move(&unsorted, &rep.positions[0].fen),
        expected_move(&rep, &rep.positions[0].fen)
    );
    let game = reviewed("1. e4 e5 2. Bc4", Color::White);
    assert_eq!(
        find_repertoire_deviation(&game, &[unsorted]),
        find_repertoire_deviation(&game, &[rep.clone()])
    );

    // Sorted repertoire with duplicate FENs still returns the first entry, matching linear find.
    let mut dup = rep.clone();
    let mut second = dup.positions[0].clone();
    second.moves[0].uci = "d2d4".into();
    dup.positions.insert(1, second);
    assert!(dup.positions.is_sorted_by(|a, b| a.fen <= b.fen));
    assert_eq!(
        expected_move(&dup, &dup.positions[0].fen),
        expected_move(&rep, &rep.positions[0].fen)
    );
}
