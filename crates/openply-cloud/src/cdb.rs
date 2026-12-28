//! Read-only chessdb.cn (CDB) cache lookups.
//!
//! `querypv` is the seed source because it reports the real search depth. `queryall` is available
//! for callers that need the known-move list, but its response has no depth and is never promoted
//! into an analysis seed. Scores from both endpoints are already from the side to move; the shared
//! cache representation stores White-POV scores, as Lichess does, so the normal conversion applies
//! exactly once. `learn=0` keeps lookups read-only and never queues a position for public analysis.

use std::sync::Arc;
use std::time::Duration;

use reqwest::header::ACCEPT;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::client::{
    CloudError, EvalSource, Lookup, Result, encode, excerpt, http_client, read_body, retry_after_ms,
};
use crate::eval::{CloudEval, CloudPv};
use crate::throttle::{Clock, RateLimiter, RatePolicy, SystemClock};
use openply_core::{Backend, Score};

pub const DEFAULT_CDB_BASE_URL: &str = "https://www.chessdb.cn";

#[derive(Debug, Deserialize)]
struct PvResponse {
    status: String,
    #[serde(default)]
    score: Option<i32>,
    #[serde(default)]
    depth: Option<u32>,
    #[serde(default)]
    pv: Vec<String>,
}

/// One known move from `queryall`. CDB reports no search depth for this endpoint.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CdbMove {
    pub uci: String,
    #[serde(default)]
    pub san: String,
    pub score: i32,
}

/// The `queryall` response. `depth` stays `None`: inventing one would poison grading provenance.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CdbAll {
    pub status: String,
    #[serde(default)]
    pub moves: Vec<CdbMove>,
    #[serde(default, skip_deserializing)]
    pub depth: Option<u32>,
}

pub struct CdbClient {
    base: String,
    http: std::result::Result<reqwest::Client, String>,
    limiter: Arc<RateLimiter>,
    gate: tokio::sync::Mutex<()>,
    clock: Arc<dyn Clock>,
}

impl CdbClient {
    pub fn new() -> CdbClient {
        CdbClient::with_base_url(DEFAULT_CDB_BASE_URL)
    }

    pub fn with_base_url(base: &str) -> CdbClient {
        CdbClient {
            base: base.trim_end_matches('/').to_string(),
            http: http_client(),
            limiter: Arc::new(RateLimiter::new(RatePolicy::default())),
            gate: tokio::sync::Mutex::new(()),
            clock: Arc::new(SystemClock),
        }
    }

    pub fn with_policy(mut self, policy: RatePolicy) -> CdbClient {
        self.limiter = Arc::new(RateLimiter::new(policy));
        self
    }

    /// Replace the clock the limiter reads (tests use a [`crate::throttle::ManualClock`]).
    pub fn with_clock(mut self, clock: Arc<dyn Clock>) -> CdbClient {
        self.clock = clock;
        self
    }

    pub fn limiter(&self) -> &RateLimiter {
        &self.limiter
    }

    pub fn lookup_url(&self, action: &str, fen: &str) -> String {
        format!(
            "{}/cdb.php?action={}&board={}&json=1&learn=0",
            self.base,
            action,
            encode(fen)
        )
    }

    async fn request<T: DeserializeOwned>(&self, action: &str, fen: &str) -> Result<T> {
        let http = self
            .http
            .as_ref()
            .map_err(|error| CloudError::Network(error.clone()))?;
        let _gate = self.gate.lock().await;
        let wait = self.limiter.wait_for(self.clock.now_ms());
        if wait > 0 {
            tokio::time::sleep(Duration::from_millis(u64::try_from(wait).unwrap_or(60_000))).await;
        }
        self.limiter.record_request(self.clock.now_ms());
        let response = match http
            .get(self.lookup_url(action, fen))
            .header(ACCEPT, "application/json")
            .send()
            .await
        {
            Ok(response) => response,
            Err(error) => {
                self.limiter.record_failure(self.clock.now_ms());
                return Err(CloudError::Network(format!("chessdb.cn: {error}")));
            }
        };
        let status = response.status().as_u16();
        let retry_after = retry_after_ms(response.headers());
        self.limiter
            .record_response_with_retry_after(self.clock.now_ms(), status, retry_after);
        match status {
            200 => {
                let body = match read_body(response, "chessdb.cn").await {
                    Ok(body) => body,
                    Err(CloudError::Network(message)) => {
                        self.limiter.record_failure(self.clock.now_ms());
                        return Err(CloudError::Network(message));
                    }
                    Err(error) => return Err(error),
                };
                serde_json::from_str(&body).map_err(|error| {
                    CloudError::Format(format!(
                        "chessdb.cn {action}: {error} (body of {} bytes: {})",
                        body.len(),
                        excerpt(&body)
                    ))
                })
            }
            429 => Err(CloudError::CdbRateLimited),
            other => Err(CloudError::CdbHttp { status: other }),
        }
    }

