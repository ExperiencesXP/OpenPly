//! Accuracy. Default: Lichess `AccuracyPercent.scala` exactly (per-move term including the +1,
//! window `((n-1)/10)` squeezed to 2..8, volatility weights squeezed to 0.5..12, final =
//! (volatility-weighted mean + harmonic mean) / 2). Option: chess.com-style expected-points
//! approximation (CAPS2 is unpublished; this is documented as an approximation). Forced moves are
//! excluded in both.
//!
//! Ported from Lichess `modules/analyse/src/main/AccuracyPercent.scala` (read 2026-11-23 at
//! `master`, <https://github.com/lichess-org/lila/blob/master/modules/analyse/src/main/AccuracyPercent.scala>)
//! and the helpers it calls, `scalalib/lila/src/main/scala/Maths.scala`
//! (`harmonicMean`, `weightedMean`, `standardDeviation` — population variance). The code these
//! constants come from is quoted in R3 §3.3.
//!
//! **chess.com-style option.** chess.com does not publish CAPS2 (R3 §2). What it does publish:
//! each move falls into one of five buckets that "has its own score", "book moves are always
//! scored as 'best'", it then "mostly averages everything", it smooths by "reducing the penalty for
//! multiple blunders", and "the majority of scores now fall mostly between 50 and 95". The
//! approximation below implements exactly that shape — bucket scores, arithmetic mean, book as
//! best, forced excluded, a harmonic-series discount for repeated blunders — and is labelled an
//! approximation wherever it surfaces.

use openply_core::{
    AccuracyMethod, AccuracyReport, Color, MoveClass, Phase, PlyAnalysis, SideAccuracy,
};

use crate::grade::loss_band;

/// `AccuracyPercent.fromWinPercents`: amplitude of the fitted exponential.
pub const LICHESS_ACCURACY_A: f64 = 103.1668100711649;
/// `AccuracyPercent.fromWinPercents`: decay constant, per win-percentage point.
pub const LICHESS_ACCURACY_K: f64 = 0.04354415386753951;
/// `AccuracyPercent.fromWinPercents`: vertical offset of the fitted exponential.
pub const LICHESS_ACCURACY_B: f64 = -3.166924740191411;
/// `AccuracyPercent.fromWinPercents`: the `+1` "uncertainty bonus (due to imperfect analysis)"
/// that most reimplementations drop (R3 §3.3).
pub const LICHESS_UNCERTAINTY_BONUS: f64 = 1.0;

/// `AccuracyPercent.gameAccuracy`: `((cps.size - 1) / 10).squeeze(2, 8)`.
const WINDOW_DIVISOR: usize = 10;
const WINDOW_MIN: usize = 2;
const WINDOW_MAX: usize = 8;
/// `AccuracyPercent.gameAccuracy`: `.squeeze(0.5, 12)` on the per-window volatility.
const VOLATILITY_MIN: f64 = 0.5;
const VOLATILITY_MAX: f64 = 12.0;

/// chess.com-style bucket scores (0..100 per move). Unpublished on chess.com; our stand-in, chosen
/// so a typical game lands inside chess.com's published 50..95 band (R3 §2).
pub const CHESSCOM_BEST_SCORE: f64 = 100.0;
pub const CHESSCOM_EXCELLENT_SCORE: f64 = 95.0;
pub const CHESSCOM_GOOD_SCORE: f64 = 88.0;
pub const CHESSCOM_INACCURACY_SCORE: f64 = 75.0;
pub const CHESSCOM_MISTAKE_SCORE: f64 = 55.0;
pub const CHESSCOM_BLUNDER_SCORE: f64 = 25.0;

/// Lichess per-move accuracy from the mover's win% before and after (0..100).
pub fn lichess_move_accuracy(win_before: f64, win_after: f64) -> f64 {
    if win_after >= win_before {
        return 100.0;
    }
    let win_diff = win_before - win_after;
    let raw = LICHESS_ACCURACY_A * (-LICHESS_ACCURACY_K * win_diff).exp() + LICHESS_ACCURACY_B;
    (raw + LICHESS_UNCERTAINTY_BONUS).clamp(0.0, 100.0)
}

