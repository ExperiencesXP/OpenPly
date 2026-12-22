//! Every number the move classifier turns on, in one place (rules `openply-grading-16`).
//!
//! [`GradeTuning::default`] *is* the shipped rule. A parity sweep (`examples/parity_sweep.rs`)
//! varies knobs through [`GradeTuning::set`] without recompiling, which is how the rule is refit
//! when a larger chess.com-labelled corpus arrives. The loss bands are chess.com's published table;
//! the curve, the special-class thresholds and the mate handling are unpublished and are ours, so
//! each carries the evidence that set it in `docs/review-spec.md` section 3.

use openply_core::Score;

use crate::grade;

/// The classification expected-points curve: mover's score -> EP in 0..1.
///
/// chess.com says only that its curve is fitted to game results and conditioned on the player's
/// rating (R3 section 1.1). OpenPly's stand-in is a logistic `EP = 1 / (1 + exp(-cp / scale))`
/// with a flat tail and a small step on each side of equality (`docs/grading-16.md`). It
/// is a *classification* curve only: the Lichess win percentage used for position display and
/// Lichess accuracy is untouched (`winprob`).
#[derive(Debug, Clone, PartialEq)]
pub struct EpCurve {
    /// Logistic scale in centipawns: EP is 0.73 at `+scale` cp. Larger = flatter = a given swing
    /// costs less EP. Lichess's own curve is `271.6`.
    pub scale_cp: f64,
    /// Tail scale: a second, much flatter logistic mixed in so a decided position keeps a little
    /// slope instead of saturating. chess.com's own labels need it: a 300 cp slip from +9 is a
    /// Good there, but costs 0.003 EP on a single logistic.
    pub tail_scale_cp: f64,
    /// Share of the core logistic in the mix (the rest is the tail); `1` = a plain logistic.
    pub core_weight: f64,
    /// Share of the whole curve that is not a logistic but a pair of steps, one at
    /// +[`Self::step_at_cp`] and one at -[`Self::step_at_cp`]: the evaluations where an edge turns
    /// into a likely result, and where chess.com prices a slip most. `0` = none.
    pub step_weight: f64,
    /// Centre of each step, in centipawns either side of equality.
    pub step_at_cp: f64,
    /// Logistic scale of each step in centipawns; small = abrupt.
    pub step_width_cp: f64,
    /// Centipawn scores are clamped to +-this before the logistic; `0` means no clamp. Lichess
    /// clamps at 1000, which saturates EP and hides every change beyond it.
    pub clamp_cp: f64,
    /// A forced mate for the mover counts as this many centipawns, minus `mate_per_move_cp` per
    /// move of mate distance, so a shorter mate is worth more and M4 -> M1 costs EP.
    pub mate_base_cp: f64,
    /// See `mate_base_cp`.
    pub mate_per_move_cp: f64,
    /// Rating at and above which `scale_cp` applies as written (the label table, 2300-3500, wants one
    /// curve throughout). Unknown ratings use it too.
    pub rating_ref: f64,
    /// Log-scale growth per 100 rating points *below* `rating_ref` (positive = a weaker player's curve
    /// is flatter, as chess.com's rating conditioning implies). `0` = no conditioning. Chosen on 23
    /// reviewed games between players rated 368 to 1207, which cannot tell 0.035 from 0.055, and the
    /// calibration game (`docs/grading-16.md`); the earlier 0.07 was an extrapolation that graded a whole class too kindly down there. The high-rated
    /// table does not constrain it.
    pub rating_scale_per_100: f64,
    /// Multiplier from this engine's centipawns to the centipawns the curve was fitted on
    /// (chess.com's Stockfish runs hotter than a local one on tactical positions, R9 section 4.6).
    pub engine_cp_scale: f64,
}

