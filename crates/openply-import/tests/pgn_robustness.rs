//! Regression tests for PGN collections that are valid but unusual, or malformed in ways that
//! used to cost other games: encodings, line endings, header layout, comments and variants.

use std::io::Cursor;

use openply_core::Game;
use openply_import::ImportError;
use openply_import::pgn::{parse_pgn, parse_pgn_reader};

fn stream(bytes: &[u8]) -> Vec<Result<Game, ImportError>> {
    let mut games = Vec::new();
    parse_pgn_reader(Cursor::new(bytes.to_vec()), None, 0, |game| {
        games.push(game)
    })
    .expect("an in-memory stream reads");
    games
}

fn ok(games: &[Result<Game, ImportError>]) -> Vec<&Game> {
    games
        .iter()
        .map(|game| game.as_ref().expect("every game parses"))
        .collect()
}

#[test]
fn oversized_comment_does_not_consume_the_next_tagged_game() {
    let text = format!(
        "1. e4 {{{}}} 1-0\n[Event \"Next\"]\n1. d4 d5 0-1",
        "x".repeat(8 * 1024 * 1024)
    );
    let games = stream(text.as_bytes());
    assert!(games[0].is_err());
    assert_eq!(games.len(), 2);
    assert_eq!(games[1].as_ref().unwrap().moves.len(), 2);
}

#[test]
fn a_latin1_header_is_decoded_instead_of_splitting_its_game() {
    let mut bytes = b"[Event \"Club\"]\n[Site \"Town\"]\n[White \"M".to_vec();
    bytes.push(0xFC); // `ü` in Latin-1 / Windows-1252
    bytes.extend_from_slice(
        b"ller\"]\n[Black \"Smith\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 1-0\n\n",
    );
    bytes.extend_from_slice(
        b"[Event \"Club\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"0-1\"]\n\n1. d4 { Z",
    );
    bytes.push(0x9A); // `š` in Windows-1252
    bytes.extend_from_slice(b"pan } d5 0-1\n");

    let games = stream(&bytes);
    let games = ok(&games);
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].white.name, "Müller");
    assert_eq!(games[0].black.name, "Smith");
    assert_eq!(games[0].moves.len(), 3);
    assert!(games[0].pgn.starts_with("[Event \"Club\"]"));
    assert_eq!(games[1].white.name, "A");
    assert!(games[1].pgn.contains("Zšpan"));
}

#[test]
fn lone_cr_and_crlf_line_endings_split_games_in_both_parsers() {
    let lf = "[Event \"1\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 1-0\n\n[Event \"2\"]\n[White \"C\"]\n[Black \"D\"]\n[Result \"0-1\"]\n\n1. d4 0-1\n";
    for ending in ["\r", "\r\n"] {
        let text = lf.replace('\n', ending);
        for games in [parse_pgn(&text, None, 0), stream(text.as_bytes())] {
            let games = ok(&games);
            assert_eq!(games.len(), 2, "{ending:?}");
            assert_eq!(games[0].white.name, "A");
            assert_eq!(games[1].moves[0].san, "d4");
            assert!(!games[0].pgn.contains('\r'));
        }
    }
}

#[test]
fn tags_and_movetext_may_share_a_line() {
    let text = "[Event \"x\"] [White \"a\"] [Black \"b\"] [Result \"1-0\"] 1. e4 e5 2. Nf3 1-0\n[Event \"y\"] [White \"c\"] [Black \"d\"] 1. d4 d5 0-1\n";
    for games in [parse_pgn(text, None, 0), stream(text.as_bytes())] {
        let games = ok(&games);
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].white.name, "a");
        assert_eq!(games[0].moves.len(), 3);
        assert_eq!(games[1].white.name, "c");
        assert_eq!(games[1].moves.len(), 2);
    }
}

#[test]
fn pasted_games_without_headers_are_each_imported() {
    let text = "1. e4 e5 2. Nf3 1-0\n\n1. d4 d5 0-1\n1. c4 *\n";
    let games = parse_pgn(text, None, 0);
    let games = ok(&games);
    assert_eq!(games.len(), 3);
    assert_eq!(games[0].moves.len(), 3);
    assert_eq!(games[1].moves[0].san, "d4");
    assert_eq!(games[2].moves[0].san, "c4");

    // A game's movetext spread over lines is still one game.
    let one = parse_pgn("1. e4 e5\n2. Nf3 Nc6\n3. Bb5 *\n", None, 0);
    assert_eq!(ok(&one).len(), 1);
    assert_eq!(ok(&one)[0].moves.len(), 5);
}