/// chess.com-style score for one move, from its loss band. Book moves are scored as best, as
/// chess.com states.
pub fn chesscom_move_score(ep_loss: f64, is_engine_best: bool, is_book: bool) -> f64 {
    if is_book {
        return CHESSCOM_BEST_SCORE;
    }
    match loss_band(ep_loss, is_engine_best) {
        MoveClass::Best => CHESSCOM_BEST_SCORE,
        MoveClass::Excellent => CHESSCOM_EXCELLENT_SCORE,
        MoveClass::Good => CHESSCOM_GOOD_SCORE,
        MoveClass::Inaccuracy => CHESSCOM_INACCURACY_SCORE,
        MoveClass::Mistake => CHESSCOM_MISTAKE_SCORE,
        _ => CHESSCOM_BLUNDER_SCORE,
    }
}

/// Accuracy report for a graded game. `white_pov_win_percents` has one entry per position
/// (moves + 1), from White's point of view, used for Lichess's volatility weights.
pub fn accuracy_report(
    plies: &[PlyAnalysis],
    white_pov_win_percents: &[f64],
    phase_starts: [Option<u16>; 2],
    method: AccuracyMethod,
) -> AccuracyReport {
    let last_ply = plies
        .len()
        .min(white_pov_win_percents.len().saturating_sub(1)) as u16;
    let mut report = AccuracyReport {
        method,
        white: SideAccuracy {
            overall: None,
            opening: None,
            middlegame: None,
            endgame: None,
        },
        black: SideAccuracy {
            overall: None,
            opening: None,
            middlegame: None,
            endgame: None,
        },
    };
    if last_ply == 0 {
        return report;
    }

    let middlegame_start = phase_starts[0];
    let endgame_start = phase_starts[1];

    let overall = range_samples(plies, white_pov_win_percents, 1, last_ply);
    let opening = range_samples(
        plies,
        white_pov_win_percents,
        1,
        middlegame_start.map_or(last_ply, |start| start.saturating_sub(1)),
    );
    let middlegame = middlegame_start.map_or_else(Vec::new, |start| {
        range_samples(
            plies,
            white_pov_win_percents,
            start,
            endgame_start.map_or(last_ply, |end| end.saturating_sub(1)),
        )
    });
    let endgame = endgame_start.map_or_else(Vec::new, |start| {
        range_samples(plies, white_pov_win_percents, start, last_ply)
    });

    for color in [Color::White, Color::Black] {
        let side = SideAccuracy {
            overall: aggregate(&overall, color, method),
            opening: aggregate(&opening, color, method),
            middlegame: aggregate(&middlegame, color, method),
            endgame: aggregate(&endgame, color, method),
        };
        match color {
            Color::White => report.white = side,
            Color::Black => report.black = side,
        }
    }
    report
}

/// One non-forced move of one colour, with everything the two aggregations need.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Sample {
    color: Color,
    /// Lichess per-move accuracy.
    lichess: f64,
    ep_loss: f64,
    is_engine_best: bool,
    is_book: bool,
    class: MoveClass,
    /// Lichess volatility weight for this move (0 when the window was unavailable).
    weight: f64,
}

/// Samples for plies `lo..=hi` (1-based), with Lichess windows computed *inside* that range — which
/// is what `phaseAccuracies` does when it re-runs `gameAccuracy` on a phase's slice.
fn range_samples(
    plies: &[PlyAnalysis],
    white_pov_win_percents: &[f64],
    lo: u16,
    hi: u16,
) -> Vec<Sample> {
    if lo == 0 || hi < lo {
        return Vec::new();
    }
    let start = (lo as usize) - 1;
    let end = (hi as usize + 1).min(white_pov_win_percents.len());
    let end = end.min(plies.len() + 1);
    if start + 1 >= end {
        return Vec::new();
    }
    let positions = &white_pov_win_percents[start..end];
    let window = window_size(positions.len());
    let weights = volatility_weights(positions, window);

    let mut samples = Vec::with_capacity(positions.len() - 1);
    for (offset, pair) in positions.windows(2).enumerate() {
        let Some(ply) = plies.get(start + offset) else {
            break;
        };
        if ply.class == MoveClass::Forced {
            continue;
        }
        let (before, after) = mover_win_percents(ply.color, pair[0], pair[1]);
        samples.push(Sample {
            color: ply.color,
            lichess: lichess_move_accuracy(before, after),
            // The stored classification loss (rules `openply-grading-8`), not the subtraction of
            // the two Lichess display values: docs/review-spec.md section 3.3.
            ep_loss: ply.ep_loss.max(0.0),
            is_engine_best: scores_as_engine_move(ply.class),
            is_book: ply.class == MoveClass::Book,
            class: ply.class,
            weight: weights.get(offset).copied().unwrap_or(0.0),
        });
    }
    samples
}

