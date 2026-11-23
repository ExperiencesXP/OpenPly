//! Lichess importer against a local fixture server serving the recorded NDJSON export.

mod support;

use openply_core::{Color, Speed, SpeedOrigin};
use openply_import::ImportError;
use openply_import::chesscom::SyncOptions;
use openply_import::lichess::LichessClient;
use support::{Recorded, Response, Server};

const NDJSON: &str = include_str!("fixtures/lichess/thibault.ndjson");
const NOW_MS: i64 = 1_800_000_000_000;
const RECORDED_ID: &str = "rBRo2im9";

async fn fetch(
    client: &LichessClient,
    username: &str,
    options: &SyncOptions,
) -> (Result<usize, ImportError>, Vec<Vec<openply_core::Game>>) {
    let mut batches: Vec<Vec<openply_core::Game>> = Vec::new();
    let outcome = {
        let mut collect = |games: Vec<openply_core::Game>| batches.push(games);
        client
            .fetch_games(username, options, NOW_MS, &mut collect)
            .await
    };
    (outcome, batches)
}

/// `count` copies of the recorded export with distinct ids, so batching can be observed.
fn synthetic_export(count: usize) -> String {
    let line = NDJSON.lines().next().expect("a recorded line");
    (0..count)
        .map(|index| line.replace(RECORDED_ID, &format!("gm{index:06}")))
        .map(|line| format!("{line}\n"))
        .collect()
}

#[tokio::test]
async fn imports_a_recorded_export() {
    let server = Server::start(|_: &Recorded| Response::ndjson(NDJSON)).await;
    let client = LichessClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "Thibault", &SyncOptions::default()).await;

    assert_eq!(outcome.expect("sync succeeds"), 3);
    assert_eq!(batches.len(), 1, "three games fit in one batch");
    let games = &batches[0];
    assert_eq!(games.len(), 3);

    let first = &games[0];
    assert_eq!(first.id.as_str(), "lichess:rbro2im9");
    assert_eq!(first.external_id.as_deref(), Some("rbro2im9"));
    assert_eq!(first.url.as_deref(), Some("https://lichess.org/rBRo2im9"));
    assert_eq!(first.source, openply_core::Source::Lichess);
    assert_eq!(first.platform, openply_core::Platform::Lichess);
    assert_eq!(first.rated, Some(true));
    assert_eq!(first.user_color, Some(Color::White));
    assert_eq!(first.white.name, "thibault");
    assert_eq!(first.white.rating, Some(1762));
    assert_eq!(first.black.name, "Vladimir23_38");
    assert_eq!(first.black.rating, Some(1813));
    // 1795458521054 is the recorded createdAt.
    assert_eq!(first.started_at, Some(1_795_458_521_054));
    assert_eq!(first.updated_at, NOW_MS);

    // `speed` from the export is the platform's own category, not a derived one.
    assert_eq!(first.time_control.speed, Some(Speed::Blitz));
    assert_eq!(first.time_control.speed_origin, SpeedOrigin::Platform);

    // The opening comes from the export, including the ply the book covers.
    let opening = first.opening.as_ref().expect("opening");
    assert_eq!(opening.eco.as_deref(), Some("B54"));
    assert_eq!(opening.book_plies, Some(8));
    assert!(opening.name.starts_with("Sicilian Defense: Dragon"));

    // Clocks arrive inside the PGN the export carries.
    assert!(!first.moves.is_empty());
    assert!(first.moves.iter().all(|mv| mv.clock_ms.is_some()));
    assert!(first.moves.iter().any(|mv| mv.think_ms.is_some()));

    let target = &server.targets()[0];
    assert!(
        target.starts_with("/api/games/user/Thibault?"),
        "the export is requested verbatim: {target}"
    );
    for parameter in [
        "pgnInJson=true",
        "clocks=true",
        "opening=true",
        "moves=true",
    ] {
        assert!(target.contains(parameter), "{parameter} in {target}");
    }
    let accept = server.requests()[0]
        .headers
        .iter()
        .find(|header| header.to_ascii_lowercase().starts_with("accept:"))
        .cloned()
        .expect("accept header");
    assert!(accept.contains("x-ndjson"), "{accept}");
}

