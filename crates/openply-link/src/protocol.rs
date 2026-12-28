//! Request/response types (owned by lane L, mirrored by `spec/link/` JSON schemas).
//!
//! Two protocols share one wire:
//!
//! * **v1** — OpenSkak 1.0.0's desktop-analyzer protocol (`hello`, `ping`, `analyze`,
//!   `cancelAnalysis`), whose frames are produced byte-for-byte the way the previous Node host
//!   produced them, so an unpatched extension keeps working.
//! * **v2** — the same handshake plus capability-gated methods (`archive.push`, `archive.has`,
//!   `analysis.get`, `insights.summary`, `game.status`, `app.open`, `live.*`). v2 answers use the v1 `result`
//!   envelope: `{type:"result", requestId, payload:{type:"…"}}`.
//!
//! Everything here is pure: parsing, validation and frame construction. The dispatcher lives in
//! [`crate::server`].

use std::collections::BTreeSet;

use openply_core::archive::UpsertOutcome;
use openply_core::{EngineProfile, Game, GameAnalysis, MoveClass, PlyAnalysis, Pressure, Score};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Highest protocol version this host speaks.
pub const PROTOCOL_VERSION: u16 = 2;
/// Oldest protocol version this host still serves.
pub const MIN_PROTOCOL_VERSION: u16 = 1;
/// `application` name OpenPly registers with Firefox.
pub const HOST_NAME: &str = "openply_link";
/// The name OpenSkak 1.0.0 asks for; kept answerable for compatibility.
pub const LEGACY_HOST_NAME: &str = "openskak_desktop";
pub const HOST_VERSION: &str = env!("CARGO_PKG_VERSION");
pub const ENGINE_NAME: &str = "openply";
/// Request ids: same pattern OpenSkak's bridge enforces.
pub const MAX_REQUEST_ID: usize = 128;
/// Most analyses that may be in flight at once (v1 behaviour, kept for parity).
pub const MAX_CONCURRENT_ANALYSES: usize = 64;
/// How many finished request ids are remembered so `cancel` can answer `already_completed`.
pub const COMPLETED_MEMORY: usize = 256;
/// Largest `archive.push` batch in games.
pub const MAX_PUSH_GAMES: usize = 200;
/// Largest `archive.has` / `game.status` batch in ids.
pub const MAX_HAS_IDS: usize = 500;
/// Most insights returned by `insights.summary`.
pub const MAX_INSIGHTS: usize = 10;
/// Most capability names a `hello` may carry (room for growth beyond what this host implements).
pub const MAX_CAPABILITIES: usize = 32;

/// Most evidence game ids one insight carries on the wire (the full count is in `gameCount`).
pub const MAX_INSIGHT_GAME_IDS: usize = 50;

/// Capabilities advertised in the v2 `hello`, in the order they appear in `PLAN.md` §3.2, then
/// additive capabilities in the order they were added (`spec/link/README.md` §2).
pub const CAPABILITIES: [&str; 9] = [
    "engine",
    "archive.push",
    "archive.query",
    "analysis.fetch",
    "insights.summary",
    "app.open",
    "live.sealed",
    "game.status",
    "archive.add",
];

// ---------------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------------

/// Wire error codes. The first block is OpenSkak 1.0.0's set, unchanged; the rest are v2.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCode {
    MalformedFrame,
    MalformedMessage,
    InvalidRequest,
    ForbiddenOverride,
    UnknownRequest,
    DuplicateRequest,
    UnknownProfile,
    StampMismatch,
    ProtocolMismatch,
    HandshakeRequired,
    UnsupportedMessage,
    EngineError,
    Refused,
    InternalError,
    UnknownGame,
    Disabled,
    InvalidRoute,
    AppOpenFailed,
    TooLarge,
}

impl ErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            ErrorCode::MalformedFrame => "malformed_frame",
            ErrorCode::MalformedMessage => "malformed_message",
            ErrorCode::InvalidRequest => "invalid_request",
            ErrorCode::ForbiddenOverride => "forbidden_override",
            ErrorCode::UnknownRequest => "unknown_request",
            ErrorCode::DuplicateRequest => "duplicate_request",
            ErrorCode::UnknownProfile => "unknown_profile",
            ErrorCode::StampMismatch => "stamp_mismatch",
            ErrorCode::ProtocolMismatch => "protocol_mismatch",
            ErrorCode::HandshakeRequired => "handshake_required",
            ErrorCode::UnsupportedMessage => "unsupported_message",
            ErrorCode::EngineError => "engine_error",
            ErrorCode::Refused => "refused",
            ErrorCode::InternalError => "internal_error",
            ErrorCode::UnknownGame => "unknown_game",
            ErrorCode::Disabled => "disabled",
            ErrorCode::InvalidRoute => "invalid_route",
            ErrorCode::AppOpenFailed => "app_open_failed",
            ErrorCode::TooLarge => "too_large",
        }
    }
}

/// A refusal that is safe to send: a code from the frozen set plus a human sentence.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestError {
    pub code: ErrorCode,
    pub message: String,
}

impl RequestError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> RequestError {
        RequestError {
            code,
            message: message.into(),
        }
    }

    pub fn invalid(message: impl Into<String>) -> RequestError {
        RequestError::new(ErrorCode::InvalidRequest, message)
    }

    pub fn malformed(message: impl Into<String>) -> RequestError {
        RequestError::new(ErrorCode::MalformedMessage, message)
    }

    /// Frame for this refusal. `request_id` is echoed as-is (`null` when the id was unusable).
    pub fn to_frame(&self, request_id: Option<&str>) -> Value {
        json!({
            "type": "error",
            "requestId": request_id,
            "code": self.code.as_str(),
            "message": self.message,
        })
    }
}

impl std::fmt::Display for RequestError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

impl std::error::Error for RequestError {}

/// Where an `analyze` request stands, as far as `cancel` is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StreamStatus {
    Running,
    Completed,
    Unknown,
}

impl From<openply_core::CoreError> for RequestError {
    fn from(error: openply_core::CoreError) -> RequestError {
        RequestError::new(ErrorCode::InternalError, error.to_string())
    }
}

impl From<openply_engine::EngineError> for RequestError {
    /// Engine failures name the binary and the OS error; those details go to the host log, and the
    /// extension gets a sentence without local paths.
    fn from(error: openply_engine::EngineError) -> RequestError {
        use openply_engine::EngineError;
        let message = match &error {
            EngineError::Cancelled => "analysis cancelled".to_string(),
            EngineError::NotFound(_) => {
                "the configured engine binary was not found; check engines.json".to_string()
            }
            EngineError::Spawn(_) => {
                "the configured engine could not be started; see the host log".to_string()
            }
            EngineError::Io(_) => "the engine could not be reached; see the host log".to_string(),
            other => other.to_string(),
        };
        if !matches!(error, EngineError::Cancelled) {
            tracing::warn!(%error, "engine error");
        }
        RequestError::new(ErrorCode::EngineError, message)
    }
}

/// Frame constructors. Nothing outside these functions writes a protocol frame.
pub fn error_frame(request_id: Option<&str>, error: &RequestError) -> Value {
    error.to_frame(request_id)
}

