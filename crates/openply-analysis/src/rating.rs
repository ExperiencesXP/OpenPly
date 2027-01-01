//! Per-game performance-rating estimate (spec 3.4): documented formula, anchored to both players'
//! ratings, always labelled "estimate" in the UI.
//!
//! No platform publishes a performance formula. chess.com's is secret but observably *anchored to
//! the players' existing ratings* — editing `[WhiteElo]`/`[BlackElo]` changes the estimate and no
//! estimate exists without them (R3 §2, verified by forum reproduction). The only published clone
//! implementation is Chesskit's `estimateElo.ts` (R3 §4.2/§10.6):
//!
//! ```text
//! elo(cpl)  = 3100 * exp(-0.01 * cpl)
//! cpl(elo)  = -100 * ln(min(elo, 3100) / 3100)
//! with a rating:  rating * exp(-0.005 * (cpl - cpl(rating)))
//! ```
//!
//! OpenPly uses that shape, adds the opponent's rating as a second anchor (an Elo performance vs a
//! stronger opponent is worth more than the same accuracy against a weaker one), and clamps to
//! `100..3200`. Method id: [`RATING_METHOD`]. Everything is an estimate and says so.

use openply_core::{Color, GameRatings, PlyAnalysis, Score};

/// Identifier of this estimation method, stamped into [`GameRatings::method`].
pub const RATING_METHOD: &str = "ep-acpl-anchored-v1";

/// Centipawn loss per move is clamped here before averaging (Chesskit clamps its `delta cp` the same
/// way, R3 §4.2).
pub const MAX_CP_LOSS: f64 = 1000.0;
/// Amplitude of Chesskit's ACPL-to-rating curve: `3100 * exp(-0.01 * acpl)`.
pub const ACPL_CURVE_AMPLITUDE: f64 = 3100.0;
/// Decay of Chesskit's ACPL-to-rating curve.
pub const ACPL_CURVE_DECAY: f64 = 0.01;
/// Sensitivity of the self-anchor: Chesskit's `exp(-0.005 * cplDiff)`.
pub const ANCHOR_SENSITIVITY: f64 = 0.005;
/// Sensitivity of the opponent anchor, per Elo point of rating difference. 400 points (one Elo
/// class) multiplies the estimate by `exp(0.2) = 1.22`.
pub const OPPONENT_SENSITIVITY: f64 = 0.0005;
/// Lowest estimate ever reported.
pub const RATING_FLOOR: u16 = 100;
/// Highest estimate ever reported.
pub const RATING_CEILING: u16 = 3200;

pub fn estimate_game_ratings(
    plies: &[PlyAnalysis],
    white_rating: Option<u16>,
    black_rating: Option<u16>,
) -> GameRatings {
    let mut ratings = GameRatings {
        white: None,
        black: None,
        method: RATING_METHOD.to_string(),
    };
    for color in [Color::White, Color::Black] {
        let Some(acpl) = average_centipawn_loss(plies, color) else {
            continue;
        };
        let (own, opponent) = match color {
            Color::White => (white_rating, black_rating),
            Color::Black => (black_rating, white_rating),
        };
        // A rating of 0 means unrated, not infinitely weak.
        let known = |rating: Option<u16>| rating.filter(|rating| *rating > 0);
        let estimate = estimate_rating(acpl, known(own), known(opponent));
        match color {
            Color::White => ratings.white = Some(estimate),
            Color::Black => ratings.black = Some(estimate),
        }
    }
    ratings
}

/// Mean centipawn loss over the colour's non-forced moves, each clamped to 0..[`MAX_CP_LOSS`].
fn average_centipawn_loss(plies: &[PlyAnalysis], color: Color) -> Option<f64> {
    let mut total = 0.0;
    let mut count = 0u32;
    for ply in plies.iter().filter(|ply| ply.color == color) {
        if ply.class == openply_core::MoveClass::Forced {
            continue;
        }
        total += centipawn_loss(ply.score_before, ply.score_after);
        count += 1;
    }
    (count > 0).then(|| total / f64::from(count))
}

/// Centipawn loss between two side-to-move scores, floored at 0 and capped at [`MAX_CP_LOSS`].
fn centipawn_loss(before: Score, after: Score) -> f64 {
    (centipawns(before) - centipawns(after)).clamp(0.0, MAX_CP_LOSS)
}

/// A mate counts as the Lichess ceiling, which is also what the expected-points curve uses.
fn centipawns(score: Score) -> f64 {
    match score {
        Score::Cp(cp) => (cp as f64).clamp(-MAX_CP_LOSS, MAX_CP_LOSS),
        Score::Mate(mate) => {
            if mate > 0 {
                MAX_CP_LOSS
            } else {
                -MAX_CP_LOSS
            }
        }
    }
}

