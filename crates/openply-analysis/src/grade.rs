//! Per-move classification (spec 3.1, 3.3). Precedence: Forced -> Book -> Brilliant -> Great ->
//! Miss -> loss bands (Best/Excellent/Good/Inaccuracy/Mistake/Blunder, upper bound inclusive).
//!
//! Every threshold below carries its source. The loss bands are chess.com's published Expected
//! Points table (`https://support.chess.com/en/articles/8572705`, fetched and confirmed by the
//! orchestrator: R3 §1.1 and the research ledger). The special-class rules are chess.com's
//! published *text* (§1.1/§1.2) plus WintrChess's 70-140 % give-back test for Miss (R3 §4.1,
//! `wintrchess-lib/src/classify/lib/classifications/miss-move.ts`). chess.com publishes no maths
//! for these, so each numeric choice is marked as ours.
//!
//! **Boundary convention.** chess.com's table overlaps at every seam. OpenPly uses
//! *upper bound inclusive*: `loss <= 0.02` is Excellent, `0.02 < loss <= 0.05` is Good, and so on.
//! Comparisons carry [`EDGE_EPS`] of slack so that an intended exact edge (0.60 - 0.58 = 0.02000…)
//! lands in the band it reads as, instead of the next one down because of binary rounding.

use openply_core::MoveClass;

/// Slack used on every band edge, in expected points. One part in a billion is far below anything
/// a player or an engine can express (1e-9 EP = 0.0001 centipawns) and far above f64 subtraction
/// error on values in 0..1.
pub const EDGE_EPS: f64 = 1e-9;

/// `Best`: the engine's first choice, or any move within this much EP of it (spec 3.1, "ties
/// within 0.005"). chess.com publishes no tie width; the spec fixes this one.
pub const BEST_TIE_EP: f64 = 0.005;
/// `Excellent` upper bound (chess.com EP table).
pub const EXCELLENT_MAX_EP: f64 = 0.02;
/// `Good` upper bound (chess.com EP table).
pub const GOOD_MAX_EP: f64 = 0.05;
/// `Inaccuracy` upper bound (chess.com EP table).
pub const INACCURACY_MAX_EP: f64 = 0.10;
/// `Mistake` upper bound (chess.com EP table); above it is `Blunder`.
pub const MISTAKE_MAX_EP: f64 = 0.20;

/// `Brilliant`: "best or nearly best" tolerance, i.e. the move must be within this much EP of the
/// best move (spec 3.1; chess.com says "the best or nearly best move").
pub const BRILLIANT_MAX_LOSS_EP: f64 = 0.02;
/// `Brilliant`: "You should not be completely winning even if you hadn't found the move"
/// (chess.com, R3 §1.1). EP before must be at most this.
pub const BRILLIANT_MAX_EP_BEFORE: f64 = 0.95;
/// `Brilliant`: "You should not be in a bad position after a Brilliant move" (chess.com). Besides
/// this absolute floor, a move that stays out of the losing outcome band also passes.
pub const BRILLIANT_NOT_WORSE_EP: f64 = 0.50;
/// `Brilliant`: minimum material given up (pawn units) for a rating below
/// [`BRILLIANT_STRONG_RATING`] or an unknown rating. "We are also more generous in defining a
/// piece sacrifice for newer players" (chess.com); the *base* of 2 pawn units is the spec's.
pub const BRILLIANT_SACRIFICE_BASE: u32 = 2;
/// `Brilliant`: minimum material given up at or above [`BRILLIANT_STRONG_RATING`]. Our choice of a
/// stricter, rating-scaled threshold, per chess.com's stated generosity curve.
pub const BRILLIANT_SACRIFICE_STRONG: u32 = 3;
/// Rating at and above which the strict sacrifice threshold applies (our choice).
pub const BRILLIANT_STRONG_RATING: u16 = 2000;

/// `Great`: within this much EP of the best move (spec 3.1).
pub const GREAT_MAX_LOSS_EP: f64 = 0.02;
/// `Great`: "the only good move" — the second-best move must lose at least this much EP
/// (spec 3.1; R3 §9 row 3, "best alternative drops >= 0.10 EP").
pub const GREAT_ONLY_MOVE_GAP_EP: f64 = 0.10;

