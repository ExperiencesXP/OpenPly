//! PGN rendering: header order, NAG annotations and the parse → render → parse round trip.

use openply_core::{Color, Game, GameResult, Platform};
use openply_import::pgn::{parse_pgn, to_pgn};

const NOW_MS: i64 = 1_800_000_000_000;
const LICHESS: &str = include_str!("fixtures/lichess/thibault.pgn");
const CHESSCOM_RAPID: &str = include_str!("fixtures/pgn/chesscom_rapid.pgn");
const CHESSCOM_DAILY: &str = include_str!("fixtures/pgn/chesscom_daily.pgn");
const CHESSCOM_BULLET: &str = include_str!("fixtures/pgn/chesscom_bullet.pgn");

/// `[Name "value"]` pairs of a PGN text, in order, with `\"`/`\\` unescaped.
fn headers_of(text: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix('[') else {
            continue;
        };
        let Some((name, value)) = rest.split_once(' ') else {
            continue;
        };
        let value = value.trim();
        let Some(value) = value.strip_prefix('"').and_then(|v| v.strip_suffix("\"]")) else {
            continue;
        };
        pairs.push((
            name.to_string(),
            value.replace("\\\"", "\"").replace("\\\\", "\\"),
        ));
    }
    pairs
}

fn parse_one(text: &str) -> Game {
    let games = parse_pgn(text, None, NOW_MS);
    assert_eq!(games.len(), 1, "expected exactly one game");
    games.into_iter().next().expect("game").expect("parses")
}

fn only(text: &str) -> Game {
    let games = parse_pgn(text, None, NOW_MS);
    assert_eq!(games.len(), 1, "expected exactly one game");
    games.into_iter().next().expect("game").expect("parses")
}

/// The movetext half of a rendered PGN (everything after the header block).
fn movetext_of(rendered: &str) -> String {
    rendered
        .split_once(
            "

",
        )
        .map(|(_, rest)| rest.trim().to_string())
        .unwrap_or_default()
}

#[test]
fn every_recorded_game_round_trips() {
    let collections = [LICHESS, CHESSCOM_RAPID, CHESSCOM_BULLET, CHESSCOM_DAILY];
    let mut checked = 0;
    for collection in collections {
        for parsed in parse_pgn(collection, None, NOW_MS) {
            let game = parsed.expect("recorded game parses");
            let rendered = to_pgn(&game, None);
            let again = parse_one(&rendered);

            assert_eq!(
                headers_of(&game.pgn),
                headers_of(&rendered),
                "headers survive a render for {}",
                game.id
            );
            assert_eq!(again.initial_fen, game.initial_fen, "{}", game.id);
            assert_eq!(again.result, game.result, "{}", game.id);
            assert_eq!(again.white, game.white, "{}", game.id);
            assert_eq!(again.black, game.black, "{}", game.id);
            assert_eq!(again.time_control, game.time_control, "{}", game.id);
            assert_eq!(again.platform, game.platform, "{}", game.id);
            assert_eq!(again.id, game.id, "{}", game.id);
            assert_eq!(again.moves.len(), game.moves.len(), "{}", game.id);
            for (before, after) in game.moves.iter().zip(again.moves.iter()) {
                assert_eq!(after.san, before.san, "{} ply {}", game.id, before.ply);
                assert_eq!(after.uci, before.uci, "{} ply {}", game.id, before.ply);
                assert_eq!(
                    after.fen_after, before.fen_after,
                    "{} ply {}",
                    game.id, before.ply
                );
                assert_eq!(
                    after.clock_ms, before.clock_ms,
                    "{} ply {}",
                    game.id, before.ply
                );
                assert_eq!(
                    after.think_ms, before.think_ms,
                    "{} ply {}",
                    game.id, before.ply
                );
            }
            checked += 1;
        }
    }
    assert!(checked >= 13, "checked {checked} games");
}

