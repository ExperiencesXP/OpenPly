//! Static peer-cohort reference curves by Elo band.
//!
//! Embedded at compile time from `src/data/cohort_benchmarks.json` — zero telemetry, zero network
//! calls. Used both to show `"You vs typical 1400–1600s"` benchmarks and to map the 5-axis skill
//! profile metrics onto a documented, monotone 0–100 score and estimated skill Elo.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::MIN_PROFILE_GAMES;
use crate::model::{
    CohortBenchmark, CohortDeltaStatus, CohortMetricComparison, ConversionLadder, GameFacts,
    TimeProfile,
};
use crate::stats;

/// Score 0 corresponds to 600 Elo; score 100 corresponds to 2400 Elo (18 Elo per score point).
pub const SCORE_ELO_FLOOR: f64 = 600.0;
pub const SCORE_ELO_SPAN: f64 = 1800.0;
pub const ESTIMATED_ELO_MIN: u16 = 400;
pub const ESTIMATED_ELO_MAX: u16 = 2600;

#[derive(Debug, Clone, Deserialize)]
pub struct CohortTable {
    pub version: String,
    pub source: String,
    pub bands: Vec<CohortBand>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CohortBand {
    pub id: String,
    pub label: String,
    pub min_elo: u16,
    pub max_elo: u16,
    pub mid_elo: f64,
    pub accuracy: f64,
    pub opening_accuracy: f64,
    pub blunder_rate_per_game: f64,
    pub errors_per_100: f64,
    pub conversion_plus3: f64,
    pub conversion_plus5: f64,
    pub conversion_plus8: f64,
    pub save_minus3: f64,
    pub scramble_rate: f64,
    pub flag_loss_share: f64,
}

static TABLE: OnceLock<CohortTable> = OnceLock::new();

/// Return the embedded, versioned static cohort reference table.
pub fn table() -> &'static CohortTable {
    TABLE.get_or_init(|| {
        serde_json::from_str(include_str!("data/cohort_benchmarks.json"))
            .expect("embedded cohort_benchmarks.json must be valid JSON")
    })
}

/// Convert an estimated Elo into the 0..=100 axis score.
pub fn elo_to_score(elo: f64) -> f64 {
    let raw = ((elo - SCORE_ELO_FLOOR) / SCORE_ELO_SPAN * 100.0).clamp(0.0, 100.0);
    (raw * 10.0).round() / 10.0
}

/// Clamp and round a continuous Elo estimate to a display `u16`.
pub fn clamp_elo(elo: f64) -> u16 {
    elo.round()
        .clamp(f64::from(ESTIMATED_ELO_MIN), f64::from(ESTIMATED_ELO_MAX)) as u16
}

/// Lookup the rating band containing `elo`.
pub fn band_for_elo(elo: u16) -> &'static CohortBand {
    let bands = &table().bands;
    bands
        .iter()
        .find(|b| elo >= b.min_elo && elo < b.max_elo)
        .unwrap_or_else(|| bands.last().expect("cohort table is non-empty"))
}

/// Piecewise-linear interpolation from a metric value onto the cohort `mid_elo` curve.
///
/// When `higher_is_better` is true, `metric(band)` must be strictly increasing across bands; when
/// false, strictly decreasing. Values beyond the endpoints extrapolate mildly and clamp to
/// `[ESTIMATED_ELO_MIN, ESTIMATED_ELO_MAX]`.
pub fn interpolate_elo(
    value: f64,
    higher_is_better: bool,
    metric: impl Fn(&CohortBand) -> f64,
) -> f64 {
    let bands = &table().bands;
    debug_assert!(bands.len() >= 2);
    let points: Vec<(f64, f64)> = bands.iter().map(|b| (metric(b), b.mid_elo)).collect();

    if higher_is_better {
        if value <= points[0].0 {
            let (x0, y0) = points[0];
            let (x1, y1) = points[1];
            let slope = (y1 - y0) / (x1 - x0).max(1e-6);
            return (y0 + (value - x0) * slope)
                .clamp(f64::from(ESTIMATED_ELO_MIN), f64::from(ESTIMATED_ELO_MAX));
        }
        for w in points.windows(2) {
            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
            if value <= x1 {
                let t = ((value - x0) / (x1 - x0).max(1e-6)).clamp(0.0, 1.0);
                return y0 + t * (y1 - y0);
            }
        }
        let (x0, y0) = points[points.len() - 2];
        let (x1, y1) = points[points.len() - 1];
        let slope = (y1 - y0) / (x1 - x0).max(1e-6);
        (y1 + (value - x1) * slope)
            .clamp(f64::from(ESTIMATED_ELO_MIN), f64::from(ESTIMATED_ELO_MAX))
    } else {
        // Metric decreases as Elo rises (e.g., blunder rate, scramble rate).
        if value >= points[0].0 {
            let (x0, y0) = points[0];
            let (x1, y1) = points[1];
            let slope = (y1 - y0) / (x1 - x0).min(-1e-6);
            return (y0 + (value - x0) * slope)
                .clamp(f64::from(ESTIMATED_ELO_MIN), f64::from(ESTIMATED_ELO_MAX));
        }
        for w in points.windows(2) {
            let ((x0, y0), (x1, y1)) = (w[0], w[1]);
            if value >= x1 {
                let t = ((x0 - value) / (x0 - x1).max(1e-6)).clamp(0.0, 1.0);
                return y0 + t * (y1 - y0);
            }
        }
        let (x0, y0) = points[points.len() - 2];
        let (x1, y1) = points[points.len() - 1];
        let slope = (y1 - y0) / (x1 - x0).min(-1e-6);
        (y1 + (value - x1) * slope)
            .clamp(f64::from(ESTIMATED_ELO_MIN), f64::from(ESTIMATED_ELO_MAX))
    }
}

