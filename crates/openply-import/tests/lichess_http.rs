//! Lichess importer against a local fixture server serving the recorded NDJSON export.

mod support;

use openply_core::archive::AccountSyncCheckpoint;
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

#[tokio::test]
async fn account_sync_remembers_an_old_active_game_until_its_finish_is_visible() {
    use std::collections::BTreeSet;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use openply_core::archive::{Archive, GameQuery, UpsertOutcome};

    const LATE_ID: &str = "LateAbCd";
    const LATE: &str = include_str!("fixtures/lichess/late-correspondence.ndjson");
    let phase = std::sync::Arc::new(AtomicUsize::new(0));
    let state = phase.clone();
    let server = Server::start(move |request: &Recorded| {
        let phase = state.load(Ordering::SeqCst);
        if request.target.contains("finished=false") {
            return if phase == 0 {
                Response::ndjson(
                    r#"{"id":"LateAbCd","createdAt":1775304000000,"status":"started"}"#,
                )
            } else {
                Response::ndjson("")
            };
        }
        if request.target.starts_with("/api/games/export/_ids?") {
            assert_eq!(request.method, "POST");
            assert_eq!(request.body, LATE_ID, "Lichess IDs are case-sensitive");
            assert!(request.target.contains("evals=true"));
            return Response::ndjson(if phase == 1 { "" } else { LATE });
        }
        if phase == 0 {
            assert!(!request.target.contains("since="), "legacy sync backfills");
            let recent = NDJSON.lines().next().unwrap();
            let ongoing = LATE.replace("\"status\":\"resign\"", "\"status\":\"started\"");
            Response::ndjson(format!("{recent}\n{ongoing}"))
        } else {
            let previous = NOW_MS + (phase as i64 - 1) * 1_000 - 300_000;
            assert!(request.target.contains(&format!("since={}", previous - 1)));
            Response::ndjson("")
        }
    })
    .await;
    let client = LichessClient::with_base_url(&server.base).with_evals(true);
    let archive = Mutex::new(Archive::open_in_memory().unwrap());
    let stored = Mutex::new(Vec::new());
    let mut store = |games: Vec<openply_core::Game>| {
        for game in games {
            let outcome = archive.lock().unwrap().upsert_game(&game).unwrap().outcome;
            stored.lock().unwrap().push((game, outcome));
        }
    };
    let mut checkpoint: Option<AccountSyncCheckpoint> = None;
    for run in 0..4 {
        phase.store(run, Ordering::SeqCst);
        let next = client
            .sync_finished_games(
                "alice",
                checkpoint.as_ref(),
                NOW_MS + run as i64 * 1_000,
                &mut store,
            )
            .await
            .unwrap();
        let expected = if run < 2 {
            BTreeSet::from([LATE_ID.into()])
        } else {
            BTreeSet::new()
        };
        assert_eq!(next.pending_game_ids, expected);
        checkpoint = Some(next);
    }
    let stored = stored.lock().unwrap();
    assert_eq!(
        stored.len(),
        2,
        "recent game and subsequently discovered final PGN"
    );
    assert_eq!(stored[0].0.external_id.as_deref(), Some("rbro2im9"));
    assert_eq!(stored[1].0.started_at, Some(1_775_304_000_000));
    assert_eq!(stored[1].0.time_control.speed, Some(Speed::Correspondence));
    assert_eq!(stored[1].1, UpsertOutcome::Inserted);
    assert_eq!(
        archive
            .lock()
            .unwrap()
            .count_games(&GameQuery::default())
            .unwrap(),
        2
    );
    assert_eq!(
        server
            .targets()
            .iter()
            .filter(|url| url.contains("/export/_ids?"))
            .count(),
        2
    );
}