pub fn result_frame(request_id: &str, payload: Value) -> Value {
    json!({ "type": "result", "requestId": request_id, "payload": payload })
}

pub fn update_frame(request_id: &str, update: &AnalysisUpdate) -> Value {
    json!({
        "type": "update",
        "requestId": request_id,
        "depth": update.depth,
        "nodes": update.nodes,
        "pvs": update.pvs,
    })
}

pub fn done_frame(request_id: &str, done: &AnalysisDone) -> Value {
    json!({
        "type": "done",
        "requestId": request_id,
        "bestMove": done.best_move,
        "cancelled": done.cancelled,
        "depth": done.depth,
        "nodes": done.nodes,
    })
}

// ---------------------------------------------------------------------------------------------
// ids and field rules
// ---------------------------------------------------------------------------------------------

/// Longest piece of request text echoed back in an error message.
pub const MAX_ECHO: usize = 64;

/// `text` cut to [`MAX_ECHO`] characters (with an ellipsis), for echoing untrusted input in an
/// error message without letting it grow the answer past the outbound frame limit.
pub fn clip(text: &str) -> String {
    if text.chars().count() <= MAX_ECHO {
        return text.to_string();
    }
    let mut clipped: String = text.chars().take(MAX_ECHO).collect();
    clipped.push('…');
    clipped
}

/// Request ids must be `[A-Za-z0-9._:-]{1,128}`, exactly what v1 accepted.
pub fn validate_request_id(raw: &str) -> Option<&str> {
    if raw.is_empty() || raw.len() > MAX_REQUEST_ID {
        return None;
    }
    raw.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | ':' | '-'))
        .then_some(raw)
}

/// Reads `requestId`, else the v1 alias `id`.
pub fn request_id(map: &Map<String, Value>) -> Option<String> {
    for key in ["requestId", "id"] {
        if let Some(raw) = map.get(key).and_then(Value::as_str)
            && let Some(valid) = validate_request_id(raw)
        {
            return Some(valid.to_string());
        }
    }
    None
}

/// Fields that would smuggle a spawn directive (or anything engine-launch-adjacent) into a
/// request. Refused before any process is touched — v1 invariant, kept in v2.
pub const FORBIDDEN_FIELDS: [&str; 25] = [
    "executable",
    "exec",
    "executablePath",
    "command",
    "cmd",
    "exe",
    "path",
    "enginePath",
    "engine_path",
    "program",
    "bin",
    "args",
    "argv",
    "options",
    "uciOptions",
    "uci_options",
    "env",
    "cwd",
    "shell",
    "spawn",
    "weights",
    "weightsFile",
    "weightsPath",
    "library",
    "dll",
];

fn check_fields(map: &Map<String, Value>, allowed: &[&str]) -> Result<(), RequestError> {
    for key in map.keys() {
        if FORBIDDEN_FIELDS.contains(&key.as_str()) {
            return Err(RequestError::new(
                ErrorCode::ForbiddenOverride,
                format!(
                    "\"{key}\" may not be supplied in a request; engines come from local configuration only"
                ),
            ));
        }
        if !allowed.contains(&key.as_str()) {
            return Err(RequestError::invalid(format!(
                "unknown field \"{}\" for message \"{}\"",
                clip(key),
                clip(map.get("type").and_then(Value::as_str).unwrap_or(""))
            )));
        }
    }
    Ok(())
}

fn required_str<'a>(
    map: &'a Map<String, Value>,
    key: &str,
    max_len: usize,
) -> Result<&'a str, RequestError> {
    match map.get(key) {
        Some(Value::String(text)) if !text.trim().is_empty() && text.len() <= max_len => Ok(text),
        Some(Value::String(_)) => Err(RequestError::invalid(format!(
            "{key} must be a non-empty string of at most {max_len} bytes"
        ))),
        Some(_) => Err(RequestError::invalid(format!("{key} must be a string"))),
        None => Err(RequestError::invalid(format!("{key} is required"))),
    }
}

fn optional_integer(
    map: &Map<String, Value>,
    key: &str,
    low: i64,
    high: i64,
) -> Result<Option<i64>, RequestError> {
    match map.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(value) => match value.as_i64() {
            Some(number) if (low..=high).contains(&number) => Ok(Some(number)),
            _ => Err(RequestError::invalid(format!(
                "{key} must be an integer between {low} and {high}"
            ))),
        },
    }
}

// ---------------------------------------------------------------------------------------------
// hello
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HelloRequest {
    pub protocol_version: u16,
    pub client: Option<String>,
    pub client_version: Option<String>,
    pub capabilities: Vec<String>,
}

/// Parses `hello`. Unknown extra fields are ignored on purpose: v1's host never policed the
/// handshake, so a client that adds a field must not lose its connection over it. Spawn-directive
/// fields are still refused, as everywhere.
pub fn parse_hello(map: &Map<String, Value>) -> Result<HelloRequest, RequestError> {
    for key in map.keys() {
        if FORBIDDEN_FIELDS.contains(&key.as_str()) {
            return Err(RequestError::new(
                ErrorCode::ForbiddenOverride,
                format!("\"{key}\" may not be supplied in a request"),
            ));
        }
    }
    let raw = map
        .get("protocolVersion")
        .and_then(Value::as_u64)
        .ok_or_else(|| RequestError::malformed("hello.protocolVersion must be an integer"))?;
    let protocol_version = u16::try_from(raw)
        .map_err(|_| RequestError::malformed("hello.protocolVersion is out of range"))?;
    let mut capabilities = Vec::new();
    match map.get("capabilities") {
        None | Some(Value::Null) => {}
        Some(Value::Array(items)) => {
            if items.len() > MAX_CAPABILITIES {
                return Err(RequestError::invalid(
                    "hello.capabilities lists more capabilities than the protocol defines",
                ));
            }
            for item in items {
                match item.as_str() {
                    Some(name) if name.len() <= 64 => capabilities.push(name.to_string()),
                    _ => {
                        return Err(RequestError::invalid(
                            "hello.capabilities entries must be short strings",
                        ));
                    }
                }
            }
        }
        Some(_) => {
            return Err(RequestError::invalid(
                "hello.capabilities must be an array of strings",
            ));
        }
    }
    Ok(HelloRequest {
        protocol_version,
        client: optional_text(map, "client"),
        client_version: optional_text(map, "clientVersion"),
        capabilities,
    })
}

fn optional_text(map: &Map<String, Value>, key: &str) -> Option<String> {
    map.get(key)
        .and_then(Value::as_str)
        .filter(|text| text.len() <= 128)
        .map(str::to_string)
}

/// A structured config problem, reported in `hello.configErrors` (never a crash).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigError {
    pub code: String,
    pub path: String,
    pub message: String,
}

impl ConfigError {
    pub fn new(path: impl Into<String>, message: impl Into<String>) -> ConfigError {
        ConfigError {
            code: "config_error".to_string(),
            path: path.into(),
            message: message.into(),
        }
    }
}

