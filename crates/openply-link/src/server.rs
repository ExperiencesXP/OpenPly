//! Request dispatch loop (owned by lane L).
//!
//! One `Server` owns the connection state (negotiated version, in-flight analyses) and talks to a
//! [`Backend`] for everything that touches the archive, an engine or the app. Tests drive it with
//! [`crate::fake::FakeBackend`] and a frame-capturing sink; `main` drives it with the real backend
//! and stdout.
//!
//! Invariants, in the order they matter:
//!
//! * nothing untrusted crashes the host — every frame, id, FEN and stamp produces a structured
//!   `error` frame and the loop keeps serving;
//! * an engine is never named by a request (v1's `forbidden_override`, checked before any work);
//! * a live (`sealed`) game gets acknowledgement frames only, byte-identical for every position.

use std::collections::VecDeque;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};

use crate::framing::{self, FrameError};
use crate::protocol::{
    self, AnalysisPayload, AnalyzeParams, ErrorCode, GamePresence, HelloRequest, HostDescription,
    InsightSummary, LivePly, RequestError, StreamStatus,
};

/// Where frames go. Clonable and callable from any thread: a streaming analysis may outlive the
/// dispatch call that started it.
#[derive(Clone)]
pub struct FrameSink(Arc<dyn Fn(Value) + Send + Sync>);

impl FrameSink {
    pub fn new(send: impl Fn(Value) + Send + Sync + 'static) -> FrameSink {
        FrameSink(Arc::new(send))
    }

    pub fn send(&self, frame: Value) {
        (self.0)(frame);
    }
}

impl std::fmt::Debug for FrameSink {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("FrameSink")
    }
}

/// A streaming analysis handed to a backend. The backend pushes `update`/`done` frames through
/// `sink`; the server marks the request finished when it sees `done`.
#[derive(Debug, Clone)]
pub struct AnalyzeJob {
    pub request_id: String,
    pub params: AnalyzeParams,
    pub sink: FrameSink,
}

/// Everything the host can do on behalf of the extension. Implementations must be safe to call
/// from the dispatch thread and from whichever thread a streaming analysis runs on.
pub trait Backend: Send + Sync + 'static {
    fn describe(&self) -> HostDescription;
    /// Start a v1 analysis. Frames are emitted through `job.sink`; a refusal is returned before
    /// any frame is sent.
    fn analyze(&self, job: AnalyzeJob) -> Result<(), RequestError>;
    /// Stop the analysis with this request id (the stream still ends with `done{cancelled:true}`).
    fn cancel(&self, request_id: &str);
    fn push(&self, envelope: &Value) -> Result<Vec<protocol::PushResult>, RequestError>;
    fn has(&self, game_ids: &[String]) -> Result<Vec<GamePresence>, RequestError>;
    fn analysis(&self, game_id: &str) -> Result<AnalysisPayload, RequestError>;
    fn insights(&self, limit: usize) -> Result<InsightSummary, RequestError>;
    /// Opens a validated deep link; returns the canonical route.
    fn open_app(&self, route: &str) -> Result<String, RequestError>;
    fn live_begin(&self, live_id: &str, initial_fen: &str) -> Result<(), RequestError>;
    fn live_ply(&self, ply: &LivePly) -> Result<(), RequestError>;
    fn live_end(&self, live_id: &str, game_id: &str, result: &str) -> Result<(), RequestError>;
    fn live_abandon(&self, live_id: &str);
}

/// Which analyses are running and which just finished (v1 answers `cancel` differently for both).
#[derive(Clone, Default)]
pub struct StreamRegistry {
    inner: Arc<Mutex<RegistryInner>>,
}

#[derive(Default)]
struct RegistryInner {
    pending: Vec<String>,
    completed: VecDeque<String>,
}

impl std::fmt::Debug for StreamRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.inner.lock().expect("registry lock");
        f.debug_struct("StreamRegistry")
            .field("pending", &inner.pending)
            .field("completed", &inner.completed.len())
            .finish()
    }
}

impl StreamRegistry {
    /// Registers a request; `false` when the id is already running.
    pub fn start(&self, request_id: &str) -> bool {
        let mut inner = self.inner.lock().expect("registry lock");
        if inner.pending.iter().any(|id| id == request_id) {
            return false;
        }
        inner.pending.push(request_id.to_string());
        true
    }

    /// Marks a request finished and remembers it for `already_completed` answers.
    pub fn finish(&self, request_id: &str) {
        let mut inner = self.inner.lock().expect("registry lock");
        inner.pending.retain(|id| id != request_id);
        if !inner.completed.iter().any(|id| id == request_id) {
            inner.completed.push_back(request_id.to_string());
        }
        while inner.completed.len() > protocol::COMPLETED_MEMORY {
            inner.completed.pop_front();
        }
    }

