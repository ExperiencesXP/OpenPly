//! End-to-end protocol tests through the real dispatcher and the in-memory backend.
//!
//! These pin the wire, not the internals: every assertion is about a frame the extension would
//! receive. The golden transcripts in `spec/link/transcripts/` are replayed by `transcripts.rs`.

use std::sync::{Arc, Mutex};

use openply_link::fake::{self, FakeBackend};
use openply_link::protocol;
use openply_link::server::{Backend, FrameSink, Server};
use serde_json::{Value, json};

struct Harness {
    server: Server,
    frames: Arc<Mutex<Vec<Value>>>,
    backend: Arc<FakeBackend>,
}

impl Harness {
    fn with(backend: FakeBackend) -> Harness {
        let backend = Arc::new(backend);
        let frames = Arc::new(Mutex::new(Vec::new()));
        let collected = Arc::clone(&frames);
        let sink = FrameSink::new(move |frame: Value| {
            collected.lock().expect("frame lock").push(frame);
        });
        let dyn_backend: Arc<dyn Backend> = Arc::clone(&backend) as Arc<dyn Backend>;
        Harness {
            server: Server::new(dyn_backend, sink),
            frames,
            backend,
        }
    }

    fn standard() -> Harness {
        Harness::with(FakeBackend::standard())
    }

    fn send(&mut self, message: Value) {
        self.server.handle(message);
    }

    /// Sends one message and returns every frame it produced.
    fn exchange(&mut self, message: Value) -> Vec<Value> {
        self.send(message);
        self.drain()
    }

    /// Sends one message that must produce exactly one frame.
    fn one(&mut self, message: Value) -> Value {
        let mut frames = self.exchange(message);
        assert_eq!(frames.len(), 1, "expected one frame, got {frames:#?}");
        frames.remove(0)
    }

    fn drain(&mut self) -> Vec<Value> {
        std::mem::take(&mut *self.frames.lock().expect("frame lock"))
    }

    fn handshake(&mut self, version: u16) {
        let hello = self.one(json!({
            "type": "hello",
            "protocolVersion": version,
            "client": "openskak-extension",
            "clientVersion": "1.0.0",
        }));
        assert_eq!(hello["type"], "hello");
        assert_eq!(hello["protocolVersion"], version);
    }

    fn analyze_request(&self, id: &str) -> Value {
        json!({
            "type": "analyze",
            "requestId": id,
            "fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "multipv": 2,
            "depth": 12,
            "profile": serde_json::to_value(fake::standard_profile()).unwrap(),
        })
    }
}

/// A `Write` that the test can read back after `server::run` returns.
#[derive(Clone, Default)]
struct SharedBuf(Arc<Mutex<Vec<u8>>>);