#[tokio::test]
async fn reassembles_lines_that_arrive_in_pieces() {
    // 256-character chunks split JSON objects at arbitrary offsets (inside strings, between the
    // digits of a timestamp) so the reader has to reassemble lines across reads.
    let chunks: Vec<String> = NDJSON
        .chars()
        .collect::<Vec<char>>()
        .chunks(256)
        .map(|chunk| chunk.iter().collect())
        .collect();
    assert!(chunks.len() > 20, "the body really is served in pieces");
    let server = Server::start(move |_: &Recorded| Response::streamed(chunks.clone())).await;
    let client = LichessClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "thibault", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("streamed sync succeeds"), 3);
    assert_eq!(batches.iter().map(Vec::len).sum::<usize>(), 3);
}

#[tokio::test]
async fn batches_every_fifty_games() {
    let server = Server::start(move |_: &Recorded| Response::ndjson(synthetic_export(120))).await;
    let client = LichessClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "thibault", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 120);
    let sizes: Vec<usize> = batches.iter().map(Vec::len).collect();
    assert_eq!(sizes, vec![50, 50, 20]);
}

#[tokio::test]
async fn max_games_stops_the_stream_and_the_request() {
    let server = Server::start(move |_: &Recorded| Response::ndjson(synthetic_export(120))).await;
    let client = LichessClient::with_base_url(&server.base);
    let options = SyncOptions {
        since_ms: None,
        max_games: Some(3),
    };
    let (outcome, batches) = fetch(&client, "thibault", &options).await;
    assert_eq!(outcome.expect("sync succeeds"), 3);
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].len(), 3);
    assert!(server.targets()[0].contains("max=3"));
}

#[tokio::test]
async fn since_is_passed_to_the_api() {
    let server = Server::start(|_: &Recorded| Response::ndjson(NDJSON)).await;
    let client = LichessClient::with_base_url(&server.base);
    let options = SyncOptions {
        since_ms: Some(1_700_000_000_000),
        max_games: Some(5),
    };
    let (outcome, _) = fetch(&client, "thibault", &options).await;
    assert_eq!(outcome.expect("sync succeeds"), 3);
    let target = &server.targets()[0];
    assert!(target.contains("since=1700000000000"), "{target}");
    assert!(target.contains("max=5"), "{target}");
}

#[tokio::test]
async fn an_unknown_user_is_not_found() {
    let server = Server::start(|_: &Recorded| Response::status(404)).await;
    let client = LichessClient::with_base_url(&server.base);
    let (outcome, _) = fetch(&client, "nobody", &SyncOptions::default()).await;
    match outcome {
        Err(ImportError::UserNotFound(user)) => assert_eq!(user, "nobody"),
        other => panic!("expected user not found, got {other:?}"),
    }
}

#[tokio::test]
async fn a_429_is_reported_without_retrying_fast() {
    let server = Server::start(|_: &Recorded| Response::status(429)).await;
    let client = LichessClient::with_base_url(&server.base);
    let (outcome, _) = fetch(&client, "thibault", &SyncOptions::default()).await;
    match outcome {
        Err(ImportError::RateLimited(platform)) => assert_eq!(platform, "lichess.org"),
        other => panic!("expected a rate limit, got {other:?}"),
    }
    assert_eq!(
        server.targets().len(),
        1,
        "no retry: Lichess asks for a full minute"
    );
}

#[tokio::test]
async fn variant_games_are_skipped() {
    let line = NDJSON.lines().next().expect("a recorded line");
    let body = format!(
        "{}\n{}\n",
        line.replace("\"variant\":\"standard\"", "\"variant\":\"chess960\""),
        line
    );
    let server = Server::start(move |_: &Recorded| Response::ndjson(body.clone())).await;
    let client = LichessClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "thibault", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 1);
    let games: Vec<&openply_core::Game> = batches.iter().flatten().collect();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].external_id.as_deref(), Some("rbro2im9"));
}

#[tokio::test]
async fn the_default_base_is_lichess_org() {
    assert_eq!(LichessClient::new().base_url(), "https://lichess.org");
    assert_eq!(LichessClient::default().base_url(), "https://lichess.org");
}