/// The documented formula:
///
/// ```text
/// base      = 3100 * exp(-0.01 * acpl)
/// anchored  = own * exp(-0.005 * (acpl - expected_acpl(own))),  expected_acpl(r) = -100 ln(min(r,3100)/3100)
/// opponent  = exp(0.0005 * (opp - own))                          (applied when both ratings are known)
/// estimate  = clamp(anchored * opponent, 100, 3200)              or clamp(base, ...) without a rating
/// ```
///
/// Equal ratings and an ACPL equal to the rating's expectation reproduce the rating exactly, which
/// is the property that makes the estimate readable: it moves only when the play does.
fn estimate_rating(acpl: f64, own: Option<u16>, opponent: Option<u16>) -> u16 {
    let base = ACPL_CURVE_AMPLITUDE * (-ACPL_CURVE_DECAY * acpl).exp();
    let estimate = match own {
        Some(own) => {
            let own_f = f64::from(own);
            let expected = -100.0 * (own_f.min(ACPL_CURVE_AMPLITUDE) / ACPL_CURVE_AMPLITUDE).ln();
            let anchored = own_f * (-ANCHOR_SENSITIVITY * (acpl - expected)).exp();
            match opponent {
                Some(opponent) => {
                    anchored * (OPPONENT_SENSITIVITY * (f64::from(opponent) - own_f)).exp()
                }
                None => anchored,
            }
        }
        None => base,
    };
    estimate
        .clamp(f64::from(RATING_FLOOR), f64::from(RATING_CEILING))
        .round() as u16
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::{MoveClass, Phase, PlyAnalysis};

    fn ply(ply: u16, color: Color, class: MoveClass, cp_before: i32, cp_after: i32) -> PlyAnalysis {
        PlyAnalysis {
            ply,
            color,
            san: "e4".to_string(),
            uci: "e2e4".to_string(),
            phase: Phase::Middlegame,
            score_before: Score::Cp(cp_before),
            score_after: Score::Cp(cp_after),
            ep_before: 0.5,
            ep_after: 0.5,
            ep_loss: 0.0,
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
            error_cause: None,
            sacrificed_material: 0,
            best_class: None,
            boundary: None,
            move_accuracy: 100.0,
        }
    }

    #[test]
    fn without_ratings_the_estimate_is_the_acpl_curve() {
        // 3100 * exp(-1) = 1140.4
        assert_eq!(estimate_rating(100.0, None, None), 1140);
        assert_eq!(estimate_rating(0.0, None, None), 3100);
    }

    #[test]
    fn equal_ratings_and_expected_acpl_reproduce_the_rating() {
        for rating in [800u16, 1500, 2200] {
            let expected = -100.0 * (f64::from(rating) / 3100.0).ln();
            assert_eq!(
                estimate_rating(expected, Some(rating), Some(rating)),
                rating
            );
        }
    }

    #[test]
    fn better_play_estimates_higher_and_worse_play_lower() {
        let expected = -100.0 * (1500.0f64 / 3100.0).ln();
        let better = estimate_rating(expected / 2.0, Some(1500), Some(1500));
        let worse = estimate_rating(expected * 1.5, Some(1500), Some(1500));
        assert!(better > 1500, "{better}");
        assert!(worse < 1500, "{worse}");
    }

    #[test]
    fn the_opponent_rating_moves_the_estimate() {
        let expected = -100.0 * (1500.0f64 / 3100.0).ln();
        let equal = estimate_rating(expected, Some(1500), Some(1500));
        let stronger = estimate_rating(expected, Some(1500), Some(1900));
        let weaker = estimate_rating(expected, Some(1500), Some(1100));
        assert_eq!(equal, 1500);
        assert!(stronger > equal, "{stronger} vs {equal}");
        assert!(weaker < equal, "{weaker} vs {equal}");
        // A 400-point stronger opponent multiplies by exp(0.2) = 1.22.
        assert_eq!(stronger, 1832);
    }

    #[test]
    fn estimates_are_clamped_to_100_3200() {
        assert_eq!(estimate_rating(0.0, Some(3000), Some(3200)), 3200);
        assert_eq!(
            estimate_rating(1000.0, Some(1200), Some(1200)),
            RATING_FLOOR
        );
        assert_eq!(estimate_rating(5000.0, None, None), RATING_FLOOR);
    }

    #[test]
    fn average_centipawn_loss_ignores_forced_moves_and_counts_mates() {
        let plies = [
            ply(1, Color::White, MoveClass::Best, 40, 40),
            ply(2, Color::Black, MoveClass::Forced, 0, -400),
            ply(3, Color::White, MoveClass::Blunder, 40, -60),
            ply(4, Color::Black, MoveClass::Best, 0, 0),
        ];
        // White: 0 and 100 -> 50. Black: only the non-forced move counts -> 0.
        assert_eq!(average_centipawn_loss(&plies, Color::White), Some(50.0));
        assert_eq!(average_centipawn_loss(&plies, Color::Black), Some(0.0));

        let mut mate = [ply(1, Color::White, MoveClass::Blunder, 0, 0)];
        // Mover's point of view: a negative mate means the opponent mates, i.e. the game is lost.
        mate[0].score_after = Score::Mate(-3);
        assert_eq!(average_centipawn_loss(&mate, Color::White), Some(1000.0));
    }

    #[test]
    fn a_rating_of_zero_is_unknown() {
        let plies = [
            ply(1, Color::White, MoveClass::Good, 40, 10),
            ply(2, Color::Black, MoveClass::Good, 40, 10),
        ];
        assert_eq!(
            estimate_game_ratings(&plies, Some(0), Some(1500)),
            estimate_game_ratings(&plies, None, Some(1500))
        );
    }

    #[test]
    fn game_ratings_are_per_side_and_labelled() {
        let plies = [
            ply(1, Color::White, MoveClass::Best, 40, 40),
            ply(2, Color::Black, MoveClass::Forced, 0, 0),
            ply(3, Color::White, MoveClass::Excellent, 40, 20),
        ];
        let ratings = estimate_game_ratings(&plies, Some(1500), Some(1900));
        assert!(ratings.white.is_some());
        assert!(ratings.black.is_none(), "Black has no non-forced move");
        assert_eq!(ratings.method, RATING_METHOD);

        let empty = estimate_game_ratings(&[], Some(1500), Some(1500));
        assert_eq!(empty.white, None);
        assert_eq!(empty.black, None);
        assert_eq!(empty.method, RATING_METHOD);
    }
}