impl std::io::Write for SharedBuf {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.lock().expect("buffer lock").extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl SharedBuf {
    fn take(&self) -> Vec<u8> {
        std::mem::take(&mut *self.0.lock().expect("buffer lock"))
    }
}

fn error_code(frame: &Value) -> &str {
    frame["code"].as_str().unwrap_or("<no code>")
}

fn strip_clock(mut frame: Value) -> Value {
    let timestamp = frame["payload"].as_object_mut().unwrap().remove("at");
    assert!(timestamp.is_some_and(|at| at.is_u64()));
    frame
}

// ---------------------------------------------------------------------------------------------
// v1: OpenSkak 1.0.0's protocol, unchanged
// ---------------------------------------------------------------------------------------------

#[test]
fn v1_hello_answers_with_everything_the_extension_parses() {
    let mut harness = Harness::standard();
    let hello = harness.one(json!({
        "type": "hello",
        "protocolVersion": 1,
        "client": "openskak-extension",
        "clientVersion": "1.0.0",
    }));
    assert_eq!(hello["protocolVersion"], 1);
    assert_eq!(hello["host"], "openply_link");
    assert_eq!(hello["backends"], json!(["desktop"]));
    assert_eq!(hello["engine"], "openply");
    assert_eq!(hello["maxDepth"], 40);
    assert_eq!(hello["threads"], 4);
    assert_eq!(hello["profiles"][0]["id"], "stockfish-17");
    assert_eq!(hello["profiles"][0]["backend"], "desktop");
    assert_eq!(hello["configErrors"], json!([]));
    // The extension parses a nested `description`; both copies must agree.
    assert_eq!(hello["description"]["protocolVersion"], 1);
    assert_eq!(hello["description"]["profiles"], hello["profiles"]);
    // A v1 peer must not be told about v2 capabilities.
    assert!(hello.get("capabilities").is_none());
}

#[test]
fn v2_hello_advertises_capabilities_and_features() {
    let mut harness = Harness::standard();
    let hello = harness.one(json!({
        "type": "hello",
        "protocolVersion": 2,
        "capabilities": ["engine", "archive.push"],
    }));
    assert_eq!(hello["protocolVersion"], 2);
    assert_eq!(hello["capabilities"], json!(protocol::CAPABILITIES));
    assert_eq!(hello["features"]["archive"], true);
    assert_eq!(hello["features"]["sealedLive"], true);
}

#[test]
fn hello_negotiates_down_and_refuses_a_nonsense_version() {
    let mut harness = Harness::standard();
    assert_eq!(
        harness.one(json!({"type": "hello", "protocolVersion": 9}))["protocolVersion"],
        2
    );
    assert_eq!(
        harness.one(json!({"type": "hello", "protocolVersion": 1}))["protocolVersion"],
        1
    );

    let mut fresh = Harness::standard();
    let error = fresh.one(json!({"type": "hello", "protocolVersion": 0}));
    assert_eq!(error_code(&error), "protocol_mismatch");
    let error = fresh.one(json!({"type": "hello"}));
    assert_eq!(error_code(&error), "malformed_message");
}

#[test]
fn ping_answers_with_a_result_envelope_when_it_has_a_request_id() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    let pong = harness.one(json!({"type": "ping", "requestId": "p1"}));
    assert_eq!(pong["type"], "result");
    assert_eq!(pong["requestId"], "p1");
    assert_eq!(pong["payload"]["type"], "pong");
    assert_eq!(pong["payload"]["protocolVersion"], 1);
    assert!(pong["payload"]["at"].as_u64().unwrap() > 0);

    let bare = harness.one(json!({"type": "ping"}));
    assert_eq!(bare["type"], "pong");
    assert!(bare["at"].as_u64().is_some());
}

#[test]
fn analyze_streams_updates_then_done() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    let frames = harness.exchange(harness.analyze_request("a1").clone());
    assert_eq!(frames.len(), 2, "{frames:#?}");
    assert_eq!(frames[0]["type"], "update");
    assert_eq!(frames[0]["requestId"], "a1");
    assert_eq!(frames[0]["depth"], 12);
    assert_eq!(frames[0]["nodes"], 1_234_567);
    assert_eq!(frames[0]["pvs"][0]["move"], "e2e4");
    assert_eq!(frames[0]["pvs"][0]["cp"], 28);
    assert_eq!(frames[1]["type"], "done");
    assert_eq!(frames[1]["bestMove"], "e2e4");
    assert_eq!(frames[1]["cancelled"], false);
    assert_eq!(frames[1]["depth"], 12);
}

#[test]
fn analyze_requires_a_handshake_and_a_request_id() {
    let mut fresh = Harness::standard();
    let error = fresh.one(json!({
        "type": "analyze",
        "requestId": "a1",
        "fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        "multipv": 2,
        "depth": 12,
        "profile": serde_json::to_value(fake::standard_profile()).unwrap(),
    }));
    assert_eq!(error_code(&error), "handshake_required");

    let mut harness = Harness::standard();
    harness.handshake(1);
    let mut request = harness.analyze_request("a1");
    request.as_object_mut().unwrap().remove("requestId");
    let error = harness.one(request);
    assert_eq!(error_code(&error), "malformed_message");
    assert!(error["requestId"].is_null());
}

#[test]
fn analyze_refuses_a_spawn_directive_before_touching_an_engine() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    let mut request = harness.analyze_request("a1");
    request["executable"] = json!("C:/Windows/System32/cmd.exe");
    let error = harness.one(request);
    assert_eq!(error_code(&error), "forbidden_override");
    assert!(error["message"].as_str().unwrap().contains("executable"));

    let mut stamp_override = harness.analyze_request("a2");
    stamp_override["profile"]["args"] = json!(["--evil"]);
    let error = harness.one(stamp_override);
    assert_eq!(error_code(&error), "forbidden_override");
}

