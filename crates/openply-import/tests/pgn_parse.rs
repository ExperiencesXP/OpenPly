//! PGN parsing against recorded chess.com and Lichess exports plus crafted edge cases.

use openply_core::timecontrol::parse_pgn_time_control;
use openply_core::{Color, GameResult, Platform, START_FEN, Source, Speed, SpeedOrigin};
use openply_import::ImportError;
use openply_import::pgn::{edit_game_pgn, parse_pgn};

#[test]
fn multiline_comment_after_result_preserves_the_next_headerless_game() {
    let text = "1. e4 e5 1-0 {first\ncomment}\n1. d4 d5 0-1";
    let mut streamed = Vec::new();
    openply_import::pgn::parse_pgn_reader(text.as_bytes(), None, NOW_MS, |game| {
        streamed.push(game)
    })
    .unwrap();
    for games in [parse_pgn(text, None, NOW_MS), streamed] {
        assert_eq!(games.len(), 2);
        assert_eq!(games[0].as_ref().unwrap().result, GameResult::WhiteWins);
        assert_eq!(games[1].as_ref().unwrap().result, GameResult::BlackWins);
    }
}

const NOW_MS: i64 = 1_800_000_000_000;

const LICHESS: &str = include_str!("fixtures/lichess/thibault.pgn");
const CHESSCOM_RAPID: &str = include_str!("fixtures/pgn/chesscom_rapid.pgn");
const CHESSCOM_BULLET: &str = include_str!("fixtures/pgn/chesscom_bullet.pgn");
const CHESSCOM_DAILY: &str = include_str!("fixtures/pgn/chesscom_daily.pgn");

/// Black to move after 1. e4 e5 2. Nf3 Nc6, with a `SetUp`/`FEN` start.
const BLACK_TO_MOVE: &str = r#"[Event "Analysis"]
[Site "OpenPly"]
[Date "2026.01.02"]
[Round "-"]
[White "Alice"]
[Black "Bob"]
[Result "1-0"]
[SetUp "1"]
[FEN "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 2 3"]
[TimeControl "180+2"]

3... Nf6 4. Nc3 Bb4 1-0
"#;

fn only(text: &str) -> openply_core::Game {
    let games = parse_pgn(text, None, NOW_MS);
    assert_eq!(games.len(), 1, "one game expected");
    games.into_iter().next().expect("game").expect("ok")
}

/// The first game of the recorded Lichess collection (OOF6Pi6Z, a 3+0 blitz game).
fn first_lichess_game() -> openply_core::Game {
    let games = parse_pgn(LICHESS, None, NOW_MS);
    games
        .into_iter()
        .next()
        .expect("the collection has games")
        .expect("the first game parses")
}

#[test]
fn parses_every_game_of_a_lichess_collection() {
    let games = parse_pgn(LICHESS, None, NOW_MS);
    assert_eq!(games.len(), 10);
    for game in &games {
        let game = game.as_ref().expect("every recorded game parses");
        assert_eq!(game.platform, Platform::Lichess);
        assert_eq!(game.source, Source::Lichess);
        assert!(game.id.as_str().starts_with("lichess:"));
        assert_eq!(game.imported_at, NOW_MS);
        assert_eq!(game.updated_at, NOW_MS);
        assert!(!game.moves.is_empty());
        assert!(game.external_id.is_some());
        assert_eq!(game.time_control.speed_origin, SpeedOrigin::Derived);
    }
}