/// What the host says about itself: everything `hello` needs and nothing position-dependent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostDescription {
    pub backends: Vec<String>,
    pub max_depth: u16,
    pub threads: u16,
    pub engine: String,
    pub version: String,
    pub profiles: Vec<EngineProfile>,
    pub config_errors: Vec<ConfigError>,
    /// The archive is reachable, so `archive.*` and `analysis.get` will work.
    pub archive_available: bool,
    /// The sealed live store is enabled in the user's settings.
    pub sealed_live: bool,
}

impl HostDescription {
    /// Description used when nothing is configured: valid, honest, no engines.
    pub fn empty() -> HostDescription {
        HostDescription {
            backends: vec!["desktop".to_string()],
            max_depth: 0,
            threads: 0,
            engine: ENGINE_NAME.to_string(),
            version: HOST_VERSION.to_string(),
            profiles: Vec::new(),
            config_errors: Vec::new(),
            archive_available: false,
            sealed_live: false,
        }
    }

    fn profile_values(&self) -> Vec<Value> {
        self.profiles
            .iter()
            .map(|profile| serde_json::to_value(profile).unwrap_or(Value::Null))
            .collect()
    }
}

/// The `hello` frame for a negotiated version.
///
/// v1 gets the exact set of fields OpenSkak 1.0.0's parser reads (plus the ones it ignores), v2
/// adds `capabilities` and `features`.
pub fn hello_frame(version: u16, description: &HostDescription) -> Value {
    let profiles = description.profile_values();
    let mut frame = json!({
        "type": "hello",
        "protocolVersion": version,
        "host": HOST_NAME,
        "hostVersion": HOST_VERSION,
        "backends": description.backends,
        "maxDepth": description.max_depth,
        "threads": description.threads,
        "engine": description.engine,
        "version": description.version,
        "profiles": profiles,
        "configErrors": description.config_errors,
        "description": {
            "backends": description.backends,
            "maxDepth": description.max_depth,
            "threads": description.threads,
            "protocolVersion": version,
            "engine": description.engine,
            "version": description.version,
            "profiles": profiles,
        },
    });
    if version >= 2
        && let Some(object) = frame.as_object_mut()
    {
        object.insert("capabilities".to_string(), json!(CAPABILITIES));
        object.insert(
            "features".to_string(),
            json!({
                "archive": description.archive_available,
                "sealedLive": description.sealed_live,
            }),
        );
    }
    frame
}

/// The highest version both sides speak, or a refusal.
pub fn negotiate(peer: u16) -> Result<u16, RequestError> {
    if peer < MIN_PROTOCOL_VERSION {
        return Err(RequestError::new(
            ErrorCode::ProtocolMismatch,
            format!("this host speaks protocol {PROTOCOL_VERSION}, the peer asked for {peer}"),
        ));
    }
    Ok(peer.min(PROTOCOL_VERSION))
}

// ---------------------------------------------------------------------------------------------
// analyze (v1)
// ---------------------------------------------------------------------------------------------

const ANALYZE_FIELDS: [&str; 9] = [
    "type",
    "id",
    "requestId",
    "fen",
    "depth",
    "nodes",
    "movetime",
    "multipv",
    "profile",
];

