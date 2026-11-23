//! Engine integration tests. They need a real Stockfish and are skipped (with a printed reason)
//! unless `OPENPLY_TEST_STOCKFISH` points at the binary.

use std::path::PathBuf;

use openply_core::Score;
use openply_engine::EngineError;
use openply_engine::process::{Engine, EngineConfig, SearchLimit};

fn stockfish() -> Option<PathBuf> {
    match std::env::var("OPENPLY_TEST_STOCKFISH") {
        Ok(path) if !path.trim().is_empty() => {
            let path = PathBuf::from(path.trim());
            if path.is_file() {
                Some(path)
            } else {
                println!(
                    "skipping: OPENPLY_TEST_STOCKFISH points at {} which is not a file",
                    path.display()
                );
                None
            }
        }
        _ => {
            println!("skipping: OPENPLY_TEST_STOCKFISH is not set (no local Stockfish configured)");
            None
        }
    }
}

async fn engine() -> Engine {
    let path = stockfish().expect("checked by the caller");
    Engine::start(EngineConfig {
        path,
        threads: 1,
        hash_mb: 16,
        options: Vec::new(),
    })
    .await
    .expect("engine starts")
}

const MATE_IN_ONE: &str = "6k1/5ppp/8/8/8/8/5PPP/3Q2K1 w - - 0 1";

#[tokio::test]
async fn starts_and_identifies_itself() {
    if stockfish().is_none() {
        return;
    }
    let engine = engine().await;
    let identity = engine.identity();
    assert!(
        identity.name.to_lowercase().contains("stockfish"),
        "{identity:?}"
    );
    assert!(!identity.author.is_empty());
    assert_eq!(identity.weights_hash.len(), 32);
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn finds_the_mate_in_one() {
    if stockfish().is_none() {
        return;
    }
    let mut engine = engine().await;
    let eval = engine
        .analyse(MATE_IN_ONE, SearchLimit::Depth(12), 1)
        .await
        .unwrap();
    assert_eq!(eval.lines.len(), 1, "{eval:?}");
    let best = eval.best().unwrap();
    assert_eq!(best.score, Score::Mate(1), "{best:?}");
    assert_eq!(best.uci, "d1d8", "{best:?}");
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn multipv_lines_are_sorted_by_index() {
    if stockfish().is_none() {
        return;
    }
    let mut engine = engine().await;
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    let eval = engine
        .analyse(start, SearchLimit::Depth(10), 3)
        .await
        .unwrap();
    assert_eq!(eval.lines.len(), 3, "{eval:?}");
    assert_eq!(eval.depth, 10);
    // First line is the engine's own best move at that depth.
    assert_eq!(eval.lines[0].uci, eval.lines[0].pv[0]);
    for line in &eval.lines {
        assert!(matches!(line.score, Score::Cp(_)), "{line:?}");
    }
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn stop_cancels_a_pending_search() {
    if stockfish().is_none() {
        return;
    }
    let mut engine = engine().await;
    let handle = engine.handle();
    let start = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    let task = tokio::spawn(async move {
        // A deep search that cannot finish quickly.
        engine.analyse(start, SearchLimit::Depth(40), 3).await
    });
    tokio::time::sleep(std::time::Duration::from_millis(400)).await;
    handle.stop();
    let result = task.await.unwrap();
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
}