#[tokio::test]
async fn account_sync_retries_the_same_creation_range_after_the_export_is_interrupted() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use openply_core::archive::{Archive, UpsertOutcome};

    let attempts = AtomicUsize::new(0);
    let server = Server::start(move |request: &Recorded| {
        if request.target.contains("finished=false") {
            return Response::ndjson("");
        }
        assert!(request.target.contains("since=1699999999999"));
        let first = NDJSON.lines().next().unwrap();
        let batch = format!("{first}\n").repeat(50);
        if attempts.fetch_add(1, Ordering::SeqCst) == 0 {
            Response::interrupted(vec![batch])
        } else {
            let rest = NDJSON.lines().nth(1).unwrap();
            Response::ndjson(format!("{batch}{rest}\n"))
        }
    })
    .await;
    let client = LichessClient::with_base_url(&server.base);
    let archive = Mutex::new(Archive::open_in_memory().unwrap());
    let previous = AccountSyncCheckpoint {
        through_ms: 1_700_000_000_000,
        ..AccountSyncCheckpoint::default()
    };
    let previous = Some(&previous);
    let mut outcomes = Vec::new();
    let mut store = |games: Vec<openply_core::Game>| {
        for game in games {
            outcomes.push(archive.lock().unwrap().upsert_game(&game).unwrap().outcome);
        }
    };
    let interrupted = client
        .sync_finished_games("alice", previous, NOW_MS, &mut store)
        .await;
    assert!(matches!(interrupted, Err(ImportError::Unreachable(_))));
    assert_eq!(
        outcomes.len(),
        50,
        "the first batch survived the disconnect"
    );
    let mut outcomes = Vec::new();
    let checkpoint = client
        .sync_finished_games("alice", previous, NOW_MS + 1_000, &mut |games| {
            for game in games {
                outcomes.push(archive.lock().unwrap().upsert_game(&game).unwrap().outcome);
            }
        })
        .await
        .unwrap();
    assert_eq!(checkpoint.through_ms, NOW_MS + 1_000 - 300_000);
    assert!(
        outcomes[..50]
            .iter()
            .all(|outcome| *outcome != UpsertOutcome::Inserted)
    );
    assert_eq!(&outcomes[50..], &[UpsertOutcome::Inserted]);
}

#[tokio::test]
async fn a_future_checkpoint_backfills_and_keeps_unresolved_ids() {
    use std::collections::BTreeSet;

    let server = Server::start(|request: &Recorded| {
        assert!(!request.target.contains("since="));
        if request.method == "POST" {
            assert_eq!(request.body, "LateAbCd");
        }
        Response::ndjson("")
    })
    .await;
    let client = LichessClient::with_base_url(&server.base);
    let known = AccountSyncCheckpoint {
        through_ms: NOW_MS + 1,
        pending_game_ids: BTreeSet::from(["LateAbCd".into()]),
        ..AccountSyncCheckpoint::default()
    };
    let checkpoint = client
        .sync_finished_games("alice", Some(&known), NOW_MS, &mut |_| {})
        .await
        .unwrap();
    assert_eq!(checkpoint.through_ms, NOW_MS - 300_000);
    assert_eq!(checkpoint.pending_game_ids, known.pending_game_ids);
    assert_eq!(server.targets().len(), 3);
}

#[tokio::test]
async fn a_final_game_is_settled_even_when_it_cannot_be_imported() {
    use std::collections::BTreeSet;

    // One finished game has no PGN, the other one is still being played.
    let server = Server::start(|request: &Recorded| {
        Response::ndjson(if request.method == "POST" {
            "{\"id\":\"GoneAbCd\",\"status\":\"noStart\"}\n{\"id\":\"LiveAbCd\",\"status\":\"started\"}\n"
        } else {
            ""
        })
    })
    .await;
    let client = LichessClient::with_base_url(&server.base);
    let previous = AccountSyncCheckpoint {
        through_ms: NOW_MS - 1_000,
        pending_game_ids: BTreeSet::from(["GoneAbCd".into(), "LiveAbCd".into()]),
        absent_since: [("LiveAbCd".to_string(), 0)].into(),
    };
    let next = client
        .sync_finished_games("alice", Some(&previous), NOW_MS, &mut |_| {})
        .await
        .unwrap();
    assert_eq!(next.pending_game_ids, BTreeSet::from(["LiveAbCd".into()]));
    assert!(next.absent_since.is_empty(), "Lichess still knows the game");
}

#[tokio::test]
async fn a_game_lichess_no_longer_returns_is_given_up_after_two_weeks() {
    const DAY_MS: i64 = 86_400_000;
    let server = Server::start(|_: &Recorded| Response::ndjson("")).await;
    let client = LichessClient::with_base_url(&server.base);
    let mut checkpoint = AccountSyncCheckpoint {
        through_ms: NOW_MS - 1_000,
        pending_game_ids: ["LateAbCd".into()].into(),
        ..AccountSyncCheckpoint::default()
    };
    for (days, kept) in [(0, true), (13, true), (14, false)] {
        checkpoint = client
            .sync_finished_games(
                "alice",
                Some(&checkpoint),
                NOW_MS + days * DAY_MS,
                &mut |_| {},
            )
            .await
            .unwrap();
        assert_eq!(!checkpoint.pending_game_ids.is_empty(), kept, "day {days}");
        assert_eq!(!checkpoint.absent_since.is_empty(), kept, "day {days}");
    }
}

fn auth_header(request: &Recorded) -> Option<String> {
    request.headers.iter().find_map(|line| {
        let (name, value) = line.split_once(':')?;
        name.eq_ignore_ascii_case("authorization")
            .then(|| value.trim().to_string())
    })
}

