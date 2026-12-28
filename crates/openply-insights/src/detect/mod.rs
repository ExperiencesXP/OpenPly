//! Detector plumbing. Every tested detector builds a [`TestedSpec`] (the observations of one
//! segment plus the baseline it is compared with) and [`evaluate`] turns it into a [`Candidate`]:
//! an effect with its interval and p-value, the evidence games, and the lifecycle facts
//! (older half vs recent half) the engine needs to decide `emerging / established / resolved`.

use std::collections::BTreeMap;

use crate::model::*;
use crate::stats::{self, Sample};

pub mod brief;
pub mod conversion;
pub mod errors;
pub mod ladders;
pub mod motifs;
pub mod openings;
pub mod phases;
pub mod quality;
pub mod skill_profile;
pub mod splits;
pub mod time;
pub mod trends;

/// Assumed correlation between two moves of the same game. Moves are nested in games, so the
/// effective sample of a move-level test is smaller than the move count: `deff = 1 + (m - 1) * rho`
/// with `m` moves per game.
pub const INTRA_GAME_RHO: f64 = 0.05;

/// An emerging claim is only worth showing when it stands on at least this many games.
pub const MIN_EMERGING_GAMES: u32 = 5;

/// What every detector reads.
pub struct Ctx<'a> {
    pub games: &'a [GameFacts],
    pub filter: &'a InsightsFilter,
    /// Newest `started_at` in the considered games.
    pub reference_ms: Option<i64>,
}

/// One observation inside a segment, bound to its game.
#[derive(Debug, Clone, Copy)]
pub struct Obs {
    pub game: usize,
    pub t: i64,
    pub v: f64,
}

pub struct Evaluated {
    pub n: u32,
    pub games: u32,
    pub value: f64,
    pub baseline: f64,
    pub effect: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub p: Option<f64>,
    pub kind: Kind,
}

/// Title, body, action.
pub type Text = (String, String, String);

pub struct TestedSpec<'a> {
    pub id: String,
    pub family: Family,
    pub unit: Unit,
    pub n_unit: &'static str,
    pub seg: Vec<Obs>,
    /// The rest of the sample; `None` compares against `fixed_baseline`.
    pub rest: Option<Sample>,
    pub fixed_baseline: f64,
    pub binary: bool,
    pub higher_is_better: bool,
    /// Smallest `|effect|` an emerging (n < 20) claim needs before it is worth showing.
    pub min_effect: f64,
    /// Expected score per game gained if a weakness closed to its baseline.
    pub impact_score: Option<f64>,
    pub text: Box<dyn Fn(&Evaluated) -> Text + 'a>,
}

pub struct Candidate {
    pub claim: Claim,
    /// p-value of the whole segment (None when it could not be tested).
    pub p: Option<f64>,
    /// p-value of the older half of the segment.
    pub p_old: Option<f64>,
    /// Observations in the older and the more recent half.
    pub old_n: u32,
    pub recent_n: u32,
    /// The recent half has lost the effect (or reversed it).
    pub recent_gone: bool,
    /// Worth surfacing while it is still below the n gate.
    pub promising: bool,
    /// Evidence games, used by the established gate.
    pub game_count: u32,
    pub tested: bool,
}

pub fn deff_for(obs: &[Obs]) -> f64 {
    let games = distinct_games(obs).max(1) as f64;
    let per_game = obs.len() as f64 / games;
    (1.0 + (per_game - 1.0).max(0.0) * INTRA_GAME_RHO).max(1.0)
}

pub fn distinct_games(obs: &[Obs]) -> usize {
    let mut seen: Vec<usize> = obs.iter().map(|o| o.game).collect();
    seen.sort_unstable();
    seen.dedup();
    seen.len()
}

pub fn sample_of(obs: &[Obs]) -> Option<Sample> {
    let values: Vec<f64> = obs.iter().map(|o| o.v).collect();
    Sample::of(&values)
}

/// Games sorted newest first (unknown dates last), duplicates removed.
fn evidence_order(games: &[GameFacts], idx: &[usize]) -> Vec<usize> {
    let mut v: Vec<usize> = idx.to_vec();
    v.sort_unstable();
    v.dedup();
    v.sort_by(|&a, &b| {
        games[b]
            .started_at
            .unwrap_or(i64::MIN)
            .cmp(&games[a].started_at.unwrap_or(i64::MIN))
            .then(games[a].id.cmp(&games[b].id))
    });
    v
}

