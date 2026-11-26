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

use crate::client::{CloudError, EvalSource, Lookup, Result, USER_AGENT, encode};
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
    http: reqwest::Client,
    limiter: Arc<RateLimiter>,
    gate: tokio::sync::Mutex<()>,
    clock: Arc<dyn Clock>,
}

impl CdbClient {
    pub fn new() -> CdbClient {
        CdbClient::with_base_url(DEFAULT_CDB_BASE_URL)
    }

    pub fn with_base_url(base: &str) -> CdbClient {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .timeout(Duration::from_secs(20))
            .build()
            .unwrap_or_default();
        CdbClient {
            base: base.trim_end_matches('/').to_string(),
            http,
            limiter: Arc::new(RateLimiter::new(RatePolicy::default())),
            gate: tokio::sync::Mutex::new(()),
            clock: Arc::new(SystemClock),
        }
    }

    pub fn with_policy(mut self, policy: RatePolicy) -> CdbClient {
        self.limiter = Arc::new(RateLimiter::new(policy));
        self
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
        let _gate = self.gate.lock().await;
        let wait = self.limiter.wait_for(self.clock.now_ms());
        if wait > 0 {
            tokio::time::sleep(Duration::from_millis(u64::try_from(wait).unwrap_or(60_000))).await;
        }
        self.limiter.record_request(self.clock.now_ms());
        let response = self
            .http
            .get(self.lookup_url(action, fen))
            .header(ACCEPT, "application/json")
            .send()
            .await
            .map_err(|error| CloudError::Network(format!("chessdb.cn: {error}")))?;
        let status = response.status().as_u16();
        self.limiter.record_response(self.clock.now_ms(), status);
        match status {
            200 => {
                let body = response
                    .text()
                    .await
                    .map_err(|error| CloudError::Network(format!("chessdb.cn: {error}")))?;
                serde_json::from_str(&body).map_err(|error| {
                    CloudError::Format(format!("chessdb.cn {action}: {error}: {body}"))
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
        if response.status == "unknown" {
            return Ok(Lookup::Miss);
        }
        if response.status != "ok" {
            return Ok(Lookup::Miss);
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
        let side_to_move = if score.abs() >= 24_999 {
            Score::Mate(score.signum())
        } else {
            Score::Cp(score)
        };
        let white = if fen.split_whitespace().nth(1) == Some("b") {
            side_to_move.negate()
        } else {
            side_to_move
        };
        let (cp, mate) = match white {
            Score::Cp(cp) => (Some(cp), None),
            Score::Mate(mate) => (None, Some(mate)),
        };
        Ok(Lookup::Hit(CloudEval {
            fen: fen.to_string(),
            knodes: 0,
            depth,
            pvs: vec![CloudPv {
                moves: response.pv.join(" "),
                cp,
                mate,
            }],
            source: Some(Backend::Cdb),
        }))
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