    pub fn len(&self) -> usize {
        self.inner.lock().expect("registry lock").pending.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    pub fn status(&self, request_id: &str) -> StreamStatus {
        let inner = self.inner.lock().expect("registry lock");
        if inner.pending.iter().any(|id| id == request_id) {
            StreamStatus::Running
        } else if inner.completed.iter().any(|id| id == request_id) {
            StreamStatus::Completed
        } else {
            StreamStatus::Unknown
        }
    }
}

/// The dispatcher. One per connection.
pub struct Server {
    backend: Arc<dyn Backend>,
    sink: FrameSink,
    registry: StreamRegistry,
    version: Option<u16>,
    description: HostDescription,
}

impl Server {
    pub fn new(backend: Arc<dyn Backend>, sink: FrameSink) -> Server {
        let description = backend.describe();
        Server {
            backend,
            sink,
            registry: StreamRegistry::default(),
            version: None,
            description,
        }
    }

    /// Never fails: a frame that cannot be served becomes an `error` frame.
    pub fn handle(&mut self, message: Value) {
        let map = match message {
            Value::Object(map) => map,
            _ => {
                self.send(RequestError::malformed("message must be a JSON object").to_frame(None));
                return;
            }
        };
        let request_id = protocol::request_id(&map);
        match map.get("type").and_then(Value::as_str) {
            Some(kind) => self.dispatch(kind, &map, request_id.as_deref()),
            None => self.send(
                RequestError::malformed("message has no string \"type\"")
                    .to_frame(request_id.as_deref()),
            ),
        }
    }

    /// The version negotiated for this connection, once `hello` has been answered.
    pub fn negotiated_version(&self) -> Option<u16> {
        self.version
    }

    fn dispatch(&mut self, kind: &str, map: &Map<String, Value>, request_id: Option<&str>) {
        let result = match kind {
            "hello" => {
                match protocol::parse_hello(map).and_then(|hello| self.answer_hello(&hello)) {
                    Ok(()) => return,
                    Err(error) => error,
                }
            }
            "ping" => {
                self.answer_ping(request_id);
                return;
            }
            "analyze" => match self.answer_analyze(map, request_id) {
                Ok(()) => return,
                Err(error) => error,
            },
            "cancelAnalysis" | "cancel" => {
                self.answer_cancel(map, request_id);
                return;
            }
            // v1 explicitly refused these; keeping the refusal is part of the frozen behaviour.
            "analyzeGame" | "job" => RequestError::new(
                ErrorCode::UnsupportedMessage,
                format!(
                    "\"{kind}\" is not implemented by this bridge; use analyze with a request id"
                ),
            ),
            "archive.push" => match self.require_v2().and_then(|_| self.answer_push(map)) {
                Ok(()) => return,
                Err(error) => error,
            },
            "archive.has" | "archive.query" => {
                match self
                    .require_v2()
                    .and_then(|_| self.answer_has(map, request_id))
                {
                    Ok(()) => return,
                    Err(error) => error,
                }
            }
            "analysis.get" | "analysis.fetch" => {
                match self
                    .require_v2()
                    .and_then(|_| self.answer_analysis(map, request_id))
                {
                    Ok(()) => return,
                    Err(error) => error,
                }
            }
            "insights.summary" => match self
                .require_v2()
                .and_then(|_| self.answer_insights(map, request_id))
            {
                Ok(()) => return,
                Err(error) => error,
            },
            "app.open" => match self
                .require_v2()
                .and_then(|_| self.answer_app_open(map, request_id))
            {
                Ok(()) => return,
                Err(error) => error,
            },
            "live.begin" => match self
                .require_v2()
                .and_then(|_| self.answer_live_begin(map, request_id))
            {
                Ok(()) => return,
                Err(error) => error,
            },
            "live.ply" => match self
                .require_v2()
                .and_then(|_| self.answer_live_ply(map, request_id))
            {
                Ok(()) => return,
                Err(error) => error,
            },
            "live.end" => match self
                .require_v2()
                .and_then(|_| self.answer_live_end(map, request_id))
            {
                Ok(()) => return,
                Err(error) => error,
            },
            "live.abandon" => {
                match self
                    .require_v2()
                    .and_then(|_| self.answer_live_abandon(map, request_id))
                {
                    Ok(()) => return,
                    Err(error) => error,
                }
            }
            other => RequestError::new(
                ErrorCode::UnsupportedMessage,
                format!("unknown message type \"{other}\""),
            ),
        };
        self.send(result.to_frame(request_id));
    }

    fn send(&self, frame: Value) {
        self.sink.send(frame);
    }

