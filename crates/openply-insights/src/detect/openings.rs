//! Results by opening, per colour: the opening family's score against the player's score in all
//! their other games with the same colour.

use std::collections::BTreeMap;

use openply_core::Color;

use super::*;
use crate::stats::Sample;

/// "Sicilian Defense: Najdorf Variation" -> "Sicilian Defense".
pub fn family_name(name: &str) -> Option<String> {
    let head = name.split(':').next()?.trim();
    (!head.is_empty()).then(|| head.to_string())
}

/// Games with a decided result and a known opening family, grouped by colour and family.
fn groups(ctx: &Ctx<'_>) -> BTreeMap<(u8, String), Vec<usize>> {
    let mut map: BTreeMap<(u8, String), Vec<usize>> = BTreeMap::new();
    for (i, g) in ctx.games.iter().enumerate() {
        if g.outcome.is_none() {
            continue;
        }
        let Some(name) = g.opening_name.as_deref().and_then(family_name) else {
            continue;
        };
        let c = u8::from(g.color == Color::Black);
        map.entry((c, name)).or_default().push(i);
    }
    map
}

/// Games with a decided result and a named variation, grouped by colour, family and variation.
fn variation_groups(ctx: &Ctx<'_>) -> BTreeMap<(u8, String, String), Vec<usize>> {
    let mut map: BTreeMap<(u8, String, String), Vec<usize>> = BTreeMap::new();
    for (i, g) in ctx.games.iter().enumerate() {
        if g.outcome.is_none() {
            continue;
        }
        let Some(full) = g
            .opening_name
            .as_deref()
            .filter(|name| !name.trim().is_empty())
        else {
            continue;
        };
        let Some(family) = family_name(full) else {
            continue;
        };
        let Some((_, variation)) = full.split_once(':') else {
            continue;
        };
        let variation = variation.trim();
        if variation.is_empty() {
            continue;
        }
        let c = u8::from(g.color == Color::Black);
        map.entry((c, family, variation.to_string()))
            .or_default()
            .push(i);
    }
    map
}

/// Minimum games before an opening family is tested at all.
pub const MIN_GAMES: usize = 5;

pub fn detect(ctx: &Ctx<'_>) -> Vec<Candidate> {
    let mut out = Vec::new();
    let total_games = ctx
        .games
        .iter()
        .filter(|g| g.outcome.is_some())
        .count()
        .max(1);
    let groups = groups(ctx);
    // Which group each game is in, and every decided game's score per colour, so the baseline of
    // one opening is a plain pass over the games of its colour.
    let mut group_of = vec![usize::MAX; ctx.games.len()];
    for (group, idx) in groups.values().enumerate() {
        for &i in idx {
            group_of[i] = group;
        }
    }
    let mut scores: [Vec<(usize, f64)>; 2] = Default::default();
    for (g, &group) in ctx.games.iter().zip(&group_of) {
        if let Some(outcome) = g.outcome {
            scores[usize::from(g.color == Color::Black)].push((group, outcome.score()));
        }
    }
    for (group, ((c, name), idx)) in groups.into_iter().enumerate() {
        if idx.len() < MIN_GAMES {
            continue;
        }
        let color = if c == 0 { Color::White } else { Color::Black };
        let rest: Vec<f64> = scores[usize::from(c)]
            .iter()
            .filter(|(other, _)| *other != group)
            .map(|(_, score)| *score)
            .collect();
        let Some(rest_sample) = Sample::of(&rest) else {
            continue;
        };
        if rest.len() < MIN_GAMES {
            continue;
        }
        let seg: Vec<Obs> = idx
            .iter()
            .map(|&i| Obs {
                game: i,
                t: t_of(&ctx.games[i]),
                v: ctx.games[i].outcome.map_or(0.0, Outcome::score),
            })
            .collect();
        let share = idx.len() as f64 / total_games as f64;
        let id = format!(
            "openings:result:{}:{}",
            if c == 0 { "w" } else { "b" },
            slug(&name)
        );
        let name_for_text = name.clone();
        let rec = record_text(ctx_record(ctx, &idx));
        let spec = TestedSpec {
            id,
            family: Family::Openings,
            unit: Unit::Share,
            n_unit: "games",
            seg,
            rest: Some(rest_sample),
            fixed_baseline: 0.0,
            binary: false,
            higher_is_better: true,
            min_effect: 0.15,
            impact_score: None,
            text: Box::new(move |ev| {
                let cw = color_word(color);
                let games = ev.n;
                match ev.kind {
                    Kind::Strength => (
                        format!("{name_for_text} works for you as {cw}"),
                        format!(
                            "As {cw} you score {} in the {name_for_text} ({games} games, {rec}) against {} in your other {cw} games, {} higher.",
                            pct(ev.value),
                            pct(ev.baseline),
                            pp(ev.effect)
                        ),
                        String::new(),
                    ),
                    _ => (
                        format!("{name_for_text} is costing you points as {cw}"),
                        format!(
                            "As {cw} you score {} in the {name_for_text} ({games} games, {rec}) against {} in your other {cw} games, {} lower.",
                            pct(ev.value),
                            pct(ev.baseline),
                            pp(ev.effect)
                        ),
                        format!(
                            "Open your losses in the {name_for_text} and find the first move where the evaluation turned. If it is always the same line, prepare that line; if it is somewhere different each time, the opening is not the cause."
                        ),
                    ),
                }
            }),
        };
        if let Some(mut cand) = evaluate(spec, ctx) {
            // Impact: the share of all games this opening covers, times the gap to the rest.
            if cand.claim.kind == Kind::Weakness {
                let gap = -cand.claim.effect;
                let s = share * gap;
                cand.claim.impact = Some(Impact {
                    score_per_game: s,
                    rating_points: crate::stats::rating_points_for_score(s),
                });
            }
            out.push(cand);
        }
    }
    out
}

