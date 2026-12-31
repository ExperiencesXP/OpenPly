//! chess.com importer against a local fixture server serving the recorded Published-Data payloads.

mod support;

use std::sync::atomic::{AtomicUsize, Ordering};

use openply_core::{Color, Game, Platform, Speed, SpeedOrigin};
use openply_import::ImportError;
use openply_import::chesscom::{ChessComClient, SyncOptions};
use support::{Recorded, Response, Server};

const ARCHIVES: &str = include_str!("fixtures/chesscom/archives.json");
const NOVEMBER: &str = include_str!("fixtures/chesscom/2026-11.json");
const NOW_MS: i64 = 1_800_000_000_000;
const EMPTY_MONTH: &str = r#"{"games":[]}"#;

fn recorded_server() -> impl Fn(&Recorded) -> Response + Send + Sync + 'static {
    |request: &Recorded| {
        let target = request.target.as_str();
        if target.ends_with("/games/archives") {
            Response::json(ARCHIVES)
        } else if target.ends_with("/games/2026/11") {
            Response::json(NOVEMBER)
        } else if target.contains("/games/") {
            Response::json(EMPTY_MONTH)
        } else {
            Response::status(404)
        }
    }
}

async fn fetch(
    client: &ChessComClient,
    username: &str,
    options: &SyncOptions,
) -> (Result<usize, ImportError>, Vec<Vec<Game>>) {
    let mut batches: Vec<Vec<Game>> = Vec::new();
    let outcome = {
        let mut collect = |games: Vec<Game>| batches.push(games);
        client
            .fetch_games(username, options, NOW_MS, &mut collect)
            .await
    };
    (outcome, batches)
}

#[tokio::test]
async fn imports_every_archive_newest_first_with_one_batch_per_month() {
    let server = Server::start(recorded_server()).await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "Erik", &SyncOptions::default()).await;

    assert_eq!(outcome.expect("sync succeeds"), 3);
    assert_eq!(batches.len(), 1, "only November has games");
    let games = &batches[0];
    assert_eq!(games.len(), 3);

    // Newest first inside the month.
    let starts: Vec<i64> = games
        .iter()
        .map(|game| game.started_at.expect("start time"))
        .collect();
    let mut sorted = starts.clone();
    sorted.sort_unstable_by(|left, right| right.cmp(left));
    assert_eq!(starts, sorted, "games arrive newest first");

    let targets = server.targets();
    assert_eq!(
        targets[0], "/pub/player/erik/games/archives",
        "the archive list is the first request, and the username is lowercased"
    );
    assert_eq!(
        targets[1], "/pub/player/erik/games/2026/11",
        "the newest month comes first"
    );
    assert_eq!(targets.len(), 5, "archives + four months: {targets:?}");
    assert_eq!(server.peak_concurrency(), 1, "requests are serial");

    let agent = server
        .requests()
        .first()
        .and_then(|request| {
            request
                .headers
                .iter()
                .find(|header| header.to_ascii_lowercase().starts_with("user-agent:"))
                .cloned()
        })
        .expect("user agent header");
    assert!(agent.contains("OpenPly/"), "{agent}");
}

#[tokio::test]
async fn keeps_the_api_facts_over_the_pgn() {
    let server = Server::start(recorded_server()).await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "erik", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 3);

    let games = &batches[0];
    let live = games
        .iter()
        .find(|game| game.external_id.as_deref() == Some("186857487618"))
        .expect("the rapid game");

    assert_eq!(live.platform, Platform::ChessCom);
    assert_eq!(
        live.url.as_deref(),
        Some("https://www.chess.com/game/live/186857487618")
    );
    assert_eq!(
        live.rated,
        Some(true),
        "the API states rated, the PGN does not"
    );
    assert_eq!(
        live.time_control.speed,
        Some(Speed::Rapid),
        "time_class is the platform's own category"
    );
    assert_eq!(live.time_control.speed_origin, SpeedOrigin::Platform);
    assert_eq!(live.user_color, Some(Color::Black));
    assert_eq!(live.white.name, "0_0_KING_0_0");
    assert_eq!(live.black.name, "erik");
    // Live archives carry no start_time, so the PGN's UTC date/time is kept (not end_time).
    assert_eq!(live.started_at, Some(1_794_242_240_000));
    assert!(live.moves.len() == 3);
    assert_eq!(live.moves[0].clock_ms, Some(592_800));
    assert_eq!(live.updated_at, NOW_MS);

    // The daily game keeps `daily` as the platform speed even though the PGN says 1/604800.
    let daily = games
        .iter()
        .find(|game| game.time_control.is_correspondence())
        .expect("the daily game");
    assert_eq!(
        daily.started_at,
        Some(1_790_270_726_000),
        "start_time (seconds) becomes started_at (ms)"
    );
    assert_eq!(daily.time_control.speed, Some(Speed::Daily));
    assert_eq!(daily.time_control.speed_origin, SpeedOrigin::Platform);

    // Every game carries the uuid as an alternate handle next to its numeric id.
    for game in games {
        let uuid_alternate = game
            .alternate_ids
            .iter()
            .any(|id| id.starts_with("chesscom:") && id.len() > 30);
        assert!(
            uuid_alternate,
            "{} alternates: {:?}",
            game.id, game.alternate_ids
        );
    }
}

