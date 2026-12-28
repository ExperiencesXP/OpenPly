//! Time management: scrambles, losses on the clock, clock spent on book moves, and the
//! think-time profile per phase.

use openply_core::{MoveClass, Phase, Pressure, Speed};

use super::phases::{PHASES, phase_index};
use super::*;
use crate::stats::Sample;

fn scrambled(p: &PlyFacts) -> bool {
    matches!(p.pressure, Some(Pressure::Scramble | Pressure::Forced))
}

/// Correspondence and daily games have no live clock and never count as losses on time.
fn is_correspondence(g: &GameFacts) -> bool {
    g.correspondence || matches!(g.speed, Some(Speed::Daily | Speed::Correspondence))
}

/// Minimum timed moves in a game before its book-time share is meaningful.
const MIN_BOOK_TIME_MOVES: usize = 8;

/// Share of a single game's think time spent on book moves.
fn game_book_time_share(a: &AnalysisFacts) -> Option<f64> {
    let mut book = 0u64;
    let mut all = 0u64;
    let mut moves = 0usize;
    for p in &a.plies {
        if let Some(t) = p.think_ms {
            all += t;
            moves += 1;
            if p.class == MoveClass::Book {
                book += t;
            }
        }
    }
    (moves >= MIN_BOOK_TIME_MOVES && all > 0).then(|| book as f64 / all as f64)
}

/// Games in which the owner spent three or more moves in a scramble.
const SCRAMBLE_MOVES: usize = 3;

pub fn detect_scrambles(ctx: &Ctx<'_>) -> Option<Candidate> {
    let mut seg = Vec::new();
    let mut rest = Vec::new();
    let mut total = 0usize;
    for (gi, g) in ctx.games.iter().enumerate() {
        let (Some(a), Some(o)) = (&g.analysis, g.outcome) else {
            continue;
        };
        if a.plies.iter().all(|p| p.pressure.is_none()) {
            continue;
        }
        total += 1;
        if a.plies.iter().filter(|p| scrambled(p)).count() >= SCRAMBLE_MOVES {
            seg.push(Obs {
                game: gi,
                t: t_of(g),
                v: o.score(),
            });
        } else {
            rest.push(o.score());
        }
    }
    if seg.len() < 5 || rest.len() < 5 {
        return None;
    }
    let rest_sample = Sample::of(&rest)?;
    let share = seg.len() as f64 / total as f64;
    let spec = TestedSpec {
        id: "time:scramble:score".to_string(),
        family: Family::Time,
        unit: Unit::Share,
        n_unit: "games",
        seg,
        rest: Some(rest_sample),
        fixed_baseline: 0.0,
        binary: false,
        higher_is_better: true,
        min_effect: 0.12,
        impact_score: None,
        text: Box::new(move |ev| {
            match ev.kind {
            Kind::Strength => (
                "You do well in time scrambles".to_string(),
                format!(
                    "You were down to the last seconds in {} of {} games ({}) and scored {} there against {} in your other games.",
                    ev.n,
                    ev.n + rest_sample.n as u32,
                    pct(share),
                    pct(ev.value),
                    pct(ev.baseline)
                ),
                String::new(),
            ),
            _ => (
                "Time scrambles cost you games".to_string(),
                format!(
                    "In {} of {} games ({}) you played three or more moves in a scramble. You scored {} in those games against {} in the rest, {} lower.",
                    ev.n,
                    ev.n + rest_sample.n as u32,
                    pct(share),
                    pct(ev.value),
                    pct(ev.baseline),
                    pp(ev.effect)
                ),
                "Play faster in the first fifteen moves, where you know the ground, and keep the clock for the middlegame. Practise at a slightly faster time control until a scramble stops feeling like a crisis.".to_string(),
            ),
        }
        }),
    };
    let mut c = evaluate(spec, ctx)?;
    if c.claim.kind == Kind::Weakness {
        let s = share * (-c.claim.effect);
        c.claim.impact = Some(Impact {
            score_per_game: s,
            rating_points: stats::rating_points_for_score(s),
        });
    }
    Some(c)
}