/// Classes that are the engine's move or better for the chess.com-style buckets: a Brilliant or
/// Great move is at least as good as Best, so it scores as Best rather than falling through to the
/// loss bands (where a non-engine move tops out at Excellent).
fn scores_as_engine_move(class: MoveClass) -> bool {
    matches!(
        class,
        MoveClass::Best | MoveClass::Brilliant | MoveClass::Great
    )
}

/// Win percentages from the mover's point of view. `white_pov_win_percents` are White's, so Black's
/// are the complement; the *difference* the Lichess formula uses is the same either way.
fn mover_win_percents(color: Color, white_before: f64, white_after: f64) -> (f64, f64) {
    match color {
        Color::White => (white_before, white_after),
        Color::Black => (100.0 - white_before, 100.0 - white_after),
    }
}

/// `((n - 1) / 10).squeeze(2, 8)`, `n` = number of positions in the range.
fn window_size(positions: usize) -> usize {
    (positions.saturating_sub(1) / WINDOW_DIVISOR).clamp(WINDOW_MIN, WINDOW_MAX)
}

/// Lichess's weights: one per move, the population standard deviation of the win percentages in the
/// window starting at that move, squeezed to 0.5..12.
///
/// `windowSize - 2` copies of the first window are prepended (`List.fill(windowSize.atMost(n) - 2)`)
/// so that the first moves borrow the volatility of the opening window.
fn volatility_weights(positions: &[f64], window: usize) -> Vec<f64> {
    let head_len = window.min(positions.len());
    let repeats = head_len.saturating_sub(2);
    let mut weights = Vec::with_capacity(repeats + positions.len());
    for _ in 0..repeats {
        weights.push(volatility(&positions[..head_len]));
    }
    if window > 0 && positions.len() >= window {
        for start in 0..=positions.len() - window {
            weights.push(volatility(&positions[start..start + window]));
        }
    }
    weights
}

fn volatility(values: &[f64]) -> f64 {
    standard_deviation(values).clamp(VOLATILITY_MIN, VOLATILITY_MAX)
}

/// Population standard deviation, `Maths.standardDeviation` (divides by `n`, not `n - 1`).
fn standard_deviation(values: &[f64]) -> f64 {
    if values.is_empty() {
        return 0.0;
    }
    let count = values.len() as f64;
    let mean = values.iter().sum::<f64>() / count;
    let variance = values
        .iter()
        .map(|value| (value - mean).powi(2))
        .sum::<f64>()
        / count;
    variance.sqrt()
}

/// `Maths.harmonicMean`: `len / sum(1 / max(1, v))` — the floor at 1 is Lichess's, and it is why a
/// zero-accuracy move cannot make the whole game zero.
fn harmonic_mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let denominator: f64 = values.iter().map(|value| 1.0 / value.max(1.0)).sum();
    Some(values.len() as f64 / denominator)
}

fn aggregate(samples: &[Sample], color: Color, method: AccuracyMethod) -> Option<f64> {
    match method {
        AccuracyMethod::Lichess => lichess_side_accuracy(samples, color),
        AccuracyMethod::ChessComStyle => chesscom_side_accuracy(samples, color),
    }
}

