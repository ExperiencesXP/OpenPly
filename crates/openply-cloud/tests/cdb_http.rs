//! chessdb.cn `querypv` / `queryall` against recorded responses from the live service.

mod support;

use openply_cloud::{CdbClient, Clock, CloudSeeder, Lookup, MemoryCache, RatePolicy};
use openply_core::{Backend, Score};
use support::{Recorded, Response, Server};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const BLACKWIN: &str = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2";

fn immediate(base: &str) -> CdbClient {
    CdbClient::with_base_url(base).with_policy(RatePolicy::immediate())
}

#[tokio::test]
async fn querypv_keeps_the_real_depth_and_the_side_to_move_score() {
    let server = Server::start(|request: &Recorded| {
        assert!(request.target.starts_with("/cdb.php?action=querypv&board="));
        assert!(request.target.ends_with("&json=1&learn=0"));
        Response::json(r#"{"status":"ok","score":1,"depth":28,"pv":["e2e4","e7e6"]}"#)
    })
    .await;
    let client = immediate(&server.base);
    let Lookup::Hit(eval) = client.lookup(START, 3).await.unwrap() else {
        panic!("the recorded position is a hit");
    };
    let converted = eval.to_position_eval(START, 3);
    assert_eq!(converted.depth, 28);
    assert_eq!(converted.source, Some(Backend::Cdb));
    assert_eq!(converted.best().unwrap().score, Score::Cp(1));
    assert_eq!(converted.best().unwrap().pv, vec!["e2e4", "e7e6"]);
}

#[tokio::test]
async fn querypv_mate_sentinels_keep_the_movers_sign() {
    let server = Server::start(|_: &Recorded| {
        Response::json(r#"{"status":"ok","score":29999,"depth":1,"pv":["d8h4"]}"#)
    })
    .await;
    let client = immediate(&server.base);
    let Lookup::Hit(eval) = client.lookup(BLACKWIN, 1).await.unwrap() else {
        panic!("the recorded mate is a hit");
    };
    let converted = eval.to_position_eval(BLACKWIN, 1);
    assert_eq!(converted.source, Some(Backend::Cdb));
    assert_eq!(converted.best().unwrap().score, Score::Mate(1));
}

#[tokio::test]
async fn queryall_parses_known_moves_without_inventing_a_depth() {
    let server = Server::start(|request: &Recorded| {
        assert!(request.target.starts_with("/cdb.php?action=queryall&board="));
        Response::json(r#"{"status":"ok","moves":[{"uci":"b8c6","san":"Nc6","score":-1,"rank":2},{"uci":"e7e5","san":"e5","score":-1,"rank":2}]}"#)
    })
    .await;
    let client = immediate(&server.base);
    let all = client.queryall(BLACKWIN).await.unwrap();
    assert_eq!(all.status, "ok");
    assert_eq!(all.moves.len(), 2);
    assert_eq!(all.moves[0].uci, "b8c6");
    assert_eq!(all.moves[0].score, -1);
    assert!(
        all.depth.is_none(),
        "queryall does not report a search depth"
    );
}

#[tokio::test]
async fn unknown_is_a_cacheable_miss_not_an_error() {
    let server = Server::start(|_: &Recorded| Response::json(r#"{"status":"unknown"}"#)).await;
    let client = immediate(&server.base);
    assert_eq!(client.lookup(START, 3).await.unwrap(), Lookup::Miss);

    let seeder = CloudSeeder::new(client);
    let cache = MemoryCache::new();
    let (_, stats) = seeder.seed(&[START.to_string()], &cache, 1_000).await;
    assert_eq!(stats.misses, 1);
    assert_eq!(cache.len(), 1);
}

#[tokio::test]
async fn querypv_keeps_the_mate_distance() {
    // 29997 is CDB's "mate in three plies" (30000 - 3): the side to move mates in two moves.
    // The score is the provider's; only the PV is checked against the position.
    const MATE_IN_TWO: &str = "6k1/5ppp/8/8/8/8/5PPP/R2R2K1 w - - 0 1";
    let server = Server::start(|_: &Recorded| {
        Response::json(r#"{"status":"ok","score":29997,"depth":30,"pv":["d1d8","a8a1"]}"#)
    })
    .await;
    let client = immediate(&server.base);
    // `a8a1` is not a legal reply here, so only the legal prefix is kept.
    let Lookup::Hit(eval) = client.lookup(MATE_IN_TWO, 1).await.unwrap() else {
        panic!("a hit");
    };
    let converted = eval.to_position_eval(MATE_IN_TWO, 1);
    assert_eq!(converted.best().unwrap().score, Score::Mate(2));
    assert_eq!(converted.best().unwrap().pv, vec!["d1d8"]);
}

#[tokio::test]
async fn querypv_with_an_illegal_pv_is_refused() {
    let server = Server::start(|_: &Recorded| {
        Response::json(r#"{"status":"ok","score":12,"depth":30,"pv":["e7e5"]}"#)
    })
    .await;
    let client = immediate(&server.base);
    assert!(matches!(
        client.lookup(START, 1).await,
        Err(openply_cloud::CloudError::Format(_))
    ));
}

#[tokio::test]
async fn nobestmove_is_a_miss_but_other_non_ok_statuses_are_uncached_errors() {
    let server = Server::start(|_: &Recorded| Response::json(r#"{"status":"nobestmove"}"#)).await;
    let seeder = CloudSeeder::new(immediate(&server.base));
    let cache = MemoryCache::new();
    let (_, stats) = seeder.seed(&[START.to_string()], &cache, 1_000).await;
    assert_eq!(stats.misses, 1);
    assert_eq!(cache.len(), 1);

    let err_server =
        Server::start(|_: &Recorded| Response::json(r#"{"status":"invalid board"}"#)).await;
    let client = immediate(&err_server.base);
    assert!(matches!(
        client.lookup(START, 1).await,
        Err(openply_cloud::CloudError::Format(_))
    ));
    let seeder = CloudSeeder::new(client);
    let cache = MemoryCache::new();
    let (_, stats) = seeder.seed(&[START.to_string()], &cache, 1_000).await;
    assert_eq!(stats.misses, 0);
    assert!(stats.stopped_early);
    assert!(
        cache.is_empty(),
        "an unexpected CDB status must not be cached as a miss"
    );
}

#[tokio::test]
async fn cdb_respects_numeric_retry_after_and_caps_it() {
    let clock = std::sync::Arc::new(openply_cloud::ManualClock::new(20_000));
    let server =
        Server::start(|_: &Recorded| Response::status(429).header("Retry-After", "240")).await;
    let client = CdbClient::with_base_url(&server.base)
        .with_policy(RatePolicy {
            min_interval_ms: 0,
            backoff_ms: 60_000,
        })
        .with_clock(clock.clone());
    assert!(matches!(
        client.lookup(START, 1).await,
        Err(openply_cloud::CloudError::CdbRateLimited)
    ));
    assert_eq!(client.limiter().wait_for(clock.now_ms()), 240_000);
}
