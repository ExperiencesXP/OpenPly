//! Phase strengths: each phase's accuracy against the same player's accuracy in the other phases
//! of the same game, so a weak endgame is judged against the player's own level and not against
//! a population number nobody calibrated for them.

use openply_core::Phase;

use super::*;

pub const PHASES: [Phase; 3] = [Phase::Opening, Phase::Middlegame, Phase::Endgame];

pub fn phase_index(p: Phase) -> usize {
    match p {
        Phase::Opening => 0,
        Phase::Middlegame => 1,
        Phase::Endgame => 2,
    }
}

pub fn phase_word(p: Phase) -> &'static str {
    match p {
        Phase::Opening => "opening",
        Phase::Middlegame => "middlegame",
        Phase::Endgame => "endgame",
    }
}

/// Mean ep_loss per decision move in each phase, and the all-phase figure, over analysed games.
struct Loss {
    per_move: [Option<f64>; 3],
    overall: Option<f64>,
    moves_per_game: [f64; 3],
}

fn loss_profile(ctx: &Ctx<'_>) -> Loss {
    let mut sum = [0.0; 3];
    let mut cnt = [0u32; 3];
    let mut games = 0u32;
    for g in ctx.games {
        let Some(a) = &g.analysis else { continue };
        games += 1;
        for p in a.plies.iter().filter(|p| p.is_decision()) {
            let i = phase_index(p.phase);
            sum[i] += p.ep_loss;
            cnt[i] += 1;
        }
    }
    let total_n: u32 = cnt.iter().sum();
    let total_s: f64 = sum.iter().sum();
    let mut per_move = [None; 3];
    let mut mpg = [0.0; 3];
    for i in 0..3 {
        if cnt[i] > 0 {
            per_move[i] = Some(sum[i] / cnt[i] as f64);
        }
        if games > 0 {
            mpg[i] = cnt[i] as f64 / games as f64;
        }
    }
    Loss {
        per_move,
        overall: (total_n > 0).then(|| total_s / total_n as f64),
        moves_per_game: mpg,
    }
}

pub fn detect(ctx: &Ctx<'_>) -> Vec<Candidate> {
    let loss = loss_profile(ctx);
    let mut out = Vec::new();
    for phase in PHASES {
        let i = phase_index(phase);
        let mut seg = Vec::new();
        for (gi, g) in ctx.games.iter().enumerate() {
            let Some(a) = &g.analysis else { continue };
            let Some(own) = a.phase_accuracy[i] else {
                continue;
            };
            let others: Vec<f64> = (0..3)
                .filter(|&j| j != i)
                .filter_map(|j| a.phase_accuracy[j])
                .collect();
            let Some(other) = stats::mean(&others) else {
                continue;
            };
            seg.push(Obs {
                game: gi,
                t: t_of(g),
                v: own - other,
            });
        }
        let impact = match (loss.per_move[i], loss.overall) {
            (Some(p), Some(o)) => Some((p - o).max(0.0) * loss.moves_per_game[i]),
            _ => None,
        };
        let word = phase_word(phase);
        let spec = TestedSpec {
            id: format!("phases:accuracy:{word}"),
            family: Family::Phases,
            unit: Unit::AccuracyPoints,
            n_unit: "games",
            seg,
            rest: None,
            fixed_baseline: 0.0,
            binary: false,
            higher_is_better: true,
            min_effect: 4.0,
            impact_score: impact,
            text: Box::new(move |ev| {
                match ev.kind {
                Kind::Strength => (
                    format!("Your {word} is your strongest phase"),
                    format!(
                        "Across {} analysed games your {word} accuracy runs {} above your accuracy in the other phases of the same game.",
                        ev.n,
                        acc_pts(ev.effect)
                    ),
                    String::new(),
                ),
                _ => (
                    format!("Your {word} is your weakest phase"),
                    format!(
                        "Across {} analysed games your {word} accuracy runs {} below your accuracy in the other phases of the same game.",
                        ev.n,
                        acc_pts(ev.effect)
                    ),
                    match phase {
                        Phase::Opening => "Pick one white and one black opening and learn the first ten moves of each, including the usual deviations. Opening accuracy is the cheapest to fix because it repeats.".to_string(),
                        Phase::Middlegame => "In the middlegame, before each move write down the opponent's threat, then your own plan. Most of the loss comes from moves played without either.".to_string(),
                        Phase::Endgame => "Drill the basic endgames (king and pawn, rook endings, Lucena and Philidor). Endgame accuracy rises fastest with a small fixed set of positions you can play without thinking.".to_string(),
                    },
                ),
            }
            }),
        };
        if let Some(c) = evaluate(spec, ctx) {
            out.push(c);
        }
    }
    out
}

pub fn table(ctx: &Ctx<'_>) -> Vec<PhaseRow> {
    let loss = loss_profile(ctx);
    let mut rows = Vec::new();
    for phase in PHASES {
        let i = phase_index(phase);
        let accs: Vec<f64> = ctx
            .games
            .iter()
            .filter_map(|g| g.analysis.as_ref()?.phase_accuracy[i])
            .collect();
        let m = stats::mean(&accs);
        let (lo, hi) = match (m, stats::variance(&accs)) {
            (Some(m), Some(v)) if accs.len() >= 2 => {
                let se = (v / accs.len() as f64).sqrt();
                let t = stats::t_crit_95(accs.len() as f64 - 1.0);
                (Some((m - t * se).max(0.0)), Some((m + t * se).min(100.0)))
            }
            _ => (None, None),
        };
        let mut errors = 0u32;
        let mut decisions = 0u32;
        for g in ctx.games {
            let Some(a) = &g.analysis else { continue };
            for p in a
                .plies
                .iter()
                .filter(|p| p.is_decision() && p.phase == phase)
            {
                decisions += 1;
                if p.is_error() {
                    errors += 1;
                }
            }
        }
        rows.push(PhaseRow {
            phase,
            accuracy: m,
            acc_low: lo,
            acc_high: hi,
            games: accs.len() as u32,
            ep_loss_per_move: loss.per_move[i],
            errors_per_100: (decisions > 0).then(|| errors as f64 * 100.0 / decisions as f64),
        });
    }
    rows
}