/// `(volatility-weighted mean + harmonic mean) / 2` over the colour's non-forced moves.
fn lichess_side_accuracy(samples: &[Sample], color: Color) -> Option<f64> {
    let mut weighted_sum = 0.0;
    let mut weight_sum = 0.0;
    let mut accuracies = Vec::new();
    for sample in samples
        .iter()
        .filter(|sample| sample.color == color && sample.weight > 0.0)
    {
        weighted_sum += sample.lichess * sample.weight;
        weight_sum += sample.weight;
        accuracies.push(sample.lichess);
    }
    if weight_sum == 0.0 || accuracies.is_empty() {
        return None;
    }
    let weighted_mean = weighted_sum / weight_sum;
    let harmonic = harmonic_mean(&accuracies)?;
    Some((weighted_mean + harmonic) / 2.0)
}

/// chess.com-style: arithmetic ("mostly average everything") over the colour's non-forced moves,
/// with the n-th blunder discounted to `100 - (100 - base) / n` so the total penalty grows like the
/// harmonic series instead of linearly.
fn chesscom_side_accuracy(samples: &[Sample], color: Color) -> Option<f64> {
    let mut total = 0.0;
    let mut count = 0u32;
    let mut blunders = 0u32;
    for sample in samples.iter().filter(|sample| sample.color == color) {
        if sample.class == MoveClass::Forced {
            continue;
        }
        let base = chesscom_move_score(sample.ep_loss, sample.is_engine_best, sample.is_book);
        let score = if base == CHESSCOM_BLUNDER_SCORE {
            blunders += 1;
            CHESSCOM_BEST_SCORE - (CHESSCOM_BEST_SCORE - base) / f64::from(blunders)
        } else {
            base
        };
        total += score;
        count += 1;
    }
    (count > 0).then(|| total / f64::from(count))
}

