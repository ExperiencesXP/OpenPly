//! Opening repertoire mining, explorer-lite statistics and spaced repetition.

use std::collections::BTreeMap;

use openply_core::{Color, Game, GameResult};
use serde::{Deserialize, Serialize};
use shakmaty::fen::{Epd, Fen};
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, FromSetup, Position};

use crate::PracticeError;

pub const MAX_REPERTOIRE_NAME_LEN: usize = 80;

/// Trim and validate a repertoire name. Rejects empty and overly long names.
pub fn validate_repertoire_name(name: &str) -> Result<String, PracticeError> {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return Err(PracticeError::Invalid(
            "repertoire name cannot be empty".to_string(),
        ));
    }
    if trimmed.chars().count() > MAX_REPERTOIRE_NAME_LEN {
        return Err(PracticeError::Invalid(format!(
            "repertoire name must be {MAX_REPERTOIRE_NAME_LEN} characters or fewer"
        )));
    }
    Ok(trimmed.to_string())
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MoveStat {
    pub uci: String,
    pub san: String,
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    /// Weight from prepared lines that have no played game result.
    #[serde(default)]
    pub book_weight: u32,
}

impl MoveStat {
    pub fn score(&self) -> f64 {
        if self.games == 0 {
            0.0
        } else {
            (f64::from(self.wins) + 0.5 * f64::from(self.draws)) / f64::from(self.games)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RepertoirePosition {
    /// Four-field FEN/EPD: clocks cannot split one opening position into different reviews.
    pub fen: String,
    pub moves: Vec<MoveStat>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Repertoire {
    pub id: String,
    pub name: String,
    pub color: Color,
    pub source: String,
    pub max_plies: u16,
    pub updated_at: i64,
    pub positions: Vec<RepertoirePosition>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initial_fen: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum DeviationBy {
    User,
    Opponent,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PreparedMove {
    pub san: String,
    pub uci: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct RepertoireDeviation {
    pub repertoire_id: String,
    pub repertoire_name: String,
    pub matched_plies: u16,
    pub deviation_ply: u16,
    pub deviation_by: DeviationBy,
    pub played_san: String,
    pub played_uci: String,
    pub prepared_moves: Vec<PreparedMove>,
}

fn position_key(position: &Chess) -> String {
    Epd::from_position(position, EnPassantMode::Legal).to_string()
}

fn user_turn(position: &Chess, color: Color) -> bool {
    position.turn().is_white() == (color == Color::White)
}

/// Keep all repertoires tied for the longest prefix until none cover the next move.
/// The shared start board alone is not a match. A different move order can enter
/// preparation at a later EPD, but never erase a deviation from a matched line.
pub fn find_repertoire_deviation(
    game: &Game,
    repertoires: &[Repertoire],
) -> Option<RepertoireDeviation> {
    let color = game.user_color?;
    let mut candidates: Vec<(&Repertoire, Option<bool>)> = repertoires
        .iter()
        .filter(|r| r.color == color)
        .map(|r| (r, None))
        .collect();
    let limit = candidates.iter().map(|(r, _)| r.max_plies).max()?;
    let mut board = crate::session::start_position(&game.initial_fen).ok()?;
    let mut matched = 0;
    for (index, record) in game.moves.iter().take(usize::from(limit)).enumerate() {
        let played = record.uci.parse::<UciMove>().ok()?.to_move(&board).ok()?;
        let key = position_key(&board);
        let mut alternative = None;
        let mut continuing = Vec::new();
        for (rep, sorted) in &mut candidates {
            if index >= usize::from(rep.max_plies) {
                continue;
            }
            let Some(pos) = find_position_cached(&rep.positions, &key, sorted) else {
                continue;
            };
            if pos.moves.iter().any(|mv| mv.uci == record.uci) {
                continuing.push((*rep, *sorted));
            } else if !pos.moves.is_empty() && alternative.is_none() {
                alternative = Some((*rep, pos));
            }
        }
        if !continuing.is_empty() {
            candidates = continuing;
            matched += 1;
        } else if matched > 0 || (alternative.is_some() && board != Chess::default()) {
            // A known non-start position also anchors a transposed or custom start,
            // even when the very first move from that position differs.
            // No saved continuations means the line ended normally.
            let (rep, pos) = alternative?;
            let user = user_turn(&board, color);
            return Some(RepertoireDeviation {
                repertoire_id: rep.id.clone(),
                repertoire_name: rep.name.clone(),
                matched_plies: matched,
                deviation_ply: index as u16 + 1,
                deviation_by: if user {
                    DeviationBy::User
                } else {
                    DeviationBy::Opponent
                },
                played_san: record.san.clone(),
                played_uci: record.uci.clone(),
                prepared_moves: pos
                    .moves
                    .iter()
                    .filter(|_| user)
                    .map(|mv| PreparedMove {
                        san: mv.san.clone(),
                        uci: mv.uci.clone(),
                    })
                    .collect(),
            });
        }
        board.play_unchecked(played);
    }
    None
}

fn play_prepared(board: &mut Chess, uci: &str) -> Result<MoveStat, PracticeError> {
    let mv = uci
        .parse::<UciMove>()
        .ok()
        .and_then(|mv| mv.to_move(board).ok())
        .ok_or_else(|| PracticeError::Invalid(format!("illegal repertoire move: {uci}")))?;
    let san = SanPlus::from_move_and_play_unchecked(board, mv).to_string();
    Ok(MoveStat {
        san,
        uci: uci.to_owned(),
        games: 0,
        wins: 0,
        draws: 0,
        losses: 0,
        book_weight: 1,
    })
}

/// Validate both moves before editing. Include the incoming edge so a drill
/// starting at the repertoire root can actually reach the new reply.
pub fn add_repertoire_reply(
    repertoire: &mut Repertoire,
    fen_before: &str,
    played_uci: &str,
    reply_uci: &str,
    deviation_ply: u16,
) -> Result<(), PracticeError> {
    let mut board = crate::session::start_position(fen_before)?;
    let key = position_key(&board);
    if user_turn(&board, repertoire.color)
        || position_at(repertoire, &key).is_none()
        || deviation_ply == 0
        || deviation_ply > repertoire.max_plies
    {
        return Err(PracticeError::Invalid(
            "Expected a known opponent position".into(),
        ));
    }
    let opponent = play_prepared(&mut board, played_uci)?;
    let after = position_key(&board);
    let reply = play_prepared(&mut board, reply_uci)?;
    for (fen, mv) in [(key, opponent), (after, reply)] {
        let idx = repertoire
            .positions
            .partition_point(|pos| pos.fen.as_str() < fen.as_str());
        if let Some(pos) = repertoire
            .positions
            .get_mut(idx)
            .filter(|pos| pos.fen == fen)
        {
            if !pos.moves.iter().any(|existing| existing.uci == mv.uci) {
                pos.moves.push(mv);
            }
        } else if let Some(pos) = repertoire.positions.iter_mut().find(|pos| pos.fen == fen) {
            if !pos.moves.iter().any(|existing| existing.uci == mv.uci) {
                pos.moves.push(mv);
            }
        } else if repertoire.positions.is_sorted_by(|a, b| a.fen <= b.fen) {
            repertoire.positions.insert(
                idx,
                RepertoirePosition {
                    fen,
                    moves: vec![mv],
                },
            );
        } else {
            repertoire.positions.push(RepertoirePosition {
                fen,
                moves: vec![mv],
            });
        }
    }
    repertoire.max_plies = repertoire.max_plies.max(deviation_ply.saturating_add(1));
    Ok(())
}

fn outcome(game: &Game, color: Color) -> Option<(u32, u32, u32)> {
    match (game.result, color) {
        (GameResult::WhiteWins, Color::White) | (GameResult::BlackWins, Color::Black) => {
            Some((1, 0, 0))
        }
        (GameResult::WhiteWins, Color::Black) | (GameResult::BlackWins, Color::White) => {
            Some((0, 0, 1))
        }
        (GameResult::Draw, _) => Some((0, 1, 0)),
        (GameResult::Unknown, _) => None,
    }
}

fn accumulate_game(
    game: &Game,
    color: Color,
    max_plies: u16,
    positions: &mut BTreeMap<String, BTreeMap<String, MoveStat>>,
    include_unfinished: bool,
) {
    if game
        .tags
        .iter()
        .any(|tag| tag.eq_ignore_ascii_case("practice"))
    {
        return;
    }
    let initial = if game.initial_fen.trim().is_empty() {
        openply_core::START_FEN
    } else {
        game.initial_fen.as_str()
    };
    let Ok(fen) = Fen::from_ascii(initial.as_bytes()) else {
        return;
    };
    let Ok(mut position) = Chess::from_setup(fen.into_setup(), CastlingMode::Standard) else {
        return;
    };
    let result = outcome(game, color);
    if result.is_none() && !include_unfinished {
        return;
    }
    for record in game.moves.iter().take(usize::from(max_plies)) {
        let Ok(uci) = UciMove::from_ascii(record.uci.as_bytes()) else {
            return;
        };
        let Ok(played) = uci.to_move(&position) else {
            return;
        };
        let key = position_key(&position);
        let stat = positions
            .entry(key)
            .or_default()
            .entry(record.uci.clone())
            .or_insert_with(|| MoveStat {
                uci: record.uci.clone(),
                san: record.san.clone(),
                games: 0,
                wins: 0,
                draws: 0,
                losses: 0,
                book_weight: 0,
            });
        if let Some((wins, draws, losses)) = result {
            stat.games += 1;
            stat.wins += wins;
            stat.draws += draws;
            stat.losses += losses;
        } else {
            stat.book_weight += 1;
        }
        position = position.clone().play(played).expect("validated move plays");
    }
}

fn name_slug(name: &str) -> String {
    name.to_lowercase().replace(' ', "-")
}

/// The id repertoires had before it named the colour. Saved ones keep it, with their reviews.
pub(crate) fn legacy_id(repertoire: &Repertoire) -> String {
    format!(
        "repertoire:{}:{}",
        repertoire.source,
        name_slug(&repertoire.name)
    )
}

fn build(name: &str, color: Color, source: &str, games: &[Game], max_plies: u16) -> Repertoire {
    let mut counted = BTreeMap::new();
    for game in games {
        accumulate_game(game, color, max_plies, &mut counted, source == "pgn");
    }
    let positions = counted
        .into_iter()
        .map(|(fen, moves)| {
            let mut moves: Vec<MoveStat> = moves.into_values().collect();
            moves.sort_by(|a, b| {
                (b.games + b.book_weight)
                    .cmp(&(a.games + a.book_weight))
                    .then_with(|| a.uci.cmp(&b.uci))
            });
            RepertoirePosition { fen, moves }
        })
        .collect();
    Repertoire {
        // The capital letter keeps this apart from every older id: those are all lower case.
        id: format!(
            "repertoire:{}:{}:{}",
            source,
            match color {
                Color::White => 'W',
                Color::Black => 'B',
            },
            name_slug(name)
        ),
        name: name.to_string(),
        color,
        source: source.to_string(),
        max_plies,
        updated_at: 0,
        positions,
        initial_fen: None,
    }
}

pub fn mine_repertoire(name: &str, color: Color, games: &[Game], max_plies: u16) -> Repertoire {
    build(name, color, "games", games, max_plies)
}

pub fn repertoire_from_pgn(
    name: &str,
    color: Color,
    pgn: &str,
    max_plies: u16,
) -> Result<Repertoire, PracticeError> {
    let parsed = openply_import::pgn::parse_pgn(pgn, None, 0);
    let mut games = Vec::new();
    let mut errors = Vec::new();
    for item in parsed {
        match item {
            Ok(game) => games.push(game),
            Err(error) => errors.push(error.to_string()),
        }
    }
    if games.is_empty() {
        return Err(PracticeError::Invalid(if errors.is_empty() {
            "the PGN contains no games".to_string()
        } else {
            errors.join("; ")
        }));
    }
    let mut repertoire = build(name, color, "pgn", &games, max_plies);
    let first = &games[0].initial_fen;
    if first != openply_core::START_FEN && games.iter().all(|game| &game.initial_fen == first) {
        repertoire.initial_fen = Some(first.clone());
    }
    Ok(repertoire)
}

/// Look up a 4-field FEN key in `positions`. `build()` and `add_repertoire_reply()` keep
/// `positions` sorted by `fen`, so hits resolve to the first match in O(log P) via
/// `partition_point`; misses fall back to a linear scan only if a caller constructed an unsorted
/// slice.
fn find_position_cached<'a>(
    positions: &'a [RepertoirePosition],
    key: &str,
    sorted: &mut Option<bool>,
) -> Option<&'a RepertoirePosition> {
    let idx = positions.partition_point(|pos| pos.fen.as_str() < key);
    if let Some(pos) = positions.get(idx)
        && pos.fen == key
    {
        return Some(pos);
    }
    let is_sorted = *sorted.get_or_insert_with(|| positions.is_sorted_by(|a, b| a.fen <= b.fen));
    if is_sorted {
        None
    } else {
        positions.iter().find(|pos| pos.fen == key)
    }
}

fn find_position<'a>(
    positions: &'a [RepertoirePosition],
    key: &str,
) -> Option<&'a RepertoirePosition> {
    let mut sorted = None;
    find_position_cached(positions, key, &mut sorted)
}

/// First four whitespace-separated fields of a FEN, borrowing without allocating for canonical
/// single-space FENs.
fn fen_four_fields(fen: &str) -> std::borrow::Cow<'_, str> {
    let trimmed = fen.trim();
    if !trimmed.contains(|c: char| c.is_whitespace() && c != ' ') && !trimmed.contains("  ") {
        let mut spaces = 0usize;
        for (idx, byte) in trimmed.bytes().enumerate() {
            if byte == b' ' {
                spaces += 1;
                if spaces == 4 {
                    return std::borrow::Cow::Borrowed(&trimmed[..idx]);
                }
            }
        }
        return std::borrow::Cow::Borrowed(trimmed);
    }
    std::borrow::Cow::Owned(
        trimmed
            .split_whitespace()
            .take(4)
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn position_at<'a>(repertoire: &'a Repertoire, fen: &str) -> Option<&'a RepertoirePosition> {
    let key = fen_four_fields(fen);
    find_position(&repertoire.positions, &key)
}

pub fn position_stats<'a>(repertoire: &'a Repertoire, fen: &str) -> Option<&'a [MoveStat]> {
    Some(position_at(repertoire, fen)?.moves.as_slice())
}