#[test]
fn the_seven_tag_roster_comes_first_in_its_own_order() {
    let game = only(CHESSCOM_RAPID);
    let rendered = to_pgn(&game, None);
    let names: Vec<String> = headers_of(&rendered)
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    assert_eq!(
        &names[..7],
        &["Event", "Site", "Date", "Round", "White", "Black", "Result"]
    );
    // The remaining headers keep the order the source had them in.
    let rest: Vec<&str> = names[7..].iter().map(String::as_str).collect();
    assert_eq!(
        rest,
        vec![
            "CurrentPosition",
            "Timezone",
            "ECO",
            "ECOUrl",
            "UTCDate",
            "UTCTime",
            "WhiteElo",
            "BlackElo",
            "TimeControl",
            "Termination",
            "StartTime",
            "EndDate",
            "EndTime",
            "Link",
        ]
    );
}

#[test]
fn a_time_control_from_another_copy_is_exported_and_survives_an_edit() {
    for header in ["", "[TimeControl \"?\"]\n"] {
        let text = format!(
            "[Event \"x\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n{header}\n1. e4 e5 *"
        );
        let mut game = only(&text);
        game.time_control = openply_core::timecontrol::parse_pgn_time_control("180+2");
        let rendered = to_pgn(&game, None);
        let controls: Vec<String> = headers_of(&rendered)
            .into_iter()
            .filter(|(name, _)| name == "TimeControl")
            .map(|(_, value)| value)
            .collect();
        assert_eq!(controls, ["180+2"], "{rendered}");

        let edited =
            openply_import::pgn::edit_game_pgn(&game, &text.replace("\"A\"", "\"Ann\""), NOW_MS)
                .unwrap();
        assert_eq!(edited.white.name, "Ann");
        assert_eq!(edited.time_control, game.time_control);
    }
}

#[test]
fn renders_move_numbers_clocks_and_the_result() {
    let game = only(CHESSCOM_RAPID);
    let rendered = to_pgn(&game, None);
    let movetext = rendered.split("\n\n").nth(1).expect("movetext");
    assert_eq!(
        movetext.trim(),
        "1. e4 {[%clk 0:09:52.800]} d6 {[%clk 0:09:58.900]} 2. d4 {[%clk 0:09:50.500]} 1-0"
    );
}

#[test]
fn annotations_become_standard_nag_glyphs() {
    let game = only(
        "[Event \"annotated\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n\n1. e4 e5 2. Nf3 Nc6 3. Bb5 *",
    );
    let classes: Vec<Option<&'static str>> = vec![
        Some("brilliant"),
        Some("blunder"),
        Some("inaccuracy"),
        Some("mistake"),
        Some("great"),
    ];
    let rendered = to_pgn(&game, Some(&classes));
    assert!(rendered.contains("1. e4!!"), "{rendered}");
    assert!(rendered.contains("e5??"), "{rendered}");
    assert!(rendered.contains("2. Nf3?!"), "{rendered}");
    assert!(rendered.contains("Nc6?"), "{rendered}");
    assert!(rendered.contains("3. Bb5!"), "{rendered}");
    assert!(rendered.trim_end().ends_with("*"));

    // Classes without a glyph in the standard NAG set add nothing.
    let plain: Vec<Option<&'static str>> = vec![Some("book"); 5];
    let rendered = to_pgn(&game, Some(&plain));
    let movetext = movetext_of(&rendered);
    assert!(!movetext.contains('!'), "{movetext}");
    assert!(!movetext.contains('?'), "{movetext}");
}

#[test]
fn renders_a_black_to_move_start_with_move_numbers() {
    let game = only(
        "[Event \"Analysis\"]\n[Site \"OpenPly\"]\n[Date \"2026.01.02\"]\n[Round \"-\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n[SetUp \"1\"]\n[FEN \"r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 2 3\"]\n\n3... Nf6 4. Nc3 Bb4 1-0",
    );
    assert_eq!(game.side_to_move_at_start(), Color::Black);
    let rendered = to_pgn(&game, None);
    let movetext = rendered.split("\n\n").nth(1).expect("movetext");
    assert_eq!(movetext.trim(), "3... Nf6 4. Nc3 Bb4 1-0");
    assert_eq!(
        headers_of(&rendered)
            .into_iter()
            .find(|(name, _)| name == "FEN")
            .map(|(_, value)| value)
            .as_deref(),
        Some("r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 2 3")
    );
}

