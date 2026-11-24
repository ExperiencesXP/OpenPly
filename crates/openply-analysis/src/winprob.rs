//! Expected points. Default curve = Lichess `WinPercent.scala` (cp clamped to +-1000, mate as
//! +-1000): win% = 50 + 50 * (2 / (1 + exp(-0.00368208 * cp)) - 1). EP = win% / 100.
//! The curve id is stamped into analyses as `ep_curve_version`.
//!
//! Ported line by line from Lichess `chess.eval.WinPercent`
//! (<https://github.com/lichess-org/scalachess/blob/master/core/src/main/scala/eval.scala>, the
//! class lila imports as `chess.eval.WinPercent`), read 2026-11-23 at `master`. R3 §3.2 quotes the
//! same code as `modules/analyse/src/main/WinPercent.scala`; the maths lives in scalachess now.

use openply_core::Score;

pub const EP_CURVE_VERSION: &str = "lichess-win-percent-v1";

/// Lichess's centipawn ceiling, `Eval.Cp.CEILING` in the same file. Centipawn scores are clamped
/// to +-1000 before the logistic and a forced mate is scored *at* the ceiling, not at infinity —
/// which is why a mate-in-one reads 97.54 %, not 100 %.
pub const CP_CEILING: f64 = 1000.0;

/// Logistic coefficient from `WinPercent.winningChances`
/// (`MULTIPLIER = -0.00368208`), a regression over tens of thousands of lila games:
/// <https://github.com/lichess-org/lila/pull/11148>.
const WIN_CHANCE_MULTIPLIER: f64 = -0.00368208;

/// Win percentage 0..100 for the side whose point of view `score` is in.
///
/// Exactly `WinPercent.fromCentiPawns` / `fromMate` / `winningChances`: the score is clamped to
/// `+-CP_CEILING` (mates included) and fed through `50 + 50 * (2 / (1 + e^(-0.00368208 cp)) - 1)`.
pub fn win_percent(score: Score) -> f64 {
    let cp = centipawns(score);
    let winning_chances = 2.0 / (1.0 + (WIN_CHANCE_MULTIPLIER * cp).exp()) - 1.0;
    (50.0 + 50.0 * winning_chances).clamp(0.0, 100.0)
}

/// Expected points 0..1 for the side whose point of view `score` is in.
pub fn expected_points(score: Score) -> f64 {
    win_percent(score) / 100.0
}

/// The score in centipawns, clamped exactly as Lichess does: `Cp::ceiled` for a centipawn score,
/// `Cp::ceilingWithSignum` for a mate (a mate of zero moves means the side to move is mated, so it
/// takes the negative ceiling).
fn centipawns(score: Score) -> f64 {
    match score {
        Score::Cp(cp) => (cp as f64).clamp(-CP_CEILING, CP_CEILING),
        Score::Mate(mate) => {
            if mate > 0 {
                CP_CEILING
            } else {
                -CP_CEILING
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn approx(actual: f64, expected: f64) {
        assert!(
            (actual - expected).abs() < 1e-9,
            "expected {expected}, got {actual}"
        );
    }

    #[test]
    fn even_position_is_fifty_percent() {
        approx(win_percent(Score::Cp(0)), 50.0);
        approx(expected_points(Score::Cp(0)), 0.5);
    }

    /// Reference values computed from `WinPercent.scala` (2026-11-23):
    /// `50 + 50 * (2 / (1 + exp(-0.00368208 * cp)) - 1)`.
    #[test]
    fn centipawn_curve_matches_lichess() {
        for (cp, expected) in [
            (-1000, 2.455_256_365_856_776_3),
            (-500, 13.692_834_003_181_723),
            (-100, 40.897_410_280_838_71),
            (-23, 47.884_068_475_933_795),
            (23, 52.115_931_524_066_205),
            (100, 59.102_589_719_161_28),
            (500, 86.307_165_996_818_27),
            (1000, 97.544_743_634_143_23),
        ] {
            approx(win_percent(Score::Cp(cp)), expected);
        }
    }

    #[test]
    fn scores_are_clamped_to_the_lichess_ceiling() {
        // Beyond the ceiling nothing moves: 3000 cp is the same as 1000 cp.
        approx(win_percent(Score::Cp(3000)), win_percent(Score::Cp(1000)));
        approx(win_percent(Score::Cp(-3000)), win_percent(Score::Cp(-1000)));
        approx(
            win_percent(Score::Cp(i32::MAX)),
            win_percent(Score::Cp(1000)),
        );
    }

    #[test]
    fn mates_use_the_ceiling_not_infinity() {
        // `fromMate` maps any mate to +-CEILING, so a mate is 97.54 % / 2.46 %, never 100 % / 0 %.
        approx(win_percent(Score::Mate(1)), 97.544_743_634_143_23);
        approx(win_percent(Score::Mate(12)), 97.544_743_634_143_23);
        approx(win_percent(Score::Mate(-1)), 2.455_256_365_856_776_3);
        approx(win_percent(Score::Mate(-12)), 2.455_256_365_856_776_3);
    }

    #[test]
    fn mates_and_centipawns_agree_at_the_ceiling() {
        approx(win_percent(Score::Mate(1)), win_percent(Score::Cp(1000)));
        approx(win_percent(Score::Mate(-3)), win_percent(Score::Cp(-1000)));
        // Mate(0) means the side to move is mated right now: the losing end of the curve.
        approx(win_percent(Score::Mate(0)), win_percent(Score::Cp(-1000)));
    }

    #[test]
    fn curve_is_monotone_and_symmetric() {
        let mut previous = -1.0;
        for cp in (-1000..=1000).step_by(25) {
            let win = win_percent(Score::Cp(cp));
            assert!(win > previous, "not monotone at {cp}");
            previous = win;
            approx(win + win_percent(Score::Cp(-cp)), 100.0);
        }
    }

    #[test]
    fn expected_points_are_win_percent_over_one_hundred() {
        for cp in [-700, -50, 0, 50, 700] {
            approx(
                expected_points(Score::Cp(cp)),
                win_percent(Score::Cp(cp)) / 100.0,
            );
        }
    }

    #[test]
    fn curve_id_is_stamped() {
        assert_eq!(EP_CURVE_VERSION, "lichess-win-percent-v1");
    }
}
