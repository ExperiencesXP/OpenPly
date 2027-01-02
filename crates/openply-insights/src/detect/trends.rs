//! Progress over time: accuracy and rating series per speed, their trend claims, and whether the
//! blunder rate of the recent games differs from the games before them.

use std::collections::BTreeMap;

use openply_core::{Platform, Speed};

use super::*;
use crate::stats::Sample;

pub const ROLLING_WINDOW: usize = 15;
const MAX_POINTS: usize = 1200;

type SpeedKey = (u8, &'static str);
/// `(game index, started_at, value)`.
type Pt = (usize, i64, f64);

fn speed_key(s: Option<Speed>) -> SpeedKey {
    match s {
        Some(Speed::UltraBullet) => (0, "ultrabullet"),
        Some(Speed::Bullet) => (1, "bullet"),
        Some(Speed::Blitz) => (2, "blitz"),
        Some(Speed::Rapid) => (3, "rapid"),
        Some(Speed::Classical) => (4, "classical"),
        Some(Speed::Daily) => (5, "daily"),
        Some(Speed::Correspondence) => (6, "correspondence"),
        None => (7, "other"),
    }
}

/// `(game index, time, value)` per speed, oldest first. Games without a date cannot be placed.
fn per_speed(
    ctx: &Ctx<'_>,
    value: impl Fn(&GameFacts) -> Option<f64>,
) -> BTreeMap<SpeedKey, Vec<Pt>> {
    let mut map: BTreeMap<SpeedKey, Vec<Pt>> = BTreeMap::new();
    for (i, g) in ctx.games.iter().enumerate() {
        let (Some(t), Some(v)) = (g.started_at, value(g)) else {
            continue;
        };
        map.entry(speed_key(g.speed)).or_default().push((i, t, v));
    }
    for v in map.values_mut() {
        v.sort_by_key(|x| (x.1, x.0));
    }
    map
}

/// Ratings per speed and platform, because the platforms' rating scales do not compare. The platform
/// is named only for a speed played on several.
fn ratings(ctx: &Ctx<'_>) -> Vec<(&'static str, Option<Platform>, Vec<Pt>)> {
    let mut out = Vec::new();
    for ((_, name), pts) in per_speed(ctx, |g| g.user_rating.map(f64::from)) {
        let mut by: Vec<(Platform, Vec<Pt>)> = Vec::new();
        for pt in pts {
            let platform = ctx.games[pt.0].platform;
            match by.iter_mut().find(|(p, _)| *p == platform) {
                Some((_, own)) => own.push(pt),
                None => by.push((platform, vec![pt])),
            }
        }
        let several = by.len() > 1;
        out.extend(
            by.into_iter()
                .map(|(p, pts)| (name, several.then_some(p), pts)),
        );
    }
    out
}

fn build_series(
    ctx: &Ctx<'_>,
    lines: impl IntoIterator<Item = (&'static str, Option<Platform>, Vec<Pt>)>,
) -> Vec<Series> {
    lines
        .into_iter()
        .filter(|(_, _, pts)| pts.len() >= 3)
        .map(|(name, platform, pts)| {
            let mut out: Vec<SeriesPoint> = Vec::with_capacity(pts.len());
            let mut window: std::collections::VecDeque<f64> = Default::default();
            let mut sum = 0.0;
            for (i, t, v) in &pts {
                window.push_back(*v);
                sum += v;
                if window.len() > ROLLING_WINDOW {
                    sum -= window.pop_front().unwrap_or(0.0);
                }
                out.push(SeriesPoint {
                    game_id: ctx.games[*i].id.clone(),
                    t: *t,
                    value: *v,
                    rolling: sum / window.len() as f64,
                });
            }
            if out.len() > MAX_POINTS {
                let last = (out.len() - 1) as u64;
                let denom = (MAX_POINTS - 1) as u64;
                out = (0..MAX_POINTS)
                    .map(|k| out[(k as u64 * last / denom) as usize].clone())
                    .collect();
            }
            Series {
                speed: name.to_string(),
                platform,
                points: out,
            }
        })
        .collect()
}

pub fn accuracy_series(ctx: &Ctx<'_>) -> Vec<Series> {
    let lines = per_speed(ctx, |g| g.analysis.as_ref()?.accuracy);
    build_series(
        ctx,
        lines.into_iter().map(|((_, name), pts)| (name, None, pts)),
    )
}

pub fn rating_series(ctx: &Ctx<'_>) -> Vec<Series> {
    build_series(ctx, ratings(ctx))
}

struct TrendClaim {
    id: String,
    kind: Kind,
    basis: Basis,
    unit: Unit,
    title: String,
    body: String,
    action: String,
    /// `(effect, ci_low, ci_high, p)`.
    effect: (f64, f64, f64, Option<f64>),
    examples: Vec<usize>,
}

fn finish(ctx: &Ctx<'_>, t: TrendClaim, idx: &[Pt]) -> Candidate {
    let TrendClaim {
        id,
        kind,
        basis,
        unit,
        title,
        body,
        action,
        effect: (effect, ci_low, ci_high, p),
        examples,
    } = t;
    let n = idx.len() as u32;
    let mut order: Vec<&(usize, i64, f64)> = idx.iter().collect();
    order.sort_by_key(|x| std::cmp::Reverse(x.1));
    let dates: Vec<i64> = idx.iter().map(|x| x.1).collect();
    let claim = Claim {
        id,
        family: Family::Trends,
        kind,
        status: Status::Emerging,
        basis,
        title,
        body,
        action,
        n,
        n_unit: "games".to_string(),
        needs_more: MIN_ESTABLISHED_N.saturating_sub(n),
        unit,
        effect,
        ci_low,
        ci_high,
        baseline: None,
        value: None,
        p_value: p,
        q_value: None,
        impact: None,
        game_ids: order.iter().map(|x| ctx.games[x.0].id.clone()).collect(),
        example_ids: examples
            .iter()
            .take(5)
            .map(|&g| ctx.games[g].id.clone())
            .collect(),
        first_game_at: dates.iter().min().copied(),
        last_game_at: dates.iter().max().copied(),
        focus_rank: None,
    };
    Candidate {
        claim,
        p,
        p_old: None,
        old_n: 0,
        recent_n: 0,
        recent_gone: false,
        promising: p.is_some_and(|p| p < 0.15),
        game_count: n,
        tested: p.is_some(),
    }
}

/// Accuracy drift per speed: least-squares line through the per-game accuracy, in game order.
pub fn detect_accuracy(ctx: &Ctx<'_>) -> Vec<Candidate> {
    let mut out = Vec::new();
    for ((_, name), pts) in per_speed(ctx, |g| g.analysis.as_ref()?.accuracy) {
        if pts.len() < 8 {
            continue;
        }
        let xs: Vec<f64> = (0..pts.len()).map(|i| i as f64).collect();
        let ys: Vec<f64> = pts.iter().map(|p| p.2).collect();
        let Some(r) = stats::linear_regression(&xs, &ys) else {
            continue;
        };
        let span = pts.len() as f64 - 1.0;
        let total = r.slope * span;
        let crit = stats::t_crit_95(r.n as f64 - 2.0);
        let half = crit * r.slope_se * span;
        if total.abs() < 1.0 && pts.len() < 20 {
            continue;
        }
        let up = total > 0.0;
        let n = pts.len();
        let recent_mean = stats::mean(&ys[ys.len().saturating_sub(10)..]).unwrap_or(0.0);
        let first_mean = stats::mean(&ys[..10.min(ys.len())]).unwrap_or(0.0);
        let (title, body, action) = if up {
            (
                format!("Your {name} accuracy is climbing"),
                format!(
                    "Across {n} analysed {name} games your accuracy has risen {} (the first ten averaged {:.1}%, the latest ten {:.1}%).",
                    acc_pts(total),
                    first_mean,
                    recent_mean
                ),
                String::new(),
            )
        } else {
            (
                format!("Your {name} accuracy is slipping"),
                format!(
                    "Across {n} analysed {name} games your accuracy has fallen {} (the first ten averaged {:.1}%, the latest ten {:.1}%).",
                    acc_pts(total),
                    first_mean,
                    recent_mean
                ),
                "Look at the error sections below for what changed: the opening, the clock, or one kind of blunder. If you changed time control or opening recently, compare before and after.".to_string(),
            )
        };
        let mut ranked: Vec<(usize, f64)> = pts.iter().rev().take(40).map(|p| (p.0, p.2)).collect();
        ranked.sort_by(|a, b| {
            if up {
                b.1.total_cmp(&a.1)
            } else {
                a.1.total_cmp(&b.1)
            }
        });
        out.push(finish(
            ctx,
            TrendClaim {
                id: format!("trends:accuracy:{name}"),
                kind: if up { Kind::Strength } else { Kind::Weakness },
                basis: Basis::Tested,
                unit: Unit::AccuracyPoints,
                title,
                body,
                action,
                effect: (total, total - half, total + half, Some(r.p)),
                examples: ranked.into_iter().map(|x| x.0).collect(),
            },
            &pts,
        ));
    }
    out
}

/// Rating drift per speed and platform: the median of the latest ten games against the median of the first ten.
/// Descriptive; ratings are a random walk, so no significance test is claimed.
pub fn detect_rating(ctx: &Ctx<'_>) -> Vec<Candidate> {
    let mut out = Vec::new();
    for (name, platform, pts) in ratings(ctx) {
        if pts.len() < 10 {
            continue;
        }
        let id = match platform {
            None => format!("trends:rating:{name}"),
            Some(Platform::ChessCom) => format!("trends:rating:{name}:chesscom"),
            Some(Platform::Lichess) => format!("trends:rating:{name}:lichess"),
            // Games from files can mix rating lists, so they get no claim beside a platform's own.
            Some(_) => continue,
        };
        let k = 10.min(pts.len() / 2);
        let first = stats::median(&pts[..k].iter().map(|p| p.2).collect::<Vec<_>>()).unwrap_or(0.0);
        let last = stats::median(&pts[pts.len() - k..].iter().map(|p| p.2).collect::<Vec<_>>())
            .unwrap_or(0.0);
        let delta = last - first;
        if delta.abs() < 20.0 {
            continue;
        }
        let up = delta > 0.0;
        let n = pts.len();
        let span_days = (pts[pts.len() - 1].1 - pts[0].1) / 86_400_000;
        let site = platform.map(super::splits::platform_word);
        let points = delta.abs();
        let title = match (site, up) {
            (None, true) => format!("Your {name} rating is up {points:.0}"),
            (None, false) => format!("Your {name} rating is down {points:.0}"),
            (Some(site), true) => format!("Your {name} rating on {site} is up {points:.0}"),
            (Some(site), false) => format!("Your {name} rating on {site} is down {points:.0}"),
        };
        let body = match site {
            None => format!(
                "Over {n} {name} games ({span_days} days) your rating moved from about {first:.0} to about {last:.0}."
            ),
            Some(site) => format!(
                "Over {n} {name} games on {site} ({span_days} days) your rating moved from about {first:.0} to about {last:.0}."
            ),
        };
        let action = if up {
            String::new()
        } else {
            "A drop of this size is usually a handful of avoidable losses, not a loss of strength. Check the weaknesses above and the games behind them.".to_string()
        };
        let ranked: Vec<usize> = pts.iter().rev().map(|p| p.0).collect();
        out.push(finish(
            ctx,
            TrendClaim {
                id,
                kind: if up { Kind::Strength } else { Kind::Weakness },
                basis: Basis::Descriptive,
                unit: Unit::RatingPoints,
                title,
                body,
                action,
                effect: (delta, delta, delta, None),
                examples: ranked,
            },
            &pts,
        ));
    }
    out
}

/// Blunders per decision move in the more recent half of the analysed games against the older half.
pub fn detect_blunder_rate(ctx: &Ctx<'_>) -> Option<Candidate> {
    let mut games: Vec<(usize, i64, f64)> = Vec::new();
    for (i, g) in ctx.games.iter().enumerate() {
        let (Some(a), Some(t)) = (&g.analysis, g.started_at) else {
            continue;
        };
        let decisions = a.plies.iter().filter(|p| p.is_decision()).count();
        if decisions < 10 {
            continue;
        }
        let blunders = a
            .plies
            .iter()
            .filter(|p| p.class == openply_core::MoveClass::Blunder)
            .count();
        games.push((i, t, blunders as f64 / decisions as f64));
    }
    games.sort_by_key(|x| (x.1, x.0));
    if games.len() < 20 {
        return None;
    }
    let half = games.len() / 2;
    let (older, recent) = games.split_at(half);
    let older_values: Vec<f64> = older.iter().map(|x| x.2).collect();
    let rest = Sample::of(&older_values)?;
    let seg: Vec<Obs> = recent
        .iter()
        .map(|x| Obs {
            game: x.0,
            t: x.1,
            v: x.2,
        })
        .collect();
    let n_recent = seg.len();
    let spec = TestedSpec {
        id: "trends:blunders:recent".to_string(),
        family: Family::Trends,
        unit: Unit::Share,
        n_unit: "games",
        seg,
        rest: Some(rest),
        fixed_baseline: 0.0,
        binary: false,
        higher_is_better: false,
        min_effect: 0.005,
        impact_score: None,
        text: Box::new(move |ev| {
            let now = ev.value * 100.0;
            let before = ev.baseline * 100.0;
            match ev.kind {
                Kind::Strength => (
                    "You blunder less than you used to".to_string(),
                    format!(
                        "In your latest {n_recent} analysed games you blunder on {now:.1} of 100 moves, down from {before:.1} in the {} games before."
                        , rest.n as u32
                    ),
                    String::new(),
                ),
                _ => (
                    "You blunder more than you used to".to_string(),
                    format!(
                        "In your latest {n_recent} analysed games you blunder on {now:.1} of 100 moves, up from {before:.1} in the {} games before.",
                        rest.n as u32
                    ),
                    "Check what changed: a new opening, a faster time control, or playing tired. The error causes below show what kind of blunder it is.".to_string(),
                ),
            }
        }),
    };
    evaluate(spec, ctx)
}