struct Record {
    wins: u32,
    draws: u32,
    losses: u32,
}

fn ctx_record(ctx: &Ctx<'_>, idx: &[usize]) -> Record {
    let mut r = Record {
        wins: 0,
        draws: 0,
        losses: 0,
    };
    for &i in idx {
        match ctx.games[i].outcome {
            Some(Outcome::Win) => r.wins += 1,
            Some(Outcome::Draw) => r.draws += 1,
            Some(Outcome::Loss) => r.losses += 1,
            None => {}
        }
    }
    r
}

fn record_text(r: Record) -> String {
    format!(
        "{}, {}, {}",
        plural(r.wins, "win", "wins"),
        plural(r.draws, "draw", "draws"),
        plural(r.losses, "loss", "losses")
    )
}

fn slug(name: &str) -> String {
    let mut out = String::new();
    let mut dash = false;
    for ch in name.chars() {
        if ch.is_ascii_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
            dash = false;
        } else if !dash && !out.is_empty() {
            out.push('-');
            dash = true;
        }
    }
    out.trim_end_matches('-').to_string()
}

/// The sortable results table: every family and variation, most played first. One-game groups are
/// kept as a tail instead of disappearing from the player's actual opening history.
pub fn table(ctx: &Ctx<'_>) -> Vec<OpeningRow> {
    let mut rows = Vec::new();
    for ((c, family), idx) in groups(ctx) {
        rows.push(opening_row(ctx, c, family.clone(), family, None, &idx));
    }
    for ((c, family, variation), idx) in variation_groups(ctx) {
        let name = format!("{family}: {variation}");
        rows.push(opening_row(ctx, c, family, name, Some(variation), &idx));
    }
    rows.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then(a.name.cmp(&b.name))
            .then(u8::from(a.color == Color::Black).cmp(&u8::from(b.color == Color::Black)))
            .then(a.variation.cmp(&b.variation))
    });
    rows
}

fn opening_row(
    ctx: &Ctx<'_>,
    c: u8,
    family: String,
    name: String,
    variation: Option<String>,
    idx: &[usize],
) -> OpeningRow {
    let color = if c == 0 { Color::White } else { Color::Black };
    let rec = ctx_record(ctx, idx);
    let n = (rec.wins + rec.draws + rec.losses) as f64;
    let points = rec.wins as f64 + 0.5 * rec.draws as f64;
    let (low, high) = crate::stats::wilson(points, n);
    let accs: Vec<f64> = idx
        .iter()
        .filter_map(|&i| ctx.games[i].analysis.as_ref()?.phase_accuracy[0])
        .collect();
    let analysed = idx
        .iter()
        .filter(|&&i| ctx.games[i].analysis.is_some())
        .count() as u32;
    let eco = idx
        .iter()
        .filter_map(|&i| ctx.games[i].eco.clone())
        .fold(BTreeMap::<String, u32>::new(), |mut m, e| {
            *m.entry(e).or_default() += 1;
            m
        })
        .into_iter()
        .max_by_key(|(_, c)| *c)
        .map(|(e, _)| e);
    let mut ordered = idx.to_vec();
    ordered.sort_by_key(|&i| std::cmp::Reverse(ctx.games[i].started_at.unwrap_or(i64::MIN)));
    let mut worst: Vec<usize> = idx.to_vec();
    worst.sort_by(|&a, &b| {
        let sa = ctx.games[a].outcome.map_or(1.0, Outcome::score);
        let sb = ctx.games[b].outcome.map_or(1.0, Outcome::score);
        sa.total_cmp(&sb)
            .then(ctx.games[b].started_at.cmp(&ctx.games[a].started_at))
    });
    OpeningRow {
        color,
        name,
        family,
        variation,
        eco,
        games: n as u32,
        wins: rec.wins,
        draws: rec.draws,
        losses: rec.losses,
        score: points / n.max(1.0),
        score_low: low,
        score_high: high,
        opening_accuracy: stats::mean(&accs),
        analysed,
        game_ids: ordered.iter().map(|&i| ctx.games[i].id.clone()).collect(),
        example_ids: worst
            .iter()
            .take(5)
            .map(|&i| ctx.games[i].id.clone())
            .collect(),
    }
}