#[test]
fn analyze_validates_fen_multipv_and_limits() {
    let mut harness = Harness::standard();
    harness.handshake(1);

    let mut bad_fen = harness.analyze_request("a1");
    bad_fen["fen"] = json!("not a fen");
    assert_eq!(error_code(&harness.one(bad_fen)), "invalid_request");

    let mut bad_multipv = harness.analyze_request("a2");
    bad_multipv["multipv"] = json!(6);
    assert_eq!(error_code(&harness.one(bad_multipv)), "invalid_request");

    let mut bad_depth = harness.analyze_request("a3");
    bad_depth["depth"] = json!(0);
    assert_eq!(error_code(&harness.one(bad_depth)), "invalid_request");

    let mut no_limit = harness.analyze_request("a4");
    no_limit.as_object_mut().unwrap().remove("depth");
    assert_eq!(error_code(&harness.one(no_limit)), "invalid_request");
}

#[test]
fn analyze_matches_the_configured_stamp_exactly() {
    let mut harness = Harness::standard();
    harness.handshake(1);

    let mut unknown = harness.analyze_request("a1");
    unknown["profile"]["id"] = json!("lc0-30");
    let error = harness.one(unknown);
    assert_eq!(error_code(&error), "unknown_profile");

    let mut varied = harness.analyze_request("a2");
    varied["profile"]["threads"] = json!(8);
    let error = harness.one(varied);
    assert_eq!(error_code(&error), "stamp_mismatch");

    let mut wrong_backend = harness.analyze_request("a3");
    wrong_backend["profile"]["backend"] = json!("wasm");
    assert_eq!(error_code(&harness.one(wrong_backend)), "invalid_request");
}

#[test]
fn a_refused_request_does_not_keep_its_id_reserved() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    let mut broken = harness.analyze_request("same-id");
    broken["multipv"] = json!(9);
    assert_eq!(error_code(&harness.one(broken)), "invalid_request");
    let frames = harness.exchange(harness.analyze_request("same-id").clone());
    assert_eq!(frames.last().unwrap()["type"], "done");
}

#[test]
fn a_duplicate_request_id_is_refused_while_it_runs() {
    let mut harness = Harness::with(FakeBackend::standard());
    harness.backend.set_hold(true);
    harness.handshake(1);
    let _ = harness.exchange(harness.analyze_request("a1").clone());
    let error = harness.one(harness.analyze_request("a1").clone());
    assert_eq!(error_code(&error), "duplicate_request");
}

#[test]
fn cancel_stops_a_running_analysis_without_a_frame_of_its_own() {
    let mut harness = Harness::standard();
    harness.backend.set_hold(true);
    harness.handshake(1);
    let _ = harness.exchange(harness.analyze_request("a1").clone());
    let frames = harness.exchange(json!({"type":"cancelAnalysis","requestId":"a1"}));
    assert!(frames.is_empty(), "{frames:#?}");
    assert_eq!(harness.backend.cancelled(), vec!["a1".to_string()]);
}

#[test]
fn cancel_of_a_finished_request_answers_already_completed() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    let _ = harness.exchange(harness.analyze_request("a1").clone());
    let ack = harness.one(json!({"type":"cancel","requestId":"a1"}));
    assert_eq!(ack["type"], "result");
    assert_eq!(ack["payload"]["status"], "already_completed");
}

#[test]
fn cancel_of_an_unknown_request_is_reported() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    let error = harness.one(json!({"type":"cancelAnalysis","requestId":"nope"}));
    assert_eq!(error_code(&error), "unknown_request");
    assert_eq!(error["requestId"], "nope");
}

#[test]
fn cancel_accepts_the_job_id_alias() {
    let mut harness = Harness::standard();
    harness.backend.set_hold(true);
    harness.handshake(1);
    let _ = harness.exchange(harness.analyze_request("job-1").clone());
    let frames = harness.exchange(json!({"type":"cancel","jobId":"job-1"}));
    assert!(frames.is_empty());
    assert_eq!(harness.backend.cancelled(), vec!["job-1".to_string()]);
}