const PROFILE_FIELDS: [&str; 9] = [
    "id",
    "version",
    "weightsHash",
    "backend",
    "threads",
    "hashMb",
    "skillLimit",
    "epCurveVersion",
    "protocolVersion",
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnalyzeParams {
    pub fen: String,
    pub multipv: u16,
    pub depth: Option<u16>,
    pub nodes: Option<u64>,
    pub movetime: Option<u64>,
    pub profile: EngineProfile,
}

pub fn parse_analyze(map: &Map<String, Value>) -> Result<AnalyzeParams, RequestError> {
    check_fields(map, &ANALYZE_FIELDS)?;
    let fen = required_str(map, "fen", 512)?.trim().to_string();
    validate_fen(&fen).map_err(|error| RequestError::invalid(format!("invalid FEN: {error}")))?;
    let multipv = optional_integer(map, "multipv", 1, 5)?
        .ok_or_else(|| RequestError::invalid("multipv must be an integer between 1 and 5"))?;
    let depth = optional_integer(map, "depth", 1, 64)?.map(|value| value as u16);
    let nodes = optional_integer(map, "nodes", 1, 1_000_000_000_000)?.map(|value| value as u64);
    let movetime = optional_integer(map, "movetime", 1, 600_000)?.map(|value| value as u64);
    let profile = match map.get("profile") {
        Some(value) => parse_profile(value)?,
        None => return Err(RequestError::invalid("profile is required")),
    };
    if nodes.is_none() && depth.is_none() && movetime.is_none() {
        return Err(RequestError::invalid(
            "analyze needs at least one of depth, nodes or movetime",
        ));
    }
    Ok(AnalyzeParams {
        fen,
        multipv: multipv as u16,
        depth,
        nodes,
        movetime,
        profile,
    })
}

/// Parses a strict `EngineProfile` stamp (`backend` must be `desktop`).
pub fn parse_profile(value: &Value) -> Result<EngineProfile, RequestError> {
    let map = value
        .as_object()
        .ok_or_else(|| RequestError::invalid("profile must be an EngineProfile stamp"))?;
    for key in map.keys() {
        if FORBIDDEN_FIELDS.contains(&key.as_str()) {
            return Err(RequestError::new(
                ErrorCode::ForbiddenOverride,
                format!(
                    "profile stamp may not carry \"{key}\"; engines come from local configuration only"
                ),
            ));
        }
        if !PROFILE_FIELDS.contains(&key.as_str()) {
            return Err(RequestError::invalid(format!(
                "unknown profile field \"{}\"",
                clip(key)
            )));
        }
    }
    let text = |key: &str| -> Result<String, RequestError> {
        match map.get(key) {
            Some(Value::String(raw)) if !raw.trim().is_empty() && raw.len() <= 128 => {
                Ok(raw.clone())
            }
            _ => Err(RequestError::invalid(format!(
                "profile.{key} must be a non-empty string of at most 128 characters"
            ))),
        }
    };
    let backend = match map.get("backend").and_then(Value::as_str) {
        Some("desktop") => openply_core::Backend::Desktop,
        Some(other) => {
            return Err(RequestError::invalid(format!(
                "profile.backend must be \"desktop\" for this bridge, got \"{}\"",
                clip(other)
            )));
        }
        None => return Err(RequestError::invalid("profile.backend must be \"desktop\"")),
    };
    let integer = |key: &str, low: i64, high: i64| -> Result<i64, RequestError> {
        match map.get(key).and_then(Value::as_i64) {
            Some(number) if (low..=high).contains(&number) => Ok(number),
            _ => Err(RequestError::invalid(format!(
                "profile.{key} must be an integer between {low} and {high}"
            ))),
        }
    };
    let skill_limit = match map.get("skillLimit") {
        None | Some(Value::Null) => None,
        Some(_) => Some(integer("skillLimit", 0, 20)? as u8),
    };
    Ok(EngineProfile {
        id: text("id")?,
        version: text("version")?,
        weights_hash: text("weightsHash")?,
        backend,
        threads: integer("threads", 0, 1024)? as u16,
        hash_mb: integer("hashMb", 0, 65_536)? as u32,
        skill_limit,
        ep_curve_version: text("epCurveVersion")?,
        protocol_version: integer("protocolVersion", 1, 1_000)? as u16,
    })
}

/// Structural FEN check: eight ranks of eight squares, a turn, castling rights, an en passant
/// square, and move counters. Deliberately not a legality proof — the engine is the authority.
pub fn validate_fen(fen: &str) -> Result<(), String> {
    let fields: Vec<&str> = fen.split_whitespace().collect();
    if fields.len() != 6 {
        return Err("a FEN has six space-separated fields".to_string());
    }
    let ranks: Vec<&str> = fields[0].split('/').collect();
    if ranks.len() != 8 {
        return Err("the board must have eight ranks".to_string());
    }
    let mut kings = 0;
    for rank in &ranks {
        let mut squares = 0;
        for symbol in rank.chars() {
            match symbol {
                '1'..='8' => squares += symbol.to_digit(10).unwrap_or(0),
                'p' | 'n' | 'b' | 'r' | 'q' | 'P' | 'N' | 'B' | 'R' | 'Q' => squares += 1,
                'k' | 'K' => {
                    kings += 1;
                    squares += 1;
                }
                other => return Err(format!("unexpected board symbol \"{other}\"")),
            }
        }
        if squares != 8 {
            return Err("every rank must describe exactly eight squares".to_string());
        }
    }
    if kings != 2 {
        return Err("the board must have exactly two kings".to_string());
    }
    if !matches!(fields[1], "w" | "b") {
        return Err("the side to move must be \"w\" or \"b\"".to_string());
    }
    if fields[2] != "-" {
        let mut seen = BTreeSet::new();
        for symbol in fields[2].chars() {
            if !matches!(symbol, 'K' | 'Q' | 'k' | 'q') {
                return Err(format!("invalid castling flag \"{symbol}\""));
            }
            if !seen.insert(symbol) {
                return Err("duplicate castling flag".to_string());
            }
        }
    }
    if fields[3] != "-" {
        let bytes = fields[3].as_bytes();
        let valid = bytes.len() == 2
            && (b'a'..=b'h').contains(&bytes[0])
            && (b'1'..=b'8').contains(&bytes[1]);
        if !valid {
            return Err("the en passant square must be \"-\" or a square".to_string());
        }
    }
    if fields[4].parse::<u32>().is_err() {
        return Err("the halfmove clock must be a number".to_string());
    }
    match fields[5].parse::<u32>() {
        Ok(number) if number >= 1 => {}
        _ => return Err("the fullmove number must be at least 1".to_string()),
    }
    Ok(())
}

/// One principal variation as the extension models it (`PrincipalVariation` in
/// `src/shared/types.ts`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrincipalVariation {
    #[serde(rename = "move")]
    pub mv: String,
    pub cp: i32,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub mate: Option<i32>,
    pub pv: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisUpdate {
    pub depth: u16,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub nodes: Option<u64>,
    pub pvs: Vec<PrincipalVariation>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnalysisDone {
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub best_move: Option<String>,
    pub cancelled: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub depth: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub nodes: Option<u64>,
}

// ---------------------------------------------------------------------------------------------
// v2 payload types
// ---------------------------------------------------------------------------------------------

/// `UpsertResult.status` for `archive.ack`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpsertStatus {
    Inserted,
    Duplicate,
    Updated,
    /// The envelope entry itself was unusable; the rest of the batch still lands.
    Failed,
}

impl From<UpsertOutcome> for UpsertStatus {
    fn from(outcome: UpsertOutcome) -> UpsertStatus {
        match outcome {
            UpsertOutcome::Inserted => UpsertStatus::Inserted,
            UpsertOutcome::Duplicate => UpsertStatus::Duplicate,
            UpsertOutcome::Updated => UpsertStatus::Updated,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PushResult {
    pub game_id: Option<String>,
    pub status: UpsertStatus,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub error: Option<String>,
}

/// One entry of `archive.has`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GamePresence {
    pub game_id: String,
    pub present: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub analysed_depth: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<EngineProfile>,
}

/// One evaluated ply, in the shape OpenSkak stores (`PlyEval` in `src/shared/types.ts`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PlyEval {
    pub game_id: String,
    /// **Zero-based** move index: 0 is White's first move. OpenPly stores 1-based plies, so the
    /// converter subtracts one.
    pub ply: u32,
    pub fen_before: String,
    pub fen_after: String,
    pub san: String,
    pub uci: String,
    pub best: String,
    pub multipv: Vec<PrincipalVariation>,
    pub cp_before: i32,
    pub cp_after: i32,
    pub depth: u16,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub nodes: Option<u64>,
    pub ep_loss: f64,
    pub grade: String,
    pub forced: bool,
    pub motifs_before: Vec<String>,
    pub motifs_after: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub think_ms: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub pressure: Option<String>,
    pub profile: EngineProfile,
}

/// `analysis.get` answer: the deepest stored analysis of one game, stamped with its profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnalysisPayload {
    pub game_id: String,
    pub present: bool,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub profile: Option<EngineProfile>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub depth: Option<u16>,
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub complete: Option<bool>,
    #[serde(skip_serializing_if = "Vec::is_empty", default)]
    pub evals: Vec<PlyEval>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightCounts {
    /// Every game in the archive.
    pub games: u64,
    /// Games with a stored engine analysis.
    pub analysed: u64,
    /// Claims eligible for the summary before `limit` was applied.
    pub insights: u64,
}

/// One claim from OpenPly's insights engine.
///
/// `id`, `kind`, `dimension`, `text` and `gameIds` are the frozen v2 shape. Everything else is an
/// additive, optional field (contract 2) a v2 client may ignore.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightClaim {
    /// Stable between runs: `<family>:<detector>:<segment>`.
    pub id: String,
    /// `strength`, `weakness` or `trend`.
    pub kind: String,
    /// One of the eight wire dimensions (see [`insight_dimension`]).
    pub dimension: String,
    /// Plain-English sentence(s) with the numbers and the sample size.
    pub text: String,
    /// Evidence games, the most telling first, capped at [`MAX_INSIGHT_GAME_IDS`].
    pub game_ids: Vec<String>,
    /// Short headline.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub title: Option<String>,
    /// What to do about it; absent for strengths and trends without advice.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub action: Option<String>,
    /// `established` (n >= 20 and screened) or `emerging`.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub status: Option<String>,
    /// 1-based rank in OpenPly's "work on next" list when the claim is a focus item.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub focus_rank: Option<u32>,
    /// Estimated rating points at stake (rough, linearised Elo).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub rating_points: Option<f64>,
    /// How many games the claim stands on in total (`gameIds` may be shorter).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub game_count: Option<u32>,
}

impl InsightClaim {
    /// A claim carrying only the frozen v2 fields.
    pub fn basic(
        id: impl Into<String>,
        kind: impl Into<String>,
        dimension: impl Into<String>,
        text: impl Into<String>,
        game_ids: Vec<String>,
    ) -> InsightClaim {
        InsightClaim {
            id: id.into(),
            kind: kind.into(),
            dimension: dimension.into(),
            text: text.into(),
            game_ids,
            title: None,
            action: None,
            status: None,
            focus_rank: None,
            rating_points: None,
            game_count: None,
        }
    }
}

/// The archive owner's record over every attributed game: the "archive summary".
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightRecord {
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    /// Mean accuracy (0..100) over the analysed games.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub accuracy: Option<f64>,
    /// Mean accuracy of the most recent 20 analysed games.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub recent_accuracy: Option<f64>,
    /// Mean accuracy of the 20 analysed games before those.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub previous_accuracy: Option<f64>,
}

/// `insights.summary` answer: real counts, the owner's record, and the top claims from the
/// insights engine — "work on next" focus items first (by `focusRank`), then established claims
/// by rating impact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct InsightSummary {
    pub generated_at: i64,
    pub counts: InsightCounts,
    pub insights: Vec<InsightClaim>,
    /// Additive (contract 2): absent when no game can be attributed to the archive owner.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub record: Option<InsightRecord>,
}