    fn answer_hello(&mut self, hello: &HelloRequest) -> Result<(), RequestError> {
        let version = protocol::negotiate(hello.protocol_version)?;
        self.description = self.backend.describe();
        self.version = Some(version);
        tracing::info!(
            version,
            peer = hello.client.as_deref().unwrap_or("unknown"),
            peer_version = hello.client_version.as_deref().unwrap_or("unknown"),
            capabilities = hello.capabilities.len(),
            "handshake"
        );
        self.send(protocol::hello_frame(version, &self.description));
        Ok(())
    }

    fn answer_ping(&self, request_id: Option<&str>) {
        let version = self.version.unwrap_or(protocol::PROTOCOL_VERSION);
        let at = now_ms();
        match request_id {
            Some(id) => self.send(protocol::result_frame(
                id,
                json!({ "type": "pong", "protocolVersion": version, "at": at }),
            )),
            None => self.send(json!({ "type": "pong", "protocolVersion": version, "at": at })),
        }
    }

    fn answer_analyze(
        &self,
        map: &Map<String, Value>,
        request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let version = self.version.ok_or_else(|| {
            RequestError::new(ErrorCode::HandshakeRequired, "send hello before analyze")
        })?;
        if version < protocol::MIN_PROTOCOL_VERSION {
            return Err(RequestError::new(
                ErrorCode::HandshakeRequired,
                "send hello before analyze",
            ));
        }
        let request_id =
            request_id.ok_or_else(|| RequestError::malformed("analyze needs a request id"))?;
        let params = protocol::parse_analyze(map)?;
        let configured = self
            .description
            .profiles
            .iter()
            .find(|profile| profile.id == params.profile.id)
            .ok_or_else(|| {
                RequestError::new(
                    ErrorCode::UnknownProfile,
                    format!(
                        "no configured engine profile \"{}\"; check configErrors in hello",
                        params.profile.id
                    ),
                )
            })?;
        if *configured != params.profile {
            return Err(RequestError::new(
                ErrorCode::StampMismatch,
                format!(
                    "profile \"{}\" does not match the configured stamp; requests may not vary threads, hash or weights",
                    params.profile.id
                ),
            ));
        }
        if self.registry.len() >= protocol::MAX_CONCURRENT_ANALYSES {
            return Err(RequestError::new(
                ErrorCode::Refused,
                "too many requests are already in flight",
            ));
        }
        if !self.registry.start(request_id) {
            return Err(RequestError::new(
                ErrorCode::DuplicateRequest,
                format!("request \"{request_id}\" is already running"),
            ));
        }
        let job = AnalyzeJob {
            request_id: request_id.to_string(),
            params,
            sink: self.streaming_sink(request_id),
        };
        if let Err(error) = self.backend.analyze(job) {
            // Nothing will finish this request; free the id so the extension can retry it.
            self.registry.finish(request_id);
            return Err(error);
        }
        Ok(())
    }

    /// A sink that notices `done` frames and retires the request id.
    fn streaming_sink(&self, request_id: &str) -> FrameSink {
        let registry = self.registry.clone();
        let out = self.sink.clone();
        let id = request_id.to_string();
        FrameSink(Arc::new(move |frame: Value| {
            if frame.get("type").and_then(Value::as_str) == Some("done") {
                registry.finish(&id);
            }
            out.send(frame);
        }))
    }

    fn answer_cancel(&self, map: &Map<String, Value>, request_id: Option<&str>) {
        let target = request_id.map(str::to_string).or_else(|| {
            map.get("jobId")
                .and_then(Value::as_str)
                .and_then(protocol::validate_request_id)
                .map(str::to_string)
        });
        let Some(target) = target else {
            self.send(RequestError::malformed("cancel needs a request id").to_frame(None));
            return;
        };
        match self.registry.status(&target) {
            StreamStatus::Running => self.backend.cancel(&target),
            StreamStatus::Completed => self.send(protocol::result_frame(
                &target,
                json!({ "status": "already_completed" }),
            )),
            StreamStatus::Unknown => self.send(
                RequestError::new(
                    ErrorCode::UnknownRequest,
                    format!("no analysis request \"{target}\" is known to this bridge"),
                )
                .to_frame(Some(&target)),
            ),
        }
    }

    fn require_v2(&self) -> Result<u16, RequestError> {
        match self.version {
            None => Err(RequestError::new(
                ErrorCode::HandshakeRequired,
                "send hello before any other message",
            )),
            Some(version) if version < 2 => Err(RequestError::new(
                ErrorCode::UnsupportedMessage,
                format!("this message needs protocol 2; this connection negotiated {version}"),
            )),
            Some(version) => Ok(version),
        }
    }

    fn answer_push(&self, map: &Map<String, Value>) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let envelope = protocol::parse_push(map)?;
        let results = self.backend.push(&envelope)?;
        self.send(protocol::archive_ack_frame(&request_id, &results));
        Ok(())
    }