pub fn expected_move<'a>(repertoire: &'a Repertoire, fen: &str) -> Option<&'a MoveStat> {
    let position = position_at(repertoire, fen)?;
    (position.fen.split_whitespace().nth(1)
        == Some(match repertoire.color {
            Color::White => "w",
            Color::Black => "b",
        }))
    .then(|| position.moves.first())
    .flatten()
}

fn random_unit(seed: u64, fen: &str) -> f64 {
    let mut hash = seed
        ^ fen.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        });
    hash = hash.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = hash;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

pub fn opponent_move<'a>(repertoire: &'a Repertoire, fen: &str, seed: u64) -> Option<&'a MoveStat> {
    let position = position_at(repertoire, fen)?;
    if position.fen.split_whitespace().nth(1)
        == Some(match repertoire.color {
            Color::White => "w",
            Color::Black => "b",
        })
    {
        return None;
    }
    let total: u32 = position
        .moves
        .iter()
        .map(|mv| mv.games.saturating_add(mv.book_weight))
        .sum();
    if total == 0 {
        return position.moves.first();
    }
    let mut needle = random_unit(seed, &position.fen) * f64::from(total);
    for mv in &position.moves {
        let weight = f64::from(mv.games.saturating_add(mv.book_weight));
        if needle < weight {
            return Some(mv);
        }
        needle -= weight;
    }
    position.moves.last()
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReviewSchedule {
    pub due_at: i64,
    pub interval_days: u32,
    pub ease: f64,
    pub repetitions: u32,
    pub lapses: u32,
}

impl ReviewSchedule {
    pub fn new(now: i64) -> ReviewSchedule {
        ReviewSchedule {
            due_at: now,
            interval_days: 0,
            ease: 2.5,
            repetitions: 0,
            lapses: 0,
        }
    }

    pub fn review(self, correct: bool, now: i64) -> ReviewSchedule {
        if !correct {
            return ReviewSchedule {
                due_at: now.saturating_add(10 * 60 * 1_000),
                interval_days: 0,
                ease: (self.ease - 0.2).max(1.3),
                repetitions: 0,
                lapses: self.lapses.saturating_add(1),
            };
        }
        let interval_days = match self.repetitions {
            0 => 1,
            1 => 3,
            _ => (f64::from(self.interval_days.max(1)) * self.ease).ceil() as u32,
        };
        ReviewSchedule {
            due_at: now.saturating_add(i64::from(interval_days).saturating_mul(86_400_000)),
            interval_days,
            ease: self.ease + 0.02,
            repetitions: self.repetitions.saturating_add(1),
            lapses: self.lapses,
        }
    }
}
