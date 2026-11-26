//! chessdb.cn `querypv` / `queryall` against recorded responses from the live service.

mod support;

use openply_cloud::{CdbClient, CloudSeeder, Lookup, MemoryCache, RatePolicy};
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
