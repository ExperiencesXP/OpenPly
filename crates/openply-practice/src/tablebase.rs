//! Opt-in Lichess Syzygy access and exact endgame move judging.
//!
//! Network policy follows <https://lichess.org/api>: one request at a time, an identifying
//! User-Agent, and a sixty-second backoff after HTTP 429. The endpoint and backoff are injectable
//! so the normal test suite uses loopback fixtures and never accesses the network.

use std::cmp::Ordering;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::lessons::Goal;

pub use crate::PracticeError;

pub const TABLEBASE_USER_AGENT: &str = "OpenPly/0.1.0 (+https://github.com/ExperiencesXP/OpenPly)";
pub const LICHESS_TABLEBASE_URL: &str = "https://tablebase.lichess.ovh/standard";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TablebaseMove {
    pub uci: String,
    pub san: String,
    pub category: String,
    pub dtm: Option<i32>,
    pub dtz: Option<i32>,
    #[serde(default)]
    pub checkmate: bool,
    #[serde(default)]
    pub zeroing: bool,
    #[serde(default)]
    pub stalemate: bool,
    #[serde(default)]
    pub insufficient_material: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TablebaseResponse {
    pub category: String,
    pub dtm: Option<i32>,
    pub dtz: Option<i32>,
    #[serde(default)]
    pub checkmate: bool,
    #[serde(default)]
    pub stalemate: bool,
    #[serde(default)]
    pub insufficient_material: bool,
    pub moves: Vec<TablebaseMove>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct MoveJudgement {
    pub uci: String,
    pub san: String,
    pub keeps_result: bool,
    pub best_uci: Option<String>,
    pub best_san: Option<String>,
    pub drawing_move: Option<String>,
    /// Extra plies (half-moves) to mate compared with the fastest tablebase-equivalent move.
    /// Lichess reports DTM in plies.
    pub dtm_cost: Option<i32>,
    /// Extra DTZ plies compared with the fastest tablebase-equivalent move.
    pub dtz_cost: Option<i32>,
    pub feedback: String,
}

pub struct TablebaseClient {
    http: reqwest::Client,
    endpoint: String,
    backoff: Duration,
    /// Lichess explicitly permits only one request at a time. The guard covers retries too.
    in_flight: Mutex<()>,
}

impl TablebaseClient {
    pub fn lichess() -> Result<TablebaseClient, PracticeError> {
        TablebaseClient::new(LICHESS_TABLEBASE_URL, Duration::from_secs(60))
    }

    pub fn new(
        endpoint: impl Into<String>,
        backoff: Duration,
    ) -> Result<TablebaseClient, PracticeError> {
        let http = reqwest::Client::builder()
            .user_agent(TABLEBASE_USER_AGENT)
            .build()
            .map_err(|error| PracticeError::Tablebase(error.to_string()))?;
        Ok(TablebaseClient {
            http,
            endpoint: endpoint.into(),
            backoff,
            in_flight: Mutex::new(()),
        })
    }

    pub async fn fetch(&self, fen: &str) -> Result<TablebaseResponse, PracticeError> {
        if fen.trim().is_empty() {
            return Err(PracticeError::Invalid("a FEN is required".to_string()));
        }
        let mut endpoint = reqwest::Url::parse(&self.endpoint)
            .map_err(|error| PracticeError::Tablebase(error.to_string()))?;
        endpoint.query_pairs_mut().append_pair("fen", fen);
        let _guard = self.in_flight.lock().await;
        let mut last_error = String::new();
        for attempt in 0..3 {
            let response = self
                .http
                .get(endpoint.clone())
                .send()
                .await
                .map_err(|error| PracticeError::Tablebase(error.to_string()))?;
            let status = response.status();
            if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                last_error = "Lichess tablebase rate limit (HTTP 429)".to_string();
                if attempt < 2 {
                    tokio::time::sleep(self.backoff).await;
                    continue;
                }
            }
            if !status.is_success() {
                return Err(PracticeError::Tablebase(format!(
                    "Lichess tablebase returned HTTP {status}"
                )));
            }
            return response
                .json::<TablebaseResponse>()
                .await
                .map_err(|error| PracticeError::Tablebase(error.to_string()));
        }
        Err(PracticeError::Tablebase(last_error))
    }
}

fn magnitude(value: Option<i32>) -> i64 {
    value.map(|value| i64::from(value).abs()).unwrap_or(0)
}

fn compare_resistance(a: &TablebaseMove, b: &TablebaseMove) -> Ordering {
    (magnitude(a.dtm), magnitude(a.dtz)).cmp(&(magnitude(b.dtm), magnitude(b.dtz)))
}

/// Choose the side-to-move's best defence. In a lost position every winning reply for the other
/// side is compared by DTM first and DTZ second, so the opponent resists as long as possible.
/// Drawn positions keep the draw; won positions use the fastest conversion.
pub fn best_defence(response: &TablebaseResponse) -> Option<&TablebaseMove> {
    match response.category.as_str() {
        "loss" | "blessed-loss" => response
            .moves
            .iter()
            .filter(|candidate| candidate.category == "win" || candidate.category == "cursed-win")
            .max_by(|a, b| compare_resistance(a, b).then_with(|| b.uci.cmp(&a.uci))),
        "draw" => response
            .moves
            .iter()
            .find(|candidate| candidate.category == "draw"),
        _ => response
            .moves
            .iter()
            .filter(|candidate| {
                candidate.category == "loss" || candidate.category == "blessed-loss"
            })
            .min_by(|a, b| compare_resistance(a, b).then_with(|| a.uci.cmp(&b.uci))),
    }
}

/// Categories that are a draw under the 50-move rule, from either side's point of view. This is
/// the app's convention everywhere else (`review_tools`, the UI's tablebase logic): a cursed win
/// or blessed loss cannot be converted before the 50-move rule draws it.
fn is_drawn(category: &str) -> bool {
    matches!(category, "draw" | "cursed-win" | "blessed-loss")
}

fn keeps_goal(candidate: &TablebaseMove, goal: Goal) -> bool {
    match goal {
        Goal::Win => candidate.checkmate || candidate.category == "loss",
        Goal::Draw => is_drawn(&candidate.category),
        Goal::MateIn(limit) => {
            // Lichess DTM counts plies. After the solver's move the opponent is to move, so a
            // mate in `limit` solver moves leaves the opponent mated within 2 * (limit - 1) plies
            // (0 plies, i.e. checkmate, for mate in one).
            let max_plies = 2 * (i64::from(limit) - 1).max(0);
            candidate.checkmate
                || (candidate.category == "loss"
                    && candidate
                        .dtm
                        .is_some_and(|dtm| magnitude(Some(dtm)) <= max_plies))
        }
    }
}

/// Judge by game-theoretic result first and by DTM/DTZ cost second. Tablebase move categories are
/// from the opponent's point of view after the played move, hence `loss` keeps the mover's win.
pub fn judge_move(
    before: &TablebaseResponse,
    uci: &str,
    goal: Goal,
) -> Result<MoveJudgement, PracticeError> {
    let played = before
        .moves
        .iter()
        .find(|candidate| candidate.uci == uci)
        .ok_or_else(|| PracticeError::Invalid(format!("{uci} is not a legal tablebase move")))?;
    let keeps_result = keeps_goal(played, goal);
    let best = before
        .moves
        .iter()
        .filter(|candidate| keeps_goal(candidate, goal))
        .min_by(|a, b| compare_resistance(a, b).then_with(|| a.uci.cmp(&b.uci)));
    let dtm_cost = best.map(|best| {
        (magnitude(played.dtm) - magnitude(best.dtm)).clamp(0, i64::from(i32::MAX)) as i32
    });
    let dtz_cost = best.map(|best| {
        (magnitude(played.dtz) - magnitude(best.dtz)).clamp(0, i64::from(i32::MAX)) as i32
    });
    let best_san = best.map(|candidate| candidate.san.clone());
    let drawing_move = is_drawn(&played.category).then(|| played.san.clone());
    let feedback = if keeps_result {
        match (goal, dtm_cost) {
            (Goal::Win | Goal::MateIn(_), Some(0)) => {
                format!(
                    "{} keeps the result and makes the fastest progress.",
                    played.san
                )
            }
            (_, Some(cost)) if cost > 0 => {
                // DTM is in plies; each extra solver move costs two of them.
                let moves = (cost + 1) / 2;
                let unit = if moves == 1 { "move" } else { "moves" };
                format!(
                    "{} keeps the result, but adds {moves} {unit} to the conversion.",
                    played.san
                )
            }
            _ => format!("{} keeps the required result.", played.san),
        }
    } else {
        let correction = best_san
            .as_deref()
            .map(|san| format!(" {san} keeps the required result."))
            .unwrap_or_default();
        match (goal, played.category.as_str()) {
            (Goal::Win | Goal::MateIn(_), category) if is_drawn(category) => format!(
                "{} throws away the win; it is only a draw.{correction}",
                played.san
            ),
            (Goal::MateIn(limit), "loss") => format!(
                "{} still wins, but not with mate in {limit}.{correction}",
                played.san
            ),
            (Goal::Win | Goal::MateIn(_), _) => {
                format!("{} loses the position.{correction}", played.san)
            }
            (Goal::Draw, _) => format!("{} throws away the draw.{correction}", played.san),
        }
    };
    Ok(MoveJudgement {
        uci: played.uci.clone(),
        san: played.san.clone(),
        keeps_result,
        best_uci: best.map(|candidate| candidate.uci.clone()),
        best_san,
        drawing_move,
        dtm_cost,
        dtz_cost,
        feedback,
    })
}
