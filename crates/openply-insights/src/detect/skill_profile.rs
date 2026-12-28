//! 5-Axis Skill Profile (`Openings`, `Tactics`, `Blunder Control`, `Conversion`, `Clock`).
//!
//! Unlocks at `MIN_PROFILE_GAMES = 5` analysed games (fixing the `<20`-game cold-start experience)
//! while explicitly flagging `provisional: true` until `MIN_ESTABLISHED_N = 20` analysed games
//! (and per-axis when that axis's own sample is below 20).
//!
//! Each axis maps its raw archive metrics onto the static cohort reference curves in `cohort.rs`
//! to produce a monotone, documented 0–100 score (`600..2400 Elo -> 0..100`) and estimated skill
//! Elo, plus the peer cohort's typical score for radar overlay.

use openply_core::{BlunderCause, MoveClass, Pressure};

use crate::cohort;
use crate::model::*;
use crate::stats;

pub fn compute(
    games: &[GameFacts],
    summary: &Summary,
    time: &TimeProfile,
    conversion: &Conversion,
    ladder: &ConversionLadder,
    motifs: &[TacticsMotifRow],
) -> Option<SkillProfile> {
    let analysed: Vec<&GameFacts> = games.iter().filter(|g| g.analysis.is_some()).collect();
    let n_analysed = analysed.len() as u32;
    if n_analysed < MIN_PROFILE_GAMES {
        return None;
    }

    let overall_provisional = n_analysed < MIN_ESTABLISHED_N;
    let peer_band = cohort::resolve_band(games, summary.mean_accuracy).map(|(b, _, _)| b);
    let peer_score = peer_band.map(|b| cohort::elo_to_score(b.mid_elo));

    let openings_axis = axis_openings(&analysed, overall_provisional, peer_score);
    let tactics_axis = axis_tactics(&analysed, motifs, overall_provisional, peer_score);
    let blunder_axis = axis_blunder_control(&analysed, overall_provisional, peer_score);
    let conversion_axis = axis_conversion(conversion, ladder, overall_provisional, peer_score);
    let clock_axis = axis_clock(&analysed, time, overall_provisional, peer_score);

    let axes = vec![
        openings_axis,
        tactics_axis,
        blunder_axis,
        conversion_axis,
        clock_axis,
    ];

    let scores: Vec<f64> = axes.iter().filter_map(|a| a.score).collect();
    let elos: Vec<f64> = axes
        .iter()
        .filter_map(|a| a.estimated_elo.map(f64::from))
        .collect();
    let overall_score = stats::mean(&scores)
        .map(|v| (v * 10.0).round() / 10.0)
        .unwrap_or(50.0);
    let overall_elo = stats::mean(&elos).map(cohort::clamp_elo).unwrap_or(1500);

    Some(SkillProfile {
        provisional: overall_provisional,
        games_analysed: n_analysed,
        established_threshold: MIN_ESTABLISHED_N,
        overall_score,
        overall_elo,
        axes,
    })
}

fn axis_openings(
    analysed: &[&GameFacts],
    overall_provisional: bool,
    peer_score: Option<f64>,
) -> SkillAxis {
    let opening_accs: Vec<f64> = analysed
        .iter()
        .filter_map(|g| g.analysis.as_ref()?.phase_accuracy[0])
        .collect();
    let sample_n = opening_accs.len() as u32;
    let (score, estimated_elo, detail) = if let Some(mean_acc) = stats::mean(&opening_accs) {
        let elo = cohort::interpolate_elo(mean_acc, true, |b| b.opening_accuracy);
        (
            Some(cohort::elo_to_score(elo)),
            Some(cohort::clamp_elo(elo)),
            format!("{mean_acc:.1}% mean opening accuracy"),
        )
    } else {
        (None, None, "No opening phase data yet".to_string())
    };
    SkillAxis {
        id: SkillAxisId::Openings,
        label: SkillAxisId::Openings.label().to_string(),
        score,
        estimated_elo,
        cohort_score: peer_score,
        provisional: overall_provisional || sample_n < MIN_ESTABLISHED_N,
        sample_n,
        sample_unit: "games".to_string(),
        detail,
    }
}