    /// All known moves and their side-to-move scores. This is not an analysis seed: no depth is
    /// reported by CDB for this endpoint.
    pub async fn queryall(&self, fen: &str) -> Result<CdbAll> {
        self.request("queryall", fen).await
    }

    pub async fn lookup(&self, fen: &str, _multipv: u16) -> Result<Lookup> {
        let response: PvResponse = self.request("querypv", fen).await?;
        match response.status.as_str() {
            "ok" => {}
            // Documented misses from chessdb.cn: position absent ("unknown") or no move available
            // ("nobestmove"). Any other status (e.g. "invalid board", server error) is an error
            // and must not be cached as a 30-day miss.
            "unknown" | "nobestmove" => return Ok(Lookup::Miss),
            status => {
                return Err(CloudError::Format(format!(
                    "chessdb.cn querypv answered status {status:?}"
                )));
            }
        }
        let score = response.score.ok_or_else(|| {
            CloudError::Format("chessdb.cn querypv returned no score".to_string())
        })?;
        let depth = response.depth.filter(|depth| *depth > 0).ok_or_else(|| {
            CloudError::Format("chessdb.cn querypv returned no real depth".to_string())
        })?;
        if response.pv.is_empty() {
            return Err(CloudError::Format(
                "chessdb.cn querypv returned no principal variation".to_string(),
            ));
        }
        let side_to_move = side_to_move_score(score);
        let white = if fen.split_whitespace().nth(1) == Some("b") {
            side_to_move.negate()
        } else {
            side_to_move
        };
        let (cp, mate) = match white {
            Score::Cp(cp) => (Some(cp), None),
            Score::Mate(mate) => (None, Some(mate)),
        };
        let eval = CloudEval {
            fen: fen.to_string(),
            knodes: 0,
            depth,
            pvs: vec![CloudPv {
                moves: response.pv.join(" "),
                cp,
                mate,
            }],
            source: Some(Backend::Cdb),
        };
        // Remote data: only a playable PV is cached or used.
        Ok(Lookup::Hit(eval.checked(fen).map_err(|error| {
            CloudError::Format(format!("chessdb.cn querypv: {error}"))
        })?))
    }
}

/// Scores at or above this magnitude are CDB's mate sentinels: `30000 - plies to mate`, from the
/// side to move (`29999` is mate with the next move, as the recorded `…Qh4#` answer shows).
const CDB_MATE: i32 = 30_000;
/// Mates further away than this many plies are not encoded as mates by CDB.
const CDB_MATE_HORIZON: i32 = 1_000;
/// Magnitude from which CDB reports a decided result that is not a mate distance (tablebase
/// wins and other sentinels below the mate band).
const CDB_DECIDED: i32 = 20_000;

/// A CDB score (side to move) as a domain score, mate distance preserved.
///
/// * `±(30000 - p)` with `p` plies to mate becomes a mate in moves: the side to move mates in
///   `(p + 1) / 2` moves, or is mated in `p / 2` moves (UCI's convention, at least 1);
/// * any other score at or above 20000 is a decided result without a mate distance, kept as a
///   large centipawn score rather than an invented mate;
/// * everything else is centipawns.
fn side_to_move_score(score: i32) -> Score {
    let magnitude = score.saturating_abs();
    if magnitude <= CDB_MATE && magnitude > CDB_MATE - CDB_MATE_HORIZON {
        let plies = CDB_MATE - magnitude;
        if score > 0 {
            Score::Mate(((plies + 1) / 2).max(1))
        } else {
            Score::Mate(-(plies / 2).max(1))
        }
    } else if magnitude >= CDB_DECIDED {
        Score::Cp(score.clamp(-CDB_DECIDED, CDB_DECIDED))
    } else {
        Score::Cp(score)
    }
}

impl Default for CdbClient {
    fn default() -> CdbClient {
        CdbClient::new()
    }
}

impl EvalSource for CdbClient {
    fn lookup<'a>(
        &'a self,
        fen: &'a str,
        _multipv: u16,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<Lookup>> + Send + 'a>> {
        Box::pin(CdbClient::lookup(self, fen, _multipv))
    }

    fn wait_ms(&self) -> i64 {
        self.limiter.wait_for(self.clock.now_ms())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mate_sentinels_keep_their_distance() {
        assert_eq!(side_to_move_score(29_999), Score::Mate(1));
        assert_eq!(side_to_move_score(29_997), Score::Mate(2));
        assert_eq!(side_to_move_score(29_977), Score::Mate(12));
        assert_eq!(side_to_move_score(-29_998), Score::Mate(-1));
        assert_eq!(side_to_move_score(-29_976), Score::Mate(-12));
        assert_eq!(side_to_move_score(-30_000), Score::Mate(-1));
    }

    #[test]
    fn other_decided_scores_are_not_invented_mates() {
        assert_eq!(side_to_move_score(25_000), Score::Cp(20_000));
        assert_eq!(side_to_move_score(-24_999), Score::Cp(-20_000));
        assert_eq!(side_to_move_score(35), Score::Cp(35));
        assert_eq!(side_to_move_score(i32::MIN), Score::Cp(-20_000));
    }
}