/// The eight dimensions the wire knows (`insights-summary-result.schema.json`).
pub const INSIGHT_DIMENSIONS: [&str; 8] = [
    "time_pressure",
    "tactics",
    "opening",
    "endgame",
    "conversion",
    "calculation",
    "recovery",
    "premove",
];

/// Maps an OpenPly claim id onto a wire dimension. `None` for claims that have no counterpart
/// there (colour/speed/hour splits, rating trends): they stay in the app's own Insights screen
/// rather than being squeezed into a dimension that would misdescribe them.
pub fn insight_dimension(claim_id: &str) -> Option<&'static str> {
    let mut parts = claim_id.splitn(3, ':');
    let family = parts.next()?;
    let detector = parts.next().unwrap_or("");
    let segment = parts.next().unwrap_or("");
    match (family, detector) {
        ("openings", _) => Some("opening"),
        ("phases", _) => match segment {
            "opening" => Some("opening"),
            "middlegame" => Some("calculation"),
            "endgame" => Some("endgame"),
            _ => None,
        },
        ("errors", "cause") if segment == "endgame_technique" => Some("endgame"),
        ("errors", "cause") => Some("tactics"),
        ("errors", "pressure") => Some("time_pressure"),
        ("errors", "rushed") => Some("calculation"),
        ("time", _) => Some("time_pressure"),
        ("conversion", "winning") => Some("conversion"),
        ("conversion", "losing") => Some("recovery"),
        ("trends", "accuracy") => Some("calculation"),
        ("trends", "blunders") => Some("tactics"),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// game.status
// ---------------------------------------------------------------------------------------------

/// Where one game stands in OpenPly, as the extension shows it next to the game.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameState {
    /// The archive does not hold the game.
    NotArchived,
    /// Stored, no analysis yet and none pending.
    Archived,
    /// An analysis is waiting or running (in the app's queue, or a review the host queued).
    Queued,
    /// A stored analysis can be opened as a review (`complete` says whether every pass landed).
    ReviewReady,
}

/// One entry of `game.status.result`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GameStatus {
    pub game_id: String,
    pub state: GameState,
    /// Depth of the stored analysis, when there is one (also while a deeper pass is queued).
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub analysed_depth: Option<u16>,
    /// Whether the stored analysis reached its target depth.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub complete: Option<bool>,
    /// For `queued`: the game is being analysed right now rather than waiting.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub active: Option<bool>,
}

impl GameStatus {
    pub fn not_archived(game_id: &str) -> GameStatus {
        GameStatus {
            game_id: game_id.to_string(),
            state: GameState::NotArchived,
            analysed_depth: None,
            complete: None,
            active: None,
        }
    }

    /// The state `archive.has` alone can tell: archived or review ready, never queued.
    pub fn from_presence(presence: &GamePresence) -> GameStatus {
        match (presence.present, presence.analysed_depth) {
            (false, _) => GameStatus::not_archived(&presence.game_id),
            (true, None) => GameStatus {
                game_id: presence.game_id.clone(),
                state: GameState::Archived,
                analysed_depth: None,
                complete: None,
                active: None,
            },
            (true, Some(depth)) => GameStatus {
                game_id: presence.game_id.clone(),
                state: GameState::ReviewReady,
                analysed_depth: Some(depth),
                complete: None,
                active: None,
            },
        }
    }
}

/// Conversion of stored analysis into the extension's `PlyEval[]`.
///
/// Documented conventions (`spec/link/README.md`):
/// * mate scores become `±10000` centipawns (OpenSkak's `MATE_SCORE_CP`), with `mate` on the PV;
/// * OpenPly stores the best line only, so `multipv` has one entry;
/// * OpenPly records motifs once per ply, so `motifsBefore` and `motifsAfter` both carry that
///   list;
/// * `Forced` has no grade of its own in OpenSkak, so it is sent as `best` with `forced: true`.
pub fn ply_evals_from(game: &Game, analysis: &GameAnalysis) -> Vec<PlyEval> {
    analysis
        .plies
        .iter()
        .filter_map(|ply| ply_eval_from(game, analysis, ply))
        .collect()
}

const MATE_CP: i32 = 10_000;

fn ply_eval_from(game: &Game, analysis: &GameAnalysis, ply: &PlyAnalysis) -> Option<PlyEval> {
    let index = usize::from(ply.ply).checked_sub(1)?;
    let played = game.moves.get(index)?;
    let fen_before = match index {
        0 => game.initial_fen.clone(),
        other => game.moves.get(other - 1)?.fen_after.clone(),
    };
    let best = ply.best_uci.clone().unwrap_or_else(|| played.uci.clone());
    let (cp_before, mate_before) = score_parts(ply.score_before);
    let (cp_after, _) = score_parts(ply.score_after);
    let mut line = PrincipalVariation {
        mv: best.clone(),
        cp: cp_before,
        mate: mate_before,
        pv: if ply.best_pv.is_empty() {
            vec![best.clone()]
        } else {
            ply.best_pv.clone()
        },
    };
    if line.pv.is_empty() {
        line.pv.push(best.clone());
    }
    Some(PlyEval {
        game_id: game.id.to_string(),
        ply: index as u32,
        fen_before,
        fen_after: played.fen_after.clone(),
        san: ply.san.clone(),
        uci: ply.uci.clone(),
        best,
        multipv: vec![line],
        cp_before,
        cp_after,
        depth: analysis.depth,
        nodes: None,
        ep_loss: ply.ep_loss,
        grade: grade_name(ply.class).to_string(),
        forced: ply.class == MoveClass::Forced,
        motifs_before: ply.motifs.clone(),
        motifs_after: ply.motifs.clone(),
        think_ms: ply.think_ms,
        pressure: ply.pressure.map(pressure_name).map(str::to_string),
        profile: analysis.profile.clone(),
    })
}

