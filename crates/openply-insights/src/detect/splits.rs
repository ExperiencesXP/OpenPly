//! Performance by colour, speed, platform and time of day: the segment's score against the
//! player's score in every other game.

use std::collections::BTreeMap;

use openply_core::{Color, Platform};

use super::*;
use crate::stats::Sample;

const MIN_SEGMENT: usize = 8;

pub fn platform_word(p: Platform) -> &'static str {
    match p {
        Platform::ChessCom => "chess.com",
        Platform::Lichess => "Lichess",
        Platform::Otb => "over the board",
        Platform::Unknown => "other sources",
        Platform::Practice => "practice",
    }
}

/// `(key, label, window text)` for the local hour of a game start.
pub fn hour_bucket(
    started_at: i64,
    tz_offset_min: i32,
) -> (&'static str, &'static str, &'static str) {
    let local_s = started_at.div_euclid(1000) - i64::from(tz_offset_min) * 60;
    let hour = local_s.div_euclid(3600).rem_euclid(24);
    match hour {
        0..=5 => ("night", "Night", "between midnight and 06:00"),
        6..=11 => ("morning", "Morning", "between 06:00 and 12:00"),
        12..=17 => ("afternoon", "Afternoon", "between 12:00 and 18:00"),
        _ => ("evening", "Evening", "between 18:00 and midnight"),
    }
}

struct Row {
    dimension: &'static str,
    key: String,
    label: String,
    phrase: String,
    games: Vec<usize>,
}

fn rows(ctx: &Ctx<'_>) -> Vec<Row> {
    let changes = &ctx.filter.tz_transitions;
    let mut by: BTreeMap<(&'static str, String), (String, String, Vec<usize>)> = BTreeMap::new();
    for (i, g) in ctx.games.iter().enumerate() {
        if g.outcome.is_none() {
            continue;
        }
        let (ck, cl) = match g.color {
            Color::White => ("w", "White"),
            Color::Black => ("b", "Black"),
        };
        by.entry(("color", ck.into()))
            .or_insert_with(|| (cl.into(), format!("as {cl}"), vec![]))
            .2
            .push(i);
        if let Some(s) = g.speed {
            let w = speed_word(s);
            by.entry(("speed", w.into()))
                .or_insert_with(|| (cap(w), format!("in {w}"), vec![]))
                .2
                .push(i);
        }
        let p = platform_word(g.platform);
        by.entry(("platform", p.into()))
            .or_insert_with(|| (p.into(), format!("on {p}"), vec![]))
            .2
            .push(i);
        // Midnight UTC means that only the date is known, so the game has no time of day.
        if let Some(t) = g.started_at.filter(|t| t % 86_400_000 != 0) {
            let tz = match changes.partition_point(|&(start, _)| start <= t) {
                0 => ctx.filter.tz_offset_min.unwrap_or(0),
                n => changes[n - 1].1,
            };
            let (k, l, ph) = hour_bucket(t, tz);
            by.entry(("hour", k.into()))
                .or_insert_with(|| (l.into(), ph.into(), vec![]))
                .2
                .push(i);
        }
    }
    by.into_iter()
        .map(|((dimension, key), (label, phrase, games))| Row {
            dimension,
            key,
            label,
            phrase,
            games,
        })
        .collect()
}

fn cap(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
        .unwrap_or_default()
}

fn score_of(ctx: &Ctx<'_>, i: usize) -> f64 {
    ctx.games[i].outcome.map_or(0.0, Outcome::score)
}

pub fn detect(ctx: &Ctx<'_>) -> Vec<Candidate> {
    let all = rows(ctx);
    let mut decided: Vec<(usize, f64)> = Vec::with_capacity(ctx.games.len());
    let mut total_points = 0.0f64;
    for (i, g) in ctx.games.iter().enumerate() {
        if let Some(outcome) = g.outcome {
            let s = outcome.score();
            decided.push((i, s));
            total_points += s;
        }
    }
    let total = decided.len();
    // A dimension only splits when it has at least two populated segments.
    let mut populated: BTreeMap<&str, usize> = BTreeMap::new();
    for r in &all {
        if r.games.len() >= MIN_SEGMENT {
            *populated.entry(r.dimension).or_default() += 1;
        }
    }
    let mut mark = vec![0u32; ctx.games.len()];
    let mut gen_id = 0u32;
    let mut out = Vec::new();
    for r in &all {
        if r.games.len() < MIN_SEGMENT || populated.get(r.dimension).copied().unwrap_or(0) < 2 {
            continue;
        }
        let rest_len = total - r.games.len();
        if rest_len < MIN_SEGMENT {
            continue;
        }
        gen_id += 1;
        let mut seg_points = 0.0f64;
        for &i in &r.games {
            mark[i] = gen_id;
            seg_points += score_of(ctx, i);
        }
        let rest_mean = (total_points - seg_points) / rest_len as f64;
        let mut ss = 0.0;
        for &(i, score) in &decided {
            if mark[i] != gen_id {
                let d = score - rest_mean;
                ss += d * d;
            }
        }
        let rest_sample = Sample {
            n: rest_len as f64,
            mean: rest_mean,
            var: if rest_len >= 2 {
                ss / (rest_len as f64 - 1.0)
            } else {
                0.0
            },
        };
        let seg: Vec<Obs> = r
            .games
            .iter()
            .map(|&i| Obs {
                game: i,
                t: t_of(&ctx.games[i]),
                v: score_of(ctx, i),
            })
            .collect();
        let share = r.games.len() as f64 / total.max(1) as f64;
        let dim = r.dimension;
        let label = r.label.clone();
        let phrase = r.phrase.clone();
        let key = r.key.clone();
        let spec = TestedSpec {
            id: format!("splits:{dim}:{key}"),
            family: Family::Splits,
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
                let (title_w, title_s, action) = match dim {
                    "color" => (
                        format!("{label} is your weaker colour"),
                        format!("You score better as {}", if label == "White" { "White" } else { "Black" }),
                        "Open the openings table, find the one or two lines you lose most with this colour and repair those first.".to_string(),
                    ),
                    "speed" => (
                        format!("{label} is your weakest time control"),
                        format!("{label} is your strongest time control"),
                        "Play fewer games at this speed for a while and put the time into the speed where your results are better, or slow the control down by one step.".to_string(),
                    ),
                    "hour" => (
                        format!("You play worse in the {}", label.to_lowercase()),
                        format!("You play best in the {}", label.to_lowercase()),
                        "Move your rated games to the hours where you score better, or stop an evening session after two losses in a row.".to_string(),
                    ),
                    _ => (
                        format!("Your results are weaker on {label}"),
                        format!("Your results are stronger on {label}"),
                        "Check whether the control, the opponents or your own state differs there. A real gap usually has a simple cause.".to_string(),
                    ),
                };
                let body = format!(
                    "You score {} {} ({} games) against {} in your other games, {} {}.",
                    pct(ev.value),
                    phrase,
                    ev.n,
                    pct(ev.baseline),
                    pp(ev.effect),
                    if ev.effect < 0.0 { "lower" } else { "higher" }
                );
                match ev.kind {
                    Kind::Strength => (title_s, body, String::new()),
                    _ => (title_w, body, action),
                }
            }),
        };
        if let Some(mut c) = evaluate(spec, ctx) {
            if populated.get(r.dimension).copied() == Some(2) && c.claim.kind != Kind::Weakness {
                continue;
            }
            if c.claim.kind == Kind::Weakness && matches!(dim, "color" | "hour") {
                let s = share * (-c.claim.effect);
                c.claim.impact = Some(Impact {
                    score_per_game: s,
                    rating_points: stats::rating_points_for_score(s),
                });
            }
            out.push(c);
        }
    }
    out
}

