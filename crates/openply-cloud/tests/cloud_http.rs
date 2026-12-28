//! `/api/cloud-eval` against a local fixture server serving recorded Lichess answers.
//!
//! The bodies below are what the live API answered on 2026-11-25 (recorded, not invented):
//! the position after 1.e4 (depth 60, three PVs), the fool's-mate position where Black mates in one
//! (`mate: -1`, i.e. White's point of view), the 404 body for a position nobody analysed, and the
//! 404 body for a request without a FEN.

mod support;

use std::sync::Arc;

use openply_cloud::cache::MemoryCache;
use openply_cloud::{Clock, CloudClient, CloudError, CloudSeeder, Lookup, RatePolicy, SeedPolicy};
use openply_core::Score;
use support::{Recorded, Response, Server};

const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
const FOOLS_MATE: &str = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq g3 0 2";
const MIDDLEGAME: &str = "r1bqk1nr/pppp1ppp/2n5/2b1p3/2B1P2Q/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4";

const AFTER_E4_BODY: &str = r#"{"fen":"rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1","knodes":119133,"depth":60,"pvs":[{"moves":"e7e5 g1f3 b8c6 f1b5 g8f6 e1h1 f6e4 f1e1 e4d6 f3e5","cp":22},{"moves":"c7c6 d2d4 d7d5 e4e5 c6c5 g1f3 c5d4 f3d4 b8c6 d4c6","cp":27},{"moves":"c7c5 g1f3 b8c6 f1b5 e7e6 e1h1 g8e7 d2d4 c5d4 f3d4","cp":32}]}"#;
const FOOLS_MATE_BODY: &str = r#"{"fen":"rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq g3 0 2","knodes":235,"depth":245,"pvs":[{"moves":"d8h4","mate":-1}]}"#;
const START_BODY: &str = r#"{"fen":"rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1","knodes":695524,"depth":75,"pvs":[{"moves":"e2e4 e7e5 g1f3 b8c6 f1c4 g8f6 d2d3 f8c5 e1h1 d7d6","cp":19}]}"#;
const NOT_FOUND_BODY: &str = r#"{"error":"No cloud evaluation available for that position"}"#;

/// A server that answers `hit` for these FENs and 404 for everything else.
async fn cloud_server() -> Server {
    Server::start(|request: &Recorded| {
        if request
            .target
            .contains("fen=rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR")
        {
            return Response::json(START_BODY);
        }
        if request.target.contains("fen=rnbqkbnr/pppppppp/8/8/4P3") {
            return Response::json(AFTER_E4_BODY);
        }
        if request.target.contains("fen=rnbqkbnr/pppp1ppp") {
            return Response::json(FOOLS_MATE_BODY);
        }
        Response::status(404).with_body(NOT_FOUND_BODY)
    })
    .await
}

fn immediate(base: &str) -> CloudClient {
    CloudClient::with_base_url(base).with_policy(RatePolicy::immediate())
}

#[tokio::test]
async fn a_position_in_the_database_is_a_hit() {
    let server = cloud_server().await;
    let client = immediate(&server.base);
    let lookup = client.lookup(AFTER_E4, 3).await.expect("the request works");
    let Lookup::Hit(eval) = lookup else {
        panic!("expected a hit, got {lookup:?}");
    };
    assert_eq!(eval.depth, 60);
    assert_eq!(eval.knodes, 119_133);
    assert_eq!(eval.pvs.len(), 3);

    let converted = eval.to_position_eval(AFTER_E4, 3);
    assert_eq!(converted.lines.len(), 3);
    assert_eq!(converted.best().unwrap().uci, "e7e5");
    assert_eq!(
        converted.best().unwrap().score,
        Score::Cp(-22),
        "Black to move, White is +0.22"
    );
    assert_eq!(converted.lines[1].score, Score::Cp(-27));

    let requests = server.requests();
    assert_eq!(requests.len(), 1);
    let target = &requests[0].target;
    assert!(target.starts_with("/api/cloud-eval?fen="), "{target}");
    assert!(target.ends_with("&multiPv=3"), "{target}");
    assert!(
        target.contains("fen=rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR%20b%20KQkq%20-%200%201"),
        "the FEN is percent-encoded: {target}"
    );
    let agent = requests[0].header("user-agent").expect("a user agent");
    assert!(agent.starts_with("OpenPly/"), "{agent}");
    assert!(
        agent.contains("github.com/ExperiencesXP/OpenPly"),
        "{agent}"
    );
}

