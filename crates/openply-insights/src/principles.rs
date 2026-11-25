//! Recurring principle patterns: the eight per-move principles (`openply-principles`) summed over
//! the archive owner's games.
//!
//! Everything here is descriptive. A row counts the moves where a principle was checked
//! (observations) and the moves that broke it (violations); the rate is violations per
//! observation. There is no population baseline: a row is called a weakness or a strength only
//! from the owner's own counts, only at 20 or more observations, and with documented fixed cut-offs.

use openply_core::{Color, Game, GameAnalysis};
use openply_principles::{PrincipleId, PrincipleResult, Severity, evaluate};

use crate::model::*;

/// A violation rate at or above this, over at least [`MIN_ESTABLISHED_N`] observations, is a
/// weakness.
pub const WEAKNESS_RATE: f64 = 0.20;
/// A violation rate at or below this, over at least [`MIN_ESTABLISHED_N`] observations, is a
/// strength.
pub const STRENGTH_RATE: f64 = 0.05;
/// Observations each half needs before a recent/previous comparison is shown.
pub const MIN_HALF_OBSERVATIONS: u32 = 10;
/// Smallest change of rate between the halves reported as improving or worsening.
pub const MIN_TREND_DELTA: f64 = 0.08;
/// Examples kept per principle.
pub const MAX_EXAMPLES: usize = 3;

/// The owner's results of one game, reduced to what the aggregation needs.
pub fn facts_for(game: &Game, analysis: &GameAnalysis, color: Color) -> Vec<PrincipleFacts> {
    let all = evaluate(game, analysis);
    all.side(color).iter().map(facts_of).collect()
}

fn facts_of(result: &PrincipleResult) -> PrincipleFacts {
    PrincipleFacts {
        id: result.id,
        observations: result.observations,
        violations: result
            .violations
            .iter()
            .map(|v| ViolationFacts {
                ply: v.ply,
                san: v.san.clone(),
                severity: v.severity,
                title: v.title.clone(),
                explanation: v.explanation.clone(),
                ep_loss: v.ep_loss,
            })
            .collect(),
    }
}

fn rate(violations: u32, observations: u32) -> Option<f64> {
    (observations > 0).then(|| f64::from(violations) / f64::from(observations))
}

struct Tally {
    observations: u32,
    violations: u32,
}

fn tally(games: &[(&GameFacts, &PrincipleFacts)]) -> Tally {
    Tally {
        observations: games.iter().map(|(_, p)| p.observations).sum(),
        violations: games.iter().map(|(_, p)| p.violations.len() as u32).sum(),
    }
}

/// One row per principle, in display order. Empty when no analysed game carries principle data.
/// `games` is newest first (the engine's order), which is what the halves rely on.
pub fn aggregate(games: &[GameFacts], reference_ms: Option<i64>) -> Vec<PrincipleInsight> {
    if games.iter().all(|g| g.principles.is_empty()) {
        return Vec::new();
    }
    PrincipleId::ALL
        .into_iter()
        .map(|id| row(id, games, reference_ms))
        .collect()
}

fn row(id: PrincipleId, games: &[GameFacts], reference_ms: Option<i64>) -> PrincipleInsight {
    // Games in which the principle was checked at least once, newest first.
    let seen: Vec<(&GameFacts, &PrincipleFacts)> = games
        .iter()
        .filter_map(|g| {
            let p = g.principles.iter().find(|p| p.id == id)?;
            (p.observations > 0).then_some((g, p))
        })
        .collect();
    let total = tally(&seen);
    let split = seen.len().div_ceil(2);
    let (recent_games, previous_games) = seen.split_at(split);
    let recent = tally(recent_games);
    let previous = tally(previous_games);

    let violation_rate = rate(total.violations, total.observations);
    let recent_rate = rate(recent.violations, recent.observations);
    let previous_rate = rate(previous.violations, previous.observations);

    let enough = total.observations >= MIN_ESTABLISHED_N;
    let kind = match violation_rate {
        Some(r) if enough && r >= WEAKNESS_RATE => Kind::Weakness,
        Some(r) if enough && r <= STRENGTH_RATE => Kind::Strength,
        _ => Kind::Observation,
    };
    let trend = match (recent_rate, previous_rate) {
        (Some(now), Some(before))
            if recent.observations >= MIN_HALF_OBSERVATIONS
                && previous.observations >= MIN_HALF_OBSERVATIONS =>
        {
            Some(if before - now >= MIN_TREND_DELTA {
                Trend::Improving
            } else if now - before >= MIN_TREND_DELTA {
                Trend::Worsening
            } else {
                Trend::Steady
            })
        }
        _ => None,
    };

    let newest = seen.iter().filter_map(|(g, _)| g.started_at).max();
    let resolved = previous.observations >= MIN_ESTABLISHED_N
        && previous_rate.is_some_and(|r| r >= WEAKNESS_RATE)
        && recent.observations >= MIN_HALF_OBSERVATIONS
        && recent_rate.is_some_and(|r| r <= WEAKNESS_RATE / 2.0);
    let status = if resolved {
        Status::Resolved
    } else if !seen.is_empty()
        && let (Some(last), Some(reference)) = (newest, reference_ms)
        && reference - last > STALE_AFTER_MS
    {
        Status::Stale
    } else if enough {
        Status::Established
    } else {
        Status::Emerging
    };

    PrincipleInsight {
        id,
        label: id.label().to_string(),
        phase: id.phase(),
        rule: id.rule().to_string(),
        games: seen.len() as u32,
        observations: total.observations,
        violations: total.violations,
        games_with_violations: seen
            .iter()
            .filter(|(_, p)| !p.violations.is_empty())
            .count() as u32,
        violation_rate,
        recent_rate,
        previous_rate,
        recent_observations: recent.observations,
        previous_observations: previous.observations,
        kind,
        trend,
        status,
        examples: examples(&seen),
    }
}

/// The most telling violations, one per game: serious before lesson, then the larger loss, then
/// the newer game.
fn examples(seen: &[(&GameFacts, &PrincipleFacts)]) -> Vec<PrincipleExample> {
    let mut picks: Vec<(&GameFacts, &ViolationFacts)> = seen
        .iter()
        .filter_map(|(g, p)| {
            p.violations
                .iter()
                .min_by(|a, b| {
                    severity_rank(a.severity)
                        .cmp(&severity_rank(b.severity))
                        .then(b.ep_loss.total_cmp(&a.ep_loss))
                        .then(a.ply.cmp(&b.ply))
                })
                .map(|v| (*g, v))
        })
        .collect();
    picks.sort_by(|(ga, a), (gb, b)| {
        severity_rank(a.severity)
            .cmp(&severity_rank(b.severity))
            .then(b.ep_loss.total_cmp(&a.ep_loss))
            .then(gb.started_at.cmp(&ga.started_at))
            .then(ga.id.cmp(&gb.id))
    });
    picks
        .into_iter()
        .take(MAX_EXAMPLES)
        .map(|(g, v)| PrincipleExample {
            game_id: g.id.clone(),
            ply: v.ply,
            san: v.san.clone(),
            title: v.title.clone(),
            explanation: v.explanation.clone(),
            started_at: g.started_at,
        })
        .collect()
}

fn severity_rank(severity: Severity) -> u8 {
    match severity {
        Severity::Serious => 0,
        Severity::Lesson => 1,
    }
}
