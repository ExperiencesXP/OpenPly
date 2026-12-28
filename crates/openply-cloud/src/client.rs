//! The `/api/cloud-eval` client: one request at a time, spaced, with an identifying User-Agent.
//!
//! Rules taken from the Lichess API introduction and honoured here:
//!
//! * every request names the app, its repository and (through the repository) a contact:
//!   `OpenPly/<version> (+https://github.com/ExperiencesXP/OpenPly)`;
//! * "only make one request at a time": a [`tokio::sync::Mutex`] is held around the whole
//!   request/response, so two lookups can never be in flight, whatever the caller does;
//! * a 429 pauses lookups for at least a minute ([`crate::throttle`]);
//! * a position that is not in the database is a 404 and is reported as [`Lookup::Miss`], not as an
//!   error: it is the normal case for anything outside the opening.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::ACCEPT;
use serde::Deserialize;

use crate::eval::CloudEval;
use crate::throttle::{Clock, RateLimiter, RatePolicy, SystemClock};

/// Lichess API root.
pub const DEFAULT_BASE_URL: &str = "https://lichess.org";

/// User agent for every request, as the Lichess API asks for.
pub const USER_AGENT: &str = concat!(
    "OpenPly/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/ExperiencesXP/OpenPly)"
);

/// Widest `multiPv` the server serves (larger values are clamped to this by Lichess itself).
pub const MAX_MULTIPV: u16 = 5;

/// Largest response body read from a cloud provider. A real answer is a few kilobytes (five PVs
/// of a few dozen moves); anything bigger is refused rather than buffered.
pub const MAX_BODY_BYTES: usize = 256 * 1024;

/// Total time one request may take, connection to last byte.
pub(crate) const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// The HTTP client every provider uses: identifying User-Agent and a request timeout. If the
/// client cannot be built (no TLS backend, for instance) the error is kept and every lookup fails
/// with it, instead of falling back to a client with neither.
pub(crate) fn http_client() -> std::result::Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(REQUEST_TIMEOUT)
        .build()
        .map_err(|error| {
            tracing::error!(%error, "the cloud-eval HTTP client could not be built");
            format!("the HTTP client could not be built: {error}")
        })
}

/// Reads a response body of at most [`MAX_BODY_BYTES`], as text.
pub(crate) async fn read_body(mut response: reqwest::Response, provider: &str) -> Result<String> {
    if response
        .content_length()
        .is_some_and(|length| length > MAX_BODY_BYTES as u64)
    {
        return Err(CloudError::Format(format!(
            "{provider} answered more than {MAX_BODY_BYTES} bytes"
        )));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| CloudError::Network(format!("{provider}: {error}")))?
    {
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            return Err(CloudError::Format(format!(
                "{provider} answered more than {MAX_BODY_BYTES} bytes"
            )));
        }
        body.extend_from_slice(&chunk);
    }
    Ok(String::from_utf8_lossy(&body).into_owned())
}

/// Parse a numeric `Retry-After` header (whole delay seconds) into milliseconds.
/// Non-numeric values (such as HTTP-date strings or negative numbers) return `None`.
pub(crate) fn retry_after_ms(headers: &reqwest::header::HeaderMap) -> Option<i64> {
    let raw = headers
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?
        .trim();
    let secs: u64 = raw.parse().ok()?;
    let ms = secs.saturating_mul(1_000);
    Some(i64::try_from(ms).unwrap_or(i64::MAX))
}

/// A short, single-line excerpt of a body for a log line or an error message (never the whole
/// answer).
pub(crate) fn excerpt(body: &str) -> String {
    const LIMIT: usize = 120;
    let flat: String = body
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(LIMIT)
        .collect();
    if body.chars().count() > LIMIT {
        format!("{flat}…")
    } else {
        flat
    }
}

/// What one lookup found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lookup {
    /// The position is in Lichess's cloud database.
    Hit(CloudEval),
    /// HTTP 404: nobody has analysed this position on lichess.org yet.
    Miss,
}

#[derive(Debug, thiserror::Error)]
pub enum CloudError {
    #[error("cloud eval request failed: {0}")]
    Network(String),
    #[error("lichess.org answered {status} for the cloud eval request")]
    Http { status: u16 },
    #[error("lichess.org rate limited cloud lookups; lookups are paused")]
    RateLimited,
    #[error("chessdb.cn answered {status} for the cloud eval request")]
    CdbHttp { status: u16 },
    #[error("chessdb.cn rate limited cloud lookups; lookups are paused")]
    CdbRateLimited,
    #[error("could not read the cloud eval answer: {0}")]
    Format(String),
}

