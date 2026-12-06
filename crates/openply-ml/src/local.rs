use serde::{Deserialize, Serialize};

use crate::{combined_expected_points, expected_points};

/// Base (pre-rating) feature names of [`LocalFeatures::vector`], in vector order.
pub(crate) const LOCAL_BASE_FEATURES: [&str; 34] = [
    "best_score_cp",
    "played_score_cp",
    "after_score_cp",
    "same_search_loss_cp",
    "after_loss_cp",
    "classification_loss_cp",
    "abs_best_score_cp",
    "abs_after_score_cp",
    "ep_best",
    "ep_played",
    "ep_after",
    "ep_same_search_loss",
    "ep_after_loss",
    "ep_classification_loss",
    "ep_core_classification_loss",
    "ep_tail_classification_loss",
    "second_score_cp",
    "best_second_gap_cp",
    "ep_second_best",
    "ep_best_second_gap",
    "best_mate",
    "played_mate",
    "after_mate",
    "second_mate",
    "best_is_mate",
    "played_is_mate",
    "after_is_mate",
    "second_is_mate",
    "played_multipv_rank",
    "played_in_multipv",
    "engine_choice",
    "same_search_best",
    "is_capture",
    "is_check",
];

/// Raw local-MultiPV inputs for the separate local-trained plain model.
///
/// Every score remains White POV; `mover_is_white` performs the only orientation step. The before
/// mate distances already include the played position's search ply and must not receive the CSV
/// adapter's synthetic before-move offset. No identity, SAN, FEN encoding or search depth is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalFeatures {
    pub played_is_best: bool,
    pub engine_choice: bool,
    pub mover_is_white: bool,
    pub best_eval_cp_white: Option<i32>,
    pub best_mate_white: Option<i32>,
    pub played_eval_cp_white: Option<i32>,
    pub played_mate_white: Option<i32>,
    pub second_eval_cp_white: Option<i32>,
    pub second_mate_white: Option<i32>,
    pub third_eval_cp_white: Option<i32>,
    pub third_mate_white: Option<i32>,
    pub after_eval_cp_white: Option<i32>,
    pub after_mate_white: Option<i32>,
    pub played_multipv_rank: Option<u8>,
    pub mover_elo: Option<u16>,
    pub is_capture: bool,
    pub is_check: bool,
    pub previous_class: Option<String>,
    pub time_class: Option<String>,
}

fn score(cp: Option<i32>, mate: Option<i32>, sign: i32) -> (f64, f64, f64) {
    // i64 arithmetic: `i32::MIN` inputs must not overflow (`abs`, sign flip).
    let sign = i64::from(sign);
    if let Some(mate) = mate {
        let oriented = sign * i64::from(mate);
        // Mate 0 means the mover has just delivered checkmate (a mover win), exactly as in the
        // chess.com feature set; White POV cannot carry a sign for 0.
        let distance = if mate == 0 { 1 } else { oriented.abs() };
        let signed_distance = if mate == 0 || oriented > 0 {
            distance
        } else {
            -distance
        };
        let score_cp = if signed_distance > 0 { 7000.0 } else { -7000.0 };
        return (score_cp, signed_distance as f64, 1.0);
    }
    cp.map_or((f64::NAN, 0.0, 0.0), |cp| {
        ((sign * i64::from(cp)) as f64, 0.0, 0.0)
    })
}

fn positive_loss(before: f64, after: f64) -> f64 {
    (before - after).max(0.0)
}

fn classification_loss(best: f64, played: f64, after: f64, third: f64) -> f64 {
    if !played.is_nan() {
        return positive_loss(best, played);
    }
    if best.is_nan() || after.is_nan() {
        return f64::NAN;
    }
    positive_loss(best, after).max(positive_loss(best, third))
}

impl LocalFeatures {
    /// Produce the exact Python local feature order (`false` omits only mover Elo).
    pub fn vector(&self, include_rating: bool) -> Vec<f64> {
        let sign = if self.mover_is_white { 1 } else { -1 };
        let (best_cp, best_mate, best_is_mate) =
            score(self.best_eval_cp_white, self.best_mate_white, sign);
        let (played_cp, played_mate, played_is_mate) =
            score(self.played_eval_cp_white, self.played_mate_white, sign);
        let (second_cp, second_mate, second_is_mate) =
            score(self.second_eval_cp_white, self.second_mate_white, sign);
        let (third_cp, _, _) = score(self.third_eval_cp_white, self.third_mate_white, sign);
        let (after_cp, after_mate, after_is_mate) =
            score(self.after_eval_cp_white, self.after_mate_white, sign);
        let played_rank = self.played_multipv_rank.map_or(f64::NAN, f64::from);

        let same_search_loss = best_cp - played_cp;
        let after_loss = best_cp - after_cp;
        let class_loss = classification_loss(best_cp, played_cp, after_cp, third_cp);
        let ep_best = combined_expected_points(best_cp);
        let ep_played = combined_expected_points(played_cp);
        let ep_after = combined_expected_points(after_cp);
        let ep_second = combined_expected_points(second_cp);
        let ep_third = combined_expected_points(third_cp);
        let component_loss = |scale: f64| {
            classification_loss(
                expected_points(best_cp, scale),
                expected_points(played_cp, scale),
                expected_points(after_cp, scale),
                expected_points(third_cp, scale),
            )
        };

        let mut vector = vec![
            best_cp,
            played_cp,
            after_cp,
            same_search_loss,
            after_loss,
            class_loss,
            best_cp.abs(),
            after_cp.abs(),
            ep_best,
            ep_played,
            ep_after,
            positive_loss(ep_best, ep_played),
            positive_loss(ep_best, ep_after),
            classification_loss(ep_best, ep_played, ep_after, ep_third),
            component_loss(125.0),
            component_loss(3300.0),
            second_cp,
            best_cp - second_cp,
            ep_second,
            positive_loss(ep_best, ep_second),
            best_mate,
            played_mate,
            after_mate,
            second_mate,
            best_is_mate,
            played_is_mate,
            after_is_mate,
            second_is_mate,
            played_rank,
            f64::from(self.played_multipv_rank.is_some()),
            f64::from(self.engine_choice),
            f64::from(self.played_is_best),
            f64::from(self.is_capture),
            f64::from(self.is_check),
        ];
        if include_rating {
            vector.push(self.mover_elo.map_or(f64::NAN, f64::from));
        }
        let previous = self.previous_class.as_deref().unwrap_or("").to_lowercase();
        for label in crate::PREVIOUS_CLASSES {
            vector.push(f64::from(previous == label));
        }
        vector.push(f64::from(
            !crate::PREVIOUS_CLASSES.contains(&previous.as_str()),
        ));
        let time_class = self.time_class.as_deref().unwrap_or("").to_lowercase();
        for label in crate::TIME_CLASSES {
            vector.push(f64::from(time_class == label));
        }
        vector.push(f64::from(
            !crate::TIME_CLASSES.contains(&time_class.as_str()),
        ));
        vector
    }
}