impl Default for EpCurve {
    fn default() -> Self {
        EpCurve {
            scale_cp: 125.0,
            tail_scale_cp: 3300.0,
            core_weight: 0.85,
            step_weight: 0.12,
            step_at_cp: 115.0,
            step_width_cp: 25.0,
            clamp_cp: 0.0,
            mate_base_cp: 7000.0,
            mate_per_move_cp: 0.0,
            rating_ref: 2300.0,
            rating_scale_per_100: 0.05,
            engine_cp_scale: 1.0,
        }
    }
}

impl EpCurve {
    /// Factor applied to both scales for a mover's rating: `exp(slope * max(0, ref - rating) / 100)`;
    /// 1 at and above `rating_ref` (chess.com's labels fit one curve from 2300 to 3500).
    pub fn rating_factor(&self, rating: Option<u16>) -> f64 {
        match rating {
            Some(rating) if self.rating_scale_per_100 != 0.0 => {
                let shift = (self.rating_ref - f64::from(rating)).max(0.0) / 100.0;
                (self.rating_scale_per_100 * shift).exp()
            }
            _ => 1.0,
        }
    }

    /// A score as signed centipawns after mate mapping and clamping.
    pub fn centipawns(&self, score: Score) -> f64 {
        let raw = match score {
            Score::Cp(cp) => f64::from(cp) * self.engine_cp_scale,
            Score::Mate(mate) => {
                let distance = f64::from(mate.unsigned_abs());
                let magnitude = (self.mate_base_cp - self.mate_per_move_cp * distance).max(0.0);
                // `Mate(0)` means the side to move is mated: the losing end.
                if mate > 0 { magnitude } else { -magnitude }
            }
        };
        if self.clamp_cp > 0.0 {
            raw.clamp(-self.clamp_cp, self.clamp_cp)
        } else {
            raw
        }
    }

    /// Expected points for the side whose point of view `score` is in.
    pub fn expected_points(&self, score: Score, rating: Option<u16>) -> f64 {
        let cp = self.centipawns(score);
        let factor = self.rating_factor(rating);
        let logistic = |cp: f64, scale: f64| 1.0 / (1.0 + (-cp / (scale * factor)).exp());
        let smooth = self.core_weight * logistic(cp, self.scale_cp)
            + (1.0 - self.core_weight) * logistic(cp, self.tail_scale_cp);
        if self.step_weight == 0.0 {
            return smooth;
        }
        let at = self.step_at_cp * factor;
        let steps =
            0.5 * (logistic(cp - at, self.step_width_cp) + logistic(cp + at, self.step_width_cp));
        (1.0 - self.step_weight) * smooth + self.step_weight * steps
    }
}