pub type Result<T> = std::result::Result<T, CloudError>;

/// The shape of the 404 body (`{"error": "No cloud evaluation available for that position"}`).
#[derive(Debug, Deserialize)]
struct ErrorBody {
    #[serde(default)]
    #[allow(dead_code)]
    error: Option<String>,
}

/// Async access to one position's cloud eval. A trait so the seeding logic can be tested without
/// HTTP; [`CloudClient`] is the real implementation.
pub trait EvalSource: Send + Sync {
    fn lookup<'a>(
        &'a self,
        fen: &'a str,
        multipv: u16,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Lookup>> + Send + 'a>>;

    /// How long a request issued right now would have to wait before it is sent. A source with no
    /// pacing of its own answers 0. The seeder asks this so a 429 pause skips lookups instead of
    /// sleeping through them while local analysis waits.
    fn wait_ms(&self) -> i64 {
        0
    }
}

pub struct CloudClient {
    base: String,
    http: std::result::Result<reqwest::Client, String>,
    limiter: Arc<RateLimiter>,
    /// Held for the whole request: the "one at a time" rule.
    gate: tokio::sync::Mutex<()>,
    clock: Arc<dyn Clock>,
}

impl CloudClient {
    pub fn new() -> CloudClient {
        CloudClient::with_base_url(DEFAULT_BASE_URL)
    }

    /// Point the client at another root (the fixture server in tests).
    pub fn with_base_url(base: &str) -> CloudClient {
        CloudClient {
            base: base.trim_end_matches('/').to_string(),
            http: http_client(),
            limiter: Arc::new(RateLimiter::new(RatePolicy::default())),
            gate: tokio::sync::Mutex::new(()),
            clock: Arc::new(SystemClock),
        }
    }

    /// Replace the pacing policy (tests use [`RatePolicy::immediate`]; the app keeps the default).
    pub fn with_policy(mut self, policy: RatePolicy) -> CloudClient {
        self.limiter = Arc::new(RateLimiter::new(policy));
        self
    }

    /// Replace the clock the limiter reads (tests use a [`crate::throttle::ManualClock`]).
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> CloudClient {
        self.clock = clock;
        self
    }

    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub fn limiter(&self) -> &RateLimiter {
        &self.limiter
    }

    /// The URL one lookup asks for. `fen` is percent-encoded by the HTTP client's query builder, so
    /// spaces in the FEN survive.
    pub fn lookup_url(&self, fen: &str, multipv: u16) -> String {
        format!(
            "{}/api/cloud-eval?fen={}&multiPv={}",
            self.base,
            encode(fen),
            multipv.clamp(1, MAX_MULTIPV)
        )
    }

    /// Look one position up, waiting for the rate limiter first. Never runs two requests at once.
    pub async fn lookup(&self, fen: &str, multipv: u16) -> Result<Lookup> {
        let http = self
            .http
            .as_ref()
            .map_err(|error| CloudError::Network(error.clone()))?;
        // One at a time, process-wide: the guard lives until the response is read.
        let _gate = self.gate.lock().await;
        let wait = self.limiter.wait_for(self.clock.now_ms());
        if wait > 0 {
            tokio::time::sleep(Duration::from_millis(u64::try_from(wait).unwrap_or(60_000))).await;
        }
        self.limiter.record_request(self.clock.now_ms());

        let url = self.lookup_url(fen, multipv);
        let response = match http
            .get(&url)
            .header(ACCEPT, "application/json")
            .send()
            .await
        {
            Ok(response) => response,
            Err(error) => {
                self.limiter.record_failure(self.clock.now_ms());
                return Err(CloudError::Network(error.to_string()));
            }
        };
        let status = response.status().as_u16();
        let retry_after = retry_after_ms(response.headers());
        self.limiter
            .record_response_with_retry_after(self.clock.now_ms(), status, retry_after);

        match status {
            200 => {
                let body = match read_body(response, "lichess.org").await {
                    Ok(body) => body,
                    Err(CloudError::Network(message)) => {
                        self.limiter.record_failure(self.clock.now_ms());
                        return Err(CloudError::Network(message));
                    }
                    Err(error) => return Err(error),
                };
                let eval: CloudEval = serde_json::from_str(&body).map_err(|error| {
                    CloudError::Format(format!(
                        "{error} (body of {} bytes: {})",
                        body.len(),
                        excerpt(&body)
                    ))
                })?;
                // Remote data: it must describe the position asked for, with playable moves,
                // before it is cached or used.
                let eval = eval.checked(fen).map_err(CloudError::Format)?;
                Ok(Lookup::Hit(eval))
            }
            // Not in the database. The body is `{"error": …}`; read it so a truncated answer still
            // leaves the stream in a sane state, but the answer is the miss either way.
            404 => {
                let body = read_body(response, "lichess.org").await.unwrap_or_default();
                if serde_json::from_str::<ErrorBody>(&body).is_err() {
                    tracing::debug!(
                        body = %excerpt(&body),
                        "cloud eval 404 without the usual body"
                    );
                }
                Ok(Lookup::Miss)
            }
            429 => Err(CloudError::RateLimited),
            other => Err(CloudError::Http { status: other }),
        }
    }
}