/// `Miss`: the opponent's previous move must have lost at least this much EP (spec 3.1).
pub const MISS_MIN_OPPONENT_LOSS_EP: f64 = 0.10;
/// `Miss`: the move must give back at least this share of the opponent's gift (WintrChess's rule,
/// R3 §4.1).
pub const MISS_GIVE_BACK_MIN: f64 = 0.70;
/// `Miss`: and at most this share of it.
pub const MISS_GIVE_BACK_MAX: f64 = 1.40;

/// Outcome-band edges in expected points, mover's view. chess.com's "losing / equal / winning"
/// cut-offs are unpublished and rating-dependent (R3 §1.1: "The engine evaluation required to
/// determine a winning, equal, or losing position varies according to the player's rating"); these
/// fixed values are OpenPly's documented stand-in.
pub const LOSING_BELOW_EP: f64 = 0.35;
/// Outcome-band edge: above this the position counts as winning.
pub const WINNING_ABOVE_EP: f64 = 0.65;

/// Everything the classifier needs about one move, precomputed by `grade_game`.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveFacts {
    pub legal_moves: u32,
    pub in_book: bool,
    pub is_engine_best: bool,
    /// Mover's expected points before (with best play) and after the played move.
    pub ep_before: f64,
    pub ep_after: f64,
    /// Expected points after the second-best engine move, if multi-PV gave one.
    pub ep_second_best: Option<f64>,
    /// Material the mover gives up along the PV that is never recovered (pawn units), as found by
    /// walking the PV, not by counting hanging pieces.
    pub sacrificed_material: u32,
    /// EP the opponent lost with their previous move (0 if none / first move).
    pub opponent_prev_loss: f64,
    /// A forced mate or decisive win was available and not played.
    pub missed_forced_win: bool,
    /// Mover's rating, for rating-dependent generosity.
    pub rating: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Classification {
    pub class: MoveClass,
    pub overridden_band: Option<MoveClass>,
}

/// Where a position sits in the three-way outcome scale used by the special rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OutcomeBand {
    Losing,
    Equal,
    Winning,
}

/// Outcome band for expected points in 0..1 (mover's view).
pub fn outcome_band(ep: f64) -> OutcomeBand {
    if ep < LOSING_BELOW_EP {
        OutcomeBand::Losing
    } else if ep > WINNING_ABOVE_EP {
        OutcomeBand::Winning
    } else {
        OutcomeBand::Equal
    }
}

/// Expected points lost by a move, floored at zero (the engine can disagree with itself by a
/// centipawn between passes, which must never read as a gain).
pub fn ep_loss(ep_before: f64, ep_after: f64) -> f64 {
    (ep_before - ep_after).max(0.0)
}

/// The pure loss-band class for an EP loss (no special rules).
pub fn loss_band(ep_loss: f64, is_engine_best: bool) -> MoveClass {
    let loss = ep_loss.max(0.0);
    if is_engine_best || loss <= BEST_TIE_EP + EDGE_EPS {
        MoveClass::Best
    } else if loss <= EXCELLENT_MAX_EP + EDGE_EPS {
        MoveClass::Excellent
    } else if loss <= GOOD_MAX_EP + EDGE_EPS {
        MoveClass::Good
    } else if loss <= INACCURACY_MAX_EP + EDGE_EPS {
        MoveClass::Inaccuracy
    } else if loss <= MISTAKE_MAX_EP + EDGE_EPS {
        MoveClass::Mistake
    } else {
        MoveClass::Blunder
    }
}

pub fn classify(facts: &MoveFacts) -> Classification {
    let loss = ep_loss(facts.ep_before, facts.ep_after);
    let band = loss_band(loss, facts.is_engine_best);
    let overridden = |class: MoveClass| Classification {
        class,
        overridden_band: Some(band),
    };

    // Precedence (spec 3.1/3.3): Forced -> Book -> Brilliant -> Great -> Miss -> loss bands.
    if facts.legal_moves <= 1 {
        return overridden(MoveClass::Forced);
    }
    if facts.in_book {
        return overridden(MoveClass::Book);
    }
    if is_brilliant(facts, loss) {
        return overridden(MoveClass::Brilliant);
    }
    if is_great(facts, loss) {
        return overridden(MoveClass::Great);
    }
    if is_miss(facts, loss) {
        return overridden(MoveClass::Miss);
    }
    Classification {
        class: band,
        overridden_band: None,
    }
}

