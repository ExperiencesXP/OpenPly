//! Engine integration tests against a real Stockfish.
//!
//! They need a local binary and are skipped (with a printed reason) unless `OPENPLY_TEST_STOCKFISH`
//! points at one. Run them with:
//!
//! ```text
//! OPENPLY_TEST_STOCKFISH='<path-to-stockfish>' \
//!   cargo test -p openply-engine --test engine -- --nocapture
//! ```

use std::path::PathBuf;
use std::time::Duration;

use openply_core::{
    Backend, Color, DelayKind, EngineProfile, Game, GameId, GameResult, MoveRecord, Platform,
    Player, START_FEN, Score, Source, SpeedOrigin, TimeControl,
};
use openply_engine::EngineError;
use openply_engine::analyze::{Pass, Progress, analyse_game};
use openply_engine::process::{Engine, EngineConfig, SearchLimit};
use tokio::sync::{mpsc, watch};

const MATE_IN_ONE: &str = "6k1/5ppp/8/8/8/8/5PPP/3Q2K1 w - - 0 1";

/// A ten-ply opening: 1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 Nf6 5. O-O Be7.
const TEN_PLIES: [&str; 10] = [
    "e2e4", "e7e5", "g1f3", "b8c6", "f1b5", "a7a6", "b5a4", "g8f6", "e1g1", "f8e7",
];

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

/// Guard so a test body reads `let Some(mut engine) = engine().await else { return };`.
async fn engine() -> Option<Engine> {
    let path = stockfish()?;
    Some(
        Engine::start(EngineConfig {
            path,
            threads: 1,
            hash_mb: 16,
            options: Vec::new(),
        })
        .await
        .expect("engine starts"),
    )
}

fn profile() -> EngineProfile {
    EngineProfile {
        id: "stockfish".into(),
        version: "18".into(),
        weights_hash: "0".repeat(32),
        backend: Backend::Desktop,
        threads: 1,
        hash_mb: 16,
        skill_limit: None,
        ep_curve_version: "1".into(),
        protocol_version: 1,
    }
}

fn game_with(moves: &[&str]) -> Game {
    Game {
        id: GameId("pgn:test-game".into()),
        alternate_ids: Vec::new(),
        source: Source::Pgn,
        platform: Platform::Unknown,
        external_id: None,
        url: None,
        white: Player {
            name: "White".into(),
            rating: None,
            title: None,
        },
        black: Player {
            name: "Black".into(),
            rating: None,
            title: None,
        },
        user_color: Some(Color::White),
        result: GameResult::Unknown,
        termination: None,
        time_control: TimeControl {
            raw: "600+0".into(),
            initial_ms: 600_000,
            increment_ms: 0,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: Vec::new(),
            daily_seconds_per_move: None,
            speed: None,
            speed_origin: SpeedOrigin::Derived,
        },
        rated: Some(false),
        started_at: None,
        initial_fen: START_FEN.to_string(),
        moves: moves
            .iter()
            .enumerate()
            .map(|(index, uci)| MoveRecord {
                ply: index as u16 + 1,
                san: String::new(),
                uci: (*uci).to_string(),
                fen_after: String::new(),
                clock_ms: None,
                think_ms: None,
            })
            .collect(),
        opening: None,
        origin: None,
        pgn: String::new(),
        tags: Vec::new(),
        favourite: false,
        imported_at: 0,
        updated_at: 0,
    }
}