fn axis_tactics(
    analysed: &[&GameFacts],
    motifs: &[TacticsMotifRow],
    overall_provisional: bool,
    peer_score: Option<f64>,
) -> SkillAxis {
    // Combine middlegame/overall accuracy with tactical sharpness (missed tactics & motif find rate).
    let mid_accs: Vec<f64> = analysed
        .iter()
        .filter_map(|g| {
            let a = g.analysis.as_ref()?;
            a.phase_accuracy[1].or(a.accuracy)
        })
        .collect();
    let sample_n = mid_accs.len() as u32;
    let Some(base_acc) = stats::mean(&mid_accs) else {
        return SkillAxis {
            id: SkillAxisId::Tactics,
            label: SkillAxisId::Tactics.label().to_string(),
            score: None,
            estimated_elo: None,
            cohort_score: peer_score,
            provisional: true,
            sample_n: 0,
            sample_unit: "games".to_string(),
            detail: "No tactical move data yet".to_string(),
        };
    };

    let mut base_elo = cohort::interpolate_elo(base_acc, true, |b| b.accuracy);

    // Tactical error adjustment (Misses + OneMoveTactic / Mate blunders per game).
    let tactical_errors: u32 = analysed
        .iter()
        .filter_map(|g| g.analysis.as_ref())
        .flat_map(|a| a.plies.iter())
        .filter(|p| {
            p.class == MoveClass::Miss
                || matches!(
                    p.cause,
                    Some(BlunderCause::OneMoveTactic | BlunderCause::Mate)
                )
        })
        .count() as u32;
    let tac_err_per_game = f64::from(tactical_errors) / f64::from(analysed.len().max(1) as u32);

    // Motif find rate adjustment when at least 5 tactical motif opportunities were observed.
    let found_total: u32 = motifs.iter().map(|m| m.found).sum();
    let missed_total: u32 = motifs.iter().map(|m| m.missed).sum();
    let motif_opps = found_total + missed_total;

    let mut adjustment = (0.6 - tac_err_per_game) * 140.0;
    let detail = if motif_opps >= 5 {
        let rate = f64::from(found_total) / f64::from(motif_opps);
        adjustment = adjustment * 0.5 + (rate - 0.55) * 320.0;
        format!(
            "{:.0}% tactics found ({found_total}/{motif_opps}) · {base_acc:.1}% middlegame acc",
            rate * 100.0
        )
    } else {
        format!("{base_acc:.1}% middlegame acc · {tac_err_per_game:.2} tactical misses/game")
    };

    base_elo = (base_elo + adjustment.clamp(-250.0, 250.0)).clamp(
        f64::from(cohort::ESTIMATED_ELO_MIN),
        f64::from(cohort::ESTIMATED_ELO_MAX),
    );

    SkillAxis {
        id: SkillAxisId::Tactics,
        label: SkillAxisId::Tactics.label().to_string(),
        score: Some(cohort::elo_to_score(base_elo)),
        estimated_elo: Some(cohort::clamp_elo(base_elo)),
        cohort_score: peer_score,
        provisional: overall_provisional || sample_n < MIN_ESTABLISHED_N,
        sample_n,
        sample_unit: "games".to_string(),
        detail,
    }
}

fn axis_blunder_control(
    analysed: &[&GameFacts],
    overall_provisional: bool,
    peer_score: Option<f64>,
) -> SkillAxis {
    let n_games = analysed.len() as u32;
    let mut blunders = 0u32;
    let mut errors = 0u32;
    let mut decisions = 0u32;
    for g in analysed {
        let Some(a) = &g.analysis else { continue };
        for p in &a.plies {
            if p.class == MoveClass::Blunder {
                blunders += 1;
            }
            if p.is_decision() {
                decisions += 1;
                if p.is_error() {
                    errors += 1;
                }
            }
        }
    }
    let blunders_per_game = f64::from(blunders) / f64::from(n_games.max(1));
    let elo_blunder =
        cohort::interpolate_elo(blunders_per_game, false, |b| b.blunder_rate_per_game);
    let elo = if decisions > 0 {
        let err_100 = f64::from(errors) * 100.0 / f64::from(decisions);
        let elo_err = cohort::interpolate_elo(err_100, false, |b| b.errors_per_100);
        0.6 * elo_blunder + 0.4 * elo_err
    } else {
        elo_blunder
    };
    SkillAxis {
        id: SkillAxisId::BlunderControl,
        label: SkillAxisId::BlunderControl.label().to_string(),
        score: Some(cohort::elo_to_score(elo)),
        estimated_elo: Some(cohort::clamp_elo(elo)),
        cohort_score: peer_score,
        provisional: overall_provisional || n_games < MIN_ESTABLISHED_N,
        sample_n: n_games,
        sample_unit: "games".to_string(),
        detail: format!("{blunders_per_game:.2} blunders/game ({blunders} total)"),
    }
}

