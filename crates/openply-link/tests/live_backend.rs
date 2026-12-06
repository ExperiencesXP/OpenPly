//! The shipped `LiveBackend` behind the real dispatcher, with a scripted stand-in for the engine.
//!
//! Unlike `real_backend.rs` these need no Stockfish: the engine is a small shell script that
//! speaks just enough UCI, so they run everywhere `sh` exists (they are skipped on Windows).
#![cfg(unix)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use openply_core::archive::Archive;
use openply_link::backend::{LiveBackend, SETTING_SEALED_LIVE};
use openply_link::server::{Backend, FrameSink, Server};
use serde_json::{Value, json};

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// A UCI engine that searches forever: it answers `go` with one `info` line and only produces a
/// `bestmove` once it is told to `stop`, which it also records in `stops.log`.
fn endless_engine(dir: &Path) -> PathBuf {
    use std::os::unix::fs::PermissionsExt;
    let log = dir.join("stops.log");
    let script = dir.join("endless-engine");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\n\
             while IFS= read -r line; do\n\
               case \"$line\" in\n\
                 uci) echo 'id name Endless'; echo 'id author test'; echo 'uciok' ;;\n\
                 isready) echo 'readyok' ;;\n\
                 go*) echo 'info depth 1 seldepth 1 multipv 1 score cp 12 nodes 10 pv e2e4' ;;\n\
                 stop) echo stop >> '{}'; echo 'bestmove e2e4' ;;\n\
                 quit) exit 0 ;;\n\
               esac\n\
             done\n",
            log.display()
        ),
    )
    .expect("write the engine script");
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    script
}

fn engines_json(engine: &Path) -> String {
    json!({
        "profiles": [{
            "id": "endless",
            "version": "test",
            "weightsHash": "binary-hash",
            "threads": 1,
            "hashMb": 16,
            "epCurveVersion": "lichess-win-percent-v1",
            "protocolVersion": 1,
            "executable": engine.to_string_lossy(),
            "args": [],
            "options": {},
            "maxDepth": 20
        }]
    })
    .to_string()
}

fn stamp() -> Value {
    json!({
        "id": "endless",
        "version": "test",
        "weightsHash": "binary-hash",
        "backend": "desktop",
        "threads": 1,
        "hashMb": 16,
        "epCurveVersion": "lichess-win-percent-v1",
        "protocolVersion": 1
    })
}

struct Session {
    server: Server,
    frames: Receiver<Value>,
    _dir: tempfile::TempDir,
    dir: PathBuf,
}

impl Session {
    /// A host with the endless engine configured and `link.sealed_live` set as given.
    fn open(sealed_live: bool) -> Session {
        let dir = tempfile::tempdir().expect("temp dir");
        let engine = endless_engine(dir.path());
        let config = dir.path().join("engines.json");
        std::fs::write(&config, engines_json(&engine)).expect("write config");
        {
            let archive = Archive::open(&dir.path().join("openply.sqlite")).expect("archive");
            archive
                .set_setting(SETTING_SEALED_LIVE, &json!(sealed_live))
                .expect("setting");
        }
        let backend = Arc::new(LiveBackend::open(dir.path(), &config).expect("open backend"));
        let (sender, frames) = std::sync::mpsc::channel();
        let sink = FrameSink::new(move |frame: Value| {
            let _ = sender.send(frame);
        });
        let mut session = Session {
            server: Server::new(backend as Arc<dyn Backend>, sink),
            frames,
            dir: dir.path().to_path_buf(),
            _dir: dir,
        };
        session.send(json!({"type": "hello", "protocolVersion": 2}));
        let hello = session.next(Duration::from_secs(5)).expect("hello");
        assert_eq!(hello["configErrors"], json!([]), "{hello}");
        session
    }

    fn send(&mut self, message: Value) {
        self.server.handle(message);
    }

    fn next(&self, within: Duration) -> Option<Value> {
        self.frames.recv_timeout(within).ok()
    }

