//! Time-control parsing, speed categories and per-colour think times (R4 section A).
//!
//! Sources: R4 §1 (chess.com's 40-move formula and 3/10-minute cuts [2][3]; Lichess's inclusive
//! ranges from `scalachess` `Speed.scala` [6] over `estimateTotalSeconds = limit + 40 * increment`
//! [7]; FIDE Appendix A.1/B.1 with the 60-increment rule [9]) and the verification ledger. Where a
//! doc comment and the research disagreed, the research won and the choice is noted in place.

use crate::{Color, DelayKind, Period, Platform, Speed, SpeedOrigin, TimeControl};

/// Moves per game both chess.com and Lichess assume when they turn a control into seconds
/// (`estimateTotalSeconds = limitSeconds + 40 * incrementSeconds`, R4 §1.1/§1.2).
pub const ESTIMATE_MOVES_PLATFORM: u64 = 40;
/// Moves FIDE uses for its rapid/blitz boundary (`time allotted plus 60 times any increment`,
/// R4 §1.3).
pub const ESTIMATE_MOVES_FIDE: u64 = 60;
/// One day in seconds: the unit of a per-move daily allowance (`1/86400`).
pub const SECONDS_PER_DAY: u64 = 86_400;

/// Parse a PGN `[TimeControl]` value: `180+2`, `600`, `1/86400` (daily), `-`, `?`, FIDE
/// multi-period forms such as `40/5400+30:1800+30`. Unknown forms yield a control with
/// `raw` preserved and zero times (never a silent 0+0 that looks real: `speed` stays `None`).
///
/// Recognised shapes, all of them documented in R4 §1:
///
/// - `seconds` and `seconds+increment`, optionally several periods separated by `:` or `,`
///   (`40/7200:20/3600:1800`), where a period is `[moves/]seconds[+increment]`;
/// - per-move forms `moves/seconds` whose per-move allowance is a whole number of days,
///   which are daily/correspondence (`1/86400` = one day per move) — the rule that separates
///   `1/86400` from a period count is the per-move day multiple, so `40/86400` stays a period;
/// - the free-text OTB forms `G/<minutes>` with an optional `;d<n>` (simple delay) or `;b<n>`
///   (Bronstein) suffix, e.g. `G/90;d5` (R4 §1.5).
///
/// `-` (no clock), `?` (unknown) and anything unparsable leave every time at zero and `speed`
/// at `None`, so no caller can mistake them for a real 0+0.
///
/// A per-period increment other than the first is not representable in [`Period`] (which carries
/// only `moves` and `seconds`) and is dropped; see the lane's contract notes.
pub fn parse_pgn_time_control(raw: &str) -> TimeControl {
    let mut tc = TimeControl {
        raw: raw.trim().to_string(),
        initial_ms: 0,
        increment_ms: 0,
        delay_ms: 0,
        delay_kind: DelayKind::None,
        periods: Vec::new(),
        daily_seconds_per_move: None,
        speed: None,
        speed_origin: SpeedOrigin::Derived,
    };

    match Parsed::parse(tc.raw.as_str()) {
        Some(Parsed::Daily { seconds_per_move }) => {
            tc.daily_seconds_per_move = Some(seconds_per_move);
            tc.speed = Some(Speed::Correspondence);
        }
        Some(Parsed::Clock {
            initial_seconds,
            increment_seconds,
            periods,
            delay_seconds,
            delay_kind,
        }) => {
            tc.initial_ms = initial_seconds.saturating_mul(1000);
            tc.increment_ms = increment_seconds.saturating_mul(1000);
            tc.delay_ms = delay_seconds.saturating_mul(1000);
            tc.delay_kind = delay_kind;
            tc.periods = periods;
            // A control parsed from a PGN has no platform, so it is labelled on the neutral scale:
            // FIDE's (the spec's rule for `Platform::Otb | Platform::Unknown`). Importers override
            // this with the platform's own category when the API states one.
            tc.speed = speed_fide(&tc);
        }
        None => {}
    }
    tc
}