fn axis_conversion(
    conversion: &Conversion,
    ladder: &ConversionLadder,
    overall_provisional: bool,
    peer_score: Option<f64>,
) -> SkillAxis {
    // Prefer the +3 pawns ahead ladder rung when at least 3 games reached it; otherwise fall back
    // to sustained winning positions from `Conversion`.
    let plus3 = ladder.ahead.iter().find(|r| r.pawns == 3);
    let (sample_n, rate, detail) = if let Some(rung) = plus3.filter(|r| r.games >= 3) {
        (
            rung.games,
            Some(rung.win_rate),
            format!(
                "{:.0}% won from +3 ({}W-{}D-{}L)",
                rung.win_rate * 100.0,
                rung.wins,
                rung.draws,
                rung.losses
            ),
        )
    } else if conversion.winning_games > 0 {
        let r = f64::from(conversion.winning_won) / f64::from(conversion.winning_games);
        (
            conversion.winning_games,
            Some(r),
            format!(
                "{:.0}% won from winning positions ({}W-{}D-{}L)",
                r * 100.0,
                conversion.winning_won,
                conversion.winning_drawn,
                conversion.winning_lost
            ),
        )
    } else {
        (0, None, "No winning positions reached yet".to_string())
    };

    let (score, estimated_elo) = match rate {
        Some(r) => {
            let elo = cohort::interpolate_elo(r, true, |b| b.conversion_plus3);
            (
                Some(cohort::elo_to_score(elo)),
                Some(cohort::clamp_elo(elo)),
            )
        }
        None => (None, None),
    };

    SkillAxis {
        id: SkillAxisId::Conversion,
        label: SkillAxisId::Conversion.label().to_string(),
        score,
        estimated_elo,
        cohort_score: peer_score,
        provisional: overall_provisional || sample_n < MIN_ESTABLISHED_N,
        sample_n,
        sample_unit: "winning games".to_string(),
        detail,
    }
}

fn axis_clock(
    analysed: &[&GameFacts],
    time: &TimeProfile,
    overall_provisional: bool,
    peer_score: Option<f64>,
) -> SkillAxis {
    let clock_games = time.games_with_clock;
    if clock_games == 0 {
        return SkillAxis {
            id: SkillAxisId::Clock,
            label: SkillAxisId::Clock.label().to_string(),
            score: None,
            estimated_elo: None,
            cohort_score: peer_score,
            provisional: true,
            sample_n: 0,
            sample_unit: "timed games".to_string(),
            detail: "No clock data recorded in these games".to_string(),
        };
    }

    let scramble_rate = f64::from(time.scramble_games) / f64::from(clock_games);
    let elo_scramble = cohort::interpolate_elo(scramble_rate, false, |b| b.scramble_rate);

    let mut elo = if time.losses >= 5 {
        let flag_share = f64::from(time.losses_on_time) / f64::from(time.losses);
        let elo_flag = cohort::interpolate_elo(flag_share, false, |b| b.flag_loss_share);
        0.65 * elo_scramble + 0.35 * elo_flag
    } else {
        elo_scramble
    };

    // Penalize steep error spikes when moving under low/scramble/forced pressure vs calm clock.
    let (mut calm_n, mut calm_err, mut low_n, mut low_err) = (0u32, 0u32, 0u32, 0u32);
    for g in analysed {
        let Some(a) = &g.analysis else { continue };
        for p in a.plies.iter().filter(|p| p.is_decision()) {
            match p.pressure {
                Some(Pressure::Comfortable | Pressure::Moderate) => {
                    calm_n += 1;
                    if p.is_error() {
                        calm_err += 1;
                    }
                }
                Some(Pressure::Low | Pressure::Scramble | Pressure::Forced) => {
                    low_n += 1;
                    if p.is_error() {
                        low_err += 1;
                    }
                }
                None => {}
            }
        }
    }
    if calm_n >= 10 && low_n >= 10 {
        let gap =
            (f64::from(low_err) / f64::from(low_n)) - (f64::from(calm_err) / f64::from(calm_n));
        // Typical gap is ~0.08; larger spikes penalize clock score, steadier play rewards it.
        elo = (elo + (0.08 - gap) * 800.0).clamp(
            f64::from(cohort::ESTIMATED_ELO_MIN),
            f64::from(cohort::ESTIMATED_ELO_MAX),
        );
    }

    let detail = if time.losses > 0 && time.losses_on_time > 0 {
        format!(
            "{:.0}% scramble games · {} of {} losses on time",
            scramble_rate * 100.0,
            time.losses_on_time,
            time.losses
        )
    } else {
        format!(
            "{:.0}% scramble games across {clock_games} timed games",
            scramble_rate * 100.0
        )
    };

    SkillAxis {
        id: SkillAxisId::Clock,
        label: SkillAxisId::Clock.label().to_string(),
        score: Some(cohort::elo_to_score(elo)),
        estimated_elo: Some(cohort::clamp_elo(elo)),
        cohort_score: peer_score,
        provisional: overall_provisional || clock_games < MIN_ESTABLISHED_N,
        sample_n: clock_games,
        sample_unit: "timed games".to_string(),
        detail,
    }
}