    /// The first frame for `request_id`, skipping others.
    fn answer(&self, request_id: &str, within: Duration) -> Option<Value> {
        let deadline = Instant::now() + within;
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            let frame = self.next(remaining)?;
            if frame["requestId"] == request_id {
                return Some(frame);
            }
        }
        None
    }

    /// The `done` frame for `request_id`.
    fn done(&self, request_id: &str, within: Duration) -> Option<Value> {
        let deadline = Instant::now() + within;
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            let frame = self.answer(request_id, remaining)?;
            if frame["type"] == "done" {
                return Some(frame);
            }
        }
        None
    }
}

#[test]
fn cancel_stops_a_search_that_would_never_finish() {
    let mut session = Session::open(false);
    session.send(json!({
        "type": "analyze",
        "requestId": "endless-1",
        "fen": START,
        "multipv": 1,
        "depth": 20,
        "profile": stamp()
    }));
    // Give the host time to start the engine and the search.
    let log = session.dir.join("stops.log");
    std::thread::sleep(Duration::from_millis(500));
    assert!(!log.exists(), "nothing has asked the engine to stop yet");
    session.send(json!({"type": "cancel", "requestId": "endless-1"}));
    let done = session
        .done("endless-1", Duration::from_secs(10))
        .expect("the cancelled search ends");
    assert_eq!(done["cancelled"], true, "{done}");
    let stops = std::fs::read_to_string(&log).expect("the engine was told to stop");
    assert!(stops.contains("stop"));
}

#[test]
fn live_messages_answer_disabled_when_the_setting_is_off() {
    let mut session = Session::open(false);
    for (id, message) in [
        (
            "b",
            json!({"type": "live.begin", "requestId": "b", "liveId": "l", "initialFen": START}),
        ),
        (
            "p",
            json!({"type": "live.ply", "requestId": "p", "liveId": "l", "ply": 1, "san": "e4"}),
        ),
        (
            "e",
            json!({"type": "live.end", "requestId": "e", "liveId": "l", "gameId": "chesscom:1", "result": "1-0"}),
        ),
        (
            "a",
            json!({"type": "live.abandon", "requestId": "a", "liveId": "l"}),
        ),
    ] {
        session.send(message);
        let answer = session
            .answer(id, Duration::from_secs(5))
            .expect("answered");
        assert_eq!(answer["code"], "disabled", "{answer}");
    }
}

#[test]
fn an_illegal_uci_ply_is_refused_and_the_game_stays_usable() {
    let mut session = Session::open(true);
    session
        .send(json!({"type": "live.begin", "requestId": "b", "liveId": "l", "initialFen": START}));
    let begun = session.answer("b", Duration::from_secs(5)).expect("begun");
    assert_eq!(begun["payload"]["accepted"], true, "{begun}");

    session.send(json!({
        "type": "live.ply", "requestId": "bad", "liveId": "l", "ply": 1, "san": "e5", "uci": "e2e5"
    }));
    let refused = session
        .answer("bad", Duration::from_secs(5))
        .expect("answered");
    assert_eq!(refused["type"], "error", "{refused}");
    assert_eq!(refused["code"], "invalid_request", "{refused}");

    session.send(json!({
        "type": "live.ply", "requestId": "good", "liveId": "l", "ply": 1, "san": "e4", "uci": "e2e4"
    }));
    let accepted = session
        .answer("good", Duration::from_secs(5))
        .expect("answered");
    assert_eq!(accepted["payload"]["accepted"], true, "{accepted}");
}

#[test]
fn live_end_for_a_game_not_in_the_archive_keeps_the_live_entry() {
    let mut session = Session::open(true);
    session
        .send(json!({"type": "live.begin", "requestId": "b", "liveId": "l", "initialFen": START}));
    session.answer("b", Duration::from_secs(5)).expect("begun");

    session.send(json!({
        "type": "live.end", "requestId": "e", "liveId": "l", "gameId": "chesscom:404", "result": "1-0"
    }));
    let refused = session
        .answer("e", Duration::from_secs(5))
        .expect("answered");
    assert_eq!(refused["code"], "unknown_game", "{refused}");

    // The live game was not consumed: it still takes plies.
    session.send(json!({
        "type": "live.ply", "requestId": "p", "liveId": "l", "ply": 1, "san": "e4", "uci": "e2e4"
    }));
    let accepted = session
        .answer("p", Duration::from_secs(5))
        .expect("answered");
    assert_eq!(accepted["payload"]["accepted"], true, "{accepted}");
}
