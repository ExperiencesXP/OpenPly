//! Accuracy. Default: Lichess `AccuracyPercent.scala` exactly (per-move term including the +1,
//! window `((n-1)/10)` squeezed to 2..8, volatility weights squeezed to 0.5..12, final =
//! (volatility-weighted mean + harmonic mean) / 2). Option: chess.com-style expected-points
//! approximation (CAPS2 is unpublished; this is documented as an approximation). Forced moves are
//! excluded in both.

use openply_core::{AccuracyMethod, AccuracyReport, PlyAnalysis};

/// Lichess per-move accuracy from the mover's win% before and after (0..100).
pub fn lichess_move_accuracy(win_before: f64, win_after: f64) -> f64 {
    let _ = (win_before, win_after);
    unimplemented!("lane G")
}

/// Accuracy report for a graded game. `white_pov_win_percents` has one entry per position
/// (moves + 1), from White's point of view, used for Lichess's volatility weights.
pub fn accuracy_report(
    plies: &[PlyAnalysis],
    white_pov_win_percents: &[f64],
    phase_starts: [Option<u16>; 2],
    method: AccuracyMethod,
) -> AccuracyReport {
    let _ = (plies, white_pov_win_percents, phase_starts, method);
    unimplemented!("lane G")
}