#[test]
fn at_most_the_v1_limit_of_analyses_run_at_once() {
    let mut harness = Harness::standard();
    harness.backend.set_hold(true);
    harness.handshake(1);
    for index in 0..protocol::MAX_CONCURRENT_ANALYSES {
        let _ = harness.exchange(harness.analyze_request(&format!("r{index}")).clone());
    }
    let error = harness.one(harness.analyze_request("one-too-many").clone());
    assert_eq!(error_code(&error), "refused");
}

#[test]
fn analyze_game_and_job_stay_unsupported_as_v1_behaved() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    for kind in ["analyzeGame", "job"] {
        let error = harness.one(json!({"type": kind, "requestId": "x1"}));
        assert_eq!(error_code(&error), "unsupported_message", "{kind}");
    }
}

#[test]
fn unknown_message_types_are_refused_by_name() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let error = harness.one(json!({"type": "delete_system32", "requestId": "x1"}));
    assert_eq!(error_code(&error), "unsupported_message");
    assert!(
        error["message"]
            .as_str()
            .unwrap()
            .contains("delete_system32")
    );
}

// ---------------------------------------------------------------------------------------------
// v2: capability-gated methods
// ---------------------------------------------------------------------------------------------

#[test]
fn v2_methods_need_a_v2_handshake() {
    let mut harness = Harness::standard();
    let error =
        harness.one(json!({"type":"archive.has","requestId":"h1","gameIds":["chesscom:1"]}));
    assert_eq!(error_code(&error), "handshake_required");

    harness.handshake(1);
    let error =
        harness.one(json!({"type":"archive.has","requestId":"h1","gameIds":["chesscom:1"]}));
    assert_eq!(error_code(&error), "unsupported_message");
}

#[test]
fn archive_push_answers_one_result_per_game() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let ack = harness.one(json!({
        "type": "archive.push",
        "requestId": "p1",
        "envelope": {
            "format": "openskak.games.v1",
            "exportedAt": 1735689600000_i64,
            "games": [{"id": "chesscom:123"}, {"id": "pgn:00112233445566778899aabb"}]
        }
    }));
    assert_eq!(ack["type"], "result");
    assert_eq!(ack["requestId"], "p1");
    assert_eq!(ack["payload"]["type"], "archive.ack");
    assert_eq!(ack["payload"]["results"][0]["gameId"], "chesscom:123");
    assert_eq!(ack["payload"]["results"][0]["status"], "inserted");
    assert_eq!(ack["payload"]["results"][1]["status"], "duplicate");
    assert_eq!(harness.backend.pushed().len(), 1);
}

#[test]
fn archive_push_rejects_a_foreign_envelope() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let error = harness.one(json!({
        "type": "archive.push",
        "requestId": "p1",
        "envelope": {"format": "something.else", "games": []}
    }));
    assert_eq!(error_code(&error), "invalid_request");
}

#[test]
fn archive_has_reports_presence_depth_and_profile() {
    let mut harness = Harness::with(FakeBackend::with_sample_analysis());
    harness.handshake(2);
    let answer = harness.one(json!({
        "type": "archive.has",
        "requestId": "h1",
        "gameIds": ["chesscom:123", "chesscom:999"]
    }));
    assert_eq!(answer["payload"]["type"], "archive.has.result");
    let games = &answer["payload"]["games"];
    assert_eq!(games[0]["present"], true);
    assert_eq!(games[0]["analysedDepth"], 20);
    assert_eq!(games[0]["profile"]["id"], "stockfish-17");
    assert_eq!(games[1]["present"], false);
    assert!(games[1].get("analysedDepth").is_none());
}

#[test]
fn archive_query_is_an_alias_for_archive_has() {
    let mut harness = Harness::with(FakeBackend::with_sample_analysis());
    harness.handshake(2);
    let answer = harness.one(json!({
        "type": "archive.query",
        "requestId": "h1",
        "gameIds": ["chesscom:123"]
    }));
    assert_eq!(answer["payload"]["games"][0]["present"], true);
}

#[test]
fn archive_has_caps_the_batch() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let ids: Vec<String> = (0..=protocol::MAX_HAS_IDS)
        .map(|index| format!("chesscom:{index}"))
        .collect();
    let error = harness.one(json!({"type":"archive.has","requestId":"h1","gameIds": ids}));
    assert_eq!(error_code(&error), "invalid_request");
}