const MAX_SPLIT_EXAMPLES: usize = 5;

pub fn table(ctx: &Ctx<'_>) -> Vec<SplitRow> {
    let mut out = Vec::new();
    for r in rows(ctx) {
        let (mut w, mut d, mut l) = (0u32, 0u32, 0u32);
        for &i in &r.games {
            match ctx.games[i].outcome {
                Some(Outcome::Win) => w += 1,
                Some(Outcome::Draw) => d += 1,
                Some(Outcome::Loss) => l += 1,
                None => {}
            }
        }
        let n = (w + d + l) as f64;
        if n == 0.0 {
            continue;
        }
        let points = w as f64 + 0.5 * d as f64;
        let (lo, hi) = stats::wilson(points, n);
        let accs: Vec<f64> = r
            .games
            .iter()
            .filter_map(|&i| ctx.games[i].analysis.as_ref()?.accuracy)
            .collect();
        let mut worst = r.games;
        worst.sort_by(|&a, &b| {
            let sa = ctx.games[a].outcome.map_or(1.0, Outcome::score);
            let sb = ctx.games[b].outcome.map_or(1.0, Outcome::score);
            sa.total_cmp(&sb)
                .then(
                    ctx.games[b]
                        .started_at
                        .unwrap_or(i64::MIN)
                        .cmp(&ctx.games[a].started_at.unwrap_or(i64::MIN)),
                )
                .then(ctx.games[a].id.cmp(&ctx.games[b].id))
        });
        let example_ids = worst
            .into_iter()
            .take(MAX_SPLIT_EXAMPLES)
            .map(|i| ctx.games[i].id.clone())
            .collect();
        out.push(SplitRow {
            dimension: r.dimension.to_string(),
            key: r.key,
            label: r.label,
            games: n as u32,
            wins: w,
            draws: d,
            losses: l,
            score: points / n,
            score_low: lo,
            score_high: hi,
            accuracy: stats::mean(&accs),
            example_ids,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hours_follow_the_players_clock() {
        // 2026-01-01T23:30:00Z
        let t = 1_767_310_200_000;
        assert_eq!(hour_bucket(t, 0).0, "evening");
        // Copenhagen in winter is UTC+1: JavaScript reports -60.
        assert_eq!(hour_bucket(t, -60).0, "night");
        // New York is UTC-5: +300.
        assert_eq!(hour_bucket(t, 300).0, "evening");
        assert_eq!(hour_bucket(t, 600).0, "afternoon");
    }
}
