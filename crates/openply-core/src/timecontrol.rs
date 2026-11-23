//! Time-control parsing, speed categories and per-colour think times (R4 section A).

use crate::{Color, Platform, Speed, TimeControl};

/// Parse a PGN `[TimeControl]` value: `180+2`, `600`, `1/86400` (daily), `-`, `?`, FIDE
/// multi-period forms such as `40/5400+30:1800+30`. Unknown forms yield a control with
/// `raw` preserved and zero times (never a silent 0+0 that looks real: `speed` stays `None`).
pub fn parse_pgn_time_control(raw: &str) -> TimeControl {
    let _ = raw;
    unimplemented!("lane G")
}

/// chess.com category: estimate = initial + 40 x increment; bullet < 180 s, blitz < 600 s,
/// rapid >= 600 s; daily when per-move days.
pub fn speed_chesscom(tc: &TimeControl) -> Option<Speed> {
    let _ = tc;
    unimplemented!("lane G")
}

/// Lichess category: estimate = initial + 40 x increment; ultrabullet <= 29 s, bullet <= 179,
/// blitz <= 479, rapid <= 1499, classical otherwise; correspondence when per-move days.
pub fn speed_lichess(tc: &TimeControl) -> Option<Speed> {
    let _ = tc;
    unimplemented!("lane G")
}

/// FIDE label: estimate = initial + 60 x increment; blitz <= 10 min, rapid < 60 min, else
/// classical (bullet below 3 min estimate is reported as Bullet for display).
pub fn speed_fide(tc: &TimeControl) -> Option<Speed> {
    let _ = tc;
    unimplemented!("lane G")
}

/// Category on the game's own platform's scale.
pub fn speed_for_platform(tc: &TimeControl, platform: Platform) -> Option<Speed> {
    match platform {
        Platform::ChessCom => speed_chesscom(tc),
        Platform::Lichess => speed_lichess(tc),
        Platform::Otb | Platform::Unknown => speed_fide(tc),
    }
}

/// Think time per ply, derived PER COLOUR: think = previous clock of the same colour + increment
/// - current clock, clamped at 0. The first move of each colour is measured from the initial
/// time. `clocks[i]` is the mover's remaining clock after ply i+1 (None when absent); a missing
/// reading yields None but does not reset that colour's pointer. `first` is the colour of ply 1.
pub fn think_times(clocks: &[Option<u64>], first: Color, tc: &TimeControl) -> Vec<Option<u64>> {
    let _ = (clocks, first, tc);
    unimplemented!("lane G")
}