#[test]
fn analysis_get_returns_the_stored_evals_for_one_game() {
    let mut harness = Harness::with(FakeBackend::with_sample_analysis());
    harness.handshake(2);
    let answer = harness.one(json!({
        "type": "analysis.get",
        "requestId": "g1",
        "gameId": "chesscom:123"
    }));
    let payload = &answer["payload"];
    assert_eq!(payload["type"], "analysis.result");
    assert_eq!(payload["present"], true);
    assert_eq!(payload["gameId"], "chesscom:123");
    assert_eq!(payload["depth"], 20);
    assert_eq!(payload["complete"], true);
    assert_eq!(payload["profile"]["weightsHash"], "nnue-default");
    assert_eq!(payload["evals"][0]["san"], "e4");
    assert_eq!(payload["evals"][0]["ply"], 0);
    assert_eq!(payload["evals"][0]["grade"], "best");
    assert_eq!(payload["evals"][0]["multipv"][0]["move"], "e2e4");
}

#[test]
fn analysis_get_for_an_unknown_game_says_present_false() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let answer = harness.one(json!({
        "type": "analysis.fetch",
        "requestId": "g1",
        "gameId": "chesscom:404"
    }));
    assert_eq!(answer["payload"]["present"], false);
    assert!(answer["payload"].get("evals").is_none());
    assert!(answer["payload"].get("profile").is_none());
}

#[test]
fn insights_summary_is_empty_until_something_is_analysed() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let answer = harness.one(json!({"type":"insights.summary","requestId":"i1"}));
    let payload = &answer["payload"];
    assert_eq!(payload["type"], "insights.summary.result");
    assert_eq!(payload["counts"]["games"], 0);
    assert_eq!(payload["counts"]["insights"], 0);
    assert_eq!(payload["insights"], json!([]));
    // No attributed games, no record: the field is omitted rather than zero-filled.
    assert!(payload.get("record").is_none());
}

#[test]
fn insights_summary_carries_claims_focus_items_and_the_record() {
    let mut harness = Harness::with(FakeBackend::with_sample_analysis());
    harness.handshake(2);
    let answer = harness.one(json!({"type":"insights.summary","requestId":"i1"}));
    let payload = &answer["payload"];
    assert_eq!(payload["counts"]["games"], 1);
    assert_eq!(payload["counts"]["analysed"], 1);
    assert_eq!(payload["counts"]["insights"], 2);
    assert!(payload["generatedAt"].as_i64().is_some());

    let focus = &payload["insights"][0];
    // The frozen v2 fields are all there, with values from the documented enums.
    for key in ["id", "kind", "dimension", "text", "gameIds"] {
        assert!(focus.get(key).is_some(), "missing {key}");
    }
    assert!(protocol::INSIGHT_DIMENSIONS.contains(&focus["dimension"].as_str().unwrap()));
    assert_eq!(focus["focusRank"], 1);
    assert_eq!(focus["status"], "established");
    assert!(
        focus["action"]
            .as_str()
            .is_some_and(|text| !text.is_empty())
    );

    // A claim without optional data omits those fields instead of sending nulls.
    let strength = &payload["insights"][1];
    assert_eq!(strength["kind"], "strength");
    assert!(strength.get("focusRank").is_none());
    assert!(strength.get("ratingPoints").is_none());

    assert_eq!(payload["record"]["wins"], 12);
    assert_eq!(payload["record"]["losses"], 9);
}

#[test]
fn insights_summary_honours_the_limit_but_counts_everything() {
    let mut harness = Harness::with(FakeBackend::with_sample_analysis());
    harness.handshake(2);
    let answer = harness.one(json!({"type":"insights.summary","requestId":"i1","limit":1}));
    assert_eq!(answer["payload"]["insights"].as_array().unwrap().len(), 1);
    assert_eq!(answer["payload"]["counts"]["insights"], 2);

    let error = harness.one(json!({"type":"insights.summary","requestId":"i2","limit":11}));
    assert_eq!(error_code(&error), "invalid_request");
}

