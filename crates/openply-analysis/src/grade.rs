//! Per-move classification (spec 3.1, 3.3). Precedence: Forced -> Book -> Brilliant -> Great ->
//! Miss -> loss bands (Best/Excellent/Good/Inaccuracy/Mistake/Blunder, upper bound inclusive).

use openply_core::MoveClass;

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

/// The pure loss-band class for an EP loss (no special rules).
pub fn loss_band(ep_loss: f64, is_engine_best: bool) -> MoveClass {
    let _ = (ep_loss, is_engine_best);
    unimplemented!("lane G")
}

pub fn classify(facts: &MoveFacts) -> Classification {
    let _ = facts;
    unimplemented!("lane G")
}