#[test]
fn escapes_header_values_that_contain_quotes_and_backslashes() {
    let mut game = only(CHESSCOM_RAPID);
    game.white.name = "O\"Brien \\ the Bold".to_string();
    let rendered = to_pgn(&game, None);
    assert!(
        rendered.contains("[White \"O\\\"Brien \\\\ the Bold\"]"),
        "{rendered}"
    );
    // And the value survives a parse of the rendered text.
    assert_eq!(parse_one(&rendered).white.name, game.white.name);
}

#[test]
fn synthesizes_headers_for_a_game_without_pgn_text() {
    let mut game = only(CHESSCOM_RAPID);
    game.pgn = String::new();
    game.result = GameResult::Draw;
    let rendered = to_pgn(&game, None);
    let headers = headers_of(&rendered);
    let names: Vec<&str> = headers.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"Date"), "{names:?}");
    assert!(names.contains(&"White"), "{names:?}");
    assert!(names.contains(&"Result"), "{names:?}");
    let reparsed = parse_one(&rendered);
    assert_eq!(reparsed.result, GameResult::Draw);
    assert_eq!(reparsed.white.name, game.white.name);
    assert_eq!(reparsed.platform, Platform::ChessCom);
    assert_eq!(reparsed.moves.len(), game.moves.len());
}

#[test]
fn renders_a_game_with_no_moves_as_its_result_only() {
    let game = only("[Event \"adjourned\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"*\"]\n");
    let rendered = to_pgn(&game, None);
    assert!(rendered.trim_end().ends_with('*'), "{rendered}");
    assert_eq!(parse_one(&rendered).moves.len(), 0);
}

#[test]
fn wraps_long_movetext_without_breaking_tokens() {
    let game = parse_pgn(LICHESS, None, NOW_MS)
        .into_iter()
        .next()
        .expect("game")
        .expect("parses");
    let rendered = to_pgn(&game, None);
    let movetext = rendered.split("\n\n").nth(1).expect("movetext");
    for line in movetext.lines() {
        assert!(
            line.chars().count() <= 81,
            "line longer than 80 columns: {line}"
        );
    }
    assert_eq!(parse_one(&rendered).moves.len(), game.moves.len());
}

#[test]
fn a_set_up_position_survives_without_the_original_pgn() {
    let fen = "4k3/8/8/8/8/8/4p3/K7 b - - 0 40";
    let mut game = only(&format!(
        "[White \"A\"]\n[Black \"B\"]\n[SetUp \"1\"]\n[FEN \"{fen}\"]\n\n40... e1=Q+ 0-1\n"
    ));
    game.pgn = String::new();
    let rendered = to_pgn(&game, None);
    assert!(rendered.contains("[SetUp \"1\"]"), "{rendered}");
    let reparsed = parse_one(&rendered);
    assert_eq!(reparsed.initial_fen, game.initial_fen);
    assert_eq!(reparsed.moves, game.moves);
}

#[test]
fn an_annotated_export_reads_headers_like_the_importer() {
    use openply_import::annotate::{ExportPgnOptions, render_annotated_pgn};
    let mut game = only("[White \"A\"]\n[Black \"B\"]\n\n1. e4 *\n");
    // Text typed into the editor is stored as typed.
    game.pgn =
        "\u{feff}[Event \"Club\"] [Date \"2026.03.04\"] [Annotator \"C\"]\r\r1. e4 *".to_string();
    let options: ExportPgnOptions = serde_json::from_str("{\"game_id\":\"x\"}").unwrap();
    let export = render_annotated_pgn(&game, None, None, &options);
    assert!(export.verified, "{:?}", export.warning);
    for header in [
        "[Event \"Club\"]",
        "[Date \"2026.03.04\"]",
        "[Annotator \"C\"]",
    ] {
        assert!(export.pgn.contains(header), "{}", export.pgn);
    }
    // Without any original text the date still comes from the record.
    game.pgn = String::new();
    game.started_at = Some(1_772_582_400_000);
    let export = render_annotated_pgn(&game, None, None, &options);
    assert!(
        export.pgn.contains("[Date \"2026.03.04\"]"),
        "{}",
        export.pgn
    );
}