#[test]
fn reads_lichess_headers_clocks_and_speed() {
    let game = first_lichess_game();

    assert_eq!(game.id.as_str(), "lichess:oof6pi6z");
    // ids are lowercased, exactly as `openply_core::ids` derives them from a URL.
    assert_eq!(game.external_id.as_deref(), Some("oof6pi6z"));
    assert_eq!(
        game.url.as_deref(),
        Some("https://lichess.org/game/OOF6Pi6Z")
    );
    assert_eq!(game.white.name, "thibault");
    assert_eq!(game.white.rating, Some(1754));
    assert_eq!(game.black.name, "brile50");
    assert_eq!(game.black.rating, Some(1783));
    assert_eq!(game.result, GameResult::WhiteWins);
    assert_eq!(game.termination.as_deref(), Some("Normal"));
    assert_eq!(game.initial_fen, START_FEN);

    // 3+0 Lichess: 180 s, no increment, blitz on Lichess's own cut-offs.
    assert_eq!(game.time_control.raw, "180+0");
    assert_eq!(game.time_control.initial_ms, 180_000);
    assert_eq!(game.time_control.increment_ms, 0);
    assert_eq!(game.time_control.speed, Some(Speed::Blitz));
    assert_eq!(game.time_control.speed_origin, SpeedOrigin::Derived);

    let opening = game.opening.as_ref().expect("opening headers");
    assert_eq!(opening.eco.as_deref(), Some("B01"));
    assert_eq!(
        opening.name, "Scandinavian Defense: Mieses-Kotrč Variation",
        "the embedded book's spelling and ECO are authoritative, not Lichess's header"
    );

    // 2026-11-21T09:35:13Z
    assert_eq!(game.started_at, Some(1_795_253_713_000));

    assert_eq!(game.moves.len(), 25);
    assert_eq!(game.moves[0].san, "e4");
    assert_eq!(game.moves[0].uci, "e2e4");
    assert_eq!(
        game.moves[0].fen_after,
        "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
    );
    assert_eq!(game.moves[0].clock_ms, Some(180_000));
    assert_eq!(game.moves[0].ply, 1);
    assert_eq!(game.moves.last().expect("last").san, "Re1+");
}

#[test]
fn think_times_are_derived_per_colour_from_the_recorded_clocks() {
    let game = first_lichess_game();
    // Recorded clocks: 3:00, 3:00, 2:59, 2:59, 2:58, 2:57, ...
    assert_eq!(game.moves[0].think_ms, Some(0));
    assert_eq!(game.moves[1].think_ms, Some(0));
    assert_eq!(game.moves[2].think_ms, Some(1_000));
    // Black's own pointer: 3:00 -> 2:59.
    assert_eq!(game.moves[3].think_ms, Some(1_000));
    assert_eq!(game.moves[4].think_ms, Some(1_000));
    // Black on move 3 thought 2 s (2:59 -> 2:57). One shared pointer would read 1 s here, because
    // it would measure from White's 2:58 instead of Black's own 2:59.
    assert_eq!(game.moves[5].think_ms, Some(2_000));
}

#[test]
fn reads_a_chess_com_live_game() {
    let game = only(CHESSCOM_RAPID);

    assert_eq!(game.platform, Platform::ChessCom);
    assert_eq!(game.source, Source::ChessCom);
    assert_eq!(game.id.as_str(), "chesscom:186857487618");
    assert_eq!(game.external_id.as_deref(), Some("186857487618"));
    assert_eq!(
        game.url.as_deref(),
        Some("https://www.chess.com/game/live/186857487618")
    );
    assert_eq!(game.white.name, "0_0_KING_0_0");
    assert_eq!(game.white.rating, Some(1919));
    assert_eq!(game.black.name, "erik");
    assert_eq!(game.black.rating, Some(1875));
    // The PGN states no rated flag: it stays unknown until the API says otherwise.
    assert_eq!(game.rated, None);
    assert_eq!(
        game.termination.as_deref(),
        Some("0_0_KING_0_0 won by resignation")
    );
    assert_eq!(
        game.opening.as_ref().and_then(|o| o.eco.as_deref()),
        Some("B00"),
        "the embedded book classifies 1.e4 d6 2.d4 as B00, independently of chess.com's B07"
    );

    // 600 s on chess.com's own scale is rapid (>= 10 min estimate).
    assert_eq!(game.time_control.initial_ms, 600_000);
    assert_eq!(game.time_control.speed, Some(Speed::Rapid));

    // 2026-11-09T16:37:20Z
    assert_eq!(game.started_at, Some(1_794_242_240_000));

    assert_eq!(game.moves.len(), 3);
    assert_eq!(game.moves[0].clock_ms, Some(592_800));
    assert_eq!(game.moves[1].clock_ms, Some(598_900));
    assert_eq!(game.moves[2].clock_ms, Some(590_500));
    // White: 600 - 592.8 = 7.2 s, then 592.8 - 590.5 = 2.3 s; Black: 600 - 598.9 = 1.1 s.
    assert_eq!(game.moves[0].think_ms, Some(7_200));
    assert_eq!(game.moves[1].think_ms, Some(1_100));
    assert_eq!(game.moves[2].think_ms, Some(2_300));
}