/// What a parsed control turned out to be.
enum Parsed {
    Daily {
        seconds_per_move: u64,
    },
    Clock {
        initial_seconds: u64,
        increment_seconds: u64,
        periods: Vec<Period>,
        delay_seconds: u64,
        delay_kind: DelayKind,
    },
}

impl Parsed {
    fn parse(raw: &str) -> Option<Parsed> {
        let raw = raw.trim();
        if raw.is_empty() || raw == "?" || raw == "-" {
            return None;
        }
        let (main, delay_seconds, delay_kind) = split_delay(raw);
        let main = main.trim();
        if main.is_empty() {
            return None;
        }

        // `G/<minutes>` free-text form (R4 §1.5 shows `G/90;d5`).
        if let Some(minutes) = main.strip_prefix("G/") {
            let minutes: u64 = minutes.trim().parse().ok()?;
            return Some(Parsed::Clock {
                initial_seconds: minutes.checked_mul(60)?,
                increment_seconds: 0,
                periods: Vec::new(),
                delay_seconds,
                delay_kind,
            });
        }

        let tokens: Vec<&str> = main
            .split([':', ','])
            .map(str::trim)
            .filter(|token| !token.is_empty())
            .collect();
        let (first, rest) = tokens.split_first()?;

        // Daily: a single `moves/seconds` token whose per-move allowance is whole days.
        if rest.is_empty()
            && let Some(seconds_per_move) = daily_allowance(first)
        {
            return Some(Parsed::Daily { seconds_per_move });
        }

        let (_, initial_seconds, increment_seconds) = parse_period(first)?;
        let mut periods = Vec::new();
        for token in rest {
            let (moves, seconds, _increment) = parse_period(token)?;
            periods.push(Period {
                moves,
                seconds: u32::try_from(seconds).ok()?,
            });
        }
        Some(Parsed::Clock {
            initial_seconds,
            increment_seconds,
            periods,
            delay_seconds,
            delay_kind,
        })
    }
}

/// `;d<n>` (simple delay) or `;b<n>` (Bronstein), returned separately from the clock part.
fn split_delay(raw: &str) -> (&str, u64, DelayKind) {
    let Some((main, suffix)) = raw.split_once(';') else {
        return (raw, 0, DelayKind::None);
    };
    let suffix = suffix.trim();
    let mut chars = suffix.chars();
    let kind = match chars.next() {
        Some('d') | Some('D') => DelayKind::Simple,
        Some('b') | Some('B') => DelayKind::Bronstein,
        _ => return (main, 0, DelayKind::None),
    };
    match chars.as_str().trim().parse::<u64>() {
        Ok(seconds) => (main, seconds, kind),
        Err(_) => (main, 0, DelayKind::None),
    }
}

/// `moves/seconds` where the allowance per move is a whole number of days.
fn daily_allowance(token: &str) -> Option<u64> {
    let (moves, seconds) = token.split_once('/')?;
    let moves: u64 = moves.trim().parse().ok()?;
    let seconds: u64 = seconds.trim().parse().ok()?;
    if moves == 0 || !seconds.is_multiple_of(moves) {
        return None;
    }
    let per_move = seconds / moves;
    (per_move >= SECONDS_PER_DAY && per_move.is_multiple_of(SECONDS_PER_DAY)).then_some(per_move)
}

/// `[moves/]seconds[+increment]`.
fn parse_period(token: &str) -> Option<(Option<u32>, u64, u64)> {
    let (moves, rest) = match token.split_once('/') {
        Some((moves, rest)) => (Some(moves.trim().parse::<u32>().ok()?), rest),
        None => (None, token),
    };
    let (seconds, increment) = match rest.split_once('+') {
        Some((seconds, increment)) => (seconds.trim(), increment.trim().parse::<u64>().ok()?),
        None => (rest.trim(), 0),
    };
    let seconds: u64 = seconds.parse().ok()?;
    Some((moves, seconds, increment))
}

