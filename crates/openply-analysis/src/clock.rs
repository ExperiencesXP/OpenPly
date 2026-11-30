//! Clock analytics for the review (R4 sections A and B): pressure bands in absolute seconds with a
//! control-aware floor, the even-pace reference trajectory, and the three-number time card.
//!
//! Every threshold is OpenPly's own documented choice (R4 §A.8: no federation or academic source
//! defines "time trouble"; the bands below follow the prior art R4 collected — Ironwood's 60-second
//! reference line [21], chess.com's "scramble" as a named state [27], and OpenSkak's
//! `max(10 s, min(10 x increment, 15 s))` floor, which R4 §4.3 item 2 identifies as the fix for
//! no-increment controls, where the literal formula makes scramble unreachable).

use openply_core::timecontrol::think_times;
use openply_core::{Color, Game, Pressure, TimeControl};
use serde::{Deserialize, Serialize};

/// `forced`: the clock is at or under this. Below it there is no thinking, only moving.
pub const FORCED_MS: u64 = 3_000;
/// `low` ceiling in absolute seconds — the coaching reference line every timing tool draws
/// (Ironwood's 60 s reference, R4 §2.1).
pub const LOW_MS: u64 = 60_000;
/// `scramble` floor: a real scramble band even in a no-increment control (R4 §A.5).
pub const SCRAMBLE_FLOOR_MS: u64 = 10_000;
/// `scramble` ceiling: no control gets a scramble band wider than this.
pub const SCRAMBLE_CAP_MS: u64 = 15_000;
/// `scramble` increment factor: ten moves of increment is a scramble (the spec's formula).
pub const SCRAMBLE_INCREMENT_FACTOR: u64 = 10;
/// Even-pace reference: the cushion a player is expected to keep at move [`REFERENCE_MOVES`].
pub const REFERENCE_CUSHION_MS: u64 = 60_000;
/// Even-pace reference horizon, in moves — chess.com's 40-move average game length (R4 §1.1).
pub const REFERENCE_MOVES: u64 = 40;
/// Above this many per-move budgets left the clock is `comfortable`.
pub const COMFORTABLE_BUDGETS: f64 = 8.0;
/// Above this many per-move budgets left (and above the absolute `low` band) it is `moderate`.
pub const MODERATE_BUDGETS: f64 = 3.0;
/// "Points lost under 10 s": moves played with less than this on the clock.
pub const UNDER_10S_MS: u64 = 10_000;

/// Pressure band for a remaining clock under a control. `scramble = clock <= max(10 s,
/// min(10 x inc, 15 s))`, `forced <= 3 s`, `low <= 60 s`, then budget-relative bands above.
pub fn pressure(clock_ms: u64, tc: &TimeControl) -> Pressure {
    let scramble_ms = SCRAMBLE_FLOOR_MS.max(
        SCRAMBLE_INCREMENT_FACTOR
            .saturating_mul(tc.increment_ms)
            .min(SCRAMBLE_CAP_MS),
    );
    if clock_ms <= FORCED_MS {
        Pressure::Forced
    } else if clock_ms <= scramble_ms {
        Pressure::Scramble
    } else if clock_ms <= LOW_MS {
        Pressure::Low
    } else {
        let budget = even_pace_budget_ms(tc) as f64;
        if budget > 0.0 && (clock_ms as f64) < MODERATE_BUDGETS * budget {
            Pressure::Moderate
        } else {
            Pressure::Comfortable
        }
    }
}

/// Even-pace per-move budget in ms: `(initial + 40 x increment) / 40`, chess.com's and Lichess's
/// 40-move game-length assumption (R4 §1.1/§1.2). Zero when the control is unknown or daily.
pub fn even_pace_budget_ms(tc: &TimeControl) -> u64 {
    if tc.is_correspondence() {
        return 0;
    }
    (tc.initial_ms + REFERENCE_MOVES.saturating_mul(tc.increment_ms)) / REFERENCE_MOVES
}