#[tokio::test]
async fn since_ms_does_not_request_older_end_months() {
    let server = Server::start(recorded_server()).await;
    let client = ChessComClient::with_base_url(&server.base);
    let options = SyncOptions {
        since_ms: Some(NOW_MS),
        max_games: None,
    };
    let (outcome, batches) = fetch(&client, "erik", &options).await;
    assert_eq!(outcome.expect("sync succeeds"), 0);
    assert!(batches.is_empty());
    assert_eq!(
        server.targets().len(),
        1,
        "only the archive list is fetched"
    );
}

#[tokio::test]
async fn since_ms_filters_games_inside_a_month() {
    let server = Server::start(recorded_server()).await;
    let client = ChessComClient::with_base_url(&server.base);
    // Between the daily game (2026-09-24) and the rapid one (2026-11-09).
    let options = SyncOptions {
        since_ms: Some(1_793_000_000_000),
        max_games: None,
    };
    let (outcome, batches) = fetch(&client, "erik", &options).await;
    let imported = outcome.expect("sync succeeds");
    assert_eq!(imported, 2, "the two November 9th and 12th games");
    for game in batches.iter().flatten() {
        assert!(game.started_at.expect("start") >= 1_793_000_000_000);
    }
}

#[tokio::test]
async fn max_games_caps_the_sync_and_stops_asking() {
    let server = Server::start(recorded_server()).await;
    let client = ChessComClient::with_base_url(&server.base);
    let options = SyncOptions {
        since_ms: None,
        max_games: Some(2),
    };
    let (outcome, batches) = fetch(&client, "erik", &options).await;
    assert_eq!(outcome.expect("sync succeeds"), 2);
    assert_eq!(batches.len(), 1);
    assert_eq!(batches[0].len(), 2);
    assert_eq!(server.targets().len(), 2, "no older month is requested");
}

#[tokio::test]
async fn a_429_is_retried_once_after_retry_after() {
    let attempts = AtomicUsize::new(0);
    let server = Server::start(move |request: &Recorded| {
        if request.target.ends_with("/games/archives")
            && attempts.fetch_add(1, Ordering::SeqCst) == 0
        {
            return Response::status(429).header("Retry-After", "0");
        }
        collected_month(request)
    })
    .await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, _) = fetch(&client, "erik", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("the retry succeeds"), 3);
    assert_eq!(
        server
            .targets()
            .iter()
            .filter(|target| target.ends_with("/games/archives"))
            .count(),
        2,
        "exactly one retry"
    );
}

fn collected_month(request: &Recorded) -> Response {
    let target = request.target.as_str();
    if target.ends_with("/games/archives") {
        Response::json(ARCHIVES)
    } else if target.ends_with("/games/2026/11") {
        Response::json(NOVEMBER)
    } else if target.contains("/games/") {
        Response::json(EMPTY_MONTH)
    } else {
        Response::status(404)
    }
}

#[tokio::test]
async fn a_second_429_is_reported_as_rate_limited() {
    let server = Server::start(|request: &Recorded| {
        if request.target.ends_with("/games/archives") {
            Response::status(429).header("Retry-After", "0")
        } else {
            Response::status(404)
        }
    })
    .await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, _) = fetch(&client, "erik", &SyncOptions::default()).await;
    match outcome {
        Err(ImportError::RateLimited(platform)) => assert_eq!(platform, "chess.com"),
        other => panic!("expected a rate limit, got {other:?}"),
    }
    assert_eq!(server.targets().len(), 2, "one retry, then give up");
}