    fn answer_has(
        &self,
        map: &Map<String, Value>,
        _request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let ids = protocol::parse_has_ids(map)?;
        let games = self.backend.has(&ids)?;
        self.send(protocol::archive_has_frame(&request_id, &games));
        Ok(())
    }

    fn answer_analysis(
        &self,
        map: &Map<String, Value>,
        _request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let game_id = protocol::parse_game_id(map)?;
        let payload = self.backend.analysis(&game_id)?;
        self.send(protocol::analysis_frame(&request_id, &payload));
        Ok(())
    }

    fn answer_insights(
        &self,
        map: &Map<String, Value>,
        _request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let limit = protocol::parse_insight_limit(map)?;
        let summary = self.backend.insights(limit)?;
        self.send(protocol::insights_frame(&request_id, &summary));
        Ok(())
    }

    fn answer_app_open(
        &self,
        map: &Map<String, Value>,
        _request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let route = protocol::parse_route(map)?;
        let canonical = self.backend.open_app(&route)?;
        self.send(protocol::app_ack_frame(&request_id, &canonical));
        Ok(())
    }

    fn answer_live_begin(
        &self,
        map: &Map<String, Value>,
        _request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let (live_id, fen) = protocol::parse_live_begin(map)?;
        self.backend.live_begin(&live_id, &fen)?;
        self.send(protocol::live_ack_frame(&request_id, &live_id));
        Ok(())
    }

    fn answer_live_ply(
        &self,
        map: &Map<String, Value>,
        _request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let ply = protocol::parse_live_ply(map)?;
        self.backend.live_ply(&ply)?;
        // Deliberately the same three fields for every position: no score, move, depth or timing.
        self.send(protocol::live_ack_frame(&request_id, &ply.live_id));
        Ok(())
    }

    fn answer_live_end(
        &self,
        map: &Map<String, Value>,
        _request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let (live_id, game_id, result) = protocol::parse_live_end(map)?;
        self.backend.live_end(&live_id, &game_id, &result)?;
        self.send(protocol::live_end_frame(&request_id, &live_id, &game_id));
        Ok(())
    }

    fn answer_live_abandon(
        &self,
        map: &Map<String, Value>,
        _request_id: Option<&str>,
    ) -> Result<(), RequestError> {
        let request_id = self.required_id(map)?;
        let live_id = protocol::parse_live_abandon(map)?;
        self.backend.live_abandon(&live_id);
        self.send(protocol::live_ack_frame(&request_id, &live_id));
        Ok(())
    }

    fn required_id(&self, map: &Map<String, Value>) -> Result<String, RequestError> {
        protocol::request_id(map).ok_or_else(|| {
            RequestError::malformed(format!(
                "\"{}\" needs a requestId of 1-{} characters of [A-Za-z0-9._:-]",
                map.get("type").and_then(Value::as_str).unwrap_or("message"),
                protocol::MAX_REQUEST_ID
            ))
        })
    }
}

fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0)
}

/// Serves one connection until the extension closes stdin.
///
/// Only frames go to `writer`; a malformed frame is reported once and then the connection ends,
/// because a stream that lost a frame boundary cannot be resynchronised.
pub fn run<R: Read, W: Write + Send + 'static>(
    backend: Arc<dyn Backend>,
    mut reader: R,
    writer: W,
) -> std::io::Result<()> {
    let writer = Arc::new(Mutex::new(writer));
    let shared = Arc::clone(&writer);
    let sink = FrameSink::new(move |frame: Value| {
        let mut guard = match shared.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Err(error) = framing::write_message(&mut *guard, &frame) {
            tracing::error!(%error, "could not write a frame");
        }
    });
    let mut server = Server::new(backend, sink.clone());
    loop {
        match framing::read_message(&mut reader) {
            Ok(Some(message)) => server.handle(message),
            Ok(None) => {
                tracing::info!("stdin closed; shutting down");
                break;
            }
            Err(FrameError::TooLarge(bytes)) => {
                tracing::error!(bytes, "refusing an oversized frame");
                sink.send(
                    RequestError::new(
                        ErrorCode::MalformedFrame,
                        format!("frame of {bytes} bytes exceeds the limit"),
                    )
                    .to_frame(None),
                );
                break;
            }
            Err(FrameError::Json(error)) => {
                sink.send(
                    RequestError::new(
                        ErrorCode::MalformedMessage,
                        format!("frame is not valid JSON: {error}"),
                    )
                    .to_frame(None),
                );
            }
            Err(FrameError::Io(error)) => {
                tracing::warn!(%error, "stdin failed");
                return Err(error);
            }
        }
    }
    Ok(())
}