#[test]
fn game_status_reports_each_state_for_the_ids_asked() {
    let backend = FakeBackend::with_sample_analysis();
    backend.insert_analysis("chesscom:7", 0, false, Vec::new());
    backend.insert_analysis("chesscom:8", 0, false, Vec::new());
    backend.queue_review("chesscom:8");
    let mut harness = Harness::with(backend);
    harness.handshake(2);
    let answer = harness.one(json!({
        "type": "game.status",
        "requestId": "s1",
        "gameIds": ["chesscom:123", "chesscom:7", "chesscom:8", "chesscom:404"]
    }));
    let payload = &answer["payload"];
    assert_eq!(payload["type"], "game.status.result");
    let games = payload["games"].as_array().unwrap();
    assert_eq!(games.len(), 4, "one entry per id, in order");
    assert_eq!(games[0]["gameId"], "chesscom:123");
    assert_eq!(games[0]["state"], "review_ready");
    assert_eq!(games[0]["analysedDepth"], 20);
    assert_eq!(games[0]["complete"], true);
    assert_eq!(games[1]["state"], "archived");
    assert!(games[1].get("analysedDepth").is_none());
    assert_eq!(games[2]["state"], "queued");
    assert_eq!(games[2]["active"], false);
    assert_eq!(games[3]["state"], "not_archived");
}

#[test]
fn a_live_game_that_ended_reads_as_queued() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    harness.one(json!({"type":"live.begin","requestId":"l1","liveId":"live-1"}));
    harness.one(json!({
        "type": "live.end", "requestId": "l2", "liveId": "live-1",
        "gameId": "chesscom:55", "result": "1-0"
    }));
    let answer =
        harness.one(json!({"type":"game.status","requestId":"s1","gameIds":["chesscom:55"]}));
    assert_eq!(answer["payload"]["games"][0]["state"], "queued");
}

#[test]
fn game_status_validates_like_archive_has_and_needs_v2() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    let error = harness.one(json!({"type":"game.status","requestId":"s1","gameIds":["a"]}));
    assert_eq!(error_code(&error), "unsupported_message");

    let mut harness = Harness::standard();
    harness.handshake(2);
    for bad in [
        json!({"type":"game.status","requestId":"s1","gameIds":[]}),
        json!({"type":"game.status","requestId":"s1","gameIds":[""]}),
        json!({"type":"game.status","requestId":"s1","gameIds":"chesscom:1"}),
        json!({"type":"game.status","requestId":"s1","gameIds":["a"],"extra":1}),
    ] {
        let error = harness.one(bad.clone());
        assert_eq!(error_code(&error), "invalid_request", "{bad}");
    }
    let too_many: Vec<String> = (0..=protocol::MAX_HAS_IDS)
        .map(|i| format!("g{i}"))
        .collect();
    let error = harness.one(json!({"type":"game.status","requestId":"s1","gameIds":too_many}));
    assert_eq!(error_code(&error), "invalid_request");
}

#[test]
fn app_open_launches_a_validated_route() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let ack = harness.one(json!({"type":"app.open","requestId":"o1","route":"game/chesscom:123"}));
    assert_eq!(ack["payload"]["type"], "app.ack");
    assert_eq!(ack["payload"]["opened"], true);
    assert_eq!(ack["payload"]["route"], "openply://game/chesscom:123");
    assert_eq!(
        harness.backend.opened(),
        vec!["openply://game/chesscom:123".to_string()]
    );
}

#[test]
fn app_open_refuses_anything_that_is_not_a_route() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    for route in [
        "https://evil.example",
        "openply://settings",
        "openply://game/1;calc",
    ] {
        let error = harness.one(json!({"type":"app.open","requestId":"o1","route": route}));
        assert_eq!(error_code(&error), "invalid_route", "{route}");
    }
    assert!(harness.backend.opened().is_empty());
}

#[test]
fn app_open_reports_a_failed_launch() {
    let mut harness = Harness::standard();
    harness.backend.set_fail_open(true);
    harness.handshake(2);
    let error = harness.one(json!({"type":"app.open","requestId":"o1","route":"insights"}));
    assert_eq!(error_code(&error), "app_open_failed");
}

// ---------------------------------------------------------------------------------------------
// live.sealed: acknowledgements only, identical for every position (FAIR-PLAY)
// ---------------------------------------------------------------------------------------------