#[test]
fn an_unterminated_comment_costs_only_its_own_game() {
    let text = "[Event \"1\"]\n[White \"A\"]\n[Black \"B\"]\n\n1. e4 { oops 1-0\n\n[Event \"2\"]\n[White \"C\"]\n[Black \"D\"]\n\n1. d4 0-1\n\n[Event \"3\"]\n[White \"E\"]\n[Black \"F\"]\n\n1. c4 1-0\n";
    for games in [parse_pgn(text, None, 0), stream(text.as_bytes())] {
        assert_eq!(games.len(), 3);
        assert_eq!(games[1].as_ref().expect("second game").white.name, "C");
        assert_eq!(games[2].as_ref().expect("third game").white.name, "E");
    }
}

#[test]
fn a_tag_like_line_inside_a_multiline_comment_stays_in_its_game() {
    let text = "[Event \"1\"]\n[White \"A\"]\n[Black \"B\"]\n\n1. e4 { see\n[Event \"quoted\"]\nfor more } e5 1-0\n";
    for games in [parse_pgn(text, None, 0), stream(text.as_bytes())] {
        let games = ok(&games);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].moves.len(), 2);
    }
}

#[test]
fn non_standard_variants_are_rejected() {
    let game = |variant: &str| {
        format!(
            "[Event \"x\"]\n[Variant \"{variant}\"]\n[White \"a\"]\n[Black \"b\"]\n\n1. e4 e5 *\n"
        )
    };
    for variant in [
        "Atomic",
        "Crazyhouse",
        "Chess960",
        "King of the Hill",
        "Three-check",
    ] {
        let games = parse_pgn(&game(variant), None, 0);
        match &games[0] {
            Err(ImportError::Pgn { message, .. }) => {
                assert!(message.contains("variant"), "{message}")
            }
            other => panic!("{variant} was accepted: {other:?}"),
        }
    }
    for variant in ["Standard", "From Position", "chess", "Normal"] {
        assert!(parse_pgn(&game(variant), None, 0)[0].is_ok(), "{variant}");
    }
}

#[test]
fn both_parsers_number_failing_games_from_one() {
    let text = "[Event \"1\"]\n[White \"A\"]\n[Black \"B\"]\n\n1. e4 1-0\n\n[Event \"2\"]\n[White \"C\"]\n[Black \"D\"]\n\n1. e4 e5 2. Qxf7 *\n";
    for games in [parse_pgn(text, None, 0), stream(text.as_bytes())] {
        assert!(games[0].is_ok());
        match &games[1] {
            Err(ImportError::IllegalMove { index, .. }) => assert_eq!(*index, 2),
            other => panic!("unexpected: {other:?}"),
        }
        assert!(
            games[1]
                .as_ref()
                .unwrap_err()
                .to_string()
                .contains("game 2")
        );
    }
}

#[test]
fn a_game_with_headers_but_no_moves_stays_apart_from_the_next_one() {
    let text = "[Event \"1\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n[Event \"2\"]\n[White \"C\"]\n[Black \"D\"]\n\n1. d4 0-1\n";
    for games in [parse_pgn(text, None, 0), stream(text.as_bytes())] {
        let games = ok(&games);
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].white.name, "A");
        assert!(games[0].moves.is_empty());
        assert_eq!(games[1].white.name, "C");
        assert_eq!(games[1].moves.len(), 1);
    }
}

#[test]
fn a_blank_line_between_the_headers_of_one_game_does_not_split_it() {
    let text = "[Event \"1\"]\n[White \"A\"]\n\n[Black \"B\"]\n[ECO \"C20\"]\n\n1. e4 1-0\n";
    for games in [parse_pgn(text, None, 0), stream(text.as_bytes())] {
        let games = ok(&games);
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].white.name, "A");
        assert_eq!(games[0].black.name, "B");
        assert_eq!(games[0].moves.len(), 1);
    }
}