/// Mate scores carry OpenSkak's centipawn surrogate (±10000) plus the mate distance.
pub(crate) fn score_parts(score: Score) -> (i32, Option<i32>) {
    match score {
        Score::Cp(cp) => (cp, None),
        Score::Mate(distance) if distance > 0 => (MATE_CP, Some(distance)),
        Score::Mate(distance) => (-MATE_CP, Some(distance)),
    }
}

/// OpenPly class -> OpenSkak `Grade`. `Forced` is not a grade there (it is the `forced` flag).
pub fn grade_name(class: MoveClass) -> &'static str {
    match class {
        MoveClass::Brilliant => "brilliant",
        MoveClass::Great => "great",
        MoveClass::Best | MoveClass::Forced => "best",
        MoveClass::Excellent => "excellent",
        MoveClass::Good => "good",
        MoveClass::Book => "book",
        MoveClass::Inaccuracy => "inaccuracy",
        MoveClass::Mistake => "mistake",
        MoveClass::Miss => "miss",
        MoveClass::Blunder => "blunder",
    }
}

fn pressure_name(pressure: Pressure) -> &'static str {
    match pressure {
        Pressure::Comfortable => "comfortable",
        Pressure::Moderate => "moderate",
        Pressure::Low => "low",
        Pressure::Scramble => "scramble",
        Pressure::Forced => "forced",
    }
}

// ---------------------------------------------------------------------------------------------
// v2 request parsing
// ---------------------------------------------------------------------------------------------

/// `archive.push {envelope}`.
pub fn parse_push(map: &Map<String, Value>) -> Result<Value, RequestError> {
    check_fields(map, &["type", "requestId", "id", "envelope"])?;
    match map.get("envelope") {
        Some(Value::Object(envelope)) => {
            match envelope.get("games") {
                Some(Value::Array(items)) if items.len() > MAX_PUSH_GAMES => {
                    return Err(RequestError::new(
                        ErrorCode::TooLarge,
                        format!("archive.push carries at most {MAX_PUSH_GAMES} games per message"),
                    ));
                }
                Some(Value::Array(items)) if items.is_empty() => {
                    return Err(RequestError::invalid(
                        "envelope.games is empty; there is nothing to push",
                    ));
                }
                Some(Value::Array(_)) | None => {}
                Some(_) => {
                    return Err(RequestError::invalid("envelope.games must be an array"));
                }
            }
            if envelope.get("games").is_none() && envelope.get("game").is_none() {
                return Err(RequestError::invalid(
                    "envelope must carry games (or a single game)",
                ));
            }
            Ok(Value::Object(envelope.clone()))
        }
        Some(_) => Err(RequestError::invalid("envelope must be an object")),
        None => Err(RequestError::invalid("envelope is required")),
    }
}

/// `archive.add {games}`. Only the list is checked here: an entry that cannot be read fails on its
/// own, like one of `archive.push`.
pub fn parse_add(map: &Map<String, Value>) -> Result<Vec<Value>, RequestError> {
    check_fields(map, &["type", "requestId", "id", "games"])?;
    match map.get("games") {
        Some(Value::Array(games)) if games.len() > MAX_PUSH_GAMES => Err(RequestError::new(
            ErrorCode::TooLarge,
            format!("archive.add carries at most {MAX_PUSH_GAMES} games per message"),
        )),
        Some(Value::Array(games)) if !games.is_empty() => Ok(games.clone()),
        _ => Err(RequestError::invalid("games must be a non-empty array")),
    }
}

/// `archive.has {gameIds}`.
pub fn parse_has_ids(map: &Map<String, Value>) -> Result<Vec<String>, RequestError> {
    check_fields(map, &["type", "requestId", "id", "gameIds"])?;
    let raw = match map.get("gameIds") {
        Some(Value::Array(items)) => items,
        Some(_) => return Err(RequestError::invalid("gameIds must be an array of strings")),
        None => return Err(RequestError::invalid("gameIds is required")),
    };
    if raw.is_empty() || raw.len() > MAX_HAS_IDS {
        return Err(RequestError::invalid(format!(
            "gameIds must list between 1 and {MAX_HAS_IDS} ids"
        )));
    }
    let mut ids = Vec::with_capacity(raw.len());
    for item in raw {
        match item.as_str() {
            Some(id) if !id.trim().is_empty() && id.len() <= 256 => ids.push(id.to_string()),
            _ => {
                return Err(RequestError::invalid(
                    "gameIds entries must be non-empty strings of at most 256 characters",
                ));
            }
        }
    }
    Ok(ids)
}

/// `game.status {gameIds}`: same id rules and batch cap as `archive.has`.
pub fn parse_status_ids(map: &Map<String, Value>) -> Result<Vec<String>, RequestError> {
    parse_has_ids(map)
}

/// `analysis.get {gameId}`.
pub fn parse_game_id(map: &Map<String, Value>) -> Result<String, RequestError> {
    check_fields(map, &["type", "requestId", "id", "gameId"])?;
    Ok(required_str(map, "gameId", 256)?.to_string())
}

/// `insights.summary {limit?}`.
pub fn parse_insight_limit(map: &Map<String, Value>) -> Result<usize, RequestError> {
    check_fields(map, &["type", "requestId", "id", "limit"])?;
    let limit = optional_integer(map, "limit", 1, MAX_INSIGHTS as i64)?;
    Ok(limit.map_or(MAX_INSIGHTS, |value| value as usize))
}

/// `app.open {route}`.
pub fn parse_route(map: &Map<String, Value>) -> Result<String, RequestError> {
    check_fields(map, &["type", "requestId", "id", "route"])?;
    let route = required_str(map, "route", 512)?;
    crate::deep_link::normalise(route)
        .map_err(|error| RequestError::new(ErrorCode::InvalidRoute, error))
}

/// `live.begin {liveId, initialFen?}`.
pub fn parse_live_begin(map: &Map<String, Value>) -> Result<(String, String), RequestError> {
    check_fields(map, &["type", "requestId", "id", "liveId", "initialFen"])?;
    let live_id = required_str(map, "liveId", 128)?.to_string();
    let fen = match map.get("initialFen") {
        None | Some(Value::Null) => openply_core::START_FEN.to_string(),
        Some(_) => {
            let fen = required_str(map, "initialFen", 512)?.trim().to_string();
            validate_fen(&fen)
                .map_err(|error| RequestError::invalid(format!("invalid FEN: {error}")))?;
            fen
        }
    };
    Ok((live_id, fen))
}