/// chess.com category: estimate = initial + 40 x increment; bullet < 180 s, blitz < 600 s,
/// rapid >= 600 s; daily when per-move days.
///
/// Verified against R4 §1.1: the rating article's worked table (`10|0` = Rapid, `3|0` = Blitz,
/// `2|12` = Rapid) settles the boundary that the other article words ambiguously.
pub fn speed_chesscom(tc: &TimeControl) -> Option<Speed> {
    if tc.is_correspondence() {
        return Some(Speed::Daily);
    }
    let estimate = estimate_seconds(tc, ESTIMATE_MOVES_PLATFORM)?;
    Some(if estimate < 180 {
        Speed::Bullet
    } else if estimate < 600 {
        Speed::Blitz
    } else {
        Speed::Rapid
    })
}

/// Lichess category: estimate = initial + 40 x increment; ultrabullet <= 29 s, bullet <= 179,
/// blitz <= 479, rapid <= 1499, classical otherwise; correspondence when per-move days.
///
/// Verified against `scalachess` `Speed.scala` (R4 §1.2): inclusive integer ranges over
/// `estimateTotalSeconds`, correspondence as the fallback above 21599 s.
pub fn speed_lichess(tc: &TimeControl) -> Option<Speed> {
    if tc.is_correspondence() {
        return Some(Speed::Correspondence);
    }
    let estimate = estimate_seconds(tc, ESTIMATE_MOVES_PLATFORM)?;
    Some(match estimate {
        0..=29 => Speed::UltraBullet,
        30..=179 => Speed::Bullet,
        180..=479 => Speed::Blitz,
        480..=1499 => Speed::Rapid,
        1500..=21_599 => Speed::Classical,
        _ => Speed::Correspondence,
    })
}

/// FIDE label: estimate = initial + 60 x increment; blitz <= 10 min, rapid < 60 min, else
/// classical (bullet below 3 min estimate is reported as Bullet for display).
///
/// Verified against FIDE Appendix A.1/B.1 (R4 §1.3). FIDE has no daily category, so a
/// correspondence control gets `None` here.
pub fn speed_fide(tc: &TimeControl) -> Option<Speed> {
    if tc.is_correspondence() {
        return None;
    }
    let estimate = estimate_seconds(tc, ESTIMATE_MOVES_FIDE)?;
    Some(if estimate < 180 {
        Speed::Bullet
    } else if estimate <= 600 {
        Speed::Blitz
    } else if estimate < 3600 {
        Speed::Rapid
    } else {
        Speed::Classical
    })
}

/// Category on the game's own platform's scale.
pub fn speed_for_platform(tc: &TimeControl, platform: Platform) -> Option<Speed> {
    match platform {
        Platform::ChessCom => speed_chesscom(tc),
        Platform::Lichess => speed_lichess(tc),
        Platform::Otb | Platform::Unknown | Platform::Practice => speed_fide(tc),
    }
}

/// Estimated game length in whole seconds, floored, or `None` when the control carries no clock at
/// all (unparsed, `-` or `?`).
fn estimate_seconds(tc: &TimeControl, increment_factor: u64) -> Option<u64> {
    if tc.initial_ms == 0 && tc.increment_ms == 0 {
        return None;
    }
    let total = tc
        .initial_ms
        .saturating_add(increment_factor.saturating_mul(tc.increment_ms));
    Some(total / 1000)
}