#[test]
fn live_cycle_acks_and_queues_without_ever_returning_an_eval() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let begun = harness.one(json!({
        "type": "live.begin",
        "requestId": "l1",
        "liveId": "live-1",
        "initialFen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1"
    }));
    assert_eq!(
        begun["payload"],
        json!({"type":"live.ack","liveId":"live-1","accepted":true})
    );

    let played = harness.one(json!({
        "type": "live.ply",
        "requestId": "l2",
        "liveId": "live-1",
        "ply": 1,
        "san": "e4",
        "clockMs": 179_500
    }));
    assert_eq!(
        played["payload"],
        json!({"type":"live.ack","liveId":"live-1","accepted":true})
    );
    assert_eq!(
        harness.backend.live_plies("live-1"),
        Some(vec![(1, "e4".to_string())])
    );

    let ended = harness.one(json!({
        "type": "live.end",
        "requestId": "l3",
        "liveId": "live-1",
        "gameId": "chesscom:555",
        "result": "1-0"
    }));
    assert_eq!(
        ended["payload"],
        json!({"type":"live.ack","liveId":"live-1","gameId":"chesscom:555","queued":true})
    );
    assert!(
        !harness.backend.has_live("live-1"),
        "the live entry must be consumed"
    );
}

#[test]
fn live_ply_acks_are_byte_identical_for_different_positions() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let _ = harness.exchange(json!({"type":"live.begin","requestId":"l0","liveId":"live-1"}));
    let positions = [
        ("e4", 179_500_u64),
        ("e5", 175_000),
        ("Nf3", 2_400),
        ("d5", 0),
    ];
    let mut rendered = Vec::new();
    for (index, (san, clock)) in positions.iter().enumerate() {
        let mut frame = harness.one(json!({
            "type": "live.ply",
            "requestId": format!("l{}", index + 1),
            "liveId": "live-1",
            "ply": index + 1,
            "san": san,
            "clockMs": clock,
        }));
        // The echoed request id is the only thing allowed to differ between the four answers.
        frame.as_object_mut().expect("object").remove("requestId");
        rendered.push(serde_json::to_string(&frame).expect("frame"));
    }
    assert_eq!(rendered.len(), 4);
    for other in &rendered[1..] {
        assert_eq!(
            &rendered[0], other,
            "live.ply acks must not vary with the position"
        );
    }
    for key in [
        "cp", "eval", "depth", "bestMove", "pvs", "score", "san", "ply",
    ] {
        assert!(
            !rendered[0].contains(&format!("\"{key}\"")),
            "live.ply ack must not carry {key}: {}",
            rendered[0]
        );
    }
}

#[test]
fn live_begin_is_refused_when_sealed_live_is_off() {
    let mut harness = Harness::with(FakeBackend::unconfigured());
    harness.handshake(2);
    let error = harness.one(json!({"type":"live.begin","requestId":"l1","liveId":"live-1"}));
    assert_eq!(error_code(&error), "disabled");
}

#[test]
fn live_ply_without_a_begin_is_refused() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let error = harness.one(json!({
        "type": "live.ply",
        "requestId": "l1",
        "liveId": "never-begun",
        "ply": 1,
        "san": "e4"
    }));
    assert_eq!(error_code(&error), "refused");
}

#[test]
fn live_abandon_discards_without_revealing() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let _ = harness.exchange(json!({"type":"live.begin","requestId":"l1","liveId":"live-1"}));
    let ack = harness.one(json!({"type":"live.abandon","requestId":"l2","liveId":"live-1"}));
    assert_eq!(
        ack["payload"],
        json!({"type":"live.ack","liveId":"live-1","accepted":true})
    );
    assert!(!harness.backend.has_live("live-1"));
}

#[test]
fn live_messages_validate_their_fields() {
    let mut harness = Harness::standard();
    harness.handshake(2);
    let _ = harness.exchange(json!({"type":"live.begin","requestId":"l0","liveId":"live-1"}));

    let bad_ply = harness.one(json!({
        "type": "live.ply", "requestId": "l1", "liveId": "live-1", "ply": 0, "san": "e4"
    }));
    assert_eq!(error_code(&bad_ply), "invalid_request");

    let bad_san = harness.one(json!({
        "type": "live.ply", "requestId": "l2", "liveId": "live-1", "ply": 1, "san": "e 4"
    }));
    assert_eq!(error_code(&bad_san), "invalid_request");

    let bad_result = harness.one(json!({
        "type": "live.end", "requestId": "l3", "liveId": "live-1", "gameId": "x", "result": "white"
    }));
    assert_eq!(error_code(&bad_result), "invalid_request");

    let bad_uci = harness.one(json!({
        "type": "live.ply", "requestId": "l4", "liveId": "live-1", "ply": 1, "san": "e4", "uci": "zz99"
    }));
    assert_eq!(error_code(&bad_uci), "invalid_request");
}