#[tokio::test]
async fn an_unknown_user_is_not_found() {
    let server = Server::start(|_: &Recorded| Response::status(404)).await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, _) = fetch(&client, "nobody", &SyncOptions::default()).await;
    match outcome {
        Err(ImportError::UserNotFound(user)) => assert_eq!(user, "nobody"),
        other => panic!("expected user not found, got {other:?}"),
    }
}

#[tokio::test]
async fn variant_games_and_broken_pgns_are_skipped_not_fatal() {
    let month = r#"{"games":[
        {"url":"https://www.chess.com/game/live/1","uuid":"u-1","rules":"chess960","time_class":"blitz","rated":true,"start_time":1794000000,"white":{"username":"a","rating":1500},"black":{"username":"erik","rating":1501},"pgn":"[Event \"x\"]\n\n1. e4 *"},
        {"url":"https://www.chess.com/game/live/2","uuid":"u-2","rules":"chess","time_class":"blitz","rated":true,"start_time":1794000100,"white":{"username":"a","rating":1500},"black":{"username":"erik","rating":1501},"pgn":"[Event \"x\"]\n\n1. e4 e5 2. Qxf7 *"},
        {"url":"https://www.chess.com/game/live/3","uuid":"u-3","rules":"chess","time_class":"blitz","rated":true,"start_time":1794000200,"white":{"username":"erik","rating":1501},"black":{"username":"b","rating":1500},"pgn":"[Event \"x\"]\n\n1. e4 e5 1-0"}
    ]}"#;
    let server = Server::start(move |request: &Recorded| {
        if request.target.ends_with("/games/archives") {
            Response::json(r#"{"archives":["https://api.chess.com/pub/player/x/games/2026/11"]}"#)
        } else {
            Response::json(month)
        }
    })
    .await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "erik", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 1);
    let games = batches.iter().flatten().collect::<Vec<_>>();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].external_id.as_deref(), Some("3"));
    assert_eq!(games[0].user_color, Some(Color::White));
}

#[tokio::test]
async fn with_base_url_keeps_archive_urls_on_the_configured_host() {
    let server = Server::start(recorded_server()).await;
    let client = ChessComClient::with_base_url(&format!("{}/", server.base));
    let (outcome, _) = fetch(&client, "erik", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 3);
    for target in server.targets() {
        assert!(target.starts_with("/pub/"), "{target}");
    }
    // The default constructor still points at the real API.
    assert_eq!(
        ChessComClient::new().base_url(),
        "https://api.chess.com/pub"
    );
    assert!(ChessComClient::default().base_url().starts_with("https://"));
}