/// Think time per ply, derived PER COLOUR: `think = previous clock of the same colour + increment
/// - current clock`, clamped at 0. The first move of each colour is measured from the initial
/// time. `clocks[i]` is the mover's remaining clock after ply i+1 (None when absent); a missing
/// reading yields None but does not reset that colour's pointer. `first` is the colour of ply 1.
///
/// Every entry is `None` for daily and correspondence games, whose clock restarts with each move,
/// and for a control that states no time. In a control with several periods, a clock that gained
/// more than the increment was given the next period's time, so that move's think time is unknown.
///
/// The `%clk` convention is "after the move and after that move's increment, including the first
/// captured move" (R4 §1.5, `pgn-clock-ledger`), and lila's `computeMoveTimes` keeps one pointer per
/// colour (`Game.scala`, R4 §1.2) — a single pointer over the alternating series biases every
/// opponent move by the other player's think time, which R4 §4.3 item 1 reports as OpenSkak's
/// highest-severity defect.
///
/// Two assumptions are ours, and both are flagged in R4's uncertainty list: the increment is
/// applied to each colour's first move (the same convention as every other move), and the last
/// move of the game is assumed to have had its increment (lila detects this case instead of
/// assuming it; without the finished/ply-count state this function cannot).
pub fn think_times(clocks: &[Option<u64>], first: Color, tc: &TimeControl) -> Vec<Option<u64>> {
    if tc.is_correspondence() || !tc.is_known() {
        return vec![None; clocks.len()];
    }
    let mut out = clock_differences(clocks, first, tc.initial_ms, tc.increment_ms);
    if !tc.periods.is_empty() {
        let mut previous = [tc.initial_ms; 2];
        for (index, after) in clocks.iter().enumerate() {
            // Alternate plies belong to alternate colours, whichever colour began.
            if let Some(after) = after {
                if *after > previous[index % 2].saturating_add(tc.increment_ms) {
                    out[index] = None;
                }
                previous[index % 2] = *after;
            }
        }
    }
    out
}