#[tokio::test]
async fn sync_without_token_sends_no_authorization_header() {
    let server = Server::start(|_: &Recorded| Response::ndjson(NDJSON)).await;
    let client = LichessClient::with_base_url(&server.base);
    assert!(!client.has_token());
    let (outcome, _) = fetch(&client, "thibault", &SyncOptions::default()).await;
    assert_eq!(outcome.expect("sync succeeds"), 3);
    assert_eq!(auth_header(&server.requests()[0]), None);
}

#[tokio::test]
async fn sync_with_token_sends_bearer_header_on_all_export_requests() {
    const FAKE_TOKEN: &str = "test-lichess-token-0123456789";
    let server = Server::start(|request: &Recorded| {
        if auth_header(request).as_deref() != Some("Bearer test-lichess-token-0123456789") {
            return Response::status(401);
        }
        if request.target.contains("finished=false") || request.method == "POST" {
            return Response::ndjson("");
        }
        Response::ndjson(NDJSON)
    })
    .await;

    let client = LichessClient::with_base_url(&server.base).with_token(FAKE_TOKEN);
    assert!(client.has_token());
    let previous = AccountSyncCheckpoint {
        through_ms: NOW_MS - 1_000,
        pending_game_ids: ["LateAbCd".into()].into(),
        ..AccountSyncCheckpoint::default()
    };
    let mut imported = Vec::new();
    client
        .sync_finished_games("thibault", Some(&previous), NOW_MS, &mut |games| {
            imported.extend(games);
        })
        .await
        .expect("authenticated sync succeeds");
    assert_eq!(imported.len(), 3);
    assert_eq!(server.requests().len(), 3);
    for request in server.requests() {
        assert_eq!(
            auth_header(&request).as_deref(),
            Some("Bearer test-lichess-token-0123456789")
        );
    }
}

#[tokio::test]
async fn invalid_or_revoked_token_returns_clear_error_without_leaking_token() {
    const FAKE_TOKEN: &str = "test-revoked-token-987654";
    let server = Server::start(|_: &Recorded| Response::status(401)).await;
    let client = LichessClient::with_base_url(&server.base).with_token(FAKE_TOKEN);
    let (outcome, _) = fetch(&client, "thibault", &SyncOptions::default()).await;
    match outcome {
        Err(ImportError::InvalidToken) => {
            let msg = ImportError::InvalidToken.to_string();
            assert!(!msg.contains(FAKE_TOKEN), "{msg}");
            assert!(
                msg.contains("invalid") || msg.contains("revoked"),
                "message should explain the rejection: {msg}"
            );
        }
        other => panic!("expected InvalidToken, got {other:?}"),
    }
}

#[tokio::test]
async fn token_is_never_sent_across_a_redirect_to_another_host_or_port() {
    const FAKE_TOKEN: &str = "test-redirect-secret-abcdef";
    let sink = Server::start(|_: &Recorded| Response::ndjson(NDJSON)).await;
    let redirect_target = format!("{}/api/games/user/thibault", sink.base);
    let source = Server::start(move |_: &Recorded| {
        Response::status(302).header("Location", &redirect_target)
    })
    .await;

    let client = LichessClient::with_base_url(&source.base).with_token(FAKE_TOKEN);
    let (outcome, _) = fetch(&client, "thibault", &SyncOptions::default()).await;
    let err = outcome.expect_err("redirect to another origin must fail");
    assert!(matches!(err, ImportError::Network(_)), "{err:?}");
    assert!(!err.to_string().contains(FAKE_TOKEN), "{err}");
    assert!(
        sink.requests().is_empty(),
        "second host must never receive a request or the token: {:?}",
        sink.requests()
    );
}

#[tokio::test]
async fn token_is_refused_for_non_lichess_hosts_and_plain_http_lichess() {
    const FAKE_TOKEN: &str = "test-untrusted-host-secret-xyz";
    for bad_base in [
        "https://evil.example",
        "http://lichess.org",
        "https://lichess.org:8443",
        "https://api.lichess.org",
        "https://lichess.org.evil.example",
        "https://user:pass@lichess.org",
    ] {
        let client = LichessClient::with_base_url(bad_base).with_token(FAKE_TOKEN);
        let (outcome, _) = fetch(&client, "thibault", &SyncOptions::default()).await;
        let err = outcome.expect_err(&format!("must refuse {bad_base}"));
        assert!(
            matches!(err, ImportError::Network(_)),
            "{bad_base}: {err:?}"
        );
        assert!(!err.to_string().contains(FAKE_TOKEN), "{bad_base}: {err}");
    }
}