#[tokio::test]
async fn account_sync_replays_a_late_daily_finish_across_the_month_boundary() {
    use openply_core::archive::{Archive, GameQuery, UpsertOutcome};

    const LATE: &str = include_str!("fixtures/chesscom/late-daily.json");
    const OCTOBER: &str = r#"{"games":[
      {"url":"https://www.chess.com/game/live/200","start_time":1793361500,"end_time":1793361600,
       "pgn":"[Event \"Live\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0"}
    ]}"#;
    const CHECKPOINT: i64 = 1_793_620_800_000; // November 2, 12:00 UTC
    let requests = AtomicUsize::new(0);
    let server = Server::start(move |request: &Recorded| {
        if request.target.ends_with("/games/archives") {
            Response::json(
                r#"{"archives":[
                "https://api.chess.com/pub/player/alice/games/2026/09",
                "https://api.chess.com/pub/player/alice/games/2026/10",
                "https://api.chess.com/pub/player/alice/games/2026/11"
            ]}"#,
            )
        } else if request.target.ends_with("/2026/11") {
            // A cached response leaves out the late finish on the first scan.
            if requests.fetch_add(1, Ordering::SeqCst) == 0 {
                Response::json(EMPTY_MONTH)
            } else {
                Response::json(LATE)
            }
        } else if request.target.ends_with("/2026/10") {
            if requests.load(Ordering::SeqCst) == 2 {
                return Response::status(500);
            }
            Response::json(OCTOBER)
        } else {
            Response::json(EMPTY_MONTH)
        }
    })
    .await;
    let client = ChessComClient::with_base_url(&server.base);
    let archive = std::sync::Mutex::new(Archive::open_in_memory().unwrap());
    let first = client
        .sync_finished_games("alice", None, CHECKPOINT, &mut |games| {
            assert_eq!(games[0].started_at, Some(1_793_361_500_000));
            archive.lock().unwrap().upsert_game(&games[0]).unwrap();
        })
        .await
        .unwrap();
    assert_eq!(first, 1);
    // Retrying the same monthly response changes only the import timestamp.
    for expected in [UpsertOutcome::Inserted, UpsertOutcome::Duplicate] {
        let start = server.targets().len();
        let result = client
            .sync_finished_games(
                "alice",
                Some(CHECKPOINT),
                CHECKPOINT + start as i64,
                &mut |games| {
                    let game = &games[0];
                    assert_eq!(game.started_at, Some(1_775_304_000_000));
                    assert_eq!(game.time_control.speed, Some(Speed::Daily));
                    assert_eq!(
                        archive.lock().unwrap().upsert_game(game).unwrap().outcome,
                        expected
                    );
                },
            )
            .await;
        if expected == UpsertOutcome::Inserted {
            assert!(matches!(result, Err(ImportError::Http { status: 500, .. })));
        } else {
            assert_eq!(result.unwrap(), 1);
        }
        assert_eq!(
            &server.targets()[start..],
            [
                "/pub/player/alice/games/archives",
                "/pub/player/alice/games/2026/11",
                "/pub/player/alice/games/2026/10",
            ]
        );
    }
    assert_eq!(
        archive
            .lock()
            .unwrap()
            .count_games(&GameQuery::default())
            .unwrap(),
        2
    );
}

#[tokio::test]
async fn an_account_without_games_is_not_an_unknown_user() {
    let server = Server::start(|_: &Recorded| Response::json("{\"archives\":[]}")).await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "newcomer", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 0);
    assert!(batches.is_empty());

    let server =
        Server::start(|_: &Recorded| Response::json("{\"archives\":[\"elsewhere\"]}")).await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, _) = fetch(&client, "newcomer", &SyncOptions::default()).await;
    assert!(
        matches!(outcome, Err(ImportError::Format(_))),
        "{outcome:?}"
    );
}

/// Since December 2026 the PGN links to the uuid. Its first digits are no game number: taking them
/// for one filed unrelated games under each other.
#[tokio::test]
async fn links_with_a_uuid_do_not_give_games_a_common_id() {
    let entry = |number: &str, uuid: &str, white: &str| {
        serde_json::json!({
            "url": format!("https://www.chess.com/game/live/{number}"), "uuid": uuid,
            "rules": "chess", "time_class": "blitz", "rated": true, "end_time": 1_793_361_600,
            "white": {"username": white, "rating": 1200, "result": "win"},
            "black": {"username": "Bob", "rating": 1200, "result": "resigned"},
            "pgn": format!("[White \"{white}\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n[Link \"https://www.chess.com/game/live/{uuid}\"]\n\n1. e4 e5 1-0\n"),
        })
    };
    let month = serde_json::json!({"games": [
        entry("190000000001", "1c000000-0000-11f2-8000-000000000001", "Anna"),
        entry("190000000003", "1d000000-0000-11f2-8000-000000000002", "Clara"),
    ]})
    .to_string();
    let server = Server::start(move |request: &Recorded| {
        if request.target.ends_with("/games/archives") {
            Response::json(r#"{"archives":["https://api.chess.com/pub/player/x/games/2026/12"]}"#)
        } else {
            Response::json(&month)
        }
    })
    .await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "bob", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 2);
    let archive = openply_core::archive::Archive::open_in_memory().unwrap();
    for game in batches.iter().flatten() {
        assert!(
            game.alternate_ids
                .iter()
                .all(|id| id.starts_with("pgn:") || id.len() == "chesscom:".len() + 36),
            "{:?}",
            game.alternate_ids
        );
        archive.upsert_game(game).unwrap();
    }
    for number in ["190000000001", "190000000003"] {
        let id = openply_core::GameId(format!("chesscom:{number}"));
        assert!(archive.get_game(&id).unwrap().is_some(), "{number}");
    }
}