/// Material a sacrifice must give up before it counts, by rating. Unknown rating gets the most
/// generous test, as chess.com is "more generous … for new players".
pub fn brilliant_sacrifice_threshold(rating: Option<u16>) -> u32 {
    match rating {
        Some(rating) if rating >= BRILLIANT_STRONG_RATING => BRILLIANT_SACRIFICE_STRONG,
        _ => BRILLIANT_SACRIFICE_BASE,
    }
}

/// chess.com's three published conditions for Brilliant, plus the spec's sound-sacrifice test:
/// (i) best or nearly best, (ii) a sacrifice the PV never recovers, (iii) not worse afterwards,
/// (iv) not already completely winning.
fn is_brilliant(facts: &MoveFacts, loss: f64) -> bool {
    loss <= BRILLIANT_MAX_LOSS_EP + EDGE_EPS
        && facts.sacrificed_material >= brilliant_sacrifice_threshold(facts.rating)
        && not_worse_after(facts.ep_after)
        && facts.ep_before <= BRILLIANT_MAX_EP_BEFORE + EDGE_EPS
}

/// "You should not be in a bad position after a Brilliant move": either comfortably above the
/// absolute floor, or at least out of the losing outcome band.
fn not_worse_after(ep_after: f64) -> bool {
    ep_after >= BRILLIANT_NOT_WORSE_EP - EDGE_EPS || outcome_band(ep_after) != OutcomeBand::Losing
}

/// `Great`: within 0.02 of best **and** either the only good move or a move that lands in a better
/// outcome band than the best alternative.
///
/// chess.com words the second condition as "turning a losing position into an equal one, an equal
/// position into a winning one". The EP *before* the move is already the best-play value, so a move
/// within 0.02 of best can never improve on it; what can differ by a whole band is where the move
/// leaves you compared with the alternative the engine would have played. That is the comparison
/// implemented here, and it needs the second PV line (without one, no band change can be shown).
fn is_great(facts: &MoveFacts, loss: f64) -> bool {
    loss <= GREAT_MAX_LOSS_EP + EDGE_EPS
        && (is_only_good_move(facts) || changes_outcome_band(facts))
}

fn is_only_good_move(facts: &MoveFacts) -> bool {
    facts
        .ep_second_best
        .is_some_and(|second| facts.ep_before - second >= GREAT_ONLY_MOVE_GAP_EP - EDGE_EPS)
}

fn changes_outcome_band(facts: &MoveFacts) -> bool {
    facts
        .ep_second_best
        .is_some_and(|second| outcome_band(facts.ep_after) > outcome_band(second))
}