#[test]
fn reads_a_chess_com_daily_game_as_correspondence() {
    let game = only(CHESSCOM_DAILY);
    assert_eq!(game.time_control.raw, "1/604800");
    assert_eq!(game.time_control.daily_seconds_per_move, Some(604_800));
    assert_eq!(game.time_control.speed, Some(Speed::Daily));
    assert!(game.time_control.is_correspondence());
    // Daily clocks run past a day's worth of hours: 15:07:20 is 15 hours, not an invalid hour of
    // day, and the reading is kept whole rather than clamped.
    assert!(
        game.moves.iter().any(|mv| mv.clock_ms == Some(54_440_000)),
        "the 15:07:20 reading survives"
    );
}

#[test]
fn reads_a_chess_com_bullet_game() {
    let game = only(CHESSCOM_BULLET);
    assert_eq!(game.time_control.raw, "60+1");
    assert_eq!(game.time_control.initial_ms, 60_000);
    assert_eq!(game.time_control.increment_ms, 1_000);
    assert_eq!(game.time_control.speed, Some(Speed::Bullet));
    assert_eq!(game.result, GameResult::BlackWins);
    // The increment is credited before the first move is measured.
    assert_eq!(game.moves[0].clock_ms, Some(60_400));
    assert_eq!(game.moves[0].think_ms, Some(600));
}

#[test]
fn starts_from_a_setup_fen_with_black_to_move() {
    let game = only(BLACK_TO_MOVE);

    assert_eq!(
        game.initial_fen,
        "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 2 3"
    );
    assert_eq!(game.side_to_move_at_start(), Color::Black);
    assert_eq!(game.mover_of(1), Color::Black);
    assert_eq!(game.mover_of(2), Color::White);
    assert_eq!(game.moves.len(), 3);
    assert_eq!(game.moves[0].san, "Nf6");
    assert_eq!(game.moves[0].uci, "g8f6");
    assert_eq!(game.moves[1].san, "Nc3");
    assert_eq!(game.moves[2].san, "Bb4");
    assert_eq!(game.mover_of(3), Color::Black);
    assert_eq!(game.platform, Platform::Unknown);
    // No clock readings, so no think times either.
    assert_eq!(game.moves[0].think_ms, None);
    // An unparsable-free but clockless control has no speed on the neutral scale.
    assert_eq!(parse_pgn_time_control("180+2").speed, Some(Speed::Blitz));
    assert_eq!(game.time_control.speed, Some(Speed::Blitz));
}