#[tokio::test]
async fn a_mate_in_the_database_keeps_the_movers_point_of_view() {
    let server = cloud_server().await;
    let client = immediate(&server.base);
    let Lookup::Hit(eval) = client.lookup(FOOLS_MATE, 1).await.expect("works") else {
        panic!("expected a hit");
    };
    let converted = eval.to_position_eval(FOOLS_MATE, 1);
    assert_eq!(converted.depth, 245);
    assert_eq!(
        converted.best().unwrap().score,
        Score::Mate(1),
        "Black to move mates in one"
    );
}

#[tokio::test]
async fn a_position_outside_the_database_is_a_miss_not_an_error() {
    let server = cloud_server().await;
    let client = immediate(&server.base);
    assert_eq!(
        client.lookup(MIDDLEGAME, 3).await.expect("works"),
        Lookup::Miss
    );
    assert_eq!(server.targets().len(), 1);
}

#[tokio::test]
async fn a_429_is_an_error_and_pauses_the_limiter_for_a_minute() {
    let server = Server::start(|_: &Recorded| Response::status(429)).await;
    let client = CloudClient::with_base_url(&server.base).with_policy(RatePolicy {
        min_interval_ms: 0,
        backoff_ms: 60_000,
    });
    let error = client
        .lookup(AFTER_E4, 3)
        .await
        .expect_err("429 is an error");
    assert!(matches!(error, CloudError::RateLimited), "{error:?}");
    assert!(
        client.limiter().wait_for(0) >= 60_000 - 5_000,
        "lookups pause for at least a minute"
    );
}

#[tokio::test]
async fn a_malformed_body_is_reported_and_not_cached_as_a_hit() {
    let server =
        Server::start(|_: &Recorded| Response::json("{\"fen\": 3, \"pvs\": \"nope\"}")).await;
    let client = immediate(&server.base);
    let error = client.lookup(AFTER_E4, 3).await.expect_err("unparsable");
    assert!(matches!(error, CloudError::Format(_)), "{error:?}");

    // A 200 that is not JSON at all is the same story.
    let server = Server::start(|_: &Recorded| Response::json("not json")).await;
    let client = immediate(&server.base);
    assert!(matches!(
        client.lookup(AFTER_E4, 3).await,
        Err(CloudError::Format(_))
    ));
}

#[tokio::test]
async fn a_server_error_is_reported_with_its_status() {
    let server = Server::start(|_: &Recorded| Response::status(500)).await;
    let client = immediate(&server.base);
    match client.lookup(AFTER_E4, 3).await {
        Err(CloudError::Http { status }) => assert_eq!(status, 500),
        other => panic!("expected an Http error, got {other:?}"),
    }
}

#[tokio::test]
async fn one_request_at_a_time_even_when_the_caller_does_not_wait() {
    let server = cloud_server().await;
    let client = Arc::new(immediate(&server.base));
    let mut handles = Vec::new();
    for _ in 0..4 {
        let client = Arc::clone(&client);
        handles.push(tokio::spawn(async move {
            client
                .lookup(AFTER_E4, 3)
                .await
                .map(|lookup| matches!(lookup, Lookup::Hit(_)))
        }));
    }
    for handle in handles {
        let hit = handle.await.expect("task").expect("lookup works");
        assert!(hit, "every concurrent lookup is a hit");
    }
    assert_eq!(server.targets().len(), 4);
    assert_eq!(
        server.peak_concurrency(),
        1,
        "the one-request-at-a-time rule"
    );
}