/// `Miss` (spec 3.1): the opponent's previous move lost at least 0.10 EP and this move gives back
/// 70-140 % of that gain, or a forced mate / decisive win was available and not played.
fn is_miss(facts: &MoveFacts, loss: f64) -> bool {
    if facts.missed_forced_win {
        return true;
    }
    if facts.opponent_prev_loss < MISS_MIN_OPPONENT_LOSS_EP - EDGE_EPS {
        return false;
    }
    let give_back = loss / facts.opponent_prev_loss;
    (MISS_GIVE_BACK_MIN - EDGE_EPS..=MISS_GIVE_BACK_MAX + EDGE_EPS).contains(&give_back)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A neutral, non-special move: nothing hangs, no sacrifice, nothing to give back.
    fn facts(ep_before: f64, ep_after: f64) -> MoveFacts {
        MoveFacts {
            legal_moves: 30,
            in_book: false,
            is_engine_best: false,
            ep_before,
            ep_after,
            ep_second_best: None,
            sacrificed_material: 0,
            opponent_prev_loss: 0.0,
            missed_forced_win: false,
            rating: Some(1500),
        }
    }

    #[test]
    fn bands_are_upper_bound_inclusive() {
        assert_eq!(loss_band(0.0, false), MoveClass::Best);
        assert_eq!(loss_band(0.005, false), MoveClass::Best);
        assert_eq!(loss_band(0.0051, false), MoveClass::Excellent);
        assert_eq!(loss_band(0.02, false), MoveClass::Excellent);
        assert_eq!(loss_band(0.021, false), MoveClass::Good);
        assert_eq!(loss_band(0.05, false), MoveClass::Good);
        assert_eq!(loss_band(0.051, false), MoveClass::Inaccuracy);
        assert_eq!(loss_band(0.10, false), MoveClass::Inaccuracy);
        assert_eq!(loss_band(0.101, false), MoveClass::Mistake);
        assert_eq!(loss_band(0.20, false), MoveClass::Mistake);
        assert_eq!(loss_band(0.201, false), MoveClass::Blunder);
        assert_eq!(loss_band(1.0, false), MoveClass::Blunder);
    }

    #[test]
    fn the_engine_move_is_best_whatever_the_loss() {
        assert_eq!(loss_band(0.0, true), MoveClass::Best);
        // A transposition tie the engine scored slightly differently is still the engine's move.
        assert_eq!(loss_band(0.03, true), MoveClass::Best);
    }

    #[test]
    fn decimal_edges_do_not_fall_through() {
        // 0.60 - 0.58 is 0.020000000000000018 in f64; it must still be Excellent.
        let loss = ep_loss(0.60, 0.58);
        assert!(loss > EXCELLENT_MAX_EP);
        assert_eq!(loss_band(loss, false), MoveClass::Excellent);
        let loss = ep_loss(0.55, 0.50);
        assert_eq!(loss_band(loss, false), MoveClass::Good);
        let loss = ep_loss(0.30, 0.10);
        assert_eq!(loss_band(loss, false), MoveClass::Mistake);
    }

    #[test]
    fn negative_loss_is_never_a_gain() {
        assert_eq!(ep_loss(0.4, 0.6), 0.0);
        assert_eq!(loss_band(ep_loss(0.4, 0.6), false), MoveClass::Best);
    }

    #[test]
    fn one_legal_move_is_forced() {
        let mut f = facts(0.9, 0.2);
        f.legal_moves = 1;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Forced);
        assert_eq!(c.overridden_band, Some(MoveClass::Blunder));
    }

    #[test]
    fn forced_beats_book() {
        let mut f = facts(0.5, 0.5);
        f.legal_moves = 1;
        f.in_book = true;
        assert_eq!(classify(&f).class, MoveClass::Forced);
    }

    #[test]
    fn book_beats_brilliant_and_the_bands() {
        let mut f = facts(0.6, 0.6);
        f.in_book = true;
        f.sacrificed_material = 3;
        f.is_engine_best = true;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Book);
        assert_eq!(c.overridden_band, Some(MoveClass::Best));

        let mut f = facts(0.9, 0.3);
        f.in_book = true;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Book);
        assert_eq!(c.overridden_band, Some(MoveClass::Blunder));
    }

    #[test]
    fn brilliant_needs_a_two_pawn_sacrifice_for_an_unknown_rating() {
        let mut f = facts(0.6, 0.6);
        f.sacrificed_material = 2;
        f.rating = None;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Brilliant);
        assert_eq!(c.overridden_band, Some(MoveClass::Best));

        f.sacrificed_material = 1;
        assert_ne!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn brilliant_is_more_generous_below_2000() {
        let mut f = facts(0.6, 0.6);
        f.sacrificed_material = 2;
        f.rating = Some(1999);
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
        f.rating = Some(2000);
        assert_eq!(classify(&f).class, MoveClass::Best);
        f.sacrificed_material = 3;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn brilliant_is_refused_when_already_completely_winning() {
        let mut f = facts(0.97, 0.96);
        f.sacrificed_material = 3;
        assert_eq!(classify(&f).class, MoveClass::Excellent);
        // 0.95 exactly is still allowed (upper bound inclusive).
        f.ep_before = 0.95;
        f.ep_after = 0.95;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn brilliant_is_refused_when_the_move_ends_in_a_losing_position() {
        let mut f = facts(0.36, 0.34);
        f.sacrificed_material = 3;
        assert_eq!(classify(&f).class, MoveClass::Excellent);
        // Equal (0.35 and above) passes even though it is below the 0.50 floor.
        f.ep_before = 0.37;
        f.ep_after = 0.35;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn brilliant_tolerance_is_two_hundredths() {
        let mut f = facts(0.60, 0.58);
        f.sacrificed_material = 3;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
        f.ep_after = 0.57;
        assert_eq!(classify(&f).class, MoveClass::Good);
    }

    #[test]
    fn great_needs_the_only_good_move() {
        let mut f = facts(0.70, 0.70);
        f.ep_second_best = Some(0.60);
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Great);
        assert_eq!(c.overridden_band, Some(MoveClass::Best));

        // A second best within 0.10 and in the same outcome band keeps it a plain band class.
        let mut f = facts(0.60, 0.60);
        f.ep_second_best = Some(0.55);
        assert_eq!(classify(&f).class, MoveClass::Best);
    }

    #[test]
    fn great_fires_on_a_band_change_even_with_a_below_ten_percent_gap() {
        // The alternative is 0.09 EP worse but sits in the equal band while the played move wins.
        let mut f = facts(0.70, 0.70);
        f.ep_second_best = Some(0.61);
        assert_eq!(classify(&f).class, MoveClass::Great);
    }

    #[test]
    fn great_needs_a_second_line() {
        let mut f = facts(0.70, 0.70);
        f.ep_second_best = None;
        assert_eq!(classify(&f).class, MoveClass::Best);
    }

    #[test]
    fn great_can_be_a_band_change_against_the_alternative() {
        // The played move keeps the position equal; the alternative loses it outright.
        let mut f = facts(0.37, 0.36);
        f.ep_second_best = Some(0.30);
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Great);
        assert_eq!(c.overridden_band, Some(MoveClass::Excellent));
    }

    #[test]
    fn great_is_refused_beyond_two_hundredths() {
        let mut f = facts(0.70, 0.67);
        f.ep_second_best = Some(0.50);
        assert_eq!(classify(&f).class, MoveClass::Good);
    }

    #[test]
    fn miss_gives_back_seventy_to_one_forty_percent() {
        let mut f = facts(0.80, 0.73);
        f.opponent_prev_loss = 0.10;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Miss);
        assert_eq!(c.overridden_band, Some(MoveClass::Inaccuracy));

        // 140 % of the gift is still a Miss.
        f.ep_after = 0.66;
        assert_eq!(classify(&f).class, MoveClass::Miss);
        // 150 % is only a Mistake instead.
        f.ep_after = 0.65;
        assert_eq!(classify(&f).class, MoveClass::Mistake);
        // 69 % is only an Inaccuracy/Mistake.
        f.ep_after = 0.731;
        assert_ne!(classify(&f).class, MoveClass::Miss);
    }

    #[test]
    fn miss_needs_a_real_opponent_error() {
        let mut f = facts(0.80, 0.70);
        f.opponent_prev_loss = 0.09;
        assert_eq!(classify(&f).class, MoveClass::Inaccuracy);
        f.opponent_prev_loss = 0.10;
        assert_eq!(classify(&f).class, MoveClass::Miss);
    }

    #[test]
    fn miss_covers_a_missed_forced_win() {
        let mut f = facts(0.92, 0.70);
        f.missed_forced_win = true;
        f.opponent_prev_loss = 0.0;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Miss);
        assert_eq!(c.overridden_band, Some(MoveClass::Blunder));
    }

    #[test]
    fn a_quiet_good_move_has_no_override() {
        let f = facts(0.60, 0.57);
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Good);
        assert_eq!(c.overridden_band, None);
    }

    #[test]
    fn outcome_bands_are_inclusive_at_the_edges() {
        assert_eq!(outcome_band(0.0), OutcomeBand::Losing);
        assert_eq!(outcome_band(0.349), OutcomeBand::Losing);
        assert_eq!(outcome_band(0.35), OutcomeBand::Equal);
        assert_eq!(outcome_band(0.65), OutcomeBand::Equal);
        assert_eq!(outcome_band(0.651), OutcomeBand::Winning);
        assert_eq!(outcome_band(1.0), OutcomeBand::Winning);
    }
}