#[test]
fn a_bad_game_fails_only_its_own_index() {
    let text = format!(
        "{}\n\n\n[Event \"illegal\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 2. Qxf7 3. Kd2 *\n\n\n[Event \"bad fen\"]\n[FEN \"not a fen\"]\n\n1. e4 *\n\n\n{}",
        CHESSCOM_RAPID, BLACK_TO_MOVE
    );
    let games = parse_pgn(&text, None, NOW_MS);
    assert_eq!(games.len(), 4);

    assert!(games[0].is_ok());
    match games[1].as_ref().expect_err("illegal move") {
        ImportError::IllegalMove { index, ply, san } => {
            // Errors number games from 1, like the user sees them.
            assert_eq!(*index, 2);
            assert_eq!(*ply, 3);
            assert_eq!(san, "Qxf7");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    match games[2].as_ref().expect_err("bad fen") {
        ImportError::Pgn { index, message } => {
            assert_eq!(*index, 3);
            assert!(message.contains("FEN"), "{message}");
        }
        other => panic!("unexpected error: {other:?}"),
    }
    assert!(games[3].is_ok());
}

#[test]
fn handles_bom_crlf_glued_games_and_escape_lines() {
    let text = "\u{feff}% this line is a PGN escape\r\n[Event \"one\"]\r\n[White \"A\"]\r\n[Black \"B\"]\r\n[Result \"1-0\"]\r\n\r\n1. e4 1-0\r\n[Event \"two\"]\r\n[White \"C\"]\r\n[Black \"D\"]\r\n[Result \"0-1\"]\r\n\r\n1. d4 0-1\r\n";
    let games = parse_pgn(text, None, NOW_MS);
    assert_eq!(games.len(), 2);
    let first = games[0].as_ref().expect("first");
    assert_eq!(first.white.name, "A");
    assert_eq!(first.moves[0].san, "e4");
    assert!(!first.pgn.contains('\r'));
    let second = games[1].as_ref().expect("second");
    assert_eq!(second.result, GameResult::BlackWins);
    assert_eq!(second.moves[0].san, "d4");
}

#[test]
fn ignores_variations_and_comments_but_keeps_the_raw_block() {
    let text = "[Event \"annotated\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 {best by test} (1. d4 d5) e5 2. Nf3 $1 Nc6 *";
    let game = only(text);
    assert_eq!(game.moves.len(), 4);
    assert_eq!(
        game.moves
            .iter()
            .map(|m| m.san.as_str())
            .collect::<Vec<_>>(),
        vec!["e4", "e5", "Nf3", "Nc6"]
    );
    assert!(game.pgn.contains("(1. d4 d5)"));
    assert!(game.pgn.contains("{best by test}"));
}

#[test]
fn a_platform_hint_fills_in_games_without_server_headers() {
    let text = "[Event \"Session\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n[TimeControl \"300+3\"]\n\n1. e4 *";
    let games = parse_pgn(text, Some(Platform::ChessCom), NOW_MS);
    let game = games[0].as_ref().expect("game");
    assert_eq!(game.platform, Platform::ChessCom);
    // 300 + 3*40 = 420 s: blitz on chess.com, and a content id because no server id is named.
    assert_eq!(game.time_control.speed, Some(Speed::Blitz));
    assert!(game.id.as_str().starts_with("pgn:"));
    assert!(game.alternate_ids.is_empty());
}

#[test]
fn a_linked_game_keeps_its_content_id_as_an_alternate() {
    let game = only(CHESSCOM_RAPID);
    assert_eq!(game.alternate_ids.len(), 1);
    assert!(game.alternate_ids[0].starts_with("pgn:"));
    // The same game without its server headers is found by that content id.
    let without_link: String = CHESSCOM_RAPID
        .lines()
        .filter(|line| !line.starts_with("[Link ") && !line.starts_with("[Site "))
        .collect::<Vec<_>>()
        .join("\n");
    let repasted = only(&without_link);
    assert_eq!(repasted.platform, Platform::Unknown);
    assert_eq!(repasted.id.as_str(), game.alternate_ids[0]);
}

#[test]
fn keeps_the_recorded_pgn_verbatim() {
    let game = only(CHESSCOM_RAPID);
    assert!(game.pgn.starts_with("[Event \"Live Chess\"]"));
    assert!(game.pgn.ends_with("2. d4 {[%clk 0:09:50.5]} 1-0"));
}

#[test]
fn reads_player_titles_and_uses_emt_for_think_time() {
    let game = only(
        "[Event \"Casual game\"]\n[Site \"https://lichess.org/abcd1234\"]\n[White \"GM Alice\"]\n[WhiteTitle \"GM\"]\n[Black \"Bob\"]\n[BlackTitle \"IM\"]\n[Result \"*\"]\n[TimeControl \"300+0\"]\n\n1. e4 {[%clk 0:04:55][%emt 0:00:05]} e5 {[%clk 0:04:50][%emt 0:00:10]} *",
    );
    assert_eq!(game.white.title.as_deref(), Some("GM"));
    assert_eq!(game.black.title.as_deref(), Some("IM"));
    assert_eq!(game.rated, Some(false), "a Casual event is unrated");
    // %emt is the recorded think time and wins over the clock subtraction.
    assert_eq!(game.moves[0].think_ms, Some(5_000));
    assert_eq!(game.moves[1].think_ms, Some(10_000));
    assert_eq!(game.moves[0].clock_ms, Some(295_000));
}

#[test]
fn empty_input_yields_no_games() {
    assert!(parse_pgn("", None, NOW_MS).is_empty());
    assert!(parse_pgn("   \n\n\t\n", None, NOW_MS).is_empty());
}

#[test]
fn names_the_game_from_positions_instead_of_platform_opening_headers() {
    let game = only(
        "[Event \"chess.com archive shape\"]\n[White \"ExperiencePoint\"]\n[Black \"Opponent\"]\n[Result \"*\"]\n[ECO \"B01\"]\n[ECOUrl \"https://www.chess.com/openings/Wrong-Platform-Name\"]\n\n1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 Nf6 5. Nc3 a6 *",
    );
    let opening = game.opening.expect("the embedded book names the game");
    assert_eq!(opening.eco.as_deref(), Some("B90"));
    assert_eq!(opening.name, "Sicilian Defense: Najdorf Variation");
    assert_eq!(opening.family, "Sicilian Defense");
    assert_eq!(opening.variation.as_deref(), Some("Najdorf Variation"));
    assert_eq!(opening.book_plies, Some(10));
    assert!(!game.pgn.contains("[Opening "));
}

#[test]
fn editing_pgn_updates_details_while_keeping_provider_metadata_and_identity() {
    let mut game = only(BLACK_TO_MOVE);
    game.white.rating = Some(1900);
    game.started_at = Some(1_800_000_123_456);
    game.favourite = true;
    let input = BLACK_TO_MOVE
        .replace("Alice", "Alicia")
        .replace("1-0\n", " {My note} 1-0\n");
    let edited = edit_game_pgn(&game, &input, NOW_MS + 1).unwrap();
    assert_eq!(edited.pgn, input);
    assert_eq!(edited.white.name, "Alicia");
    assert_eq!(edited.white.rating, game.white.rating);
    assert_eq!(edited.started_at, game.started_at);
    assert_eq!(edited.id, game.id);
    assert_eq!(edited.alternate_ids, game.alternate_ids);
    assert!(edited.favourite);
    assert!(game.analysis_inputs_match(&edited));
}

#[test]
fn the_pgn_editor_rejects_multiple_games_illegal_moves_and_conflicting_results() {
    let game = only(BLACK_TO_MOVE);
    for text in [
        format!("{BLACK_TO_MOVE}\n{BLACK_TO_MOVE}"),
        "1. e4 * 1. d4 *".into(),
        "1. e5 *".into(),
        "[Result \"1-0\"]\n\n1. e4 0-1".into(),
    ] {
        assert!(edit_game_pgn(&game, &text, NOW_MS).is_err(), "{text}");
    }
}

#[test]
fn parse_pgn_and_reader_agree_on_escapes_comments_clocks_and_unicode() {
    use openply_import::pgn::parse_pgn_reader;
    use std::io::BufReader;

    let sample = "\u{feff}% escape before\r\n\
[Event \"Übung\"]\r\n\
[White \"Spieler 🐺\"]\r\n\
[Black \"日本語\"]\r\n\
[TimeControl \"180+2\"]\r\n\
[Result \"1-0\"]\r\n\
\r\n\
1. e4 { [%CLK 0:03:00] [%EmT 0:00:02] } 1... e5 { [%clk 0:02:58] } 1-0{trailing\r\n\
comment}\r\n\
% escape inside\r\n\
1. d4 { ; inside brace } d5 ; line comment\r\n\
% escape mid-game\r\n\
2. c4 e6 1/2-1/2\r\n\
[Event \"LoneCR\"]\r[White \"P1\"]\r[Black \"P2\"]\r[Result \"*\"]\r\r1. Nf3 *\r";

    let from_mem: Vec<_> = parse_pgn(sample, None, NOW_MS)
        .into_iter()
        .collect::<Result<Vec<_>, _>>()
        .unwrap();
    let mut from_stream = Vec::new();
    parse_pgn_reader(BufReader::new(sample.as_bytes()), None, NOW_MS, |res| {
        from_stream.push(res.unwrap());
    })
    .unwrap();
    assert_eq!(from_mem.len(), 3);
    assert_eq!(from_mem, from_stream);
    assert_eq!(from_mem[0].moves[0].clock_ms, Some(180_000));
    assert_eq!(from_mem[0].moves[0].think_ms, Some(2_000));
    assert_eq!(from_mem[0].white.name, "Spieler 🐺");
    assert_eq!(from_mem[0].black.name, "日本語");
    assert!(!from_mem[1].pgn.contains("% escape mid-game"));
    assert_eq!(from_mem[1].moves.len(), 4);
    assert_eq!(from_mem[2].moves[0].san, "Nf3");
    assert!(!from_mem[2].pgn.contains('\r'));
    assert!(parse_pgn("", None, NOW_MS).is_empty());
    assert!(parse_pgn("\u{feff}% only escape\r\n   \n", None, NOW_MS).is_empty());
}