#[tokio::test]
async fn seeding_asks_about_the_opening_once_and_caches_every_answer() {
    let server = cloud_server().await;
    let client = immediate(&server.base);
    let seeder = CloudSeeder::new(client).with_policy(SeedPolicy {
        max_lookups: 8,
        ..SeedPolicy::default()
    });
    let cache = MemoryCache::new();
    let positions = vec![
        openply_core::START_FEN.to_string(),
        AFTER_E4.to_string(),
        MIDDLEGAME.to_string(),
        "r1bqk1nr/pppp1ppp/2n5/2b1p3/2B1P3/8/PPPP1PPP/RNB1K1NR b KQkq - 3 3".to_string(),
    ];
    let (evals, stats) = seeder.seed(&positions, &cache, 1_000).await;
    assert_eq!(stats.asked, 3, "the start, 1.e4 and the first miss");
    assert_eq!(stats.hits, 2);
    assert_eq!(stats.misses, 1);
    assert!(stats.stopped_early, "the walk stops at the miss");
    assert_eq!(evals.len(), 2);
    assert_eq!(server.targets().len(), 3);

    // A second game with the same opening moves asks about nothing new.
    let (again, stats) = seeder.seed(&positions, &cache, 2_000).await;
    assert_eq!(stats.asked, 0);
    assert_eq!(stats.cached, 3);
    assert_eq!(again.len(), 2);
    assert_eq!(server.targets().len(), 3);
}

#[tokio::test]
async fn a_rate_limited_server_stops_the_seed_without_retrying() {
    let server = Server::start(|_: &Recorded| Response::status(429)).await;
    let client = CloudClient::with_base_url(&server.base).with_policy(RatePolicy {
        min_interval_ms: 0,
        backoff_ms: 60_000,
    });
    let seeder = CloudSeeder::new(client);
    let cache = MemoryCache::new();
    let (evals, stats) = seeder
        .seed(
            &[AFTER_E4.to_string(), MIDDLEGAME.to_string()],
            &cache,
            1_000,
        )
        .await;
    assert_eq!(stats.asked, 1, "one 429 ends the walk for this game");
    assert!(stats.stopped_early);
    assert!(evals.is_empty());
    assert!(cache.is_empty(), "a 429 is not cached as a miss");
}

#[tokio::test]
async fn an_answer_for_another_position_is_refused_and_not_cached() {
    // The server answers the start position's entry whatever was asked.
    let server = Server::start(|_: &Recorded| Response::json(START_BODY)).await;
    let client = immediate(&server.base);
    assert!(matches!(
        client.lookup(AFTER_E4, 3).await,
        Err(CloudError::Format(_))
    ));

    let seeder = CloudSeeder::new(immediate(&server.base));
    let cache = MemoryCache::new();
    let (evals, stats) = seeder.seed(&[AFTER_E4.to_string()], &cache, 1_000).await;
    assert!(evals.is_empty());
    assert_eq!(stats.hits, 0);
    assert_eq!(cache.len(), 0, "a refused answer is never cached");
}

#[tokio::test]
async fn illegal_moves_never_reach_a_seed() {
    let body = r#"{"fen":"rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1","knodes":1,"depth":99999,"pvs":[{"moves":"e2e4 e7e5","cp":5},{"moves":"e7e5 g1f3 h8h1","cp":22}]}"#;
    let server = Server::start(move |_: &Recorded| Response::json(body)).await;
    let client = immediate(&server.base);
    let Lookup::Hit(eval) = client.lookup(AFTER_E4, 3).await.unwrap() else {
        panic!("one variation is playable");
    };
    assert_eq!(
        eval.pvs.len(),
        1,
        "the variation starting with White's move is dropped"
    );
    assert_eq!(eval.pvs[0].moves, "e7e5 g1f3");
    assert_eq!(eval.depth, openply_cloud::MAX_CLOUD_DEPTH);
}

