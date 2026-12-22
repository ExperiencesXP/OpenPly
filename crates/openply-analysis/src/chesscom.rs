//! Chess.com's expected-points curve and its centipawns, measured from its own reviews.
//!
//! The open-brilly-finder table lists Chess.com's evaluation of each reviewed move and of the best
//! move beside the label. Read with those evaluations, the published bands (0.02 / 0.05 / 0.10)
//! and one rising curve reproduce the labels, so the curve can be measured instead of guessed.
//! Its scores are not Stockfish's, though: a clear advantage reads up to twice as large. Both
//! tables come out of `tools/openply-parity/tools/chesscom_curve.py`, which never looks at an
//! OpenPly grade (`docs/grading-16.md`).

/// Stockfish 18 centipawns and the median Chess.com evaluation of the same positions.
const UNITS: [(f64, f64); 23] = [
    (0.0, 0.0),
    (25.0, 19.0),
    (50.0, 43.0),
    (75.0, 72.0),
    (100.0, 104.0),
    (125.0, 140.0),
    (150.0, 183.0),
    (175.0, 229.0),
    (200.0, 294.0),
    (225.0, 360.0),
    (250.0, 438.0),
    (275.0, 520.0),
    (300.0, 583.0),
    (350.0, 712.0),
    (400.0, 786.0),
    (450.0, 846.0),
    (500.0, 892.0),
    (600.0, 966.0),
    (700.0, 1010.0),
    (800.0, 1050.0),
    (1000.0, 1123.0),
    (3000.0, 3000.0),
    (100000.0, 100000.0),
];

/// Chess.com's centipawns and the expected points above one half. Beyond +7.00 the labels no
/// longer constrain the curve; the last entries only keep better scores ahead of worse ones.
const CURVE: [(f64, f64); 26] = [
    (0.0, 0.0),
    (15.0, 0.027),
    (30.0, 0.053),
    (45.0, 0.079),
    (60.0, 0.104),
    (75.0, 0.128),
    (90.0, 0.161),
    (105.0, 0.198),
    (120.0, 0.23),
    (135.0, 0.262),
    (150.0, 0.29),
    (170.0, 0.323),
    (190.0, 0.353),
    (215.0, 0.379),
    (240.0, 0.397),
    (270.0, 0.414),
    (300.0, 0.432),
    (340.0, 0.448),
    (380.0, 0.463),
    (430.0, 0.474),
    (500.0, 0.486),
    (600.0, 0.497),
    (700.0, 0.498),
    (1100.0, 0.499),
    (3000.0, 0.4995),
    (7000.0, 0.5),
];

/// A Stockfish evaluation in Chess.com's centipawns.
pub fn centipawns(stockfish_cp: f64) -> f64 {
    interpolate(&UNITS, stockfish_cp)
}

/// Expected points, 0..1, of an evaluation in Chess.com's centipawns.
pub fn expected_points(chesscom_cp: f64) -> f64 {
    0.5 + interpolate(&CURVE, chesscom_cp)
}

/// Piecewise linear, odd, flat beyond the last entry.
fn interpolate(table: &[(f64, f64)], at: f64) -> f64 {
    let size = at.abs();
    let value = table.windows(2).find(|pair| size <= pair[1].0).map_or_else(
        || table.last().map_or(0.0, |last| last.1),
        |pair| {
            let ((x0, y0), (x1, y1)) = (pair[0], pair[1]);
            y0 + (size - x0) * (y1 - y0) / (x1 - x0)
        },
    );
    value.copysign(at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_tables_are_symmetric_and_keep_the_order_of_scores() {
        for cp in -6000..6000 {
            let (here, next) = (f64::from(cp), f64::from(cp + 1));
            assert!(centipawns(here) < centipawns(next), "{cp}");
            assert!(expected_points(here) < expected_points(next), "{cp}");
            assert_eq!(centipawns(-here), -centipawns(here));
            assert!((expected_points(here) + expected_points(-here) - 1.0).abs() < 1e-12);
        }
        assert_eq!(expected_points(0.0), 0.5);
        assert_eq!(expected_points(50_000.0), 1.0);
    }

    #[test]
    fn a_clear_edge_reads_hotter_than_a_small_one() {
        assert!((centipawns(50.0) - 50.0).abs() < 12.0);
        assert!(centipawns(300.0) > 500.0);
        // A won game is won on both scales: the two meet again far out.
        assert!(centipawns(1000.0) / 1000.0 < centipawns(300.0) / 300.0);
    }

    #[test]
    fn the_curve_reproduces_typical_chesscom_labels() {
        // From level, Chess.com's Excellent ends near 12 cp lost, Good near 29, Inaccuracy near 59.
        let lost = |cp: f64| expected_points(0.0) - expected_points(-cp);
        assert!(lost(11.0) < 0.02 && lost(13.0) > 0.02);
        assert!(lost(27.0) < 0.05 && lost(31.0) > 0.05);
        assert!(lost(56.0) < 0.10 && lost(61.0) > 0.10);
    }
}