#[tokio::test]
async fn live_and_daily_games_with_the_same_number_stay_separate() {
    let month = serde_json::json!({"games": [
        {
            "url": "https://www.chess.com/game/live/13172",
            "uuid": "11111111-0000-11f2-8000-000000000001",
            "rules": "chess", "time_class": "blitz", "rated": true, "end_time": 1_793_361_600,
            "white": {"username": "Alice", "rating": 1500, "result": "win"},
            "black": {"username": "Bob", "rating": 1480, "result": "resigned"},
            "pgn": "[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n[TimeControl \"180+2\"]\n[Link \"https://www.chess.com/game/live/13172\"]\n\n1. e4 e5 1-0\n",
        },
        {
            "url": "https://www.chess.com/game/daily/13172",
            "uuid": "22222222-0000-11f2-8000-000000000002",
            "rules": "chess", "time_class": "daily", "rated": true, "end_time": 1_793_365_200,
            "white": {"username": "Alice", "rating": 1600, "result": "win"},
            "black": {"username": "Carol", "rating": 1580, "result": "resigned"},
            "pgn": "[White \"Alice\"]\n[Black \"Carol\"]\n[Result \"1-0\"]\n[TimeControl \"1/259200\"]\n[Link \"https://www.chess.com/game/daily/13172\"]\n\n1. d4 d5 1-0\n",
        }
    ]})
    .to_string();
    let server = Server::start(move |request: &Recorded| {
        if request.target.ends_with("/games/archives") {
            Response::json(
                r#"{"archives":["https://api.chess.com/pub/player/alice/games/2026/12"]}"#,
            )
        } else {
            Response::json(&month)
        }
    })
    .await;
    let client = ChessComClient::with_base_url(&server.base);
    let (outcome, batches) = fetch(&client, "alice", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 2);
    let archive = openply_core::archive::Archive::open_in_memory().unwrap();
    for game in batches.iter().flatten() {
        archive.upsert_game(game).unwrap();
    }
    let live = archive
        .get_game(&openply_core::GameId("chesscom:13172".into()))
        .unwrap()
        .expect("live game stored");
    let daily = archive
        .get_game(&openply_core::GameId("chesscom:daily-13172".into()))
        .unwrap()
        .expect("daily game stored");
    assert_eq!(live.black.name, "Bob");
    assert_eq!(daily.black.name, "Carol");
}

/// The newest month arrives and the next one breaks off: the first batch stays, and the error says
/// that the site was the problem without naming the player.
#[tokio::test]
async fn a_download_that_breaks_off_keeps_the_games_before_it() {
    let server = Server::start(|request: &Recorded| {
        if request.target.ends_with("/games/archives") {
            Response::json(
                r#"{"archives":[
                "https://api.chess.com/pub/player/example-player/games/2024/01",
                "https://api.chess.com/pub/player/example-player/games/2024/02"
            ]}"#,
            )
        } else if request.target.ends_with("/2024/02") {
            Response::json(
                r#"{"games":[{"url":"https://www.chess.com/game/live/900000001","end_time":1707000000,
                "pgn":"[Event \"Live\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0"}]}"#,
            )
        } else {
            Response::interrupted(vec![r#"{"games":["#.to_string()])
        }
    })
    .await;
    let client = ChessComClient::with_base_url(&server.base);
    let mut stored = 0;
    let error = client
        .sync_finished_games("example-player", None, 1_800_000_000_000, &mut |games| {
            stored += games.len();
        })
        .await
        .unwrap_err();
    assert_eq!(stored, 1);
    let ImportError::Unreachable(unreachable) = &error else {
        panic!("expected a broken connection, got {error:?}");
    };
    assert_eq!(unreachable.reason, openply_import::net::Reason::Dropped);
    assert!(!format!("{error:?} {error}").contains("example-player"));
}

#[tokio::test]
async fn errors_name_the_host_and_not_the_player() {
    for (status, body) in [(503, ""), (200, "<html>"), (200, "{}")] {
        let server = Server::start(move |_: &Recorded| {
            if status == 200 {
                Response::json(body)
            } else {
                Response::status(status)
            }
        })
        .await;
        let error = ChessComClient::with_base_url(&server.base)
            .sync_finished_games("example-player", None, 0, &mut |_| {})
            .await
            .unwrap_err()
            .to_string();
        assert!(!error.contains("example-player"), "{error}");
        assert!(error.contains("127.0.0.1"), "{error}");
    }
}