/// `live.ply {liveId, ply, san, uci?, clockMs?}` — the host acks and stores, never answers.
pub fn parse_live_ply(map: &Map<String, Value>) -> Result<LivePly, RequestError> {
    check_fields(
        map,
        &[
            "type",
            "requestId",
            "id",
            "liveId",
            "ply",
            "san",
            "uci",
            "clockMs",
        ],
    )?;
    let live_id = required_str(map, "liveId", 128)?.to_string();
    let ply = optional_integer(map, "ply", 1, 4_000)?
        .ok_or_else(|| RequestError::invalid("ply must be an integer between 1 and 4000"))?;
    let san = required_str(map, "san", 16)?.to_string();
    if san.chars().any(char::is_whitespace) {
        return Err(RequestError::invalid("san must not contain whitespace"));
    }
    let uci = match map.get("uci") {
        None | Some(Value::Null) => None,
        Some(_) => {
            let uci = required_str(map, "uci", 8)?.to_string();
            let bytes = uci.as_bytes();
            let shape_ok = matches!(bytes.len(), 4 | 5)
                && (b'a'..=b'h').contains(&bytes[0])
                && (b'1'..=b'8').contains(&bytes[1])
                && (b'a'..=b'h').contains(&bytes[2])
                && (b'1'..=b'8').contains(&bytes[3])
                && (bytes.len() == 4 || matches!(bytes[4], b'q' | b'r' | b'b' | b'n'));
            if !shape_ok {
                return Err(RequestError::invalid("uci must be a long-algebraic move"));
            }
            Some(uci)
        }
    };
    let clock_ms = optional_integer(map, "clockMs", 0, 86_400_000)?.map(|value| value as u64);
    Ok(LivePly {
        live_id,
        ply: ply as u16,
        san,
        uci,
        clock_ms,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LivePly {
    pub live_id: String,
    /// 1-based ply, as OpenPly stores it.
    pub ply: u16,
    pub san: String,
    /// Optional: the host replays `san` from the live game's start position when absent.
    pub uci: Option<String>,
    pub clock_ms: Option<u64>,
}

/// `live.end {liveId, gameId, result}`.
pub fn parse_live_end(map: &Map<String, Value>) -> Result<(String, String, String), RequestError> {
    check_fields(
        map,
        &["type", "requestId", "id", "liveId", "gameId", "result"],
    )?;
    let live_id = required_str(map, "liveId", 128)?.to_string();
    let game_id = required_str(map, "gameId", 256)?.to_string();
    let result = required_str(map, "result", 7)?.to_string();
    if !matches!(result.as_str(), "1-0" | "0-1" | "1/2-1/2") {
        return Err(RequestError::invalid(
            "result must be one of \"1-0\", \"0-1\", \"1/2-1/2\"",
        ));
    }
    Ok((live_id, game_id, result))
}

/// `live.abandon {liveId}`.
pub fn parse_live_abandon(map: &Map<String, Value>) -> Result<String, RequestError> {
    check_fields(map, &["type", "requestId", "id", "liveId"])?;
    Ok(required_str(map, "liveId", 128)?.to_string())
}

// ---------------------------------------------------------------------------------------------
// v2 response builders
// ---------------------------------------------------------------------------------------------

pub fn archive_ack_frame(request_id: &str, results: &[PushResult]) -> Value {
    result_frame(
        request_id,
        json!({ "type": "archive.ack", "results": results }),
    )
}

pub fn archive_has_frame(request_id: &str, games: &[GamePresence]) -> Value {
    result_frame(
        request_id,
        json!({ "type": "archive.has.result", "games": games }),
    )
}

pub fn game_status_frame(request_id: &str, games: &[GameStatus]) -> Value {
    result_frame(
        request_id,
        json!({ "type": "game.status.result", "games": games }),
    )
}

pub fn analysis_frame(request_id: &str, payload: &AnalysisPayload) -> Value {
    let mut value = serde_json::to_value(payload).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.insert("type".to_string(), json!("analysis.result"));
    }
    result_frame(request_id, value)
}

pub fn insights_frame(request_id: &str, summary: &InsightSummary) -> Value {
    let mut value = serde_json::to_value(summary).unwrap_or(Value::Null);
    if let Some(object) = value.as_object_mut() {
        object.insert("type".to_string(), json!("insights.summary.result"));
    }
    result_frame(request_id, value)
}

pub fn app_ack_frame(request_id: &str, route: &str) -> Value {
    result_frame(
        request_id,
        json!({ "type": "app.ack", "opened": true, "route": route }),
    )
}

/// The only live reply shape: an acknowledgement with no score, move, depth or timing in it.
pub fn live_ack_frame(request_id: &str, live_id: &str) -> Value {
    result_frame(
        request_id,
        json!({ "type": "live.ack", "liveId": live_id, "accepted": true }),
    )
}

/// `live.end` also names the finished game and that its analysis is queued.
pub fn live_end_frame(request_id: &str, live_id: &str, game_id: &str) -> Value {
    result_frame(
        request_id,
        json!({ "type": "live.ack", "liveId": live_id, "gameId": game_id, "queued": true }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn profile_json() -> Value {
        json!({
            "id": "stockfish-17",
            "version": "17",
            "weightsHash": "nnue-default",
            "backend": "desktop",
            "threads": 4,
            "hashMb": 512,
            "epCurveVersion": "lichess-win-percent-v1",
            "protocolVersion": 1
        })
    }

    #[test]
    fn parses_a_strict_profile_stamp() {
        let profile = parse_profile(&profile_json()).unwrap();
        assert_eq!(profile.id, "stockfish-17");
        assert_eq!(profile.threads, 4);
        assert_eq!(profile.hash_mb, 512);
        assert_eq!(profile.backend, openply_core::Backend::Desktop);
        assert_eq!(profile.skill_limit, None);
    }

    #[test]
    fn profile_serialises_camel_case_like_openskak() {
        let profile = parse_profile(&profile_json()).unwrap();
        let value = serde_json::to_value(&profile).unwrap();
        assert_eq!(value["weightsHash"], "nnue-default");
        assert_eq!(value["hashMb"], 512);
        assert_eq!(value["epCurveVersion"], "lichess-win-percent-v1");
        assert!(value.get("skillLimit").is_none());
    }

    #[test]
    fn refuses_a_spawn_directive_in_a_stamp() {
        let mut value = profile_json();
        value["executable"] = json!("C:/evil.exe");
        let error = parse_profile(&value).unwrap_err();
        assert_eq!(error.code, ErrorCode::ForbiddenOverride);
    }

    #[test]
    fn refuses_a_non_desktop_backend() {
        let mut value = profile_json();
        value["backend"] = json!("wasm");
        let error = parse_profile(&value).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
        assert!(error.message.contains("desktop"));
    }

    #[test]
    fn request_ids_follow_the_v1_pattern() {
        assert!(validate_request_id("abc-123:x.y_z").is_some());
        assert!(validate_request_id("").is_none());
        assert!(validate_request_id("has space").is_none());
        assert!(validate_request_id(&"x".repeat(129)).is_none());
    }

    #[test]
    fn request_id_prefers_camel_case_then_id() {
        let mut map = Map::new();
        map.insert("requestId".into(), json!("one"));
        assert_eq!(request_id(&map).as_deref(), Some("one"));
        map.remove("requestId");
        map.insert("id".into(), json!("two"));
        assert_eq!(request_id(&map).as_deref(), Some("two"));
    }

    #[test]
    fn negotiates_down_to_two() {
        assert_eq!(negotiate(1).unwrap(), 1);
        assert_eq!(negotiate(2).unwrap(), 2);
        assert_eq!(negotiate(9).unwrap(), 2);
        assert_eq!(negotiate(0).unwrap_err().code, ErrorCode::ProtocolMismatch);
    }

    #[test]
    fn hello_ignores_unknown_fields_but_not_spawn_directives() {
        let map = json!({
            "type": "hello",
            "protocolVersion": 2,
            "client": "openskak-extension",
            "clientVersion": "1.2.0",
            "language": "da",
            "capabilities": ["engine", "archive.push", "brand.new.capability"],
        });
        let hello = parse_hello(map.as_object().unwrap()).unwrap();
        assert_eq!(hello.capabilities.len(), 3);

        let map = json!({"type": "hello", "protocolVersion": 1, "executable": "C:/evil.exe"});
        assert_eq!(
            parse_hello(map.as_object().unwrap()).unwrap_err().code,
            ErrorCode::ForbiddenOverride
        );
    }

    #[test]
    fn hello_v1_carries_every_field_the_extension_reads() {
        let frame = hello_frame(1, &HostDescription::empty());
        for key in [
            "type",
            "protocolVersion",
            "backends",
            "maxDepth",
            "threads",
            "engine",
            "version",
            "profiles",
            "configErrors",
            "description",
        ] {
            assert!(frame.get(key).is_some(), "missing {key}");
        }
        assert!(frame.get("capabilities").is_none());
        assert_eq!(frame["description"]["protocolVersion"], 1);
    }

    #[test]
    fn hello_v2_advertises_capabilities_and_features() {
        let frame = hello_frame(2, &HostDescription::empty());
        assert_eq!(frame["capabilities"], json!(CAPABILITIES));
        assert_eq!(frame["features"]["archive"], false);
        assert_eq!(frame["features"]["sealedLive"], false);
        assert_eq!(frame["description"]["protocolVersion"], 2);
    }

    #[test]
    fn validate_fen_accepts_the_start_position_and_rejects_junk() {
        assert!(validate_fen(openply_core::START_FEN).is_ok());
        assert!(validate_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1").is_ok());
        assert!(
            validate_fen("8/8/8/8/8/8/8/8 w - - 0 1").is_err(),
            "no kings"
        );
        assert!(validate_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0").is_err());
        assert!(validate_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR x KQkq - 0 1").is_err());
        assert!(validate_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkqK - 0 1").is_err());
        assert!(validate_fen("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBN w KQkq - 0 1").is_err());
    }

    #[test]
    fn analyze_requires_a_limit() {
        let map = json!({
            "type": "analyze",
            "requestId": "r1",
            "fen": openply_core::START_FEN,
            "multipv": 2,
            "profile": profile_json(),
        });
        let error = parse_analyze(map.as_object().unwrap()).unwrap_err();
        assert!(error.message.contains("depth"), "{}", error.message);
    }

    #[test]
    fn analyze_refuses_an_unknown_field_and_a_forbidden_one() {
        let base = json!({
            "type": "analyze",
            "requestId": "r1",
            "fen": openply_core::START_FEN,
            "multipv": 2,
            "depth": 12,
            "profile": profile_json(),
        });
        let mut with_unknown = base.clone();
        with_unknown["hash"] = json!(64);
        let error = parse_analyze(with_unknown.as_object().unwrap()).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);

        let mut with_exec = base.clone();
        with_exec["executable"] = json!("C:/evil.exe");
        let error = parse_analyze(with_exec.as_object().unwrap()).unwrap_err();
        assert_eq!(error.code, ErrorCode::ForbiddenOverride);
    }

    #[test]
    fn analyze_rejects_multipv_outside_one_to_five() {
        for multipv in [0, 6] {
            let map = json!({
                "type": "analyze",
                "requestId": "r1",
                "fen": openply_core::START_FEN,
                "multipv": multipv,
                "depth": 12,
                "profile": profile_json(),
            });
            assert!(
                parse_analyze(map.as_object().unwrap()).is_err(),
                "multipv {multipv}"
            );
        }
    }

    #[test]
    fn push_refuses_an_empty_envelope() {
        let map = json!({
            "type": "archive.push",
            "requestId": "p1",
            "envelope": {"format": "openskak.games.v1", "exportedAt": 0, "games": []},
        });
        let error = parse_push(map.as_object().unwrap()).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);

        let map = json!({
            "type": "archive.push",
            "requestId": "p2",
            "envelope": {"format": "openskak.games.v1", "exportedAt": 0},
        });
        let error = parse_push(map.as_object().unwrap()).unwrap_err();
        assert_eq!(error.code, ErrorCode::InvalidRequest);
    }

    #[test]
    fn push_caps_the_batch_size() {
        let games = json!(vec![json!({"id": "x"}); MAX_PUSH_GAMES + 1]);
        let map = json!({
            "type": "archive.push",
            "requestId": "p1",
            "envelope": {"format": "openskak.games.v1", "exportedAt": 0, "games": games},
        });
        let error = parse_push(map.as_object().unwrap()).unwrap_err();
        assert_eq!(error.code, ErrorCode::TooLarge);
    }

    #[test]
    fn live_ply_accepts_optional_uci_and_clock() {
        let map = json!({
            "type": "live.ply",
            "requestId": "l1",
            "liveId": "live-1",
            "ply": 3,
            "san": "Nf3",
            "clockMs": 179_000,
        });
        let ply = parse_live_ply(map.as_object().unwrap()).unwrap();
        assert_eq!(ply.ply, 3);
        assert_eq!(ply.uci, None);
        assert_eq!(ply.clock_ms, Some(179_000));
    }

    #[test]
    fn live_end_refuses_unfinished_games() {
        let frame =
            json!({"type":"live.end","liveId":"live","gameId":"chesscom:1234","result":"*"});
        assert!(parse_live_end(frame.as_object().unwrap()).is_err());
    }

    #[test]
    fn live_end_only_accepts_pgn_results() {
        let map = json!({
            "type": "live.end",
            "requestId": "l1",
            "liveId": "live-1",
            "gameId": "chesscom:1",
            "result": "white",
        });
        assert!(parse_live_end(map.as_object().unwrap()).is_err());
    }

    #[test]
    fn error_frames_echo_the_request_id_and_code() {
        let error = RequestError::new(ErrorCode::Refused, "too many requests");
        assert_eq!(
            error.to_frame(Some("r1")),
            json!({"type":"error","requestId":"r1","code":"refused","message":"too many requests"})
        );
        assert!(error.to_frame(None)["requestId"].is_null());
    }

    #[test]
    fn clip_keeps_short_text_and_cuts_long_text_on_a_char_boundary() {
        assert_eq!(clip("analyze"), "analyze");
        let long = "é".repeat(MAX_ECHO * 4);
        let clipped = clip(&long);
        assert_eq!(clipped.chars().count(), MAX_ECHO + 1);
        assert!(clipped.ends_with('…'));
    }

    #[test]
    fn engine_errors_do_not_reveal_local_paths() {
        let error: RequestError =
            openply_engine::EngineError::NotFound("/home/someone/engines/sf".to_string()).into();
        assert_eq!(error.code, ErrorCode::EngineError);
        assert!(!error.message.contains("/home/someone"));
        let error: RequestError =
            openply_engine::EngineError::Spawn("C:\\Users\\someone\\sf.exe: denied".to_string())
                .into();
        assert!(!error.message.contains("someone"));
    }
}
