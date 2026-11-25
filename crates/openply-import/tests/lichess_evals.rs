//! The Lichess export with its own server analysis (`evals=true`), against a local fixture server.
//!
//! The NDJSON line is shaped exactly like the live `GET /api/games/user/{user}?evals=true` answer
//! (checked 2026-11-25): one `[%eval …]` comment per move, in the same comment as `[%clk …]`, and
//! only for games Lichess itself analysed.

mod support;

use openply_core::Score;
use openply_import::chesscom::SyncOptions;
use openply_import::lichess::LichessClient;
use openply_import::server_evals::{SERVER_ANALYSIS_DEPTH, server_analysis_plies, server_evals};
use support::{Recorded, Response, Server};

const NOW_MS: i64 = 1_800_000_000_000;

/// One export record with Lichess's analysis in the PGN.
const NDJSON: &str = concat!(
    r#"{"id":"HqjDTU4A","rated":true,"variant":"standard","speed":"blitz","createdAt":1760000000000,"#,
    r#""url":"https://lichess.org/HqjDTU4A","#,
    r#""players":{"white":{"user":{"name":"Thibault","title":"GM"},"rating":3177},"black":{"user":{"name":"Night-King96"},"rating":2848}},"#,
    r#""pgn":"[Event \"Fixture\"]\n[Site \"https://lichess.org/HqjDTU4A\"]\n[Date \"2026.10.14\"]\n[White \"Thibault\"]\n[Black \"Night-King96\"]\n[Result \"*\"]\n[Variant \"Standard\"]\n[TimeControl \"180+0\"]\n\n1. d4 { [%eval 0.15] [%clk 0:03:00] } 1... Nf6 { [%eval 0.15] [%clk 0:03:00] } 2. c4 { [%eval 0.16] [%clk 0:02:58] } 2... e6 { [%eval 0.35] [%clk 0:02:59] } 3. Nc3 { [%eval 0.4] [%clk 0:02:57] } 3... Bb4 { [%eval #-2] [%clk 0:02:56] } *"}"#,
    "\n"
);

async fn import(client: &LichessClient) -> Vec<openply_core::Game> {
    let mut batches: Vec<Vec<openply_core::Game>> = Vec::new();
    {
        let mut collect = |games: Vec<openply_core::Game>| batches.push(games);
        client
            .fetch_games("Thibault", &SyncOptions::default(), NOW_MS, &mut collect)
            .await
            .expect("the fixture export imports");
    }
    batches.into_iter().flatten().collect()
}

/// The same export with every `[%eval …]` directive stripped: a game Lichess did not analyse.
fn without_evals(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(start) = rest.find("[%eval") {
        out.push_str(&rest[..start]);
        let after = &rest[start..];
        let end = after.find(']').map_or(after.len(), |index| index + 1);
        rest = &after[end..];
    }
    out.push_str(rest);
    out
}

#[tokio::test]
async fn evals_are_requested_only_when_the_client_asks_for_them() {
    let server = Server::start(|_: &Recorded| Response::ndjson(NDJSON)).await;

    let plain = LichessClient::with_base_url(&server.base);
    assert!(!plain.wants_evals());
    import(&plain).await;
    let targets = server.targets();
    assert!(
        !targets[0].contains("evals="),
        "a plain export does not ask for analysis: {}",
        targets[0]
    );

    let with_evals = LichessClient::with_base_url(&server.base).with_evals(true);
    assert!(with_evals.wants_evals());
    import(&with_evals).await;
    let targets = server.targets();
    assert!(
        targets[1].contains("evals=true"),
        "the analysis export asks for evals: {}",
        targets[1]
    );
    assert!(targets[1].contains("pgnInJson=true"), "{}", targets[1]);
    assert!(targets[1].contains("clocks=true"), "{}", targets[1]);
}

#[tokio::test]
async fn the_annotations_survive_the_import_and_become_a_seed() {
    let server = Server::start(|_: &Recorded| Response::ndjson(NDJSON)).await;
    let client = LichessClient::with_base_url(&server.base).with_evals(true);
    let games = import(&client).await;
    assert_eq!(games.len(), 1);
    let game = &games[0];

    assert!(
        game.pgn.contains("[%eval 0.15]"),
        "the export's analysis is kept verbatim in the stored PGN"
    );
    assert_eq!(server_analysis_plies(&game.pgn), 6);

    let seeds = server_evals(game, SERVER_ANALYSIS_DEPTH);
    assert_eq!(seeds.len(), 6, "one per annotated position, start excluded");
    for seed in &seeds {
        assert_eq!(seed.depth, SERVER_ANALYSIS_DEPTH);
        assert_eq!(seed.lines.len(), 1);
        assert!(
            seed.best().unwrap().pv.is_empty(),
            "no best move in the PGN"
        );
    }
    // After 1.d4 Black is to move: White's +0.15 is Black's -15.
    assert_eq!(seeds[0].best().unwrap().score, Score::Cp(-15));
    // After 2...e6 White is to move: the score is already White's.
    assert_eq!(seeds[3].best().unwrap().score, Score::Cp(35));
    // After 3...Bb4 White is to move and Black mates in two, so White's view is -2 and the mover's
    // view (White) is the same: the annotation's White point of view needs no flip here.
    assert_eq!(seeds[5].best().unwrap().score, Score::Mate(-2));
    // Every seeded FEN is a position of the imported game.
    for seed in &seeds {
        assert!(
            game.moves.iter().any(|record| record.fen_after == seed.fen),
            "{} is one of the game's positions",
            seed.fen
        );
    }
}

#[tokio::test]
async fn an_export_without_analysis_seeds_nothing() {
    let plain = without_evals(NDJSON);
    let server = Server::start(move |_: &Recorded| Response::ndjson(plain.clone())).await;
    let client = LichessClient::with_base_url(&server.base).with_evals(true);
    let games = import(&client).await;
    assert_eq!(games.len(), 1);
    assert!(server_evals(&games[0], SERVER_ANALYSIS_DEPTH).is_empty());
}