/// Every classification threshold. `Default` is the shipped rule.
#[derive(Debug, Clone, PartialEq)]
pub struct GradeTuning {
    /// The classification EP curve.
    pub curve: EpCurve,
    /// `Excellent` upper bound (chess.com's published EP table).
    pub excellent_max_ep: f64,
    /// `Excellent` upper bound once the game is decided: from [`Self::decided_won_ep`] up...
    pub excellent_decided_max_ep: f64,
    /// ...or down from [`Self::decided_lost_ep`], in EP before the move.
    pub decided_won_ep: f64,
    /// See [`Self::decided_won_ep`].
    pub decided_lost_ep: f64,
    /// `Good` upper bound.
    pub good_max_ep: f64,
    /// `Inaccuracy` upper bound.
    pub inaccuracy_max_ep: f64,
    /// `Mistake` upper bound; above it is `Blunder`.
    pub mistake_max_ep: f64,
    /// `Great`: within this much EP of the best move.
    pub great_max_loss_ep: f64,
    /// `Great`: the second-best move must lose at least this much EP.
    pub great_only_move_gap_ep: f64,
    /// `Great`: the position before must not be worse than this EP (chess.com labels no Great
    /// below about -80 cp: 0 of 6,000+ best moves under -100 cp).
    pub great_min_ep: f64,
    /// `Great`: a position above this EP is decided when the alternative is also playable.
    pub great_max_ep: f64,
    /// `Great`: second-best EP that counts as a playable alternative in a decided position.
    pub great_decided_alternative_ep: f64,
    /// `Great`: smallest gap to the second-best move for a change of outcome band to count.
    pub great_band_change_gap_ep: f64,
    /// `Great`: opponent's error (EP) that the engine's move punishes...
    pub great_punish_min_gift_ep: f64,
    /// ...when it beats the second move by at least this much EP...
    pub great_punish_gap_ep: f64,
    /// ...and the position it is played in is worth at least this much EP...
    pub great_punish_min_ep: f64,
    /// ...and at most this much.
    pub great_punish_max_ep: f64,
    /// `Great`: static-exchange gain that makes a capture obviously Best rather than Great.
    pub great_obvious_capture_min: f64,
    /// Below this rating an obvious capture can be `Great`, and shed material is no `Mistake`.
    pub beginner_below_rating: f64,
    /// Pawn units from which a beginner's winning capture is a find whatever came before it.
    pub beginner_find_gain: f64,
    /// `Great`: an evasion winning at most this much material is obvious with several legal replies.
    pub great_check_max_capture_gain: f64,
    /// `Great`: a check evasion with at least this many legal replies is routine at low EP.
    pub great_check_min_legal_moves: f64,
    /// `Miss`: the move must lose more than this much EP (exclusive)...
    pub miss_min_loss_ep: f64,
    /// ...but at most this much more than the opponent's error gave...
    pub miss_overshoot_max_ep: f64,
    /// ...or this much more when it also sheds material, or nobody checked.
    pub miss_overshoot_material_ep: f64,
    /// Count "a decisive advantage was there and the move let it go" as a chance a Miss can waste
    /// (`> 0` enables). Off: a winning position thrown away is graded by its loss, usually Blunder.
    pub miss_on_missed_win: f64,
    /// Walking into a forced mate from at least this many cp (mover's view) is a Blunder.
    pub mate_blunder_above_cp: f64,
    /// From a lost position, a mate in this many moves or fewer is a Mistake; longer is Inaccuracy.
    pub mate_short_moves: f64,
    /// ...and a longer mate from below this many cp is only a Good.
    pub mate_good_below_cp: f64,
    /// Giving up a longer forced mate is a Miss below this EP afterwards, a Good at or above it.
    pub mate_lost_winning_ep: f64,
    /// `Blunder`: pawn units a loss beyond the Mistake band must also cost (0 = loss alone).
    pub blunder_min_material: f64,
    /// Below this EP before the move, shedding material is a `Mistake` whatever the loss reads...
    pub shed_max_ep: f64,
    /// ...from this many pawn units...
    pub shed_min_material: f64,
    /// ...when it loses more than this much EP.
    pub shed_min_loss_ep: f64,
    /// ...or, below `losing_below_ep`, more than this much.
    pub shed_losing_min_loss_ep: f64,
    /// `Best`: a move the engine did not pick ties when the search after it scores it at most this
    /// many centipawns below the first line (`0` = at least as good, negative disables)...
    pub best_raw_tolerance_cp: f64,
    /// ...or when the same search stores it within this many of the first line (negative disables)...
    pub best_tie_root_cp: f64,
    /// ...and the search after it within this many.
    pub best_tie_after_cp: f64,
    /// `Miss`: the opponent's previous move must have lost at least this much EP for there to be a
    /// chance to miss (a forced mate the mover had counts as one too).
    pub miss_min_opponent_loss_ep: f64,
    /// A decisive win was available above this EP before the move.
    pub decisive_ep: f64,
    /// ...and was thrown away when the EP after is below this.
    pub missed_win_ep_after: f64,
    /// Outcome bands: below this EP the position is losing.
    pub losing_below_ep: f64,
    /// Outcome bands: above this EP the position is winning.
    pub winning_above_ep: f64,
    /// `Brilliant`: maximum EP loss outside the first choice, without a mate transition.
    pub brilliant_max_loss_ep: f64,
    /// `Brilliant`: ceiling on the best alternative, or on EP before without MultiPV.
    pub brilliant_max_ep_before: f64,
    /// `Brilliant`: not a bad position afterwards (EP after at least this).
    pub brilliant_not_worse_ep: f64,
    /// A non-engine move only ties for `Best` when the raw engine score drops by at most this many
    /// centipawns where EP saturates.
    pub saturated_tie_cp: f64,
    /// Scores at or beyond this many centipawns (and every mate) count as saturated for that tie.
    pub tie_from_cp: f64,
}

