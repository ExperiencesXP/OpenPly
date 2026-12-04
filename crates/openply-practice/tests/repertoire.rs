use openply_core::{Color, Game};
use openply_practice::repertoire::{
    ReviewSchedule, expected_move, mine_repertoire, opponent_move, repertoire_from_pgn,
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