/// Even-pace reference: remaining clock (ms) a player "should" have after their `move_number`-th
/// move, spending linearly from the initial time to a 60 s cushion at move 40, increment included.
///
/// `reference(n) = initial + n x inc - n x spend`, with
/// `spend = (initial + 40 x inc - cushion) / 40` floored at zero. When the initial time is already
/// at or below the cushion (bullet), nothing is prescribed and the reference is the initial time
/// plus accumulated increment. Daily/correspondence has no trajectory and returns 0.
pub fn reference_remaining_ms(tc: &TimeControl, move_number: u16) -> u64 {
    if tc.is_correspondence() {
        return 0;
    }
    let moves = i128::from(move_number);
    let initial = i128::from(tc.initial_ms);
    let increment = i128::from(tc.increment_ms);
    let total = initial + i128::from(REFERENCE_MOVES) * increment;
    let cushion = i128::from(REFERENCE_CUSHION_MS);
    let spend = if total > cushion {
        (total - cushion) / i128::from(REFERENCE_MOVES)
    } else {
        0
    };
    let remaining = initial + moves * increment - moves * spend;
    u64::try_from(remaining.max(0)).unwrap_or(0)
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
    if game.time_control.is_correspondence() {
        return None;
    }
    if game.moves.iter().all(|record| record.clock_ms.is_none()) {
        return None;
    }

    let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
    let derived = think_times(&clocks, game.side_to_move_at_start(), &game.time_control);
    let mut cards = [
        TimeCard {
            color: Color::White,
            pressure_onset_ply: None,
            ep_lost_under_10s: 0.0,
            ms_on_trivial_moves: 0,
        },
        TimeCard {
            color: Color::Black,
            pressure_onset_ply: None,
            ep_lost_under_10s: 0.0,
            ms_on_trivial_moves: 0,
        },
    ];

    for (index, record) in game.moves.iter().enumerate() {
        let slot = match game.mover_of(record.ply) {
            Color::White => 0,
            Color::Black => 1,
        };
        let Some(card) = cards.get_mut(slot) else {
            continue;
        };
        let Some(clock) = record.clock_ms else {
            continue;
        };
        if card.pressure_onset_ply.is_none()
            && matches!(
                pressure(clock, &game.time_control),
                Pressure::Low | Pressure::Scramble | Pressure::Forced
            )
        {
            card.pressure_onset_ply = Some(record.ply);
        }
        if clock < UNDER_10S_MS {
            card.ep_lost_under_10s += ep_losses.get(index).copied().unwrap_or(0.0);
        }
        if trivial.get(index).copied().unwrap_or(false) {
            let spent = record
                .think_ms
                .or_else(|| derived.get(index).copied().flatten())
                .unwrap_or(0);
            card.ms_on_trivial_moves = card.ms_on_trivial_moves.saturating_add(spent);
        }
    }
    Some(cards)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::timecontrol::parse_pgn_time_control;
    use openply_core::{GameId, GameResult, MoveRecord, Platform, Player, Source, SpeedOrigin};

    fn tc(raw: &str) -> TimeControl {
        parse_pgn_time_control(raw)
    }

    #[test]
    fn forced_and_scramble_use_absolute_seconds() {
        // 3+0: no increment, so the floor gives a real 10 s scramble band.
        let bullet = tc("180+0");
        assert_eq!(pressure(3_000, &bullet), Pressure::Forced);
        assert_eq!(pressure(3_001, &bullet), Pressure::Scramble);
        assert_eq!(pressure(10_000, &bullet), Pressure::Scramble);
        assert_eq!(pressure(10_001, &bullet), Pressure::Low);
        assert_eq!(pressure(60_000, &bullet), Pressure::Low);
        assert_eq!(pressure(60_001, &bullet), Pressure::Comfortable);
    }

    #[test]
    fn scramble_band_scales_with_the_increment_up_to_fifteen_seconds() {
        assert_eq!(pressure(15_000, &tc("180+2")), Pressure::Scramble);
        assert_eq!(pressure(15_001, &tc("180+2")), Pressure::Low);
        // 90+30 would ask for 300 s; the band is capped at 15 s.
        assert_eq!(pressure(15_000, &tc("5400+30")), Pressure::Scramble);
        assert_eq!(pressure(15_001, &tc("5400+30")), Pressure::Low);
    }

    #[test]
    fn budget_relative_bands_sit_above_the_absolute_ones() {
        // 90+30: budget = (5400 + 1200) / 40 = 165 s.
        let classical = tc("5400+30");
        assert_eq!(even_pace_budget_ms(&classical), 165_000);
        assert_eq!(pressure(61_000, &classical), Pressure::Moderate);
        assert_eq!(pressure(494_000, &classical), Pressure::Moderate);
        assert_eq!(pressure(495_000, &classical), Pressure::Comfortable);
    }

    #[test]
    fn an_unknown_control_has_no_budget_and_is_comfortable() {
        let unknown = tc("?");
        assert_eq!(even_pace_budget_ms(&unknown), 0);
        assert_eq!(pressure(61_000, &unknown), Pressure::Comfortable);
        // The absolute bands still work.
        assert_eq!(pressure(60_000, &unknown), Pressure::Low);
    }

    #[test]
    fn reference_spends_down_to_sixty_seconds_at_move_forty() {
        // 3+0: 180 s initial, 3 s per move to a 60 s cushion at move 40.
        let three_plus_zero = tc("180+0");
        assert_eq!(reference_remaining_ms(&three_plus_zero, 0), 180_000);
        assert_eq!(reference_remaining_ms(&three_plus_zero, 10), 150_000);
        assert_eq!(reference_remaining_ms(&three_plus_zero, 20), 120_000);
        assert_eq!(reference_remaining_ms(&three_plus_zero, 40), 60_000);
        // Past move 40 the line keeps spending: the cushion is a reference, not a floor.
        assert_eq!(reference_remaining_ms(&three_plus_zero, 50), 30_000);
        assert_eq!(reference_remaining_ms(&three_plus_zero, 70), 0);
    }

    #[test]
    fn reference_includes_the_increment() {
        // 180+2: total 260 s, spend 5 s/move.
        let three_plus_two = tc("180+2");
        assert_eq!(reference_remaining_ms(&three_plus_two, 10), 150_000);
        assert_eq!(reference_remaining_ms(&three_plus_two, 40), 60_000);
    }

    #[test]
    fn reference_for_bullet_is_the_initial_time_when_it_is_already_below_the_cushion() {
        // 1+0: 60 s initial is the cushion, so nothing is prescribed and the clock does not move.
        let one_plus_zero = tc("60+0");
        assert_eq!(reference_remaining_ms(&one_plus_zero, 0), 60_000);
        assert_eq!(reference_remaining_ms(&one_plus_zero, 40), 60_000);
        // With an increment the line spends exactly the increment, so it stays at the cushion.
        let one_plus_one = tc("60+1");
        assert_eq!(reference_remaining_ms(&one_plus_one, 40), 60_000);
        // A longer initial time with the same increment prescribes a real spend.
        let five_plus_one = tc("300+1");
        assert_eq!(reference_remaining_ms(&five_plus_one, 40), 60_000);
        assert_eq!(reference_remaining_ms(&five_plus_one, 20), 180_000);
    }

    #[test]
    fn reference_for_daily_is_zero() {
        assert_eq!(reference_remaining_ms(&tc("1/86400"), 20), 0);
    }

    fn game_with(raw_tc: &str, clocks: &[Option<u64>], thinks: &[Option<u64>]) -> Game {
        let moves = clocks
            .iter()
            .enumerate()
            .map(|(index, clock)| MoveRecord {
                ply: index as u16 + 1,
                san: "e4".to_string(),
                uci: "e2e4".to_string(),
                fen_after: openply_core::START_FEN.to_string(),
                clock_ms: *clock,
                think_ms: thinks.get(index).copied().flatten(),
            })
            .collect();
        Game {
            id: GameId("test".to_string()),
            alternate_ids: Vec::new(),
            source: Source::Pgn,
            platform: Platform::Lichess,
            external_id: None,
            url: None,
            white: Player {
                name: "white".to_string(),
                rating: Some(1500),
                title: None,
            },
            black: Player {
                name: "black".to_string(),
                rating: Some(1500),
                title: None,
            },
            user_color: None,
            result: GameResult::Draw,
            termination: None,
            time_control: parse_pgn_time_control(raw_tc),
            rated: Some(true),
            started_at: None,
            initial_fen: openply_core::START_FEN.to_string(),
            moves,
            opening: None,
            origin: None,
            pgn: String::new(),
            tags: Vec::new(),
            favourite: false,
            imported_at: 0,
            updated_at: 0,
        }
    }

    #[test]
    fn time_card_reports_onset_losses_and_trivial_time() {
        // 3+0 game, 6 plies. White drifts under 60 s at ply 5; Black never does.
        let clocks = [
            Some(170_000),
            Some(175_000),
            Some(120_000),
            Some(140_000),
            Some(50_000),
            Some(130_000),
        ];
        let thinks = [
            Some(10_000),
            Some(5_000),
            Some(50_000),
            Some(35_000),
            Some(70_000),
            Some(10_000),
        ];
        let game = game_with("180+0", &clocks, &thinks);
        let ep_losses = [0.01, 0.0, 0.02, 0.0, 0.3, 0.0];
        let trivial = [true, false, false, false, false, false];
        let cards = time_cards(&game, &ep_losses, &trivial).expect("clock data");
        assert_eq!(cards[0].color, Color::White);
        assert_eq!(cards[0].pressure_onset_ply, Some(5));
        assert_eq!(cards[1].pressure_onset_ply, None);
        // Ply 5 was played with 50 s left: above the 10 s line, so nothing counts.
        assert_eq!(cards[0].ep_lost_under_10s, 0.0);
        // Only ply 1 is trivial.
        assert_eq!(cards[0].ms_on_trivial_moves, 10_000);
    }

    #[test]
    fn ep_lost_under_ten_seconds_counts_only_pressure_moves() {
        let clocks = [Some(9_000), Some(8_000), Some(7_000), Some(120_000)];
        let game = game_with("180+0", &clocks, &[None; 4]);
        let ep_losses = [0.1, 0.2, 0.05, 0.9];
        let cards = time_cards(&game, &ep_losses, &[false; 4]).expect("clock data");
        assert!((cards[0].ep_lost_under_10s - 0.15).abs() < 1e-12);
        assert!((cards[1].ep_lost_under_10s - 0.2).abs() < 1e-12);
    }

    #[test]
    fn time_card_is_absent_without_clock_data_or_for_daily_games() {
        let game = game_with("180+0", &[None, None, None], &[None; 3]);
        assert!(time_cards(&game, &[0.0; 3], &[false; 3]).is_none());

        let daily = game_with("1/86400", &[Some(1_000), Some(1_000)], &[None; 2]);
        assert!(time_cards(&daily, &[0.0; 2], &[false; 2]).is_none());

        // An unparsed control is not correspondence but has no budget; clock data still yields cards.
        let unknown = game_with("?", &[Some(1_000), Some(1_000)], &[None; 2]);
        assert!(time_cards(&unknown, &[0.0; 2], &[false; 2]).is_some());
    }

    #[test]
    fn time_card_derives_think_time_when_the_record_has_none() {
        // 3+2: White burns 5 s, Black 20 s on move one; only ply 1 is marked trivial.
        let clocks = [Some(177_000), Some(162_000)];
        let game = game_with("180+2", &clocks, &[None, None]);
        let cards = time_cards(&game, &[0.0, 0.0], &[true, false]).expect("clock data");
        assert_eq!(cards[0].ms_on_trivial_moves, 5_000);
        assert_eq!(cards[1].ms_on_trivial_moves, 0);
        assert_eq!(game.time_control.speed_origin, SpeedOrigin::Derived);
    }
}