/// The clock arithmetic of [`think_times`], without asking whether the control supports it.
pub(crate) fn clock_differences(
    clocks: &[Option<u64>],
    first: Color,
    initial_ms: u64,
    increment_ms: u64,
) -> Vec<Option<u64>> {
    let mut previous = [initial_ms, initial_ms];
    let mut out = Vec::with_capacity(clocks.len());
    for (index, clock) in clocks.iter().enumerate() {
        let color = if index % 2 == 0 { first } else { first.other() };
        let slot = match color {
            Color::White => 0,
            Color::Black => 1,
        };
        match clock {
            Some(after) => {
                let past = previous.get(slot).copied().unwrap_or(initial_ms);
                let with_increment = past.saturating_add(increment_ms);
                out.push(Some(with_increment.saturating_sub(*after)));
                if let Some(slot_ref) = previous.get_mut(slot) {
                    *slot_ref = *after;
                }
            }
            None => out.push(None),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_initial_and_increment() {
        let tc = parse_pgn_time_control("180+2");
        assert_eq!(tc.initial_ms, 180_000);
        assert_eq!(tc.increment_ms, 2_000);
        assert_eq!(tc.delay_ms, 0);
        assert_eq!(tc.delay_kind, DelayKind::None);
        assert!(tc.periods.is_empty());
        assert_eq!(tc.daily_seconds_per_move, None);
        assert_eq!(tc.speed, Some(Speed::Blitz));
        assert_eq!(tc.speed_origin, SpeedOrigin::Derived);
        assert_eq!(tc.raw, "180+2");
    }

    #[test]
    fn parses_a_bare_clock() {
        let tc = parse_pgn_time_control("600");
        assert_eq!(tc.initial_ms, 600_000);
        assert_eq!(tc.increment_ms, 0);
        assert_eq!(
            tc.speed,
            Some(Speed::Blitz),
            "FIDE: exactly 10 min is blitz"
        );
    }

    #[test]
    fn parses_daily() {
        let tc = parse_pgn_time_control("1/86400");
        assert_eq!(tc.daily_seconds_per_move, Some(86_400));
        assert_eq!(tc.initial_ms, 0, "a daily clock is not a 36-minute budget");
        assert!(tc.is_correspondence());
        assert_eq!(tc.speed, Some(Speed::Correspondence));
        assert_eq!(tc.periods, Vec::new());
    }

    #[test]
    fn parses_multi_day_per_move_allowances() {
        assert_eq!(
            parse_pgn_time_control("1/172800").daily_seconds_per_move,
            Some(172_800)
        );
        assert_eq!(
            parse_pgn_time_control("2/172800").daily_seconds_per_move,
            Some(86_400)
        );
    }

    #[test]
    fn a_long_first_period_is_not_a_daily_allowance() {
        // 40 moves in one day is 36 minutes a move, not a correspondence game.
        let tc = parse_pgn_time_control("40/86400");
        assert_eq!(tc.daily_seconds_per_move, None);
        assert_eq!(tc.initial_ms, 86_400_000);
    }

    #[test]
    fn parses_missing_and_unknown_controls_honestly() {
        for raw in ["", "?", "-", "not a control", "abc+def"] {
            let tc = parse_pgn_time_control(raw);
            assert_eq!(tc.initial_ms, 0, "{raw}");
            assert_eq!(tc.increment_ms, 0, "{raw}");
            assert_eq!(tc.speed, None, "{raw}");
            assert!(!tc.is_correspondence(), "{raw}");
        }
        assert_eq!(parse_pgn_time_control(" - ").raw, "-");
    }

    #[test]
    fn parses_fide_multi_period_control() {
        let tc = parse_pgn_time_control("40/5400+30:1800+30");
        assert_eq!(tc.initial_ms, 5_400_000);
        assert_eq!(tc.increment_ms, 30_000);
        assert_eq!(
            tc.periods,
            vec![Period {
                moves: None,
                seconds: 1800
            }]
        );
        assert_eq!(tc.speed, Some(Speed::Classical));
    }

    #[test]
    fn parses_a_three_stage_control() {
        let tc = parse_pgn_time_control("40/7200:20/3600:1800");
        assert_eq!(tc.initial_ms, 7_200_000);
        assert_eq!(
            tc.periods,
            vec![
                Period {
                    moves: Some(20),
                    seconds: 3600
                },
                Period {
                    moves: None,
                    seconds: 1800
                },
            ]
        );
    }

    #[test]
    fn parses_delay_forms() {
        let simple = parse_pgn_time_control("G/90;d5");
        assert_eq!(simple.initial_ms, 5_400_000);
        assert_eq!(simple.delay_ms, 5_000);
        assert_eq!(simple.delay_kind, DelayKind::Simple);
        assert_eq!(simple.increment_ms, 0);

        let bronstein = parse_pgn_time_control("G/90;b10");
        assert_eq!(bronstein.delay_ms, 10_000);
        assert_eq!(bronstein.delay_kind, DelayKind::Bronstein);

        // A delay on a normal control is kept too.
        let mixed = parse_pgn_time_control("300+2;d3");
        assert_eq!(mixed.initial_ms, 300_000);
        assert_eq!(mixed.increment_ms, 2_000);
        assert_eq!(mixed.delay_ms, 3_000);
        assert_eq!(mixed.delay_kind, DelayKind::Simple);
    }

    #[test]
    fn chesscom_cuts_match_the_published_worked_examples() {
        // R4 §1.1: 1|5 = 4.5 min Blitz, 2|12 = 10 min Rapid, 3|0 = 3 min Blitz, 10|0 = Rapid,
        // 4|4 = 6.5 min Blitz, 15|10 = 22 min Rapid, 1 minute = Bullet.
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("60+5")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("120+12")),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("180+0")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("600")),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("240+4")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("900+10")),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("60")),
            Some(Speed::Bullet)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("179")),
            Some(Speed::Bullet)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("180")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("599")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_chesscom(&parse_pgn_time_control("1/86400")),
            Some(Speed::Daily)
        );
    }

    #[test]
    fn lichess_cuts_are_inclusive_integer_seconds() {
        // scalachess: 0..29 ultrabullet, 30..179 bullet, 180..479 blitz, 480..1499 rapid,
        // 1500..21599 classical, else correspondence.
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("29")),
            Some(Speed::UltraBullet)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("30")),
            Some(Speed::Bullet)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("179")),
            Some(Speed::Bullet)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("180")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("479")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("480")),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("1499")),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("1500")),
            Some(Speed::Classical)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("21599")),
            Some(Speed::Classical)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("21600")),
            Some(Speed::Correspondence)
        );
        assert_eq!(
            speed_lichess(&parse_pgn_time_control("1/86400")),
            Some(Speed::Correspondence)
        );
    }

    #[test]
    fn fide_cuts_use_sixty_times_the_increment() {
        // blitz <= 10 min, rapid < 60 min, classical otherwise; bullet below 3 min for display.
        assert_eq!(
            speed_fide(&parse_pgn_time_control("180")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_fide(&parse_pgn_time_control("179")),
            Some(Speed::Bullet)
        );
        assert_eq!(
            speed_fide(&parse_pgn_time_control("600")),
            Some(Speed::Blitz)
        );
        assert_eq!(
            speed_fide(&parse_pgn_time_control("601")),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_fide(&parse_pgn_time_control("3599")),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_fide(&parse_pgn_time_control("3600")),
            Some(Speed::Classical)
        );
        // 30+0 is Rapid under FIDE and Classical on Lichess: the 40-vs-60 multiplier (R4 §1.3).
        let thirty = parse_pgn_time_control("1800");
        assert_eq!(speed_fide(&thirty), Some(Speed::Rapid));
        assert_eq!(speed_lichess(&thirty), Some(Speed::Classical));
        assert_eq!(speed_chesscom(&thirty), Some(Speed::Rapid));
        // A correspondence control has no FIDE category.
        assert_eq!(speed_fide(&parse_pgn_time_control("1/86400")), None);
    }

    #[test]
    fn unparsable_controls_have_no_speed_on_any_scale() {
        let unknown = parse_pgn_time_control("?");
        assert_eq!(speed_chesscom(&unknown), None);
        assert_eq!(speed_lichess(&unknown), None);
        assert_eq!(speed_fide(&unknown), None);
        assert_eq!(speed_for_platform(&unknown, Platform::ChessCom), None);
    }

    #[test]
    fn platform_dispatch_uses_the_right_scale() {
        let thirty = parse_pgn_time_control("1800");
        assert_eq!(
            speed_for_platform(&thirty, Platform::Lichess),
            Some(Speed::Classical)
        );
        assert_eq!(
            speed_for_platform(&thirty, Platform::ChessCom),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_for_platform(&thirty, Platform::Otb),
            Some(Speed::Rapid)
        );
        assert_eq!(
            speed_for_platform(&thirty, Platform::Unknown),
            Some(Speed::Rapid)
        );
    }

    #[test]
    fn think_times_are_per_colour_on_a_three_plus_two_game() {
        // 3+2. White spends 5 s and Black spends 20 s on move one; on move two White spends 3 s.
        let tc = parse_pgn_time_control("180+2");
        let clocks = [
            Some(177_000), // White: 180 + 2 - 5
            Some(162_000), // Black: 180 + 2 - 20
            Some(176_000), // White: 177 + 2 - 3
            Some(152_000), // Black: 162 + 2 - 12
        ];
        let thinks = think_times(&clocks, Color::White, &tc);
        assert_eq!(
            thinks,
            vec![Some(5_000), Some(20_000), Some(3_000), Some(12_000),]
        );
    }

    #[test]
    fn a_single_pointer_would_have_biased_the_second_colour() {
        // The same game: with one shared pointer Black's first move would read 177 - 162 + 2 = 17 s.
        let tc = parse_pgn_time_control("180+2");
        let clocks = [Some(177_000), Some(162_000)];
        let thinks = think_times(&clocks, Color::White, &tc);
        assert_eq!(thinks[1], Some(20_000));
    }

    #[test]
    fn a_missing_reading_yields_none_without_resetting_the_pointer() {
        let tc = parse_pgn_time_control("300+0");
        let clocks = [Some(290_000), None, Some(270_000), Some(280_000)];
        let thinks = think_times(&clocks, Color::White, &tc);
        assert_eq!(thinks[0], Some(10_000));
        assert_eq!(thinks[1], None);
        // White's second move still measures from White's own 290 s: 290 - 270 = 20 s.
        assert_eq!(thinks[2], Some(20_000));
        // Black's first move that has a reading measures from the initial 300 s: 300 - 280 = 20 s.
        assert_eq!(thinks[3], Some(20_000));
    }

    #[test]
    fn think_times_are_unknown_without_a_running_clock() {
        let clocks = [Some(86_000_000), Some(80_000_000), Some(70_000_000)];
        for raw in ["1/86400", "-", "?", "", "nonsense"] {
            let tc = parse_pgn_time_control(raw);
            assert_eq!(
                think_times(&clocks, Color::White, &tc),
                vec![None; 3],
                "{raw}"
            );
        }
        // The platform's word is enough, even when the control itself reads like a clock.
        let mut stated = parse_pgn_time_control("600");
        stated.speed = Some(Speed::Daily);
        assert_eq!(think_times(&clocks, Color::White, &stated), vec![None; 3]);
    }

    #[test]
    fn the_move_that_earns_the_next_period_has_no_think_time() {
        let tc = parse_pgn_time_control("40/5400+30:1800+30");
        let clocks = [
            Some(60_000),
            Some(5_000_000),
            Some(1_800_000),
            None,
            Some(1_790_000),
        ];
        let thinks = think_times(&clocks, Color::White, &tc);
        assert_eq!(thinks[0], Some(5_370_000));
        assert_eq!(thinks[2], None);
        assert_eq!(thinks[4], Some(40_000));
    }

    #[test]
    fn think_times_clamp_at_zero() {
        let tc = parse_pgn_time_control("60");
        // A clock that went up (mis-ordered comment, or a move that gained time) never yields a
        // negative think time.
        let clocks = [Some(70_000)];
        assert_eq!(think_times(&clocks, Color::White, &tc), vec![Some(0)]);
        let empty = think_times(&[Some(100_000)], Color::White, &tc);
        assert_eq!(empty, vec![Some(0)]);
    }

    #[test]
    fn think_times_start_from_the_first_movers_colour() {
        let tc = parse_pgn_time_control("300+0");
        // Black to move first: ply 1 is Black's, and White's first move still measures from the
        // initial 300 s.
        let clocks = [Some(280_000), Some(260_000)];
        let thinks = think_times(&clocks, Color::Black, &tc);
        assert_eq!(thinks, vec![Some(20_000), Some(40_000)]);
    }

    #[test]
    fn think_times_include_the_increment_on_the_first_move() {
        // R4 §1.2: `%clk` is recorded after the move's increment, so the first move of a colour is
        // measured as initial + increment - clock.
        let tc = parse_pgn_time_control("60+5");
        let clocks = [Some(62_000)];
        assert_eq!(think_times(&clocks, Color::White, &tc), vec![Some(3_000)]);
    }

    #[test]
    fn delay_controls_still_derive_think_times_from_the_clock() {
        // With a simple delay the `%clk` readings already account for the protection, so the plain
        // per-colour subtraction is what is left of the move.
        let tc = parse_pgn_time_control("G/90;d5");
        let clocks = [Some(5_395_000)];
        assert_eq!(think_times(&clocks, Color::White, &tc), vec![Some(5_000)]);
    }
}
