//! Opt-in Lichess Syzygy access and exact endgame move judging.
//!
//! Network policy follows <https://lichess.org/api>: one request at a time, an identifying
//! User-Agent, and no request for at least sixty seconds after HTTP 429. Callers never wait for that
//! pause: they get an error and go on without the tablebase. The endpoint and backoff are injectable
//! so the normal test suite uses loopback fixtures and never accesses the network.

use std::time::{Duration, Instant};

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
    /// Lichess reports DTM in plies. `None` when a distance is unknown or the results differ.
    pub dtm_cost: Option<i32>,
    /// Extra DTZ plies compared with the fastest tablebase-equivalent move.
    pub dtz_cost: Option<i32>,
    pub feedback: String,
}

pub struct TablebaseClient {
    http: reqwest::Client,
    endpoint: String,
    backoff: Duration,
    /// Lichess explicitly permits only one request at a time. Holds the end of the pause it asked
    /// for with its last HTTP 429.
    paused_until: Mutex<Option<Instant>>,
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
            // A hung request would hold up every later one.
            .connect_timeout(Duration::from_secs(5))
            .timeout(Duration::from_secs(10))
            .build()
            .map_err(|error| PracticeError::Tablebase(error.to_string()))?;
        Ok(TablebaseClient {
            http,
            endpoint: endpoint.into(),
            backoff,
            paused_until: Mutex::new(None),
        })
    }

    pub async fn fetch(&self, fen: &str) -> Result<TablebaseResponse, PracticeError> {
        if fen.trim().is_empty() {
            return Err(PracticeError::Invalid("a FEN is required".to_string()));
        }
        let mut endpoint = reqwest::Url::parse(&self.endpoint)
            .map_err(|error| PracticeError::Tablebase(error.to_string()))?;
        endpoint.query_pairs_mut().append_pair("fen", fen);
        let limited =
            || PracticeError::Tablebase("Lichess tablebase rate limit (HTTP 429)".to_string());
        let mut paused_until = self.paused_until.lock().await;
        if paused_until.is_some_and(|until| Instant::now() < until) {
            return Err(limited());
        }
        let response = self
            .http
            .get(endpoint)
            .send()
            .await
            .map_err(|error| PracticeError::Tablebase(error.to_string()))?;
        let status = response.status();
        if status == reqwest::StatusCode::TOO_MANY_REQUESTS {
            let asked = response
                .headers()
                .get(reqwest::header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()?.trim().parse().ok())
                .map(Duration::from_secs)
                .unwrap_or_default();
            *paused_until = Instant::now().checked_add(asked.max(self.backoff));
            return Err(limited());
        }
        if !status.is_success() {
            return Err(PracticeError::Tablebase(format!(
                "Lichess tablebase returned HTTP {status}"
            )));
        }
        response
            .json::<TablebaseResponse>()
            .await
            .map_err(|error| PracticeError::Tablebase(error.to_string()))
    }
}

fn magnitude(value: i32) -> i64 {
    i64::from(value).abs()
}

/// Plies to mate after this move, if the tablebase knows them.
fn plies_to_mate(candidate: &TablebaseMove) -> Option<i64> {
    if candidate.checkmate {
        return Some(0);
    }
    candidate.dtm.map(magnitude)
}

/// How good a move is for the player who makes it, or `None` when the result is not certain. The
/// category of a move belongs to the side to move after it, the opponent, so `loss` is a win here.
/// The three results in the middle are all draws under the 50-move rule.
fn result_rank(candidate: &TablebaseMove) -> Option<u8> {
    if candidate.checkmate {
        return Some(4);
    }
    match candidate.category.as_str() {
        "loss" => Some(4),
        "blessed-loss" => Some(3),
        "draw" => Some(2),
        "cursed-win" => Some(1),
        "win" => Some(0),
        _ => None,
    }
}

/// The best of these moves: the better result first, then the fastest win or the longest defence.
/// Mates are compared by DTM only when every move with that result has one. Otherwise all of them
/// are compared by DTZ, and a move without a known distance comes last.
fn best_of<'a>(candidates: impl Iterator<Item = &'a TablebaseMove>) -> Option<&'a TablebaseMove> {
    let ranked: Vec<_> = candidates
        .filter_map(|candidate| Some((result_rank(candidate)?, candidate)))
        .collect();
    let rank = ranked.iter().map(|(rank, _)| *rank).max()?;
    let mut tied: Vec<_> = ranked
        .into_iter()
        .filter(|(candidate, _)| *candidate == rank)
        .map(|(_, candidate)| candidate)
        .collect();
    if rank == 2 {
        // Plain draws have no distance to compare; keep the order of the tablebase.
        return tied.first().copied();
    }
    let by_mate = tied.iter().all(|mv| plies_to_mate(mv).is_some());
    let distance = |mv: &TablebaseMove| match plies_to_mate(mv) {
        Some(plies) if by_mate || mv.checkmate => Some(plies),
        _ => mv.dtz.map(magnitude),
    };
    tied.sort_by_key(|mv| {
        let key = |plies: Option<i64>| match plies {
            Some(plies) if rank > 2 => (0, plies),
            Some(plies) => (0, -plies),
            None => (1, 0),
        };
        (key(distance(mv)), key(mv.dtz.map(magnitude)), &mv.uci)
    });
    tied.first().copied()
}

/// Choose the side-to-move's best move: keep the result, resist as long as possible in a lost
/// position and convert as fast as possible in a won one.
pub fn best_defence(response: &TablebaseResponse) -> Option<&TablebaseMove> {
    let wanted = match response.category.as_str() {
        "loss" => 0..=0,
        "draw" | "blessed-loss" | "cursed-win" => 1..=3,
        _ => 4..=4,
    };
    best_of(
        response
            .moves
            .iter()
            .filter(|candidate| result_rank(candidate).is_some_and(|rank| wanted.contains(&rank))),
    )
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
                    && candidate.dtm.is_some_and(|dtm| magnitude(dtm) <= max_plies))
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
    let best = best_of(
        before
            .moves
            .iter()
            .filter(|candidate| keeps_goal(candidate, goal)),
    );
    // A cost compares two known distances to the same result, and is unknown otherwise.
    let cost = |distance: fn(&TablebaseMove) -> Option<i64>| {
        let best = best.filter(|best| result_rank(best) == result_rank(played))?;
        let extra = distance(played)? - distance(best)?;
        Some(extra.clamp(0, i64::from(i32::MAX)) as i32)
    };
    // Without a mate distance for every move of that result, the best one was chosen by DTZ. Its own
    // mate may be further away than another's, so it is no measure of the fastest win.
    let by_mate = best.is_some_and(|best| {
        best.checkmate
            || before
                .moves
                .iter()
                .filter(|mv| keeps_goal(mv, goal) && result_rank(mv) == result_rank(best))
                .all(|mv| plies_to_mate(mv).is_some())
    });
    let dtm_cost = cost(plies_to_mate).filter(|_| by_mate);
    let dtz_cost = cost(|candidate| candidate.dtz.map(magnitude));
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
            (Goal::Win | Goal::MateIn(_), Some(cost)) if cost > 0 => {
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