#[tokio::test]
async fn an_oversized_body_is_refused() {
    let huge = format!(
        r#"{{"fen":"{AFTER_E4}","knodes":1,"depth":40,"pvs":[{{"moves":"{}","cp":1}}]}}"#,
        "e7e5 ".repeat(100_000)
    );
    let server = Server::start(move |_: &Recorded| Response::json(huge.clone())).await;
    let client = immediate(&server.base);
    match client.lookup(AFTER_E4, 3).await {
        Err(CloudError::Format(message)) => {
            assert!(message.contains("more than"), "{message}");
            assert!(message.len() < 300, "the body is never echoed whole");
        }
        other => panic!("expected a size refusal, got {other:?}"),
    }
}

#[tokio::test]
async fn retry_after_header_extends_and_caps_429_pause() {
    let clock = Arc::new(openply_cloud::ManualClock::new(10_000));
    let server =
        Server::start(|_: &Recorded| Response::status(429).header("Retry-After", "180")).await;
    let client = CloudClient::with_base_url(&server.base)
        .with_policy(RatePolicy {
            min_interval_ms: 0,
            backoff_ms: 60_000,
        })
        .with_clock(clock.clone());
    assert!(matches!(
        client.lookup(AFTER_E4, 3).await,
        Err(CloudError::RateLimited)
    ));
    assert_eq!(client.limiter().wait_for(clock.now_ms()), 180_000);

    let huge =
        Server::start(|_: &Recorded| Response::status(429).header("Retry-After", "999999")).await;
    let client = CloudClient::with_base_url(&huge.base)
        .with_policy(RatePolicy {
            min_interval_ms: 0,
            backoff_ms: 60_000,
        })
        .with_clock(clock.clone());
    assert!(matches!(
        client.lookup(AFTER_E4, 3).await,
        Err(CloudError::RateLimited)
    ));
    assert_eq!(
        client.limiter().wait_for(clock.now_ms()),
        openply_cloud::throttle::MAX_RETRY_AFTER_MS
    );
}

#[tokio::test]
async fn server_5xx_pauses_provider_for_subsequent_games_and_recovers() {
    let clock = Arc::new(openply_cloud::ManualClock::new(50_000));
    let failing = Arc::new(std::sync::atomic::AtomicBool::new(true));
    let failing_flag = Arc::clone(&failing);
    let server = Server::start(move |_: &Recorded| {
        if failing_flag.load(std::sync::atomic::Ordering::SeqCst) {
            Response::status(503)
        } else {
            Response::json(AFTER_E4_BODY)
        }
    })
    .await;

    let client = CloudClient::with_base_url(&server.base)
        .with_policy(RatePolicy::default())
        .with_clock(clock.clone());
    let seeder = CloudSeeder::new(client);
    let cache = MemoryCache::new();

    // First game sees 503 and pauses the provider briefly.
    let (_, stats1) = seeder.seed(&[AFTER_E4.to_string()], &cache, 50_000).await;
    assert_eq!(stats1.asked, 1);
    assert!(stats1.stopped_early);
    assert_eq!(server.targets().len(), 1);

    // Second game immediately skips without hitting the server again.
    let (_, stats2) = seeder.seed(&[AFTER_E4.to_string()], &cache, 51_000).await;
    assert_eq!(stats2.asked, 0);
    assert!(stats2.stopped_early);
    assert_eq!(server.targets().len(), 1);

    // After the short failure pause elapses, the provider recovers immediately.
    failing.store(false, std::sync::atomic::Ordering::SeqCst);
    clock.advance(openply_cloud::throttle::DEFAULT_FAILURE_BACKOFF_MS);
    let (evals, stats3) = seeder
        .seed(
            &[AFTER_E4.to_string()],
            &cache,
            50_000 + openply_cloud::throttle::DEFAULT_FAILURE_BACKOFF_MS,
        )
        .await;
    assert_eq!(stats3.asked, 1);
    assert_eq!(stats3.hits, 1);
    assert_eq!(evals.len(), 1);
}
