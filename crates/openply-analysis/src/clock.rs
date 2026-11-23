//! Clock analytics for the review (R4 sections A and B): pressure bands in absolute seconds with a
//! control-aware floor, the even-pace reference trajectory, and the three-number time card.

use openply_core::{Color, Game, Pressure, TimeControl};
use serde::{Deserialize, Serialize};

/// Pressure band for a remaining clock under a control. `scramble = clock <= max(10 s,
/// min(10 x inc, 15 s))`, `forced <= 3 s`, `low <= 60 s`, then budget-relative bands above.
pub fn pressure(clock_ms: u64, tc: &TimeControl) -> Pressure {
    let _ = (clock_ms, tc);
    unimplemented!("lane G")
}

/// Even-pace reference: remaining clock (ms) a player "should" have after their `move_number`-th
/// move, spending linearly from the initial time to a 60 s cushion at move 40, increment included.
pub fn reference_remaining_ms(tc: &TimeControl, move_number: u16) -> u64 {
    let _ = (tc, move_number);
    unimplemented!("lane G")
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TimeCard {
    pub color: Color,
    /// First ply where the player entered Low pressure or worse, if ever.
    pub pressure_onset_ply: Option<u16>,
    /// Expected points lost on moves played with < 10 s on the clock.
    pub ep_lost_under_10s: f64,
    /// Milliseconds spent on book or forced moves.
    pub ms_on_trivial_moves: u64,
}

/// `None` when the game has no clock data or is daily/correspondence.
pub fn time_cards(game: &Game, ep_losses: &[f64], trivial: &[bool]) -> Option<[TimeCard; 2]> {
    let _ = (game, ep_losses, trivial);
    unimplemented!("lane G")
}