// ---------------------------------------------------------------------------------------------
// framing of the server loop
// ---------------------------------------------------------------------------------------------

#[test]
fn the_loop_serves_frames_until_stdin_closes() {
    let backend = Arc::new(FakeBackend::standard());
    let dyn_backend: Arc<dyn Backend> = backend;
    let mut input = Vec::new();
    input.extend(
        openply_link::framing::encode_frame(&json!({"type":"hello","protocolVersion":2})).unwrap(),
    );
    input.extend(
        openply_link::framing::encode_frame(&json!({"type":"ping","requestId":"p1"})).unwrap(),
    );
    let output = SharedBuf::default();
    openply_link::server::run(dyn_backend, input.as_slice(), output.clone()).expect("run");

    let bytes = output.take();
    let mut reader = bytes.as_slice();
    let hello = openply_link::framing::read_message(&mut reader)
        .unwrap()
        .unwrap();
    let pong = openply_link::framing::read_message(&mut reader)
        .unwrap()
        .unwrap();
    assert_eq!(hello["type"], "hello");
    assert_eq!(pong["type"], "result");
    assert!(
        openply_link::framing::read_message(&mut reader)
            .unwrap()
            .is_none()
    );
}

#[test]
fn the_loop_reports_bad_json_and_keeps_serving() {
    let backend: Arc<dyn Backend> = Arc::new(FakeBackend::standard());
    let mut input = Vec::new();
    let garbage = b"{oops";
    input.extend((garbage.len() as u32).to_le_bytes());
    input.extend_from_slice(garbage);
    input.extend(openply_link::framing::encode_frame(&json!({"type":"ping"})).unwrap());
    let output = SharedBuf::default();
    openply_link::server::run(backend, input.as_slice(), output.clone()).expect("run");

    let bytes = output.take();
    let mut reader = bytes.as_slice();
    let error = openply_link::framing::read_message(&mut reader)
        .unwrap()
        .unwrap();
    assert_eq!(error["code"], "malformed_message");
    assert!(error["requestId"].is_null());
    let pong = openply_link::framing::read_message(&mut reader)
        .unwrap()
        .unwrap();
    assert_eq!(pong["type"], "pong");
}

#[test]
fn the_loop_stops_after_an_oversized_frame() {
    let backend: Arc<dyn Backend> = Arc::new(FakeBackend::standard());
    let mut input = ((openply_link::framing::MAX_INBOUND + 1) as u32)
        .to_le_bytes()
        .to_vec();
    input.extend(openply_link::framing::encode_frame(&json!({"type":"ping"})).unwrap());
    let output = SharedBuf::default();
    openply_link::server::run(backend, input.as_slice(), output.clone()).expect("run");

    let bytes = output.take();
    let mut reader = bytes.as_slice();
    let error = openply_link::framing::read_message(&mut reader)
        .unwrap()
        .unwrap();
    assert_eq!(error["code"], "malformed_frame");
    assert!(
        openply_link::framing::read_message(&mut reader)
            .unwrap()
            .is_none()
    );
}

#[test]
fn a_non_object_frame_is_a_malformed_message() {
    let mut harness = Harness::standard();
    let error = harness.one(json!(["hello"]));
    assert_eq!(error_code(&error), "malformed_message");
    let error = harness.one(json!("hello"));
    assert_eq!(error_code(&error), "malformed_message");
}

#[test]
fn the_pong_frame_is_only_a_clock_away_from_being_reproducible() {
    let mut harness = Harness::standard();
    harness.handshake(1);
    let first = strip_clock(harness.one(json!({"type":"ping","requestId":"p"})));
    let second = strip_clock(harness.one(json!({"type":"ping","requestId":"p"})));
    assert_eq!(first, second);
}