/// Turn a segment into a candidate claim. Returns `None` when there is nothing to say (empty
/// segment, no variation, or too small an effect to be worth showing below the n gate).
pub fn evaluate(spec: TestedSpec<'_>, ctx: &Ctx<'_>) -> Option<Candidate> {
    let seg = sample_of(&spec.seg)?;
    let deff = deff_for(&spec.seg);
    let baseline = spec.rest.map_or(spec.fixed_baseline, |r| r.mean);
    let diff = stats::compare(seg, spec.rest, spec.fixed_baseline, deff, spec.binary)?;
    let n = spec.seg.len() as u32;
    let game_idx: Vec<usize> = spec.seg.iter().map(|o| o.game).collect();
    let games = distinct_games(&spec.seg) as u32;
    let kind = if diff.effect == 0.0 {
        Kind::Observation
    } else if (diff.effect > 0.0) == spec.higher_is_better {
        Kind::Strength
    } else {
        Kind::Weakness
    };
    let ev = Evaluated {
        n,
        games,
        value: seg.mean,
        baseline,
        effect: diff.effect,
        ci_low: diff.ci_low,
        ci_high: diff.ci_high,
        p: Some(diff.p),
        kind,
    };

    // Lifecycle: the older and the more recent half of the segment, against the same baseline.
    let mut ordered = spec.seg.clone();
    ordered.sort_by_key(|o| o.t);
    let half = ordered.len() / 2;
    let (old, recent) = ordered.split_at(half);
    let old_n = old.len() as u32;
    let recent_n = recent.len() as u32;
    let sample_half = |obs: &[Obs]| {
        let s = sample_of(obs)?;
        stats::compare(s, None, baseline, deff_for(obs), spec.binary)
    };
    let d_old = sample_half(old);
    let d_recent = sample_half(recent);
    let recent_gone = match (d_old, d_recent) {
        (Some(o), Some(r)) => {
            let reversed = r.effect != 0.0 && (r.effect > 0.0) != (o.effect > 0.0);
            let faded = r.effect.abs() <= 0.25 * o.effect.abs() && r.p > 0.2;
            reversed || faded
        }
        _ => false,
    };

    let games_order = evidence_order(ctx.games, &game_idx);
    let mut severity: BTreeMap<usize, (f64, u32)> = BTreeMap::new();
    for o in &spec.seg {
        let e = severity.entry(o.game).or_insert((0.0, 0));
        e.0 += o.v;
        e.1 += 1;
    }
    let sign = if spec.higher_is_better { -1.0 } else { 1.0 };
    let mut ranked: Vec<(usize, f64)> = severity
        .into_iter()
        .map(|(g, (sum, c))| (g, sign * sum / c as f64))
        .collect();
    let newest = |g: usize| ctx.games[g].started_at.unwrap_or(i64::MIN);
    if kind == Kind::Strength {
        ranked.sort_by(|a, b| a.1.total_cmp(&b.1).then(newest(b.0).cmp(&newest(a.0))));
    } else {
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then(newest(b.0).cmp(&newest(a.0))));
    }
    let example_ids: Vec<String> = ranked
        .iter()
        .take(5)
        .map(|(g, _)| ctx.games[*g].id.clone())
        .collect();

    let dates: Vec<i64> = games_order
        .iter()
        .filter_map(|&g| ctx.games[g].started_at)
        .collect();
    let (title, body, action) = (spec.text)(&ev);
    let impact = match (kind, spec.impact_score) {
        (Kind::Weakness, Some(s)) if s > 0.0 => Some(Impact {
            score_per_game: s,
            rating_points: stats::rating_points_for_score(s),
        }),
        _ => None,
    };
    let claim = Claim {
        id: spec.id,
        family: spec.family,
        kind,
        status: Status::Emerging,
        basis: Basis::Tested,
        title,
        body,
        action: if kind == Kind::Weakness {
            action
        } else {
            String::new()
        },
        n,
        n_unit: spec.n_unit.to_string(),
        needs_more: MIN_ESTABLISHED_N
            .saturating_sub(n)
            .max(MIN_ESTABLISHED_N.saturating_sub(games)),
        unit: spec.unit,
        effect: diff.effect,
        ci_low: diff.ci_low,
        ci_high: diff.ci_high,
        baseline: Some(baseline),
        value: Some(seg.mean),
        p_value: Some(diff.p),
        q_value: None,
        impact,
        game_ids: games_order
            .iter()
            .map(|&g| ctx.games[g].id.clone())
            .collect(),
        example_ids,
        first_game_at: dates.iter().min().copied(),
        last_game_at: dates.iter().max().copied(),
        focus_rank: None,
    };
    let promising = diff.p < 0.15
        && diff.effect.abs() >= spec.min_effect
        && games >= MIN_EMERGING_GAMES
        && n >= 8;
    Some(Candidate {
        claim,
        p: Some(diff.p),
        p_old: d_old.map(|d| d.p),
        old_n,
        recent_n,
        recent_gone,
        promising,
        game_count: games,
        tested: true,
    })
}