impl Default for GradeTuning {
    fn default() -> Self {
        GradeTuning {
            curve: EpCurve::default(),
            excellent_max_ep: grade::EXCELLENT_MAX_EP,
            excellent_decided_max_ep: grade::EXCELLENT_DECIDED_MAX_EP,
            decided_won_ep: 1.0 - grade::SHED_MAX_EP,
            decided_lost_ep: grade::SHED_MAX_EP,
            good_max_ep: grade::GOOD_MAX_EP,
            inaccuracy_max_ep: grade::INACCURACY_MAX_EP,
            mistake_max_ep: grade::MISTAKE_MAX_EP,
            great_max_loss_ep: grade::GREAT_MAX_LOSS_EP,
            great_only_move_gap_ep: grade::GREAT_ONLY_MOVE_GAP_EP,
            great_min_ep: 0.37,
            great_max_ep: grade::GREAT_MAX_EP,
            great_decided_alternative_ep: grade::GREAT_DECIDED_ALTERNATIVE_EP,
            great_band_change_gap_ep: grade::GREAT_BAND_CHANGE_GAP_EP,
            great_punish_min_gift_ep: grade::GREAT_PUNISH_MIN_GIFT_EP,
            great_punish_gap_ep: grade::GREAT_PUNISH_GAP_EP,
            great_punish_min_ep: grade::GREAT_PUNISH_MIN_EP,
            great_punish_max_ep: grade::GREAT_PUNISH_MAX_EP,
            beginner_find_gain: f64::from(grade::BEGINNER_FIND_GAIN),
            beginner_below_rating: f64::from(grade::BEGINNER_BELOW_RATING),
            great_obvious_capture_min: f64::from(grade::GREAT_OBVIOUS_CAPTURE_MIN),
            great_check_max_capture_gain: f64::from(grade::GREAT_CHECK_MAX_CAPTURE_GAIN),
            great_check_min_legal_moves: f64::from(grade::GREAT_CHECK_MIN_LEGAL_MOVES),
            miss_min_loss_ep: grade::MISS_MIN_LOSS_EP,
            miss_overshoot_max_ep: grade::MISS_OVERSHOOT_MAX_EP,
            miss_overshoot_material_ep: grade::MISS_OVERSHOOT_MATERIAL_EP,
            miss_on_missed_win: 0.0,
            mate_blunder_above_cp: -150.0,
            mate_short_moves: 3.0,
            mate_good_below_cp: -900.0,
            mate_lost_winning_ep: 0.76,
            blunder_min_material: f64::from(grade::BLUNDER_MIN_MATERIAL),
            shed_max_ep: grade::SHED_MAX_EP,
            shed_min_material: f64::from(grade::SHED_MIN_MATERIAL),
            shed_min_loss_ep: grade::SHED_MIN_LOSS_EP,
            shed_losing_min_loss_ep: grade::SHED_LOSING_MIN_LOSS_EP,
            best_raw_tolerance_cp: 0.0,
            best_tie_root_cp: 10.0,
            best_tie_after_cp: 10.0,
            miss_min_opponent_loss_ep: grade::MISS_MIN_OPPONENT_LOSS_EP,
            decisive_ep: crate::DECISIVE_EP,
            missed_win_ep_after: crate::MISSED_WIN_EP_AFTER,
            losing_below_ep: grade::LOSING_BELOW_EP,
            winning_above_ep: grade::WINNING_ABOVE_EP,
            brilliant_max_loss_ep: grade::BRILLIANT_MAX_LOSS_EP,
            brilliant_max_ep_before: grade::BRILLIANT_MAX_EP_BEFORE,
            brilliant_not_worse_ep: grade::BRILLIANT_NOT_WORSE_EP,
            saturated_tie_cp: grade::SATURATED_TIE_CP as f64,
            tie_from_cp: crate::winprob::CP_CEILING,
        }
    }
}

