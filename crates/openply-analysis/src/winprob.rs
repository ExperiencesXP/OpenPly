//! Expected points. Default curve = Lichess `WinPercent.scala` (cp clamped to +-1000, mate as
//! +-1000): win% = 50 + 50 * (2 / (1 + exp(-0.00368208 * cp)) - 1). EP = win% / 100.
//! The curve id is stamped into analyses as `ep_curve_version`.

use openply_core::Score;

pub const EP_CURVE_VERSION: &str = "lichess-win-percent-v1";

/// Win percentage 0..100 for the side whose point of view `score` is in.
pub fn win_percent(score: Score) -> f64 {
    let _ = score;
    unimplemented!("lane G")
}

/// Expected points 0..1 for the side whose point of view `score` is in.
pub fn expected_points(score: Score) -> f64 {
    win_percent(score) / 100.0
}