/// Pick the player's peer cohort band from their recent ratings (or accuracy estimate when unrated).
pub fn resolve_band(
    games: &[GameFacts],
    mean_accuracy: Option<f64>,
) -> Option<(&'static CohortBand, Option<u16>, bool)> {
    // Games are ordered newest-first; take up to the 20 most recent rated games of the platform
    // played last, as ratings of different platforms do not compare.
    let platform = games
        .iter()
        .find(|g| g.user_rating.is_some())
        .map(|g| g.platform);
    let ratings: Vec<f64> = games
        .iter()
        .filter(|g| Some(g.platform) == platform)
        .filter_map(|g| g.user_rating.map(f64::from))
        .take(20)
        .collect();
    if let Some(med) = stats::median(&ratings) {
        let r = med.round().clamp(100.0, 3500.0) as u16;
        return Some((band_for_elo(r), Some(r), false));
    }
    let acc = mean_accuracy?;
    let est = clamp_elo(interpolate_elo(acc, true, |b| b.accuracy));
    Some((band_for_elo(est), None, true))
}

fn classify_delta(delta: f64, higher_is_better: bool, par_tolerance: f64) -> CohortDeltaStatus {
    let signed = if higher_is_better { delta } else { -delta };
    if signed > par_tolerance {
        CohortDeltaStatus::Above
    } else if signed < -par_tolerance {
        CohortDeltaStatus::Below
    } else {
        CohortDeltaStatus::OnPar
    }
}

/// Build the `"You vs typical <band>s"` peer cohort comparison.
pub fn benchmark(
    games: &[GameFacts],
    mean_accuracy: Option<f64>,
    time: &TimeProfile,
    ladder: &ConversionLadder,
) -> Option<CohortBenchmark> {
    let analysed: Vec<&GameFacts> = games.iter().filter(|g| g.analysis.is_some()).collect();
    if analysed.is_empty() {
        return None;
    }
    let (band, player_rating, rating_estimated) = resolve_band(games, mean_accuracy)?;

    let analysed_n = analysed.len() as u32;
    let blunders: u32 = analysed
        .iter()
        .filter_map(|g| g.analysis.as_ref())
        .flat_map(|a| a.plies.iter())
        .filter(|p| p.class == openply_core::MoveClass::Blunder)
        .count() as u32;
    let blunder_rate = f64::from(blunders) / f64::from(analysed_n);

    let plus3 = ladder.ahead.iter().find(|r| r.pawns == 3);
    let conv_val = plus3.filter(|r| r.games > 0).map(|r| r.win_rate * 100.0);
    let conv_n = plus3.map_or(0, |r| r.games);

    let clock_n = time.games_with_clock;
    let clock_val =
        (clock_n > 0).then(|| f64::from(time.scramble_games) / f64::from(clock_n) * 100.0);

    let make = |id: &str,
                label: &str,
                player: Option<f64>,
                cohort: f64,
                higher_is_better: bool,
                unit: &str,
                sample_n: u32,
                tol: f64| {
        let delta = player.map(|p| ((p - cohort) * 100.0).round() / 100.0);
        let status = match delta {
            Some(d) if sample_n >= MIN_PROFILE_GAMES => classify_delta(d, higher_is_better, tol),
            _ => CohortDeltaStatus::InsufficientData,
        };
        CohortMetricComparison {
            id: id.to_string(),
            label: label.to_string(),
            player_value: player.map(|p| (p * 100.0).round() / 100.0),
            cohort_value: (cohort * 100.0).round() / 100.0,
            delta,
            higher_is_better,
            unit: unit.to_string(),
            sample_n,
            status,
        }
    };

    let metrics = vec![
        make(
            "accuracy",
            "Accuracy",
            mean_accuracy,
            band.accuracy,
            true,
            "percent",
            analysed_n,
            1.5,
        ),
        make(
            "blunder_rate",
            "Blunders / game",
            Some(blunder_rate),
            band.blunder_rate_per_game,
            false,
            "per_game",
            analysed_n,
            0.2,
        ),
        make(
            "conversion",
            "Conversion (+3)",
            conv_val,
            band.conversion_plus3 * 100.0,
            true,
            "percent",
            conv_n,
            4.0,
        ),
        make(
            "clock_trouble",
            "Clock trouble",
            clock_val,
            band.scramble_rate * 100.0,
            false,
            "percent",
            clock_n,
            4.0,
        ),
    ];

    Some(CohortBenchmark {
        version: table().version.clone(),
        band_id: band.id.clone(),
        band_label: band.label.clone(),
        player_rating,
        rating_estimated,
        metrics,
    })
}