/// An unknown knob name or a value the knob cannot take.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
#[error("{0}")]
pub struct KnobError(pub String);

impl GradeTuning {
    /// The names [`GradeTuning::set`] and [`GradeTuning::get`] accept, in display order.
    pub const KNOBS: &'static [&'static str] = &[
        "scale_cp",
        "tail_scale_cp",
        "core_weight",
        "step_weight",
        "step_at_cp",
        "step_width_cp",
        "engine_cp_scale",
        "clamp_cp",
        "mate_base_cp",
        "mate_per_move_cp",
        "rating_ref",
        "rating_scale_per_100",
        "excellent_max_ep",
        "excellent_decided_max_ep",
        "decided_won_ep",
        "decided_lost_ep",
        "good_max_ep",
        "inaccuracy_max_ep",
        "mistake_max_ep",
        "great_max_loss_ep",
        "great_only_move_gap_ep",
        "great_min_ep",
        "great_max_ep",
        "great_decided_alternative_ep",
        "great_band_change_gap_ep",
        "great_punish_min_gift_ep",
        "great_punish_gap_ep",
        "great_punish_min_ep",
        "great_punish_max_ep",
        "great_obvious_capture_min",
        "beginner_below_rating",
        "beginner_find_gain",
        "great_check_max_capture_gain",
        "great_check_min_legal_moves",
        "miss_min_loss_ep",
        "miss_overshoot_max_ep",
        "miss_overshoot_material_ep",
        "miss_on_missed_win",
        "mate_blunder_above_cp",
        "mate_short_moves",
        "mate_good_below_cp",
        "mate_lost_winning_ep",
        "blunder_min_material",
        "shed_max_ep",
        "shed_min_material",
        "shed_min_loss_ep",
        "shed_losing_min_loss_ep",
        "best_raw_tolerance_cp",
        "best_tie_root_cp",
        "best_tie_after_cp",
        "miss_min_opponent_loss_ep",
        "decisive_ep",
        "missed_win_ep_after",
        "losing_below_ep",
        "winning_above_ep",
        "brilliant_max_loss_ep",
        "brilliant_max_ep_before",
        "brilliant_not_worse_ep",
        "saturated_tie_cp",
        "tie_from_cp",
    ];

    fn slot(&mut self, name: &str) -> Option<&mut f64> {
        Some(match name {
            "scale_cp" => &mut self.curve.scale_cp,
            "tail_scale_cp" => &mut self.curve.tail_scale_cp,
            "core_weight" => &mut self.curve.core_weight,
            "step_weight" => &mut self.curve.step_weight,
            "step_at_cp" => &mut self.curve.step_at_cp,
            "step_width_cp" => &mut self.curve.step_width_cp,
            "engine_cp_scale" => &mut self.curve.engine_cp_scale,
            "clamp_cp" => &mut self.curve.clamp_cp,
            "mate_base_cp" => &mut self.curve.mate_base_cp,
            "mate_per_move_cp" => &mut self.curve.mate_per_move_cp,
            "rating_ref" => &mut self.curve.rating_ref,
            "rating_scale_per_100" => &mut self.curve.rating_scale_per_100,
            "excellent_max_ep" => &mut self.excellent_max_ep,
            "excellent_decided_max_ep" => &mut self.excellent_decided_max_ep,
            "decided_won_ep" => &mut self.decided_won_ep,
            "decided_lost_ep" => &mut self.decided_lost_ep,
            "good_max_ep" => &mut self.good_max_ep,
            "inaccuracy_max_ep" => &mut self.inaccuracy_max_ep,
            "mistake_max_ep" => &mut self.mistake_max_ep,
            "great_max_loss_ep" => &mut self.great_max_loss_ep,
            "great_only_move_gap_ep" => &mut self.great_only_move_gap_ep,
            "great_min_ep" => &mut self.great_min_ep,
            "great_max_ep" => &mut self.great_max_ep,
            "great_decided_alternative_ep" => &mut self.great_decided_alternative_ep,
            "great_band_change_gap_ep" => &mut self.great_band_change_gap_ep,
            "great_punish_min_gift_ep" => &mut self.great_punish_min_gift_ep,
            "great_punish_gap_ep" => &mut self.great_punish_gap_ep,
            "great_punish_min_ep" => &mut self.great_punish_min_ep,
            "great_punish_max_ep" => &mut self.great_punish_max_ep,
            "beginner_find_gain" => &mut self.beginner_find_gain,
            "beginner_below_rating" => &mut self.beginner_below_rating,
            "great_obvious_capture_min" => &mut self.great_obvious_capture_min,
            "great_check_max_capture_gain" => &mut self.great_check_max_capture_gain,
            "great_check_min_legal_moves" => &mut self.great_check_min_legal_moves,
            "miss_min_loss_ep" => &mut self.miss_min_loss_ep,
            "miss_overshoot_max_ep" => &mut self.miss_overshoot_max_ep,
            "miss_overshoot_material_ep" => &mut self.miss_overshoot_material_ep,
            "miss_on_missed_win" => &mut self.miss_on_missed_win,
            "mate_blunder_above_cp" => &mut self.mate_blunder_above_cp,
            "mate_short_moves" => &mut self.mate_short_moves,
            "mate_good_below_cp" => &mut self.mate_good_below_cp,
            "mate_lost_winning_ep" => &mut self.mate_lost_winning_ep,
            "blunder_min_material" => &mut self.blunder_min_material,
            "shed_max_ep" => &mut self.shed_max_ep,
            "shed_min_material" => &mut self.shed_min_material,
            "shed_min_loss_ep" => &mut self.shed_min_loss_ep,
            "shed_losing_min_loss_ep" => &mut self.shed_losing_min_loss_ep,
            "best_raw_tolerance_cp" => &mut self.best_raw_tolerance_cp,
            "best_tie_root_cp" => &mut self.best_tie_root_cp,
            "best_tie_after_cp" => &mut self.best_tie_after_cp,
            "miss_min_opponent_loss_ep" => &mut self.miss_min_opponent_loss_ep,
            "decisive_ep" => &mut self.decisive_ep,
            "missed_win_ep_after" => &mut self.missed_win_ep_after,
            "losing_below_ep" => &mut self.losing_below_ep,
            "winning_above_ep" => &mut self.winning_above_ep,
            "brilliant_max_loss_ep" => &mut self.brilliant_max_loss_ep,
            "brilliant_max_ep_before" => &mut self.brilliant_max_ep_before,
            "brilliant_not_worse_ep" => &mut self.brilliant_not_worse_ep,
            "saturated_tie_cp" => &mut self.saturated_tie_cp,
            "tie_from_cp" => &mut self.tie_from_cp,
            _ => return None,
        })
    }

    /// Set one knob by name.
    pub fn set(&mut self, name: &str, value: f64) -> Result<(), KnobError> {
        if !value.is_finite() {
            return Err(KnobError(format!("{name}: {value} is not a finite number")));
        }
        match self.slot(name) {
            Some(slot) => {
                *slot = value;
                Ok(())
            }
            None => Err(KnobError(format!(
                "unknown knob `{name}`; known: {}",
                Self::KNOBS.join(", ")
            ))),
        }
    }

    /// Read one knob by name.
    pub fn get(&self, name: &str) -> Option<f64> {
        let mut copy = self.clone();
        copy.slot(name).map(|slot| *slot)
    }

    /// Classification EP of a score for a mover of the given rating.
    pub fn expected_points(&self, score: Score, rating: Option<u16>) -> f64 {
        self.curve.expected_points(score, rating)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_listed_knob_is_settable_and_readable() {
        let mut tuning = GradeTuning::default();
        for name in GradeTuning::KNOBS {
            let before = tuning.get(name).expect("listed knob reads");
            tuning.set(name, before + 1.0).expect("listed knob sets");
            assert_eq!(tuning.get(name), Some(before + 1.0), "{name}");
        }
        assert!(tuning.set("no_such_knob", 1.0).is_err());
        assert!(tuning.set("scale_cp", f64::NAN).is_err());
    }

    #[test]
    fn a_core_weight_of_one_is_a_plain_logistic() {
        let curve = EpCurve {
            clamp_cp: 0.0,
            scale_cp: 100.0,
            core_weight: 1.0,
            step_weight: 0.0,
            rating_scale_per_100: 0.0,
            ..EpCurve::default()
        };
        let ep = curve.expected_points(Score::Cp(100), None);
        assert!((ep - 1.0 / (1.0 + (-1.0f64).exp())).abs() < 1e-12);
        assert!((curve.expected_points(Score::Cp(0), None) - 0.5).abs() < 1e-12);
    }

    #[test]
    fn the_shipped_curve_keeps_a_slope_where_a_single_logistic_saturates() {
        let curve = EpCurve::default();
        let five = curve.expected_points(Score::Cp(500), None);
        let ten = curve.expected_points(Score::Cp(1000), None);
        // chess.com still charges for a 500 cp slip from +10: the tail must price it.
        assert!((0.015..0.05).contains(&(ten - five)), "{five} {ten}");
        let eight = curve.expected_points(Score::Cp(800), None);
        // ...and it is symmetric around an even position.
        let down = curve.expected_points(Score::Cp(-800), None);
        assert!((eight + down - 1.0).abs() < 1e-12);
    }

    #[test]
    fn a_slip_costs_most_around_an_edge_of_a_pawn() {
        // chess.com's own evaluations and labels: from level the Mistake starts about 59 cp down,
        // from +1 to +1.5 about 48, and from +3 about 141 (docs/grading-16.md).
        let curve = EpCurve::default();
        let ep = |cp| curve.expected_points(Score::Cp(cp), None);
        let mistake_at = |best: i32| {
            (1..)
                .find(|loss| ep(best) - ep(best - loss) > grade::INACCURACY_MAX_EP)
                .unwrap()
        };
        let (level, edge, winning) = (mistake_at(0), mistake_at(130), mistake_at(300));
        assert!(edge < level && level < winning, "{edge} {level} {winning}");
        assert!(
            (55..70).contains(&level) && (45..65).contains(&edge),
            "{level} {edge}"
        );
        // The steps are symmetric and never turn the curve around.
        assert!((ep(115) + ep(-115) - 1.0).abs() < 1e-12);
        assert!((-1500..1500).all(|cp| ep(cp) < ep(cp + 1)));
    }

    #[test]
    fn mate_distance_moves_the_curve_when_it_is_priced() {
        let curve = EpCurve {
            clamp_cp: 0.0,
            mate_base_cp: 2000.0,
            mate_per_move_cp: 100.0,
            scale_cp: 600.0,
            ..EpCurve::default()
        };
        let near = curve.expected_points(Score::Mate(-1), None);
        let far = curve.expected_points(Score::Mate(-4), None);
        assert!(near < far, "being mated sooner is worse: {near} vs {far}");
        let flat = EpCurve::default();
        assert_eq!(
            flat.expected_points(Score::Mate(-1), None),
            flat.expected_points(Score::Mate(-9), None)
        );
    }

    #[test]
    fn a_weaker_rating_flattens_the_curve_and_a_strong_one_is_untouched() {
        let mut curve = EpCurve::default();
        let strong = curve.expected_points(Score::Cp(300), Some(2900));
        assert_eq!(strong, curve.expected_points(Score::Cp(300), Some(2300)));
        assert_eq!(strong, curve.expected_points(Score::Cp(300), None));
        assert!(curve.expected_points(Score::Cp(300), Some(700)) < strong);
        curve.rating_scale_per_100 = 0.0;
        assert_eq!(
            curve.expected_points(Score::Cp(300), Some(700)),
            curve.expected_points(Score::Cp(300), Some(2900))
        );
    }
}