impl Default for CloudClient {
    fn default() -> CloudClient {
        CloudClient::new()
    }
}

impl EvalSource for CloudClient {
    fn lookup<'a>(
        &'a self,
        fen: &'a str,
        multipv: u16,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Lookup>> + Send + 'a>> {
        Box::pin(CloudClient::lookup(self, fen, multipv))
    }

    fn wait_ms(&self) -> i64 {
        self.limiter.wait_for(self.clock.now_ms())
    }
}

/// Percent-encode a FEN for a query string: everything but the FEN's own safe characters.
pub fn encode(fen: &str) -> String {
    let mut out = String::with_capacity(fen.len() + 8);
    for byte in fen.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' | b'/' => {
                out.push(char::from(byte));
            }
            other => out.push_str(&format!("%{other:02X}")),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_user_agent_names_the_app_and_the_repository() {
        assert!(USER_AGENT.starts_with("OpenPly/"));
        assert!(USER_AGENT.contains("github.com/ExperiencesXP/OpenPly"));
    }

    #[test]
    fn the_lookup_url_encodes_the_fen() {
        let client = CloudClient::new();
        assert_eq!(
            client.lookup_url(
                "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1",
                3
            ),
            "https://lichess.org/api/cloud-eval?fen=rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR%20b%20KQkq%20-%200%201&multiPv=3"
        );
    }

    #[test]
    fn multipv_is_kept_inside_the_servers_range() {
        let client = CloudClient::with_base_url("http://127.0.0.1:1/");
        assert!(client.lookup_url("x", 0).ends_with("multiPv=1"));
        assert!(client.lookup_url("x", 9).ends_with("multiPv=5"));
        assert_eq!(client.base_url(), "http://127.0.0.1:1");
    }

    #[test]
    fn the_default_limiter_is_the_polite_one() {
        let limiter = CloudClient::new().limiter().policy();
        assert_eq!(limiter.min_interval_ms, 1_000);
        assert_eq!(limiter.backoff_ms, 60_000);
    }

    #[test]
    fn a_rate_limited_error_says_what_happened() {
        assert_eq!(
            CloudError::RateLimited.to_string(),
            "lichess.org rate limited cloud lookups; lookups are paused"
        );
        assert_eq!(
            CloudError::Http { status: 500 }.to_string(),
            "lichess.org answered 500 for the cloud eval request"
        );
    }

    #[tokio::test]
    async fn missing_http_client_fails_without_counting_a_request() {
        let clock = Arc::new(crate::throttle::ManualClock::new(1_000));
        let client = CloudClient {
            base: DEFAULT_BASE_URL.to_string(),
            http: Err("no tls backend".to_string()),
            limiter: Arc::new(RateLimiter::new(RatePolicy::default())),
            gate: tokio::sync::Mutex::new(()),
            clock: clock.clone(),
        };
        let err = client
            .lookup(openply_core::START_FEN, 1)
            .await
            .expect_err("missing http client must fail");
        assert!(matches!(err, CloudError::Network(_)), "{err:?}");
        assert_eq!(client.limiter().counts(), (0, 0));
        assert_eq!(client.limiter().wait_for(clock.now_ms()), 0);
    }

    #[test]
    fn parses_numeric_retry_after_header_only() {
        let mut headers = reqwest::header::HeaderMap::new();
        assert_eq!(retry_after_ms(&headers), None);

        headers.insert(reqwest::header::RETRY_AFTER, "120".parse().unwrap());
        assert_eq!(retry_after_ms(&headers), Some(120_000));

        headers.insert(reqwest::header::RETRY_AFTER, " -5 ".parse().unwrap());
        assert_eq!(retry_after_ms(&headers), None);

        headers.insert(
            reqwest::header::RETRY_AFTER,
            "Wed, 21 Oct 2026 07:28:00 GMT".parse().unwrap(),
        );
        assert_eq!(retry_after_ms(&headers), None);
    }
}