/// A counted fact: no baseline, never ranked by significance.
pub struct DescriptiveSpec<'a> {
    pub id: String,
    pub family: Family,
    pub kind: Kind,
    pub unit: Unit,
    pub n_unit: &'static str,
    /// Observations the share is computed over.
    pub n: u32,
    /// Distinct games those `n` observations come from (used by the established gate).
    pub sample_games: u32,
    /// The value reported (a share 0..1 or a mean).
    pub value: f64,
    /// Interval around `value` (same unit).
    pub ci: (f64, f64),
    pub game_idx: Vec<usize>,
    /// Games in `game_idx` ordered most telling first.
    pub example_idx: Vec<usize>,
    pub impact_score: Option<f64>,
    pub text: Box<dyn Fn(&DescriptiveSpec<'_>) -> Text + 'a>,
}

pub fn describe(spec: DescriptiveSpec<'_>, ctx: &Ctx<'_>) -> Candidate {
    let order = evidence_order(ctx.games, &spec.game_idx);
    let dates: Vec<i64> = order
        .iter()
        .filter_map(|&g| ctx.games[g].started_at)
        .collect();
    let (title, body, action) = (spec.text)(&spec);
    let evidence_games = order.len() as u32;
    let sample_games = spec.sample_games.max(evidence_games);
    let impact = spec.impact_score.filter(|s| *s > 0.0).map(|s| Impact {
        score_per_game: s,
        rating_points: stats::rating_points_for_score(s),
    });
    let mut seen = Vec::new();
    let examples: Vec<String> = spec
        .example_idx
        .iter()
        .filter(|g| {
            let fresh = !seen.contains(*g);
            seen.push(**g);
            fresh
        })
        .take(5)
        .map(|&g| ctx.games[g].id.clone())
        .collect();
    let claim = Claim {
        id: spec.id.clone(),
        family: spec.family,
        kind: spec.kind,
        status: Status::Emerging,
        basis: Basis::Descriptive,
        title,
        body,
        action: if spec.kind == Kind::Weakness {
            action
        } else {
            String::new()
        },
        n: spec.n,
        n_unit: spec.n_unit.to_string(),
        needs_more: MIN_ESTABLISHED_N
            .saturating_sub(spec.n)
            .max(MIN_ESTABLISHED_N.saturating_sub(sample_games)),
        unit: spec.unit,
        effect: spec.value,
        ci_low: spec.ci.0,
        ci_high: spec.ci.1,
        baseline: None,
        value: Some(spec.value),
        p_value: None,
        q_value: None,
        impact,
        game_ids: order.iter().map(|&g| ctx.games[g].id.clone()).collect(),
        example_ids: examples,
        first_game_at: dates.iter().min().copied(),
        last_game_at: dates.iter().max().copied(),
        focus_rank: None,
    };
    Candidate {
        claim,
        p: None,
        p_old: None,
        old_n: 0,
        recent_n: 0,
        recent_gone: false,
        promising: spec.n >= 5 && evidence_games >= MIN_EMERGING_GAMES,
        game_count: sample_games,
        tested: false,
    }
}

// ---- shared small helpers -----------------------------------------------------------------

pub fn t_of(g: &GameFacts) -> i64 {
    g.started_at.unwrap_or(0)
}

/// "41%" for 0.41.
pub fn pct(x: f64) -> String {
    format!("{:.0}%", x * 100.0)
}

/// "12 points" for a 0.12 difference of shares.
pub fn pp(x: f64) -> String {
    let v = (x.abs() * 100.0).round() as i64;
    if v == 1 {
        "1 point".to_string()
    } else {
        format!("{v} points")
    }
}

/// "3.4 accuracy points".
pub fn acc_pts(x: f64) -> String {
    let v = (x.abs() * 10.0).round() / 10.0;
    if (v - 1.0).abs() < 1e-9 {
        "1.0 accuracy point".to_string()
    } else {
        format!("{v:.1} accuracy points")
    }
}

pub fn plural(n: u32, one: &str, many: &str) -> String {
    if n == 1 {
        format!("1 {one}")
    } else {
        format!("{n} {many}")
    }
}

pub fn color_word(c: openply_core::Color) -> &'static str {
    match c {
        openply_core::Color::White => "White",
        openply_core::Color::Black => "Black",
    }
}

pub fn speed_word(s: openply_core::Speed) -> &'static str {
    use openply_core::Speed::*;
    match s {
        UltraBullet => "ultrabullet",
        Bullet => "bullet",
        Blitz => "blitz",
        Rapid => "rapid",
        Classical => "classical",
        Daily => "daily",
        Correspondence => "correspondence",
    }
}

pub fn under_pressure(p: Option<openply_core::Pressure>) -> Option<bool> {
    use openply_core::Pressure::*;
    match p? {
        Low | Scramble | Forced => Some(true),
        Comfortable | Moderate => Some(false),
    }
}

/// Mean ep_loss of a set of plies.
pub fn mean_loss<'a>(plies: impl Iterator<Item = &'a PlyFacts>) -> Option<(f64, u32)> {
    let mut sum = 0.0;
    let mut n = 0u32;
    for p in plies {
        sum += p.ep_loss;
        n += 1;
    }
    (n > 0).then(|| (sum / n as f64, n))
}
