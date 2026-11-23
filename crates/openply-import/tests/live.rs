//! Live smoke tests against the real public APIs.
//!
//! Ignored by default because they need the network (LANES rule 6: no network in the normal test
//! run). Run them once with:
//!
//! ```sh
//! cargo test -p openply-import --test live -- --ignored --nocapture
//! ```

use openply_core::Platform;
use openply_import::chesscom::{ChessComClient, SyncOptions};
use openply_import::lichess::LichessClient;

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(0))
        .unwrap_or(0)
}

#[tokio::test]
#[ignore = "network: fetches a real public chess.com archive"]
async fn chesscom_live_smoke() {
    let client = ChessComClient::new();
    let options = SyncOptions {
        since_ms: None,
        max_games: Some(2),
    };
    let mut batches = Vec::new();
    let mut collect = |games: Vec<openply_core::Game>| {
        for game in &games {
            println!(
                "chess.com {} {} vs {} {} | {} moves | speed {:?} | url {:?}",
                game.id,
                game.white.name,
                game.black.name,
                game.result.as_pgn(),
                game.moves.len(),
                game.time_control.speed,
                game.url
            );
        }
        batches.extend(games);
    };
    let total = client
        .fetch_games("erik", &options, now_ms(), &mut collect)
        .await
        .expect("chess.com archive sync");
    println!("chess.com: {total} games in {} final batch", batches.len());
    assert!(total >= 1, "the account has public games");
    assert!(batches.len() <= 2, "max_games is honoured");
    for game in &batches {
        assert_eq!(game.platform, Platform::ChessCom);
        assert!(game.id.as_str().starts_with("chesscom:"), "{}", game.id);
        assert!(!game.moves.is_empty(), "{}", game.id);
    }
}

#[tokio::test]
#[ignore = "network: fetches a real public Lichess export"]
async fn lichess_live_smoke() {
    let client = LichessClient::new();
    let options = SyncOptions {
        since_ms: None,
        max_games: Some(2),
    };
    let mut batches = Vec::new();
    let mut collect = |games: Vec<openply_core::Game>| {
        for game in &games {
            println!(
                "lichess {} {} vs {} {} | {} moves | speed {:?} | url {:?}",
                game.id,
                game.white.name,
                game.black.name,
                game.result.as_pgn(),
                game.moves.len(),
                game.time_control.speed,
                game.url
            );
        }
        batches.extend(games);
    };
    let total = client
        .fetch_games("thibault", &options, now_ms(), &mut collect)
        .await
        .expect("Lichess export sync");
    println!("lichess: {total} games in {} final batch", batches.len());
    assert!(total >= 1, "the account has public games");
    assert!(batches.len() <= 2, "max_games is honoured");
    for game in &batches {
        assert_eq!(game.platform, Platform::Lichess);
        assert!(game.id.as_str().starts_with("lichess:"), "{}", game.id);
        assert!(!game.moves.is_empty(), "{}", game.id);
    }
}
