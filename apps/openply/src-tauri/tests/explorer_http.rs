mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use openply_app::openings::{ExplorerDatabase, OpeningExplorerClient};
use openply_core::START_FEN;
use support::{Response, Server};

const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
const PAYLOAD: &str = r#"{"white":958331,"draws":1346565,"black":692516,"moves":[{"uci":"e2e4","san":"e4","averageRating":2390,"white":431551,"draws":610338,"black":326236,"game":null,"opening":{"eco":"B00","name":"King's Pawn Game"}},{"uci":"d2d4","san":"d4","averageRating":2405,"white":342556,"draws":488326,"black":239633,"game":null,"opening":{"eco":"A40","name":"Queen's Pawn Game"}}],"topGames":[],"opening":null}"#;

fn client(server: &Server) -> OpeningExplorerClient {
    OpeningExplorerClient::with_base_url(&server.base).with_min_interval(Duration::ZERO)
}

#[tokio::test]
async fn masters_are_public_serial_and_cached() {
    let server = Server::start(|_| Response::json(PAYLOAD).delay(25)).await;
    let client = client(&server);
    let (first, second) = tokio::join!(
        client.lookup(ExplorerDatabase::Masters, START_FEN, None),
        client.lookup(ExplorerDatabase::Masters, AFTER_E4, None),
    );
    let first = first.unwrap();
    second.unwrap();
    assert_eq!(first.white, 958331);
    assert_eq!(first.draws, 1_346_565);
    assert_eq!(first.black, 692_516);
    assert_eq!(first.moves[0].uci, "e2e4");
    assert_eq!(
        first.moves[0].opening.as_ref().unwrap().name,
        "King's Pawn Game"
    );
    assert!(!first.requires_token);
    assert!(!first.cached);
    assert_eq!(
        server.peak_concurrency(),
        1,
        "the client holds one request gate"
    );

    let cached = client
        .lookup(ExplorerDatabase::Masters, START_FEN, None)
        .await
        .unwrap();
    assert!(cached.cached);
    assert_eq!(
        server.targets().len(),
        2,
        "the third answer comes from cache"
    );
    assert!(
        server
            .targets()
            .iter()
            .all(|target| target.starts_with("/masters?"))
    );
    assert!(server.requests().iter().all(|request| {
        !request
            .headers
            .iter()
            .any(|header| header.to_ascii_lowercase().starts_with("authorization:"))
    }));
}

#[tokio::test]
async fn lichess_games_need_a_token_and_bearer_auth_stays_on_that_host() {
    let server = Server::start(|_| Response::json(PAYLOAD)).await;
    let client = client(&server);
    let anonymous = client
        .lookup(ExplorerDatabase::Lichess, START_FEN, None)
        .await
        .unwrap();
    assert!(anonymous.requires_token);
    assert!(client.cached_lichess(START_FEN).is_none());
    assert!(anonymous.moves.is_empty());
    assert_eq!(
        server.targets().len(),
        0,
        "no anonymous request is attempted"
    );

    let authenticated = client
        .lookup(ExplorerDatabase::Lichess, START_FEN, Some("test-token"))
        .await
        .unwrap();
    assert!(!authenticated.requires_token);
    let cached = client.cached_lichess(START_FEN).unwrap();
    assert!(cached.cached);
    assert_eq!(cached.moves, authenticated.moves);
    assert!(client.cached_lichess(AFTER_E4).is_none());
    assert_eq!(server.targets().len(), 1);
    assert!(server.targets()[0].starts_with("/lichess?"));
    assert!(server.targets()[0].contains("variant=standard"));
    let headers = &server.requests()[0].headers;
    assert!(
        headers
            .iter()
            .any(|header| header.eq_ignore_ascii_case("authorization: Bearer test-token"))
    );
}

#[tokio::test]
async fn a_429_backs_off_and_retries_once() {
    let attempts = AtomicUsize::new(0);
    let server = Server::start(move |_| {
        if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            Response::status(429).header("Retry-After", "0")
        } else {
            Response::json(PAYLOAD)
        }
    })
    .await;
    let client = client(&server);
    let response = client
        .lookup(ExplorerDatabase::Masters, START_FEN, None)
        .await
        .unwrap();
    assert_eq!(response.moves.len(), 2);
    assert_eq!(
        server.targets().len(),
        2,
        "one delayed retry, not a fast retry loop"
    );
}

#[tokio::test]
async fn a_rate_limit_that_lasts_stops_further_requests() {
    for (retry_after, sent) in [("0", 2), ("600", 1)] {
        let server =
            Server::start(move |_| Response::status(429).header("Retry-After", retry_after)).await;
        let client = client(&server);
        for fen in [START_FEN, AFTER_E4, START_FEN] {
            assert!(
                client
                    .lookup(ExplorerDatabase::Masters, fen, None)
                    .await
                    .is_err()
            );
        }
        assert_eq!(server.targets().len(), sent, "Retry-After: {retry_after}");
    }
}