/// "Lost on time" as a share of all non-correspondence losses, with the games where the
/// evaluation was still fine.
pub fn detect_flags(ctx: &Ctx<'_>) -> Option<Candidate> {
    let losses: Vec<usize> = ctx
        .games
        .iter()
        .enumerate()
        .filter(|(_, g)| g.outcome == Some(Outcome::Loss) && !is_correspondence(g))
        .map(|(i, _)| i)
        .collect();
    let flagged: Vec<usize> = losses
        .iter()
        .copied()
        .filter(|&i| ctx.games[i].lost_on_time)
        .collect();
    if flagged.len() < 5 {
        return None;
    }
    let share = flagged.len() as f64 / losses.len() as f64;
    if share < 0.2 {
        return None;
    }
    let mut equal: Vec<(usize, f64)> = Vec::new();
    let mut lost_points = 0.0;
    let mut n_analysed_flag = 0u32;
    for &i in &flagged {
        if let Some(last) = ctx.games[i].analysis.as_ref().and_then(|a| a.plies.last()) {
            n_analysed_flag += 1;
            if last.ep_after >= 0.5 {
                equal.push((i, last.ep_after));
                lost_points += last.ep_after;
            }
        }
    }
    equal.sort_by(|a, b| b.1.total_cmp(&a.1));
    let mut examples: Vec<usize> = equal.iter().map(|(i, _)| *i).collect();
    examples.extend(flagged.iter().copied());
    let (lo, hi) = stats::wilson(flagged.len() as f64, losses.len() as f64);
    let n_equal = equal.len() as u32;
    let n_flag = flagged.len() as u32;
    let n_loss = losses.len() as u32;
    let all = ctx
        .games
        .iter()
        .filter(|g| g.outcome.is_some() && !is_correspondence(g))
        .count()
        .max(1) as f64;
    Some(describe(
        DescriptiveSpec {
            id: "time:flag:losses".to_string(),
            family: Family::Time,
            kind: Kind::Weakness,
            unit: Unit::Share,
            n_unit: "losses",
            n: n_loss,
            sample_games: n_loss,
            value: share,
            ci: (lo, hi),
            game_idx: flagged,
            example_idx: examples,
            impact_score: (n_equal > 0).then(|| lost_points / all),
            text: Box::new(move |s| {
                let tail = if n_equal > 0 {
                    if n_analysed_flag < n_flag {
                        format!(
                            " In {n_equal} of the {n_analysed_flag} analysed the evaluation was still at least equal on your last move."
                        )
                    } else {
                        format!(
                            " In {n_equal} of them the evaluation was still at least equal on your last move."
                        )
                    }
                } else {
                    String::new()
                };
                (
                    "You lose games on the clock".to_string(),
                    format!(
                        "{} of your {} losses ({}) ended on time.{tail}",
                        n_flag,
                        n_loss,
                        pct(s.value)
                    ),
                    "Count your clock against the position: if you are better and under a minute, simplify and play on increment-safe moves. Practise the same speed with a longer control until the clock stops deciding games.".to_string(),
                )
            }),
        },
        ctx,
    ))
}

/// Share of the clock spent on book moves, averaged over games with clocks.
pub fn detect_book_time(ctx: &Ctx<'_>) -> Option<Candidate> {
    let mut shares = Vec::new();
    let mut idx = Vec::new();
    for (gi, g) in ctx.games.iter().enumerate() {
        let Some(a) = &g.analysis else { continue };
        if let Some(share) = game_book_time_share(a) {
            shares.push((gi, share));
            idx.push(gi);
        }
    }
    if shares.len() < 5 {
        return None;
    }
    let values: Vec<f64> = shares.iter().map(|(_, s)| *s).collect();
    let m = stats::mean(&values)?;
    if m < 0.15 {
        return None;
    }
    let se = (stats::variance(&values).unwrap_or(0.0) / values.len() as f64).sqrt();
    let t = stats::t_crit_95(values.len() as f64 - 1.0);
    shares.sort_by(|a, b| b.1.total_cmp(&a.1));
    let n = values.len() as u32;
    Some(describe(
        DescriptiveSpec {
            id: "time:book:share".to_string(),
            family: Family::Time,
            kind: Kind::Weakness,
            unit: Unit::Share,
            n_unit: "games",
            n,
            sample_games: n,
            value: m,
            ci: ((m - t * se).max(0.0), (m + t * se).min(1.0)),
            game_idx: idx,
            example_idx: shares.iter().map(|(g, _)| *g).collect(),
            impact_score: None,
            text: Box::new(move |s| {
                (
                    "You spend a lot of clock on opening theory".to_string(),
                    format!(
                        "In {} games with clock times, {} of your time went on moves that were still in the book. That is time you could carry into the middlegame.",
                        s.n,
                        pct(s.value)
                    ),
                    "Play the first moves of your main lines from memory, and keep the clock for the first move that is not theory. If you do not remember the line, that is the line to study.".to_string(),
                )
            }),
        },
        ctx,
    ))
}

pub fn profile(ctx: &Ctx<'_>) -> TimeProfile {
    let mut by_phase: [Vec<f64>; 3] = [vec![], vec![], vec![]];
    let mut with_clock = 0u32;
    let mut book_shares = Vec::new();
    let mut scramble_games = 0u32;
    let mut equal = 0u32;
    let mut flagged_analysed = 0u32;
    let mut losses = 0u32;
    let mut on_time = 0u32;
    for g in ctx.games {
        if g.outcome == Some(Outcome::Loss) && !is_correspondence(g) {
            losses += 1;
            if g.lost_on_time {
                on_time += 1;
                if let Some(last) = g.analysis.as_ref().and_then(|a| a.plies.last()) {
                    flagged_analysed += 1;
                    if last.ep_after >= 0.5 {
                        equal += 1;
                    }
                }
            }
        }
        let Some(a) = &g.analysis else { continue };
        let mut any = false;
        for p in &a.plies {
            if let Some(t) = p.think_ms {
                any = true;
                by_phase[phase_index(p.phase)].push(t as f64 / 1000.0);
            }
        }
        if let Some(share) = game_book_time_share(a) {
            book_shares.push(share);
        }
        // Pressure can be known even when the previous clock reading is missing.
        if any || a.plies.iter().any(|p| p.pressure.is_some()) {
            with_clock += 1;
        }
        if a.plies.iter().filter(|p| scrambled(p)).count() >= SCRAMBLE_MOVES {
            scramble_games += 1;
        }
    }
    let rows = PHASES
        .iter()
        .filter_map(|&ph: &Phase| {
            let v = &by_phase[phase_index(ph)];
            Some(ThinkRow {
                phase: ph,
                median_seconds: stats::median(v)?,
                moves: v.len() as u32,
            })
        })
        .collect();
    TimeProfile {
        games_with_clock: with_clock,
        median_think_by_phase: rows,
        losses,
        losses_on_time: on_time,
        flagged_from_equal: equal,
        flagged_analysed,
        book_time_share: stats::mean(&book_shares),
        book_time_games: book_shares.len() as u32,
        scramble_games,
    }
}
