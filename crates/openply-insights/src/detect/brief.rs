//! Deterministic Coach Brief: concise 2–3 sentence narrative summarizing top strength, top
//! bottleneck, and concrete next focus directly from the report's ranked evidence.

use crate::model::*;

/// Take the first clean sentence of a claim's advice string.
fn first_sentence(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if let Some(pos) = trimmed.find(". ") {
        format!("{}.", &trimmed[..pos])
    } else if trimmed.ends_with('.') {
        trimmed.to_string()
    } else {
        format!("{trimmed}.")
    }
}

pub fn build(
    games_analysed: u32,
    summary: &Summary,
    skill_profile: Option<&SkillProfile>,
    cohort: Option<&CohortBenchmark>,
    claims: &[Claim],
    focus: &[Focus],
    tactics_motifs: &[TacticsMotifRow],
    conversion_ladder: &ConversionLadder,
    game_bands: &[GameQualityBand],
) -> Option<CoachBrief> {
    if games_analysed == 0 {
        return None;
    }

    let provisional = games_analysed < MIN_ESTABLISHED_N;
    let headline = if provisional {
        format!("Provisional coach brief ({games_analysed}/{MIN_ESTABLISHED_N} games)")
    } else {
        "Coach brief".to_string()
    };

    // Cold-start 1..4 analysed games: still provide an honest short summary.
    if games_analysed < MIN_PROFILE_GAMES {
        let acc_part = summary
            .mean_accuracy
            .map(|a| format!(" averaging {a:.1}% accuracy"))
            .unwrap_or_default();
        let need_profile = MIN_PROFILE_GAMES - games_analysed;
        let narrative = format!(
            "Early snapshot from {games_analysed} analysed {}{acc_part}. Analyse {need_profile} more {} to unlock your provisional 5-axis Skill Profile and peer benchmark, and {} more for statistically established findings.",
            if games_analysed == 1 { "game" } else { "games" },
            if need_profile == 1 { "game" } else { "games" },
            MIN_ESTABLISHED_N - games_analysed
        );
        return Some(CoachBrief {
            headline,
            narrative,
            provisional: true,
            top_strength: None,
            top_bottleneck: None,
            next_focus: Some(format!(
                "Analyse {need_profile} more games to unlock your 5-axis profile"
            )),
        });
    }

    // ---- Identify top strength ----
    let best_axis = skill_profile.and_then(|sp| {
        sp.axes
            .iter()
            .filter_map(|a| Some((a, a.score?)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(a, _)| a)
    });
    let strength_claim = claims
        .iter()
        .find(|c| c.kind == Kind::Strength && c.status == Status::Established)
        .or_else(|| {
            claims
                .iter()
                .find(|c| c.kind == Kind::Strength && c.status == Status::Emerging)
        });

    let top_strength = match (best_axis, strength_claim) {
        (Some(ax), _) => Some(format!("{} ({:.0}/100)", ax.label, ax.score.unwrap_or(0.0))),
        (None, Some(c)) => Some(c.title.clone()),
        (None, None) => None,
    };

    // ---- Identify top bottleneck ----
    let worst_axis = skill_profile.and_then(|sp| {
        sp.axes
            .iter()
            .filter_map(|a| Some((a, a.score?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(a, _)| a)
    });
    let top_focus = focus.first();
    let worst_motif = tactics_motifs.iter().find(|m| m.missed + m.allowed >= 2);
    let thrown_band = game_bands
        .iter()
        .find(|b| b.id == GameQualityBandId::ThrownByOneMove && b.games > 0);
    let plus3 = conversion_ladder
        .ahead
        .iter()
        .find(|r| r.pawns == 3 && r.games >= 3);

    let top_bottleneck = if let Some(f) = top_focus {
        let pts = f
            .rating_points
            .filter(|p| *p >= 1.0)
            .map(|p| format!(" (~+{:.0} rating)", p.round()))
            .unwrap_or_default();
        Some(format!("{}{pts}", f.headline))
    } else if let Some(ax) = worst_axis {
        Some(format!("{} ({:.0}/100)", ax.label, ax.score.unwrap_or(0.0)))
    } else {
        None
    };

    // ---- Sentence 1: Standing + Top Strength ----
    let cohort_clause = cohort
        .map(|c| {
            let acc = summary
                .mean_accuracy
                .map(|a| format!("{a:.1}% accuracy, "))
                .unwrap_or_default();
            format!(" ({acc}vs typical {}s)", c.band_label)
        })
        .unwrap_or_else(|| {
            summary
                .mean_accuracy
                .map(|a| format!(" ({a:.1}% accuracy)"))
                .unwrap_or_default()
        });

    let sample_prefix = if provisional {
        format!("From a provisional sample of {games_analysed} analysed games{cohort_clause}")
    } else {
        format!("Across {games_analysed} analysed games{cohort_clause}")
    };

    let s1 = match (best_axis, strength_claim) {
        (Some(ax), Some(sc)) => format!(
            "{sample_prefix}, your strongest axis is {} ({:.0}/100, ~{} est.), backed by {}.",
            ax.label,
            ax.score.unwrap_or(0.0),
            ax.estimated_elo.unwrap_or(1500),
            sc.title.to_lowercase()
        ),
        (Some(ax), None) => format!(
            "{sample_prefix}, your strongest axis is {} ({:.0}/100, ~{} est. — {}).",
            ax.label,
            ax.score.unwrap_or(0.0),
            ax.estimated_elo.unwrap_or(1500),
            ax.detail
        ),
        (None, Some(sc)) => format!(
            "{sample_prefix}, your clearest strength is {}.",
            sc.title.to_lowercase()
        ),
        (None, None) => format!("{sample_prefix}, your play is balanced across phases."),
    };

    // ---- Sentence 2: Top Bottleneck ----
    let s2 = if let Some(f) = top_focus {
        let axis_tail = worst_axis
            .map(|ax| {
                format!(
                    ", with {} trailing at {:.0}/100",
                    ax.label,
                    ax.score.unwrap_or(0.0)
                )
            })
            .unwrap_or_default();
        let impact_tail = f
            .rating_points
            .filter(|p| *p >= 1.0)
            .map(|p| format!(" (about +{:.0} rating upside)", p.round()))
            .unwrap_or_default();
        format!(
            "Your top bottleneck is \"{}\"{impact_tail}{axis_tail}.",
            f.headline
        )
    } else if let Some(ax) = worst_axis {
        let extra = if let Some(b) = thrown_band.filter(|b| b.share >= 0.15) {
            format!(
                ", and {:.0}% of your games were thrown by a single move",
                b.share * 100.0
            )
        } else if let Some(r) = plus3.filter(|r| r.win_rate < 0.75) {
            format!(
                ", converting only {:.0}% of +3 advantages into wins",
                r.win_rate * 100.0
            )
        } else {
            String::new()
        };
        format!(
            "Your main room to grow is {} ({:.0}/100 — {}){extra}.",
            ax.label,
            ax.score.unwrap_or(0.0),
            ax.detail
        )
    } else {
        "No single bottleneck stands out beyond normal game-to-game variance yet.".to_string()
    };

    // ---- Sentence 3: Concrete Next Focus ----
    let (s3, next_focus) = if let Some(f) = top_focus.filter(|f| !f.action.trim().is_empty()) {
        let step = first_sentence(&f.action);
        (format!("Next focus: {step}"), Some(step))
    } else if let Some(m) = worst_motif {
        let step = format!(
            "Review your {} missed/allowed {} examples and drill that motif before your next session.",
            m.missed + m.allowed,
            m.label.to_lowercase()
        );
        (format!("Next focus: {step}"), Some(step))
    } else if let Some(b) = thrown_band {
        let step = format!(
            "Replay your {} one-move throws to build a pre-move blunder check.",
            b.games
        );
        (format!("Next focus: {step}"), Some(step))
    } else if let Some(ax) = worst_axis {
        let step = format!(
            "Spend your next study block tightening {}.",
            ax.label.to_lowercase()
        );
        (format!("Next focus: {step}"), Some(step))
    } else {
        let step = "Keep analysing new games to sharpen your profile.".to_string();
        (format!("Next focus: {step}"), Some(step))
    };

    Some(CoachBrief {
        headline,
        narrative: format!("{s1} {s2} {s3}"),
        provisional,
        top_strength,
        top_bottleneck,
        next_focus,
    })
}