#[tokio::test]
async fn starts_and_identifies_itself() {
    let Some(engine) = engine().await else {
        return;
    };
    let identity = engine.identity();
    assert!(
        identity.name.to_lowercase().contains("stockfish"),
        "{identity:?}"
    );
    assert!(!identity.author.is_empty(), "{identity:?}");
    // The weights hash is a stable content digest of the binary (no EvalFile override here).
    assert_eq!(identity.weights_hash.len(), 32, "{identity:?}");
    assert!(identity.weights_hash.chars().all(|c| c.is_ascii_hexdigit()));
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn finds_the_mate_in_one() {
    let Some(mut engine) = engine().await else {
        return;
    };
    let eval = engine
        .analyse(MATE_IN_ONE, SearchLimit::Depth(12), 1)
        .await
        .unwrap();
    let best = eval.best().expect("an engine line");
    assert_eq!(best.score, Score::Mate(1), "{eval:?}");
    assert_eq!(best.uci, "d1d8", "{eval:?}");
    assert_eq!(eval.depth, 12, "{eval:?}");
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn terminal_positions_return_no_lines() {
    let Some(mut engine) = engine().await else {
        return;
    };
    // Fool's mate: white is checkmated.
    let eval = engine
        .analyse(
            "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3",
            SearchLimit::Depth(10),
            3,
        )
        .await
        .unwrap();
    assert!(eval.lines.is_empty(), "{eval:?}");
    assert_eq!(eval.depth, 0);
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn multipv_lines_are_sorted_and_scored_from_the_side_to_move() {
    let Some(mut engine) = engine().await else {
        return;
    };
    let eval = engine
        .analyse(START_FEN, SearchLimit::Depth(10), 3)
        .await
        .unwrap();
    assert_eq!(eval.lines.len(), 3, "{eval:?}");
    for line in &eval.lines {
        assert!(matches!(line.score, Score::Cp(_)), "{line:?}");
        assert_eq!(line.uci, line.pv[0]);
        assert_eq!(line.depth, 10);
    }
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn analyse_game_runs_two_passes_over_ten_plies() {
    let Some(mut engine) = engine().await else {
        return;
    };
    let game = game_with(&TEN_PLIES);
    let passes = [
        Pass {
            limit: SearchLimit::Depth(8),
            multipv: 1,
        },
        Pass {
            limit: SearchLimit::Depth(9),
            multipv: 2,
        },
    ];
    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
    let (_cancel_tx, cancel_rx) = watch::channel(false);

    let evals = analyse_game(
        &mut engine,
        &profile(),
        &game,
        &passes,
        &[],
        progress_tx,
        cancel_rx,
    )
    .await
    .unwrap();

    // One eval per position: the start position plus one per ply.
    assert_eq!(evals.positions.len(), TEN_PLIES.len() + 1, "{evals:?}");
    assert_eq!(evals.game_id, game.id);
    assert_eq!(evals.profile, profile());
    for position in &evals.positions {
        assert!(!position.fen.is_empty());
        assert!(!position.lines.is_empty(), "no line: {position:?}");
        assert_eq!(position.lines[0].uci, position.lines[0].pv[0]);
    }

    let mut progress = Vec::new();
    while let Ok(message) = progress_rx.try_recv() {
        progress.push(message);
    }
    let pass_done = progress
        .iter()
        .filter(|message| matches!(message, Progress::PassDone { .. }))
        .count();
    let positions = progress
        .iter()
        .filter(|message| matches!(message, Progress::Position { .. }))
        .count();
    assert_eq!(pass_done, 2, "{progress:?}");
    // Every pass reports every position, analysed or skipped.
    assert_eq!(positions, 2 * (TEN_PLIES.len() + 1));

    // The second pass refined the first: multipv 2 data where the engine could supply it and at
    // least the pass-2 depth.
    let deepest = evals.positions[0].depth;
    assert!(deepest >= 9, "{deepest}");
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn analyse_game_reuses_deep_enough_seeds() {
    let Some(mut engine) = engine().await else {
        return;
    };
    use openply_engine::analyze::game_positions;

    let game = game_with(&TEN_PLIES[..2]);
    let fens = game_positions(&game).unwrap();
    let seed: Vec<_> = fens
        .iter()
        .enumerate()
        .map(|(index, fen)| {
            let uci = TEN_PLIES.get(index).copied().unwrap_or("g1f3");
            openply_core::PositionEval {
                fen: fen.clone(),
                depth: 30,
                lines: vec![openply_core::Line {
                    uci: uci.to_string(),
                    score: Score::Cp(15),
                    pv: vec![uci.to_string()],
                    depth: 30,
                    nodes: None,
                }],
                source: None,
                search_ms: None,
            }
        })
        .collect();

    let passes = [Pass {
        limit: SearchLimit::Depth(8),
        multipv: 1,
    }];
    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
    let (_cancel_tx, cancel_rx) = watch::channel(false);
    let evals = analyse_game(
        &mut engine,
        &profile(),
        &game,
        &passes,
        &seed,
        progress_tx,
        cancel_rx,
    )
    .await
    .unwrap();

    // Nothing was searched (the seed is deeper than the pass), so the seed's depth survives.
    assert_eq!(evals.positions.len(), 3);
    assert!(evals.positions.iter().all(|p| p.depth == 30), "{evals:?}");
    let done = std::iter::from_fn(|| progress_rx.try_recv().ok())
        .filter(|message| matches!(message, Progress::PassDone { .. }))
        .count();
    assert_eq!(done, 1);
    engine.shutdown().await.unwrap();
}

#[tokio::test]
async fn stop_cancels_a_pending_search() {
    let Some(mut engine) = engine().await else {
        return;
    };
    let handle = engine.handle();
    let task = tokio::spawn(async move {
        // A search that cannot finish in the time we give it.
        engine.analyse(START_FEN, SearchLimit::Depth(60), 3).await
    });
    tokio::time::sleep(Duration::from_millis(400)).await;
    handle.stop();
    let result = task.await.unwrap();
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
}

#[tokio::test]
async fn analyse_game_honours_cancellation_between_positions() {
    let Some(mut engine) = engine().await else {
        return;
    };
    let game = game_with(&TEN_PLIES);
    let passes = [Pass {
        limit: SearchLimit::Depth(30),
        multipv: 1,
    }];
    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
    let (cancel_tx, cancel_rx) = watch::channel(false);

    let task = tokio::spawn(async move {
        analyse_game(
            &mut engine,
            &profile(),
            &game,
            &passes,
            &[],
            progress_tx,
            cancel_rx,
        )
        .await
    });
    // Let the first position start, then cancel mid-search.
    tokio::time::sleep(Duration::from_millis(300)).await;
    cancel_tx.send(true).unwrap();
    let result = task.await.unwrap();
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");

    // The pass never completed, so no PassDone was reported.
    let done = std::iter::from_fn(|| progress_rx.try_recv().ok())
        .filter(|message| matches!(message, Progress::PassDone { .. }))
        .count();
    assert_eq!(done, 0);
}

#[tokio::test]
async fn the_engine_still_works_after_a_cancelled_game() {
    let Some(mut engine) = engine().await else {
        return;
    };
    let game = game_with(&TEN_PLIES[..4]);
    let passes = [Pass {
        limit: SearchLimit::Depth(40),
        multipv: 1,
    }];
    let (progress_tx, _progress_rx) = mpsc::unbounded_channel();
    let (cancel_tx, cancel_rx) = watch::channel(false);
    cancel_tx.send(true).unwrap();
    let result = analyse_game(
        &mut engine,
        &profile(),
        &game,
        &passes,
        &[],
        progress_tx,
        cancel_rx,
    )
    .await;
    assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");

    // The stream is still in sync: a fresh search returns a usable evaluation.
    let eval = engine
        .analyse(START_FEN, SearchLimit::Depth(8), 1)
        .await
        .unwrap();
    assert!(!eval.lines.is_empty(), "{eval:?}");
    engine.shutdown().await.unwrap();
}

const GAME_186615125778: [&str; 41] = [
    "g1f3", "d7d5", "e2e4", "d5e4", "f3e5", "d8d5", "e5c4", "g7g6", "b1c3", "d5d4", "d2d3", "h7h5",
    "d3e4", "c8g4", "d1d4", "b8c6", "d4h8", "f8g7", "h8g8", "g7f8", "c1h6", "e8d7", "c3b5", "d7e6",
    "b5c7", "e6d7", "c7a8", "f8h6", "g8f7", "c6b4", "c4e5", "d7d6", "e5c4", "d6c5", "f7e7", "c5d4",
    "a1d1", "b4d3", "f1d3", "g4d1", "e7d6",
];

#[tokio::test]
async fn game_186615125778_completes_without_losing_bestmove() {
    let Some(path) = stockfish() else {
        return;
    };
    let mut engine = Engine::start(EngineConfig {
        path,
        threads: 2,
        hash_mb: 512,
        options: Vec::new(),
    })
    .await
    .expect("engine starts");
    let game = game_with(&GAME_186615125778);
    let passes = [Pass {
        limit: SearchLimit::Depth(18),
        multipv: 3,
    }];
    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel();
    let progress_task = tokio::spawn(async move {
        while let Some(progress) = progress_rx.recv().await {
            if let Progress::Position { pass, index, total } = progress {
                eprintln!("game 186615125778: completed pass {pass} position {index}/{total}");
            }
        }
    });
    let (_cancel_tx, cancel_rx) = watch::channel(false);
    let mut profile = profile();
    profile.threads = 2;
    profile.hash_mb = 512;
    let result = tokio::time::timeout(
        Duration::from_secs(900),
        analyse_game(
            &mut engine,
            &profile,
            &game,
            &passes,
            &[],
            progress_tx,
            cancel_rx,
        ),
    )
    .await;
    let shutdown = engine.shutdown().await;
    progress_task.abort();
    let evals = match result {
        Ok(Ok(evals)) => evals,
        Ok(Err(error)) => panic!("game 186615125778 failed: {error}"),
        Err(_) => panic!("game 186615125778 stalled; see the last completed position above"),
    };
    shutdown.unwrap();
    assert_eq!(evals.positions.len(), GAME_186615125778.len() + 1);
    assert!(evals.positions.last().unwrap().lines.is_empty());
}

#[tokio::test]
async fn timed_search_keeps_its_budget_reaches_the_minimum_depth_and_leaves_a_clean_engine() {
    let Some(mut engine) = engine().await else {
        return;
    };
    let limit = SearchLimit::TimeWithMinDepth {
        ms: 400,
        min_depth: 10,
    };
    // A quiet start, a forced mate and a position with one legal move.
    for fen in [START_FEN, MATE_IN_ONE, "7k/8/8/8/8/8/6q1/7K w - - 0 1"] {
        let started = std::time::Instant::now();
        let eval = engine.analyse(fen, limit, 3).await.expect("timed search");
        let spent = started.elapsed();
        println!("{fen}: depth {} in {spent:?}", eval.depth);
        assert!(!eval.lines.is_empty(), "{fen}");
        assert!(eval.depth >= 10, "{fen}: depth {}", eval.depth);
        assert!(eval.search_ms >= Some(400), "{fen}: {:?}", eval.search_ms);
        assert!(spent < Duration::from_secs(10), "{fen}: took {spent:?}");
    }
    // The stopped searches must not leak an answer into the next one.
    let after = engine
        .analyse(MATE_IN_ONE, SearchLimit::Depth(8), 1)
        .await
        .expect("search after timed searches");
    assert_eq!(after.best().expect("a best move").score, Score::Mate(1));
}
