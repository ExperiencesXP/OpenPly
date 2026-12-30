//! Real-backend integration: the shipped `LiveBackend` (archive + engine + grading) behind the
//! real dispatcher.
//!
//! The archive round trip runs unconditionally. Set `OPENPLY_TEST_STOCKFISH` to a local
//! Stockfish binary to also exercise position analysis.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use openply_link::backend::LiveBackend;
use openply_link::server::{Backend, FrameSink, Server};
use serde_json::{Value, json};

fn stockfish() -> Option<PathBuf> {
    match std::env::var("OPENPLY_TEST_STOCKFISH") {
        Ok(path) if Path::new(&path).is_file() => Some(PathBuf::from(path)),
        Ok(path) => {
            eprintln!("skipped: OPENPLY_TEST_STOCKFISH={path} is not a file");
            None
        }
        Err(_) => {
            eprintln!("skipped: set OPENPLY_TEST_STOCKFISH to a Stockfish binary to run this test");
            None
        }
    }
}

fn engines_json(engine: &Path) -> String {
    let escaped = engine.to_string_lossy().replace('\\', "\\\\");
    format!(
        r#"{{
          "profiles": [
            {{
              "id": "stockfish-test",
              "version": "test",
              "weightsHash": "binary-hash",
              "threads": 2,
              "hashMb": 64,
              "epCurveVersion": "lichess-win-percent-v1",
              "protocolVersion": 1,
              "executable": "{escaped}",
              "args": [],
              "options": {{}},
              "maxDepth": 20
            }}
          ]
        }}"#
    )
}

struct Session {
    server: Server,
    frames: Receiver<Value>,
}

impl Session {
    fn start(backend: Arc<LiveBackend>) -> Session {
        let (sender, frames) = std::sync::mpsc::channel();
        let sink = FrameSink::new(move |frame: Value| {
            let _ = sender.send(frame);
        });
        let dyn_backend: Arc<dyn Backend> = backend as Arc<dyn Backend>;
        Session {
            server: Server::new(dyn_backend, sink),
            frames,
        }
    }

    fn send(&mut self, message: Value) {
        self.server.handle(message);
    }

    fn next(&self, within: Duration) -> Option<Value> {
        match self.frames.recv_timeout(within) {
            Ok(frame) => Some(frame),
            Err(RecvTimeoutError::Timeout) => None,
            Err(RecvTimeoutError::Disconnected) => None,
        }
    }

    /// Collects frames until a `done` arrives (or the timeout expires).
    fn until_done(&self, within: Duration) -> Vec<Value> {
        let mut frames = Vec::new();
        let deadline = std::time::Instant::now() + within;
        while let Some(remaining) = deadline.checked_duration_since(std::time::Instant::now()) {
            match self.next(remaining) {
                Some(frame) => {
                    let done = frame["type"] == "done";
                    frames.push(frame);
                    if done {
                        break;
                    }
                }
                None => break,
            }
        }
        frames
    }
}

#[test]
fn the_real_backend_analyses_a_position_end_to_end() {
    let Some(engine) = stockfish() else { return };
    let dir = tempfile::tempdir().expect("temp dir");
    let config = dir.path().join("engines.json");
    std::fs::write(&config, engines_json(&engine)).expect("write config");
    let backend = Arc::new(LiveBackend::open(dir.path(), &config).expect("open backend"));

    let mut session = Session::start(Arc::clone(&backend));
    session.send(json!({"type":"hello","protocolVersion":2}));
    let hello = session.next(Duration::from_secs(5)).expect("hello");
    assert_eq!(hello["protocolVersion"], 2);
    assert_eq!(hello["profiles"][0]["id"], "stockfish-test");
    assert_eq!(
        hello["configErrors"],
        json!([]),
        "the configured engine must validate"
    );

    session.send(json!({
        "type": "analyze",
        "requestId": "real-1",
        "fen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
        "multipv": 2,
        "depth": 10,
        "profile": {
            "id": "stockfish-test",
            "version": "test",
            "weightsHash": "binary-hash",
            "backend": "desktop",
            "threads": 2,
            "hashMb": 64,
            "epCurveVersion": "lichess-win-percent-v1",
            "protocolVersion": 1
        }
    }));
    let frames = session.until_done(Duration::from_secs(120));
    let done = frames.last().expect("a done frame");
    assert_eq!(done["type"], "done", "{frames:#?}");
    assert_eq!(done["cancelled"], false);
    assert!(done["bestMove"].as_str().is_some(), "{frames:#?}");
    assert!(
        frames.iter().any(|frame| frame["type"] == "update"),
        "at least one update precedes done"
    );
}