/// Phase a ply belongs to, from the phase starts (1-based plies, `[middlegame, endgame]`).
pub fn phase_of_ply(ply: u16, phase_starts: [Option<u16>; 2]) -> Phase {
    let [middlegame_start, endgame_start] = phase_starts;
    if endgame_start.is_some_and(|start| ply >= start) {
        Phase::Endgame
    } else if middlegame_start.is_some_and(|start| ply >= start) {
        Phase::Middlegame
    } else {
        Phase::Opening
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grade::ep_loss;
    use openply_core::Score;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    /// `AccuracyPercent.fromWinPercents`, evaluated in Python (2026-11-23) for a handful of inputs.
    #[test]
    fn per_move_term_matches_lichess() {
        for (before, after, expected) in [
            (52.117, 51.379, 97.737_263_382_795_33),
            (60.0, 50.0, 64.579_828_453_720_67),
            (80.0, 20.0, 5.399_328_234_910_814),
            (100.0, 0.0, 0.0),
            (55.0, 54.5, 98.778_004_849_389_9),
        ] {
            approx(lichess_move_accuracy(before, after), expected);
        }
    }

    #[test]
    fn per_move_term_never_rewards_a_move() {
        // A move that holds or improves the win percentage scores 100, never more.
        approx(lichess_move_accuracy(50.0, 50.0), 100.0);
        approx(lichess_move_accuracy(40.0, 60.0), 100.0);
        // The +1 bonus is inside the clamp, so 90 -> 89.9 is 100, not 100.55.
        approx(lichess_move_accuracy(90.0, 89.9), 100.0);
    }

    #[test]
    fn window_size_squeezes_to_two_and_eight() {
        assert_eq!(window_size(1), 2);
        assert_eq!(window_size(11), 2);
        assert_eq!(window_size(21), 2);
        assert_eq!(window_size(31), 3);
        assert_eq!(window_size(61), 6);
        assert_eq!(window_size(91), 8);
        assert_eq!(window_size(400), 8);
    }

    #[test]
    fn standard_deviation_is_the_population_one() {
        approx(
            standard_deviation(&[2.0, 4.0, 4.0, 4.0, 5.0, 5.0, 7.0, 9.0]),
            2.0,
        );
        approx(standard_deviation(&[10.0]), 0.0);
        approx(standard_deviation(&[]), 0.0);
    }

    #[test]
    fn harmonic_mean_floors_each_value_at_one() {
        approx(harmonic_mean(&[50.0]).unwrap(), 50.0);
        // 2 / (1/100 + 1/max(1, 0)) = 2 / 1.01
        approx(harmonic_mean(&[100.0, 0.0]).unwrap(), 200.0 / 101.0);
    }

    #[test]
    fn first_window_is_prepended_window_minus_two_times() {
        // 5 positions -> window 2 -> min(2, 5) - 2 = 0 prepended windows + 4 sliding ones.
        assert_eq!(
            volatility_weights(&[50.0, 45.0, 40.0, 35.0, 30.0], 2).len(),
            4
        );
        // 11 positions -> window 2 -> 0 + 10.
        assert_eq!(volatility_weights(&[50.0; 11], 2).len(), 10);
    }

    #[test]
    fn volatility_is_squeezed() {
        // Flat window: stddev 0 -> floor 0.5.
        approx(volatility(&[50.0, 50.0]), 0.5);
        // Wild window: stddev of [0, 100] is 50 -> ceiling 12.
        approx(volatility(&[0.0, 100.0]), 12.0);
    }

    fn ply(ply: u16, color: Color, class: MoveClass, ep_before: f64, ep_after: f64) -> PlyAnalysis {
        let phase = Phase::Middlegame;
        let score_before = Score::Cp(0);
        PlyAnalysis {
            ply,
            color,
            san: "e4".to_string(),
            uci: "e2e4".to_string(),
            phase,
            score_before,
            score_after: score_before,
            ep_before,
            ep_after,
            ep_loss: ep_loss(ep_before, ep_after),
            class,
            overridden_band: None,
            turning_point: false,
            best_uci: None,
            best_pv: Vec::new(),
            ep_if_best: None,
            think_ms: None,
            pressure: None,
            motifs: Vec::new(),
            blunder_cause: None,
            sacrificed_material: 0,
            best_class: None,
            boundary: None,
            move_accuracy: lichess_move_accuracy(ep_before * 100.0, ep_after * 100.0),
        }
    }

    /// Four plies, alternating colours, from a 5-position White-POV curve.
    fn four_plies(classes: [MoveClass; 4]) -> Vec<PlyAnalysis> {
        let eps = [0.50, 0.40, 0.45, 0.30, 0.35];
        let mut plies = Vec::new();
        for index in 0..4 {
            let color = if index % 2 == 0 {
                Color::White
            } else {
                Color::Black
            };
            plies.push(ply(
                index as u16 + 1,
                color,
                classes[index],
                eps[index],
                eps[index + 1],
            ));
        }
        plies
    }

    const CURVE: [f64; 5] = [50.0, 40.0, 45.0, 30.0, 35.0];

    /// Reference values from a line-by-line Python port of `AccuracyPercent.gameAccuracy` +
    /// `Maths.weightedMean` / `harmonicMean` (2026-11-23), for the 5-position White-POV curve
    /// 50, 40, 45, 30, 35 with White to move first. Window 2, weights [5, 2.5, 7.5, 2.5]; White's
    /// two moves score 64.5798 and 51.5208, Black's two both 80.8153.
    #[test]
    fn game_accuracy_matches_a_port_of_the_scala_code() {
        let plies = four_plies([MoveClass::Best; 4]);
        let report = accuracy_report(&plies, &CURVE, [None, None], AccuracyMethod::Lichess);
        approx(report.white.overall.unwrap(), 57.030_158_434_463_4);
        approx(report.black.overall.unwrap(), 80.815_299_920_414_36);
    }

    /// A 41-position game: `windowSize = ((41-1)/10).squeeze(2,8) = 4`, so this exercises the
    /// `List.fill(windowSize - 2)` prefix of Lichess's window construction rather than only the
    /// sliding windows. Values from the same Python port (2026-11-23).
    #[test]
    fn a_long_game_matches_the_scala_aggregation_with_a_wide_window() {
        let positions: [f64; 41] = [
            50.00, 64.32, 71.98, 69.44, 57.97, 43.03, 31.73, 29.44, 37.31, 51.72, 65.95, 73.39,
            70.60, 58.97, 44.04, 32.90, 30.86, 38.95, 53.44, 67.58, 74.79, 71.76, 59.97, 45.04,
            34.07, 32.29, 40.59, 55.16, 69.20, 76.19, 72.91, 60.97, 46.05, 35.26, 33.72, 42.24,
            56.88, 70.82, 77.58, 74.05, 61.96,
        ];
        assert_eq!(window_size(positions.len()), 4);
        let mut plies = Vec::new();
        for index in 0..positions.len() - 1 {
            let color = if index % 2 == 0 {
                Color::White
            } else {
                Color::Black
            };
            plies.push(ply(index as u16 + 1, color, MoveClass::Best, 0.5, 0.5));
        }
        let report = accuracy_report(&plies, &positions, [None, None], AccuracyMethod::Lichess);
        approx(report.white.overall.unwrap(), 82.184_196_546_695_5);
        approx(report.black.overall.unwrap(), 80.868_211_025_986_44);
    }

    #[test]
    fn forced_moves_are_excluded_from_both_methods() {
        let mut plies = four_plies([MoveClass::Best; 4]);
        let before = accuracy_report(&plies, &CURVE, [None, None], AccuracyMethod::Lichess);
        plies[1].class = MoveClass::Forced;
        plies[3].class = MoveClass::Forced;
        let after = accuracy_report(&plies, &CURVE, [None, None], AccuracyMethod::Lichess);
        assert_eq!(before.white.overall, after.white.overall);
        assert!(
            after.black.overall.is_none(),
            "both Black moves were forced"
        );

        let chesscom = accuracy_report(&plies, &CURVE, [None, None], AccuracyMethod::ChessComStyle);
        assert!(chesscom.black.overall.is_none());
        assert!(chesscom.white.overall.is_some());
    }

    #[test]
    fn a_side_with_no_moves_has_no_accuracy() {
        let plies = vec![ply(1, Color::White, MoveClass::Best, 0.5, 0.5)];
        let report = accuracy_report(&plies, &[50.0, 50.0], [None, None], AccuracyMethod::Lichess);
        assert!(report.white.overall.is_some());
        assert!(report.black.overall.is_none());
    }

    #[test]
    fn an_empty_game_has_no_accuracy() {
        let report = accuracy_report(&[], &[50.0], [None, None], AccuracyMethod::Lichess);
        assert_eq!(report.white.overall, None);
        assert_eq!(report.black.overall, None);
        assert_eq!(report.method, AccuracyMethod::Lichess);
    }

    #[test]
    fn phases_use_their_own_slice() {
        let plies = four_plies([MoveClass::Best; 4]);
        let report = accuracy_report(&plies, &CURVE, [Some(3), Some(5)], AccuracyMethod::Lichess);
        // Opening = plies 1..2 (positions 0..=2), middlegame = plies 3..4 (positions 2..=4), and no
        // ply reaches the endgame. Values from the same Python port.
        approx(report.white.opening.unwrap(), 64.579_828_453_720_67);
        approx(report.black.opening.unwrap(), 80.815_299_920_414_36);
        approx(report.white.middlegame.unwrap(), 51.520_826_825_283_32);
        approx(report.black.middlegame.unwrap(), 80.815_299_920_414_36);
        assert!(report.white.endgame.is_none(), "no ply in the endgame");
        assert!(report.black.endgame.is_none());
    }

    #[test]
    fn chesscom_style_scores_buckets_with_book_as_best() {
        approx(chesscom_move_score(0.5, false, true), CHESSCOM_BEST_SCORE);
        approx(chesscom_move_score(0.0, true, false), CHESSCOM_BEST_SCORE);
        // Not the engine's move: Excellent at best since grading-3, even at zero measured loss.
        approx(
            chesscom_move_score(0.0, false, false),
            CHESSCOM_EXCELLENT_SCORE,
        );
        approx(
            chesscom_move_score(0.01, false, false),
            CHESSCOM_EXCELLENT_SCORE,
        );
        approx(chesscom_move_score(0.04, false, false), CHESSCOM_GOOD_SCORE);
        approx(
            chesscom_move_score(0.07, false, false),
            CHESSCOM_INACCURACY_SCORE,
        );
        approx(
            chesscom_move_score(0.15, false, false),
            CHESSCOM_MISTAKE_SCORE,
        );
        approx(
            chesscom_move_score(0.50, false, false),
            CHESSCOM_BLUNDER_SCORE,
        );
    }

    #[test]
    fn chesscom_style_is_the_mean_of_the_bucket_scores() {
        // White: Best (100) and Excellent (95).
        let mut plies = four_plies([
            MoveClass::Best,
            MoveClass::Best,
            MoveClass::Excellent,
            MoveClass::Best,
        ]);
        plies[2].ep_loss = 0.01; // stored class loss -> Excellent bucket
        let report = accuracy_report(&plies, &CURVE, [None, None], AccuracyMethod::ChessComStyle);
        approx(
            report.white.overall.unwrap(),
            (CHESSCOM_BEST_SCORE + CHESSCOM_EXCELLENT_SCORE) / 2.0,
        );
    }

    #[test]
    fn repeated_blunders_are_discounted() {
        // One blunder counts 25; a second blunder counts 100 - 75/2 = 62.5.
        let mut plies = four_plies([MoveClass::Blunder; 4]);
        plies[0].ep_loss = 0.50; // blunder bucket
        plies[2].ep_loss = 0.45; // blunder bucket
        let report = accuracy_report(&plies, &CURVE, [None, None], AccuracyMethod::ChessComStyle);
        let second = CHESSCOM_BEST_SCORE - (CHESSCOM_BEST_SCORE - CHESSCOM_BLUNDER_SCORE) / 2.0;
        approx(
            report.white.overall.unwrap(),
            (CHESSCOM_BLUNDER_SCORE + second) / 2.0,
        );

        // The first blunder alone takes the full penalty.
        let mut single = four_plies([
            MoveClass::Blunder,
            MoveClass::Best,
            MoveClass::Best,
            MoveClass::Best,
        ]);
        single[0].ep_loss = 0.50;
        let report = accuracy_report(&single, &CURVE, [None, None], AccuracyMethod::ChessComStyle);
        approx(
            report.white.overall.unwrap(),
            (CHESSCOM_BLUNDER_SCORE + CHESSCOM_BEST_SCORE) / 2.0,
        );
    }

    /// docs/review-spec.md section 3.3: the chess.com-style buckets read the stored classification
    /// loss (`PlyAnalysis::ep_loss`), not the subtraction of the two Lichess display values.
    #[test]
    fn chesscom_style_buckets_read_the_stored_classification_loss() {
        let mut plies = four_plies([
            MoveClass::Good,
            MoveClass::Best,
            MoveClass::Best,
            MoveClass::Best,
        ]);
        // Display values say 0.25 lost (Blunder bucket); the class loss that graded it Good is 0.04.
        plies[0].ep_before = 0.75;
        plies[0].ep_after = 0.50;
        plies[0].ep_loss = 0.04;
        let report = accuracy_report(&plies, &CURVE, [None, None], AccuracyMethod::ChessComStyle);
        approx(
            report.white.overall.unwrap(),
            (CHESSCOM_GOOD_SCORE + CHESSCOM_BEST_SCORE) / 2.0,
        );
    }

    #[test]
    fn brilliant_and_great_moves_score_as_best_in_the_chesscom_style() {
        for class in [MoveClass::Brilliant, MoveClass::Great] {
            let mut plies = four_plies([class, MoveClass::Best, MoveClass::Best, MoveClass::Best]);
            plies[0].ep_loss = 0.0;
            plies[2].ep_loss = 0.0;
            let report =
                accuracy_report(&plies, &CURVE, [None, None], AccuracyMethod::ChessComStyle);
            approx(report.white.overall.unwrap(), CHESSCOM_BEST_SCORE);
        }
    }

    #[test]
    fn phase_of_ply_uses_the_starts() {
        assert_eq!(phase_of_ply(1, [Some(9), Some(30)]), Phase::Opening);
        assert_eq!(phase_of_ply(9, [Some(9), Some(30)]), Phase::Middlegame);
        assert_eq!(phase_of_ply(30, [Some(9), Some(30)]), Phase::Endgame);
        assert_eq!(phase_of_ply(4, [None, None]), Phase::Opening);
    }
}