#[test]
fn the_real_backend_pushes_and_reads_back_a_game() {
    let dir = tempfile::tempdir().expect("temp dir");
    let config = dir.path().join("engines.json");
    std::fs::write(&config, r#"{"profiles":[]}"#).expect("write config");
    let backend = Arc::new(LiveBackend::open(dir.path(), &config).expect("open backend"));

    let mut session = Session::start(backend);
    session.send(json!({"type":"hello","protocolVersion":2}));
    let hello = session.next(Duration::from_secs(5)).expect("hello");
    assert_eq!(hello["features"]["archive"], true);

    session.send(json!({
        "type": "archive.push",
        "requestId": "push-1",
        "envelope": {
            "format": "openskak.games.v1",
            "exportedAt": 1735689600000_i64,
            "games": [{
                "id": "chesscom:1234",
                "source": "chesscom",
                "pgn": "",
                "white": "alex",
                "black": "opponent",
                "userColor": "w",
                "timeControl": {"initial": 180, "increment": 2, "family": "blitz"},
                "rated": true,
                "result": "1-0",
                "ratedAt": 1735689600000_i64,
                "initialFen": "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
                "moves": [{
                    "san": "e4",
                    "uci": "e2e4",
                    "fen": "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1"
                }],
                "importedAt": 1735689600000_i64,
                "updatedAt": 1735689600000_i64
            }]
        }
    }));
    let ack = session.next(Duration::from_secs(10)).expect("archive.ack");
    assert_eq!(ack["payload"]["type"], "archive.ack", "{ack}");
    assert_eq!(ack["payload"]["results"][0]["status"], "inserted");

    session.send(json!({"type":"archive.has","requestId":"has-1","gameIds":["chesscom:1234"]}));
    let present = session
        .next(Duration::from_secs(10))
        .expect("archive.has.result");
    assert_eq!(present["payload"]["games"][0]["present"], true, "{present}");
}

#[test]
fn the_real_backend_keeps_chesscom_live_and_daily_with_same_number_apart() {
    let dir = tempfile::tempdir().expect("temp dir");
    let config = dir.path().join("engines.json");
    std::fs::write(&config, r#"{"profiles":[]}"#).expect("write config");
    let backend = Arc::new(LiveBackend::open(dir.path(), &config).expect("open backend"));

    let mut session = Session::start(backend);
    session.send(json!({"type":"hello","protocolVersion":2}));
    let _ = session.next(Duration::from_secs(5)).expect("hello");

    // Add daily 13172 first via archive.add (same shape the extension sends).
    session.send(json!({
        "type": "archive.add",
        "requestId": "add-daily",
        "games": [{
            "headers": {
                "Event": "Daily Chess", "Site": "Chess.com", "Date": "2026.12.01",
                "White": "alice", "Black": "carol", "Result": "1-0",
                "TimeControl": "1/259200", "Link": "https://www.chess.com/game/daily/13172"
            },
            "moves": ["d2d4", "d7d5"]
        }]
    }));
    let ack = session.next(Duration::from_secs(10)).expect("daily ack");
    assert_eq!(ack["payload"]["results"][0]["status"], "inserted", "{ack}");
    assert_eq!(
        ack["payload"]["results"][0]["gameId"],
        "chesscom:daily-13172"
    );

    // An older extension asking for bare `chesscom:13172` still sees it archived.
    session.send(json!({
        "type": "game.status",
        "requestId": "status-legacy",
        "gameIds": ["chesscom:13172", "chesscom:daily-13172"]
    }));
    let status = session.next(Duration::from_secs(10)).expect("status");
    assert_eq!(status["payload"]["games"][0]["state"], "archived");
    assert_eq!(status["payload"]["games"][1]["state"], "archived");

    // Now add live 13172 too: both are stored and stay distinct.
    session.send(json!({
        "type": "archive.add",
        "requestId": "add-live",
        "games": [{
            "headers": {
                "Event": "Live Chess", "Site": "Chess.com", "Date": "2026.12.02",
                "White": "alice", "Black": "bob", "Result": "0-1",
                "TimeControl": "180+2", "Link": "https://www.chess.com/game/live/13172"
            },
            "moves": ["e2e4", "e7e5"]
        }]
    }));
    let ack = session.next(Duration::from_secs(10)).expect("live ack");
    assert_eq!(ack["payload"]["results"][0]["status"], "inserted", "{ack}");
    assert_eq!(ack["payload"]["results"][0]["gameId"], "chesscom:13172");

    session.send(json!({
        "type": "archive.has",
        "requestId": "has-both",
        "gameIds": ["chesscom:13172", "chesscom:daily-13172"]
    }));
    let has = session.next(Duration::from_secs(10)).expect("has");
    assert_eq!(has["payload"]["games"][0]["present"], true);
    assert_eq!(has["payload"]["games"][1]["present"], true);
}
