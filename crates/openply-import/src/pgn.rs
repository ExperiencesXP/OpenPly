//! PGN import. Handles multi-game files, `%clk` comments (H:MM:SS and H:MM:SS.f), FEN/SetUp
//! starts, chess.com and Lichess header conventions, BOM and CRLF.
//!
//! A PGN file is split into per-game blocks first and each block is parsed on its own, so a
//! malformed game costs exactly its own `Err` and never the rest of the file. The block text is
//! kept verbatim in [`Game::pgn`], which is what [`to_pgn`] renders from: headers come back in
//! their original order (Seven Tag Roster first), so a parsed game can be exported and parsed
//! again without losing a header.

use std::io::{self, BufRead, Cursor};
use std::ops::ControlFlow;

use pgn_reader::{Outcome, RawComment, Reader, SanPlus, Visitor};
use shakmaty::{CastlingMode, Chess, EnPassantMode, fen::Fen};
use time::{Date, Month};

use openply_analysis::book::OpeningBook;
use openply_core::ids::{CanonicalKey, GameIdentity, derive_openply_identity, link_reference};
use openply_core::pgn_tags::parse_tag_pair;
use openply_core::timecontrol::{parse_pgn_time_control, speed_for_platform, think_times};
use openply_core::{
    Color, Game, GameId, GameResult, MoveRecord, Platform, Player, START_FEN, Source, SpeedOrigin,
};

use crate::{ImportError, Result};

/// Parse every game in `text`. Each game is parsed independently: one bad game does not stop the
/// rest. `platform_hint` is used when headers do not reveal the platform. Errors number games from 1.
pub fn parse_pgn(text: &str, platform_hint: Option<Platform>, now_ms: i64) -> Vec<Result<Game>> {
    let mut games = Vec::new();
    let mut index = 0;
    for_each_block(text, |block| {
        index += 1;
        games.push(parse_block(index, block, platform_hint, now_ms, false));
    });
    games
}

/// Longest PGN [`parse_finished_game`] reads, in bytes.
pub const MAX_FINISHED_PGN_BYTES: usize = 256 * 1024;

/// Reads exactly one game that has a final result, for callers outside the app (the browser
/// extension's host, `openply-mcp`). A game without a result may still be being played, so it is
/// refused: nothing here helps with a game in progress. The error is a sentence for the user.
pub fn parse_finished_game(pgn: &str, now_ms: i64) -> std::result::Result<Game, String> {
    if pgn.len() > MAX_FINISHED_PGN_BYTES {
        return Err(format!(
            "the game is longer than {MAX_FINISHED_PGN_BYTES} bytes"
        ));
    }
    let mut games = parse_pgn(pgn, None, now_ms);
    let game = match games.len() {
        1 => games.remove(0).map_err(|error| error.to_string())?,
        0 => return Err("the PGN holds no game".to_string()),
        _ => return Err("an entry holds exactly one game".to_string()),
    };
    if game.result == GameResult::Unknown {
        return Err("the game has no final result, so it is not finished".to_string());
    }
    Ok(game)
}

/// Keep streamed parsing bounded even if a source contains one enormous game or line.
const MAX_GAME_BYTES: u64 = 8 * 1024 * 1024;

/// Parse tagged archive exports from a buffered stream, reporting each game as it finishes.
///
/// Lines may end in LF, CRLF or a lone CR. A line that is not valid UTF-8 is read as
/// Windows-1252 (a superset of Latin-1), the encoding of most older PGN databases, so an accented
/// name costs nothing instead of failing (and splitting) its game. Errors number games from 1.
pub fn parse_pgn_reader(
    mut reader: impl BufRead,
    platform_hint: Option<Platform>,
    now_ms: i64,
    mut on_game: impl FnMut(Result<Game>),
) -> io::Result<()> {
    let limit = usize::try_from(MAX_GAME_BYTES).unwrap_or(usize::MAX);
    let mut buffer = Vec::new();
    let mut game = String::new();
    let mut index = 0;
    let mut splitter = GameSplitter::default();
    let mut malformed = None;
    let mut first_line = true;
    loop {
        buffer.clear();
        let read = read_pgn_line(&mut reader, &mut buffer, limit)?;
        if read.consumed == 0 {
            break;
        }
        let decoded = decode_pgn_line(&buffer);
        let mut line: &str = &decoded;
        if first_line {
            first_line = false;
            line = line.trim_start_matches('\u{feff}');
        }
        if line.starts_with('%') {
            continue;
        }
        if splitter.starts_new_game(line) {
            emit_stream_game(
                &game,
                malformed,
                &mut index,
                platform_hint,
                now_ms,
                &mut on_game,
            );
            game.clear();
            malformed = None;
        }
        if read.too_long {
            // The discarded suffix may have closed a comment. A truncated line
            // must not hide the next tagged game, even without a blank line.
            splitter.comment = false;
            malformed = Some("PGN line exceeds 8 MiB");
        }
        if game.len().saturating_add(line.len() + 1) as u64 > MAX_GAME_BYTES {
            malformed = Some("PGN game exceeds 8 MiB");
        }
        if malformed.is_none() {
            game.push_str(line);
            game.push('\n');
        }
    }
    emit_stream_game(
        &game,
        malformed,
        &mut index,
        platform_hint,
        now_ms,
        &mut on_game,
    );
    Ok(())
}

fn emit_stream_game(
    game: &str,
    malformed: Option<&str>,
    index: &mut usize,
    platform_hint: Option<Platform>,
    now_ms: i64,
    on_game: &mut impl FnMut(Result<Game>),
) {
    if let Some(message) = malformed {
        on_game(Err(ImportError::Pgn {
            index: *index + 1,
            message: message.to_string(),
        }));
    } else if !game.trim().is_empty() {
        on_game(parse_block(
            *index + 1,
            game.trim(),
            platform_hint,
            now_ms,
            false,
        ));
    } else {
        return;
    }
    *index += 1;
}

/// What [`read_pgn_line`] read.
struct LineRead {
    /// Bytes taken from the reader, terminator included (0 at the end of the input).
    consumed: usize,
    /// The line was longer than the limit; only its first `limit` bytes were kept.
    too_long: bool,
}

/// Read one line ending in LF, CRLF or a lone CR into `line`, without its terminator. A longer
/// line than `limit` is still consumed to its end, but only `limit` bytes of it are kept.
fn read_pgn_line(
    reader: &mut impl BufRead,
    line: &mut Vec<u8>,
    limit: usize,
) -> io::Result<LineRead> {
    let mut read = LineRead {
        consumed: 0,
        too_long: false,
    };
    loop {
        let (used, terminator) = {
            let available = reader.fill_buf()?;
            if available.is_empty() {
                return Ok(read);
            }
            let end = available
                .iter()
                .position(|byte| matches!(byte, b'\n' | b'\r'));
            let content = &available[..end.unwrap_or(available.len())];
            let room = limit.saturating_sub(line.len());
            if content.len() > room {
                read.too_long = true;
            }
            line.extend_from_slice(&content[..content.len().min(room)]);
            match end {
                Some(end) => (end + 1, Some(available[end])),
                None => (available.len(), None),
            }
        };
        reader.consume(used);
        read.consumed += used;
        match terminator {
            Some(b'\r') => {
                if reader.fill_buf()?.first() == Some(&b'\n') {
                    reader.consume(1);
                    read.consumed += 1;
                }
                return Ok(read);
            }
            Some(_) => return Ok(read),
            None => {}
        }
    }
}

/// A line as text: UTF-8 when it is valid UTF-8, else Windows-1252.
fn decode_pgn_line(bytes: &[u8]) -> std::borrow::Cow<'_, str> {
    match std::str::from_utf8(bytes) {
        Ok(text) => std::borrow::Cow::Borrowed(text),
        Err(_) => std::borrow::Cow::Owned(bytes.iter().map(|&byte| windows_1252(byte)).collect()),
    }
}

/// One Windows-1252 byte as a char. 0x80-0x9F hold the typographic extras; the five bytes the
/// code page leaves undefined map to the C1 control of the same value, as WHATWG does.
fn windows_1252(byte: u8) -> char {
    const HIGH: [char; 32] = [
        '\u{20AC}', '\u{0081}', '\u{201A}', '\u{0192}', '\u{201E}', '\u{2026}', '\u{2020}',
        '\u{2021}', '\u{02C6}', '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008D}',
        '\u{017D}', '\u{008F}', '\u{0090}', '\u{2018}', '\u{2019}', '\u{201C}', '\u{201D}',
        '\u{2022}', '\u{2013}', '\u{2014}', '\u{02DC}', '\u{2122}', '\u{0161}', '\u{203A}',
        '\u{0153}', '\u{009D}', '\u{017E}', '\u{0178}',
    ];
    match byte {
        0x80..=0x9F => HIGH[usize::from(byte - 0x80)],
        other => char::from(other),
    }
}

/// Where one game ends and the next begins, line by line; shared by the in-memory and the streamed
/// parser so both split a collection the same way.
///
/// A new game starts at:
/// - the first tag pair that follows movetext (how every server export lays games out; a blank
///   line is optional, and the movetext may continue on the tag line itself);
/// - a tag pair after a blank line that names a tag the current game already has: the current game
///   has headers but no moves. Other tags after a blank line still belong to it, because some
///   tools separate groups of headers;
/// - a move-number line (`1. d4 …`) after movetext that ended with a result token, for pasted
///   games that carry no headers at all.
///
/// A `{` comment may span lines and contain tag-like text, which then belongs to the current game.
/// A comment never closed would swallow the rest of the file, so a complete tag-pair line after a
/// blank line ends it: that is the next game's header far more often than annotation text.
#[derive(Default)]
struct GameSplitter {
    in_movetext: bool,
    comment: bool,
    /// The movetext read so far ends with a game-termination marker.
    ended: bool,
    after_blank: bool,
    /// Lower-case names of the current game's tags.
    tags: Vec<String>,
}

impl GameSplitter {
    /// Feed one line (without its terminator). True when this line begins a new game, so the
    /// lines before it form a complete block.
    fn starts_new_game(&mut self, line: &str) -> bool {
        if line.trim().is_empty() {
            self.after_blank = true;
            return false;
        }
        let after_blank = std::mem::replace(&mut self.after_blank, false);

        if self.comment {
            let header_after_gap =
                after_blank && tag_line_movetext(line).is_some_and(|rest| rest.trim().is_empty());
            if !header_after_gap {
                self.scan(line);
                return false;
            }
            self.comment = false;
        }

        if let Some(rest) = tag_line_movetext(line) {
            let names = tag_names(line);
            let new_game = self.in_movetext
                || (after_blank && names.iter().any(|name| self.tags.contains(name)));
            if new_game {
                self.tags.clear();
            }
            self.tags.extend(names);
            self.in_movetext = false;
            self.ended = false;
            if !rest.trim().is_empty() {
                self.in_movetext = true;
                self.scan(rest);
            }
            return new_game;
        }

        let new_game = self.in_movetext && self.ended && starts_with_move_number(line);
        if new_game {
            self.ended = false;
        }
        self.in_movetext = true;
        self.scan(line);
        new_game
    }

    /// Track comments across the line and whether its last token (outside comments) is a result.
    fn scan(&mut self, line: &str) {
        let mut last_token: Option<&str> = None;
        let mut token_start: Option<usize> = None;
        for (idx, c) in line.char_indices() {
            match (self.comment, c) {
                (false, ';') => {
                    if let Some(start) = token_start.take() {
                        last_token = Some(&line[start..idx]);
                    }
                    break;
                }
                (false, '{') => {
                    if let Some(start) = token_start.take() {
                        last_token = Some(&line[start..idx]);
                    }
                    self.comment = true;
                }
                (true, '}') => self.comment = false,
                (false, other) => {
                    if other.is_whitespace() {
                        if let Some(start) = token_start.take() {
                            last_token = Some(&line[start..idx]);
                        }
                    } else if token_start.is_none() {
                        token_start = Some(idx);
                    }
                }
                (true, _) => {}
            }
        }
        if let Some(start) = token_start {
            last_token = Some(&line[start..]);
        }
        // A trailing comment can close on a later line. Remember a result before
        // its opening brace so the next headerless game still starts a new block.
        if let Some(last) = last_token {
            self.ended = matches!(last, "1-0" | "0-1" | "1/2-1/2" | "*");
        }
    }
}

/// `1.`, `12...` and the like at the start of a line.
fn starts_with_move_number(line: &str) -> bool {
    let trimmed = line.trim_start();
    let digits = trimmed.len()
        - trimmed
            .trim_start_matches(|c: char| c.is_ascii_digit())
            .len();
    digits > 0 && trimmed[digits..].starts_with('.')
}

/// For a line that starts with a tag pair, the text after its tag pairs (empty when the line holds
/// only tags); `None` for any other line.
fn tag_line_movetext(line: &str) -> Option<&str> {
    let mut rest = line.trim_start();
    if !is_header_line(rest) {
        return None;
    }
    let mut parsed = false;
    while let Some((_, used)) = parse_tag_pair(rest) {
        rest = rest[used..].trim_start();
        parsed = true;
    }
    // A tag line that does not even parse (an unterminated value) still counts as a header line.
    Some(if parsed { rest } else { "" })
}

/// Lower-case names of the tag pairs a line starts with.
fn tag_names(line: &str) -> Vec<String> {
    let mut rest = line.trim_start();
    let mut names = Vec::new();
    while let Some(((name, _), used)) = parse_tag_pair(rest) {
        names.push(name.to_ascii_lowercase());
        rest = rest[used..].trim_start();
    }
    names
}

/// Text to edit for an archive record, including older records with no saved PGN.
pub fn editable_pgn(game: &Game) -> String {
    if game.pgn.trim().is_empty() {
        to_pgn(game, None)
    } else {
        game.pgn.clone()
    }
}

/// Apply one game's PGN changes to its existing record. Comparing the parsed versions keeps
/// supplemental provider metadata when the user has left the corresponding PGN fields alone.
pub fn edit_game_pgn(game: &Game, text: &str, now_ms: i64) -> Result<Game> {
    let blocks = split_games(text);
    let [block] = blocks.as_slice() else {
        return Err(ImportError::Pgn {
            index: 1,
            message: "Enter PGN for exactly one game.".into(),
        });
    };
    let mut parsed = parse_block(1, block, Some(game.platform), now_ms, true)?;
    parsed.time_control.speed = speed_for_platform(&parsed.time_control, game.platform);
    let previous = parse_pgn(&editable_pgn(game), Some(game.platform), now_ms)
        .into_iter()
        .next()
        .and_then(|result| result.ok());

    let mut edited = game.clone();
    if let Some(previous) = previous {
        retain_unchanged(
            &game.white.name,
            &previous.white.name,
            &mut parsed.white.name,
        );
        retain_unchanged(
            &game.white.rating,
            &previous.white.rating,
            &mut parsed.white.rating,
        );
        retain_unchanged(
            &game.white.title,
            &previous.white.title,
            &mut parsed.white.title,
        );
        retain_unchanged(
            &game.black.name,
            &previous.black.name,
            &mut parsed.black.name,
        );
        retain_unchanged(
            &game.black.rating,
            &previous.black.rating,
            &mut parsed.black.rating,
        );
        retain_unchanged(
            &game.black.title,
            &previous.black.title,
            &mut parsed.black.title,
        );
        retain_unchanged(&game.result, &previous.result, &mut parsed.result);
        retain_unchanged(
            &game.termination,
            &previous.termination,
            &mut parsed.termination,
        );
        retain_unchanged(&game.rated, &previous.rated, &mut parsed.rated);
        retain_unchanged(
            &game.started_at,
            &previous.started_at,
            &mut parsed.started_at,
        );
        if parsed.time_control.raw == previous.time_control.raw {
            parsed.time_control = game.time_control.clone();
        }
        if parsed.initial_fen == previous.initial_fen && parsed.moves == previous.moves {
            parsed.initial_fen = game.initial_fen.clone();
            parsed.moves = game.moves.clone();
            parsed.opening = game.opening.clone();
        }
    }
    edited.white = parsed.white;
    edited.black = parsed.black;
    edited.result = parsed.result;
    edited.termination = parsed.termination;
    edited.time_control = parsed.time_control;
    edited.rated = parsed.rated;
    edited.started_at = parsed.started_at;
    edited.initial_fen = parsed.initial_fen;
    edited.moves = parsed.moves;
    edited.opening = parsed.opening;
    edited.pgn = text.to_string();
    edited.updated_at = now_ms;
    Ok(edited)
}

fn retain_unchanged<T: PartialEq + Clone>(stored: &T, previous: &T, edited: &mut T) {
    if edited == previous {
        *edited = stored.clone();
    }
}

/// Render a game back to PGN: original headers, SAN moves, `%clk` comments, and (when given)
/// class annotations as NAG glyphs.
///
/// `annotations` is indexed by ply (0 = first move) and holds a
/// [`openply_core::MoveClass::id`]; the glyph is [`openply_core::MoveClass::annotation`], so
/// `brilliant`/`great` become `!!`/`!`, `inaccuracy`/`mistake`/`blunder` become `?!`/`?`/`??` and
/// the other classes render without a glyph.
pub fn to_pgn(game: &Game, annotations: Option<&[Option<&'static str>]>) -> String {
    let mut out = String::new();
    write_headers(&mut out, game);
    out.push('\n');
    out.push_str(&render_movetext(game, annotations));
    out.push('\n');
    out
}

/// The game's headers: the original ones in their order, Seven Tag Roster first, or what the record
/// knows. A game that began from a set-up position always gets `SetUp` and `FEN`, without which its
/// moves cannot be read back.
pub(crate) fn write_headers(out: &mut String, game: &Game) {
    let headers = Headers::scan(&first_block(&game.pgn));
    // Another copy of the game can have supplied the control that this text does not state.
    let control = (game.time_control.is_known() && !game.time_control.raw.is_empty())
        .then_some(game.time_control.raw.as_str());
    let states_control = headers
        .get("TimeControl")
        .is_some_and(|raw| parse_pgn_time_control(raw).is_known());
    if headers.pairs().is_empty() {
        write_synthesized_headers(out, game);
    } else {
        for name in SEVEN_TAG_ROSTER {
            let value = match name {
                "White" => Some(game.white.name.clone()),
                "Black" => Some(game.black.name.clone()),
                "Result" => Some(game.result.as_pgn().to_string()),
                "Date" => Some(
                    headers
                        .get("Date")
                        .map(str::to_string)
                        .or_else(|| date_string_from_ms(game.started_at.unwrap_or(0)))
                        .unwrap_or_else(|| UNKNOWN_DATE.to_string()),
                ),
                // Event, Site and Round are only rendered when the source had them.
                _ => headers.get(name).map(str::to_string),
            };
            if let Some(value) = value {
                write_header(out, name, &value);
            }
        }
        for (name, value) in headers.pairs() {
            if SEVEN_TAG_ROSTER
                .iter()
                .any(|roster| roster.eq_ignore_ascii_case(name))
            {
                continue;
            }
            match control {
                // Written below, with the value the record knows.
                Some(_) if !states_control && name.eq_ignore_ascii_case("TimeControl") => {}
                _ => write_header(out, name, value),
            }
        }
        if let Some(raw) = control.filter(|_| !states_control) {
            write_header(out, "TimeControl", raw);
        }
    }

    let fen = game.initial_fen.trim();
    if !fen.is_empty() && fen != START_FEN {
        if headers.get("SetUp").is_none() {
            write_header(out, "SetUp", "1");
        }
        if headers.get("FEN").is_none() {
            write_header(out, "FEN", fen);
        }
    }
}

/// The first game of `pgn` as the parser reads it. Text a user edited is stored as typed, so it can
/// still hold a BOM, CR line endings or `%` lines.
pub(crate) fn first_block(pgn: &str) -> String {
    split_games(pgn).into_iter().next().unwrap_or_default()
}

/// Where the movetext of a [`first_block`] starts.
pub(crate) fn movetext_start(block: &str) -> usize {
    Headers::scan(block).movetext_offset
}

const SEVEN_TAG_ROSTER: [&str; 7] = ["Event", "Site", "Date", "Round", "White", "Black", "Result"];
const UNKNOWN_DATE: &str = "????.??.??";

/// Parse one game block: headers, then movetext applied to a shakmaty position.
fn parse_block(
    index: usize,
    block: &str,
    platform_hint: Option<Platform>,
    now_ms: i64,
    editing: bool,
) -> Result<Game> {
    if block.trim().is_empty() {
        return Err(ImportError::Pgn {
            index,
            message: "empty game".to_string(),
        });
    }
    let headers = Headers::scan(block);
    let movetext = block
        .get(headers.movetext_offset..)
        .unwrap_or_default()
        .trim_start();

    if let Some(variant) = headers.get("Variant") {
        let key: String = variant
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .collect::<String>()
            .to_ascii_lowercase();
        // Other rules (Chess960, Crazyhouse, Atomic, …) would be read as standard chess whenever
        // the moves happen to be legal, and analysed as such.
        if !matches!(
            key.as_str(),
            "" | "standard" | "chess" | "normal" | "fromposition"
        ) {
            return Err(ImportError::Pgn {
                index,
                message: format!(
                    "unsupported variant \"{variant}\" (only standard chess is supported)"
                ),
            });
        }
    }

    let platform = detect_platform(&headers, platform_hint);
    let start_position = match headers.get("FEN") {
        Some(fen) => parse_fen(fen).ok_or_else(|| ImportError::Pgn {
            index,
            message: format!("invalid FEN tag \"{fen}\""),
        })?,
        None => Chess::default(),
    };
    let initial_fen = fen_string(&start_position);

    let mut visitor = GameVisitor::new(index, start_position);
    visitor.editing = editing;
    let mut reader = Reader::new(Cursor::new(movetext.as_bytes()));
    if let Err(error) = reader.read_game(&mut visitor) {
        return Err(ImportError::Pgn {
            index,
            message: error.to_string(),
        });
    }
    if let Some(error) = visitor.error {
        return Err(error);
    }

    if editing {
        let more = reader.has_more().map_err(|error| ImportError::Pgn {
            index,
            message: error.to_string(),
        })?;
        if more || (visitor.moves.is_empty() && visitor.outcome.is_none()) {
            return Err(ImportError::Pgn {
                index,
                message: "Enter the movetext for exactly one game.".into(),
            });
        }
        if let (Some(result), Some(outcome)) = (headers.get("Result"), visitor.outcome)
            && result != outcome.as_pgn()
        {
            return Err(ImportError::Pgn {
                index,
                message: "The Result tag and the movetext result must match.".into(),
            });
        }
    }

    let (date, started_at) = parse_date(&headers);
    let result = visitor
        .outcome
        .or_else(|| headers.get("Result").map(GameResult::from_pgn))
        .unwrap_or(GameResult::Unknown);

    let mut time_control = parse_pgn_time_control(headers.get("TimeControl").unwrap_or_default());
    time_control.speed = speed_for_platform(&time_control, platform);
    time_control.speed_origin = SpeedOrigin::Derived;

    let first_mover = side_to_move(&initial_fen);
    let clocks: Vec<Option<u64>> = visitor.moves.iter().map(|m| m.clock_ms).collect();
    let thinks = think_times(&clocks, first_mover, &time_control);
    let moves: Vec<MoveRecord> = visitor
        .moves
        .iter()
        .enumerate()
        .map(|(position, pending)| MoveRecord {
            ply: u16::try_from(position + 1).unwrap_or(u16::MAX),
            san: pending.san.clone(),
            uci: pending.uci.clone(),
            fen_after: pending.fen_after.clone(),
            clock_ms: pending.clock_ms,
            think_ms: pending
                .emt_ms
                .or_else(|| thinks.get(position).copied().flatten()),
        })
        .collect();

    let mut game = Game {
        id: GameId(String::new()),
        alternate_ids: Vec::new(),
        source: Source::Pgn,
        platform,
        external_id: None,
        url: read_url(&headers),
        white: read_player(&headers, "White"),
        black: read_player(&headers, "Black"),
        user_color: None,
        result,
        termination: headers.get("Termination").map(str::to_string),
        time_control,
        rated: read_rated(&headers),
        started_at,
        initial_fen,
        moves,
        opening: None,
        origin: None,
        pgn: block.trim().to_string(),
        tags: Vec::new(),
        favourite: false,
        imported_at: now_ms,
        updated_at: now_ms,
    };

    // The embedded CC0 book is authoritative for every source. Platform headers often carry only
    // an ECO code (or a platform-specific name); positions give one consistent, transposition-safe
    // classification for chess.com, Lichess and pasted PGNs alike.
    game.opening = OpeningBook::bundled().classify(&game.initial_fen, &game.moves);

    let identity = derive_openply_identity(
        identity_link(&headers, platform).as_deref(),
        &canonical_key(&game, &date),
    );
    apply_identity(&mut game, identity);
    Ok(game)
}

/// Header pairs of a PGN block, in file order, plus where the movetext starts.
struct Headers {
    pairs: Vec<(String, String)>,
    movetext_offset: usize,
}

impl Headers {
    /// Tag pairs from the top of the block. Several may share a line, and the movetext may begin
    /// on the line of the last tag pair (`[White "a"] [Black "b"] 1. e4 …`).
    fn scan(block: &str) -> Headers {
        let mut pairs = Vec::new();
        let mut offset = 0;
        for line in block.split_inclusive('\n') {
            let body = line.trim_end_matches(['\n', '\r']);
            let mut rest = body.trim_start();
            let mut found = false;
            while let Some((pair, used)) = parse_tag_pair(rest) {
                pairs.push(pair);
                rest = rest[used..].trim_start();
                found = true;
            }
            if rest.is_empty() {
                offset += line.len();
                continue;
            }
            if found {
                // `rest` is a suffix of `body`: the movetext starts there.
                offset += body.len() - rest.len();
            }
            break;
        }
        Headers {
            pairs,
            movetext_offset: offset.min(block.len()),
        }
    }

    fn pairs(&self) -> &[(String, String)] {
        &self.pairs
    }

    fn get(&self, name: &str) -> Option<&str> {
        self.pairs
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.trim())
    }
}

/// `[Name "value"]`, with `\"` and `\\` unescaped. Lines that do not start with a complete tag
/// pair yield `None`.
#[cfg(test)]
fn parse_header_line(line: &str) -> Option<(String, String)> {
    parse_tag_pair(line.trim_start()).map(|(pair, _)| pair)
}

/// Visit each game block in `text` without holding every block copy in memory at once.
/// Borrows directly from `text` when there are no CRs, leading BOM or `%` escape lines inside the
/// block.
fn for_each_block(text: &str, mut on_block: impl FnMut(&str)) {
    let normalized = normalize_newlines(text);
    let src: &str = &normalized;
    let mut splitter = GameSplitter::default();
    let mut block_start: Option<usize> = None;
    let mut block_end: usize = 0;
    let mut buffered: Option<String> = None;

    let flush = |block_start: &mut Option<usize>,
                 block_end: &mut usize,
                 buffered: &mut Option<String>,
                 on_block: &mut dyn FnMut(&str)| {
        if let Some(buf) = buffered.take() {
            let trimmed = buf.trim();
            if !trimmed.is_empty() {
                on_block(trimmed);
            }
        } else if let Some(start) = block_start.take() {
            let trimmed = src[start..*block_end].trim();
            if !trimmed.is_empty() {
                on_block(trimmed);
            }
        }
        *block_end = 0;
    };

    let mut offset = 0;
    for raw_line in src.split_inclusive('\n') {
        let line = raw_line.strip_suffix('\n').unwrap_or(raw_line);
        let line_start = offset;
        let line_end = offset + line.len();
        offset += raw_line.len();

        if line.starts_with('%') {
            if buffered.is_none()
                && let Some(start) = block_start.take()
            {
                buffered = Some(src[start..block_end].to_string());
            }
            continue;
        }
        if splitter.starts_new_game(line) {
            flush(
                &mut block_start,
                &mut block_end,
                &mut buffered,
                &mut on_block,
            );
        }
        if let Some(buf) = &mut buffered {
            if !buf.is_empty() {
                buf.push('\n');
            }
            buf.push_str(line);
        } else {
            if block_start.is_none() {
                block_start = Some(line_start);
            }
            block_end = line_end;
        }
    }
    flush(
        &mut block_start,
        &mut block_end,
        &mut buffered,
        &mut on_block,
    );
}

/// Split a PGN collection into game blocks (see [`GameSplitter`] for where one game ends).
///
/// `%` escape lines, a leading BOM and CR/CRLF line endings are handled here so the rest of the
/// parser only sees LF and plain moves.
fn split_games(text: &str) -> Vec<String> {
    let mut blocks = Vec::new();
    for_each_block(text, |block| blocks.push(block.to_string()));
    blocks
}

fn is_header_line(line: &str) -> bool {
    let Some(rest) = line.trim_start().strip_prefix('[') else {
        return false;
    };
    let rest = rest.trim_start();
    let name_end = rest
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(rest.len());
    name_end > 0 && rest[name_end..].trim_start().starts_with('"')
}

fn normalize_newlines(text: &str) -> std::borrow::Cow<'_, str> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    if !text.contains('\r') {
        return std::borrow::Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    std::borrow::Cow::Owned(out)
}

fn detect_platform(headers: &Headers, hint: Option<Platform>) -> Platform {
    let text = format!(
        "{} {}",
        headers.get("Link").unwrap_or_default(),
        headers.get("Site").unwrap_or_default()
    )
    .to_ascii_lowercase();
    if text.contains("chess.com") {
        Platform::ChessCom
    } else if text.contains("lichess") {
        Platform::Lichess
    } else {
        hint.unwrap_or(Platform::Unknown)
    }
}

/// The URL the identity is taken from: a `[Link]`/`[Site]` that names a server game, else a Lichess
/// `[GameId]` turned into its canonical URL.
fn identity_link(headers: &Headers, platform: Platform) -> Option<String> {
    for name in ["Link", "Site"] {
        if let Some(value) = headers.get(name)
            && link_reference(value).is_some()
        {
            return Some(value.to_string());
        }
    }
    if platform == Platform::Lichess
        && let Some(game_id) = headers.get("GameId")
        && is_lichess_id(game_id)
    {
        return Some(format!(
            "https://lichess.org/{}",
            game_id.trim().to_ascii_lowercase()
        ));
    }
    None
}

fn is_lichess_id(value: &str) -> bool {
    let value = value.trim();
    (8..=12).contains(&value.len()) && value.chars().all(|c| c.is_ascii_alphanumeric())
}

fn read_url(headers: &Headers) -> Option<String> {
    let link = headers.get("Link").filter(|value| !value.is_empty());
    let site = headers.get("Site").filter(|value| {
        let lower = value.to_ascii_lowercase();
        lower.starts_with("http://") || lower.starts_with("https://")
    });
    link.or(site).map(str::to_string)
}

fn read_player(headers: &Headers, color: &str) -> Player {
    let name = headers
        .get(color)
        .filter(|value| !value.is_empty() && *value != "?")
        .unwrap_or("?")
        .to_string();
    Player {
        name,
        rating: headers
            .get(&format!("{color}Elo"))
            .and_then(|value| value.parse::<u16>().ok())
            .filter(|rating| *rating > 0),
        title: headers
            .get(&format!("{color}Title"))
            .filter(|value| !value.is_empty())
            .map(str::to_string),
    }
}

/// `[Rated]` when present, else the Lichess `[Event]` prefix (`Rated …` / `Casual …`). chess.com
/// PGNs state neither, and an unstated game stays `None` rather than guessing.
fn read_rated(headers: &Headers) -> Option<bool> {
    if let Some(explicit) = headers.get("Rated") {
        return match explicit.to_ascii_lowercase().as_str() {
            "true" | "yes" | "1" => Some(true),
            "false" | "no" | "0" => Some(false),
            _ => None,
        };
    }
    let event = headers.get("Event")?.to_ascii_lowercase();
    match event.split_whitespace().next().unwrap_or_default() {
        "rated" => Some(true),
        "casual" | "unrated" => Some(false),
        _ => None,
    }
}

/// `(YYYY.MM.DD, started_at)` from `UTCDate`/`UTCTime`, falling back to `Date`/`Time`, then to
/// chess.com's `StartTime` and `EndTime`. A PGN copied from its website has only the end, which is
/// close enough to keep the games of a day in order; midnight would put the game below all of them.
fn parse_date(headers: &Headers) -> (String, Option<i64>) {
    let raw_date = headers
        .get("UTCDate")
        .filter(|value| *value != UNKNOWN_DATE)
        .or_else(|| headers.get("Date"))
        .unwrap_or_default();
    let Some(date) = calendar_date(raw_date) else {
        return (String::new(), None);
    };
    let start_time = headers
        .get("UTCTime")
        .or_else(|| headers.get("Time"))
        .or_else(|| chesscom_time(headers, "StartTime"));
    let end_time = chesscom_time(headers, "EndTime");
    // The end belongs to the next day when the game was played over midnight.
    let played_on = match (start_time, end_time) {
        (None, Some(_)) => headers
            .get("EndDate")
            .and_then(calendar_date)
            .unwrap_or(date),
        _ => date,
    };
    let raw_time = start_time.or(end_time).unwrap_or_default();
    let (hour, minute, second) = parse_time_parts(raw_time);
    let seconds = i64::from(hour) * 3600 + i64::from(minute) * 60 + i64::from(second);
    let started_at =
        (i64::from(played_on.to_julian_day()) - 2_440_588) * 86_400_000 + seconds * 1000;
    (
        format!(
            "{:04}.{:02}.{:02}",
            date.year(),
            u8::from(date.month()),
            date.day()
        ),
        Some(started_at),
    )
}

/// The clock part of `23:10:02 GMT+0000`, or of `23:10:02` with chess.com's `Timezone "UTC"`.
/// Other zones are left out: the date they belong to is not known in UTC.
fn chesscom_time<'a>(headers: &'a Headers, name: &str) -> Option<&'a str> {
    let raw = headers.get(name)?.trim();
    let (time, zone) = match raw.split_once(' ') {
        Some((time, zone)) => (time, zone.trim()),
        None => (raw, headers.get("Timezone").unwrap_or("UTC")),
    };
    matches!(zone, "GMT+0000" | "GMT" | "UTC").then_some(time)
}

fn calendar_date(raw: &str) -> Option<Date> {
    let (year, month, day) = parse_date_parts(raw)?;
    let month = Month::try_from(u8::try_from(month).ok()?).ok()?;
    Date::from_calendar_date(year, month, u8::try_from(day).ok()?).ok()
}

fn parse_date_parts(raw: &str) -> Option<(i32, u32, u32)> {
    let mut parts = raw.trim().split(['.', '-', '/']);
    let year: i32 = parts.next()?.trim().parse().ok()?;
    let month: u32 = parts.next()?.trim().parse().ok()?;
    let day: u32 = parts.next()?.trim().parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    Some((year, month, day))
}

fn parse_time_parts(raw: &str) -> (u32, u32, u32) {
    let mut parts = raw.trim().split(':');
    let hour = parts
        .next()
        .and_then(|part| part.trim().parse().ok())
        .unwrap_or(0);
    let minute = parts
        .next()
        .and_then(|part| part.trim().parse().ok())
        .unwrap_or(0);
    let second = parts
        .next()
        .and_then(|part| {
            part.trim()
                .split(|c: char| !c.is_ascii_digit())
                .next()
                .and_then(|value| value.parse().ok())
        })
        .unwrap_or(0);
    (hour.min(23), minute.min(59), second.min(59))
}

fn date_string_from_ms(ms: i64) -> Option<String> {
    if ms <= 0 {
        return None;
    }
    let days = ms.div_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    Some(format!("{year:04}.{month:02}.{day:02}"))
}

/// Howard Hinnant's `civil_from_days`.
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = i64::from(yoe) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

fn parse_fen(fen: &str) -> Option<Chess> {
    let bytes = fen.trim().as_bytes();
    if let Ok(parsed) = Fen::from_ascii(bytes)
        && let Ok(position) = parsed.into_position::<Chess>(CastlingMode::Standard)
    {
        return Some(position);
    }
    if let Ok(parsed) = shakmaty::fen::Epd::from_ascii(bytes)
        && let Ok(position) = parsed.into_position::<Chess>(CastlingMode::Standard)
    {
        return Some(position);
    }
    None
}

fn fen_string(position: &Chess) -> String {
    Fen::from_position(position, EnPassantMode::Legal).to_string()
}

fn side_to_move(fen: &str) -> Color {
    if fen.split_whitespace().nth(1) == Some("b") {
        Color::Black
    } else {
        Color::White
    }
}

pub(crate) fn fullmove_number(fen: &str) -> u32 {
    fen.split_whitespace()
        .nth(5)
        .and_then(|value| value.parse().ok())
        .unwrap_or(1)
        .max(1)
}

/// The canonical key of a parsed game: player names, `YYYY.MM.DD` date, result, start FEN and the
/// SAN sequence. Comments, clocks and NAGs are excluded (see `openply_core::ids`).
fn canonical_key(game: &Game, date: &str) -> CanonicalKey {
    CanonicalKey {
        white: game.white.name.clone(),
        black: game.black.name.clone(),
        date: date.to_string(),
        result: game.result.as_pgn().to_string(),
        initial_fen: game.initial_fen.clone(),
        sans: game.moves.iter().map(|m| m.san.clone()).collect(),
    }
}

/// Replace a game's identity, keeping every previously known id as an alternate.
pub(crate) fn apply_identity(game: &mut Game, identity: GameIdentity) {
    let previous_id = game.id.0.clone();
    let mut alternates: Vec<String> = Vec::new();
    let mut push = |id: &str| {
        if !id.is_empty() && id != identity.id && !alternates.iter().any(|known| known == id) {
            alternates.push(id.to_string());
        }
    };
    push(&previous_id);
    for id in game
        .alternate_ids
        .iter()
        .chain(identity.alternate_ids.iter())
    {
        push(id);
    }
    game.id = GameId(identity.id);
    game.external_id = identity.external_id;
    game.alternate_ids = alternates;
    if identity.source != Source::Pgn {
        game.source = identity.source;
    }
}

/// `YYYY.MM.DD` from a block's date headers, as the content key uses it (empty when unknown).
pub(crate) fn header_date(block: &str) -> String {
    parse_date(&Headers::scan(&first_block(block))).0
}

/// Re-derive a game's identity from `link` (or from its own headers when `link` is `None`), used
/// by the API importers once they learn the server id.
pub(crate) fn reidentify(game: &mut Game, link: Option<&str>) {
    let link = link
        .map(str::to_string)
        .or_else(|| identity_link(&Headers::scan(&first_block(&game.pgn)), game.platform));
    let key = canonical_key(game, &header_date(&game.pgn));
    apply_identity(game, derive_openply_identity(link.as_deref(), &key));
}

/// Per-move state while the movetext is applied.
struct PendingMove {
    san: String,
    uci: String,
    fen_after: String,
    clock_ms: Option<u64>,
    emt_ms: Option<u64>,
}

struct GameVisitor {
    index: usize,
    position: Chess,
    moves: Vec<PendingMove>,
    pending_comments: Vec<String>,
    outcome: Option<GameResult>,
    error: Option<ImportError>,
    editing: bool,
}

impl GameVisitor {
    fn new(index: usize, position: Chess) -> GameVisitor {
        GameVisitor {
            index,
            position,
            moves: Vec::new(),
            pending_comments: Vec::new(),
            outcome: None,
            error: None,
            editing: false,
        }
    }

    /// Attach the comments seen since the previous move to that move and read `%clk`/`%emt` out of
    /// them. Comments before the first move have no move to belong to and are dropped (the raw
    /// block keeps them).
    fn flush_comments(&mut self) {
        let comments = std::mem::take(&mut self.pending_comments);
        let Some(last) = self.moves.last_mut() else {
            return;
        };
        for comment in comments {
            if let Some(clock) = directive_value(&comment, "clk").and_then(parse_clock) {
                last.clock_ms = Some(clock);
            }
            if let Some(elapsed) = directive_value(&comment, "emt").and_then(parse_clock) {
                last.emt_ms = Some(elapsed);
            }
        }
    }
}

impl Visitor for GameVisitor {
    type Tags = ();
    type Movetext = ();
    type Output = ();

    fn begin_tags(&mut self) -> ControlFlow<Self::Output, Self::Tags> {
        ControlFlow::Continue(())
    }

    fn begin_movetext(&mut self, _tags: Self::Tags) -> ControlFlow<Self::Output, Self::Movetext> {
        ControlFlow::Continue(())
    }

    fn san(
        &mut self,
        _movetext: &mut Self::Movetext,
        san_plus: SanPlus,
    ) -> ControlFlow<Self::Output> {
        self.flush_comments();
        if self.editing && self.outcome.is_some() {
            self.error = Some(ImportError::Pgn {
                index: self.index,
                message: "Moves must come before the game result.".into(),
            });
            return ControlFlow::Break(());
        }
        let ply = self.moves.len() + 1;
        let Ok(mv) = san_plus.san.to_move(&self.position) else {
            self.error = Some(ImportError::IllegalMove {
                index: self.index,
                ply,
                san: san_plus.to_string(),
            });
            return ControlFlow::Break(());
        };
        let uci = mv.to_uci(CastlingMode::Standard).to_string();
        // `san_plus.san.to_move(&self.position)` already validated legality against this position.
        let san = SanPlus::from_move_and_play_unchecked(&mut self.position, mv).to_string();
        self.moves.push(PendingMove {
            san,
            uci,
            fen_after: fen_string(&self.position),
            clock_ms: None,
            emt_ms: None,
        });
        ControlFlow::Continue(())
    }

    fn comment(
        &mut self,
        _movetext: &mut Self::Movetext,
        comment: RawComment<'_>,
    ) -> ControlFlow<Self::Output> {
        self.pending_comments
            .push(String::from_utf8_lossy(comment.as_bytes()).into_owned());
        ControlFlow::Continue(())
    }

    fn outcome(
        &mut self,
        _movetext: &mut Self::Movetext,
        outcome: Outcome,
    ) -> ControlFlow<Self::Output> {
        if self.editing && self.outcome.is_some() {
            self.error = Some(ImportError::Pgn {
                index: self.index,
                message: "Enter the movetext for exactly one game.".into(),
            });
            return ControlFlow::Break(());
        }
        self.outcome = Some(match outcome {
            Outcome::Known(shakmaty::KnownOutcome::Decisive {
                winner: shakmaty::Color::White,
            }) => GameResult::WhiteWins,
            Outcome::Known(shakmaty::KnownOutcome::Decisive {
                winner: shakmaty::Color::Black,
            }) => GameResult::BlackWins,
            Outcome::Known(shakmaty::KnownOutcome::Draw) => GameResult::Draw,
            Outcome::Unknown => GameResult::Unknown,
        });
        ControlFlow::Continue(())
    }

    fn end_game(&mut self, _movetext: Self::Movetext) {
        self.flush_comments();
    }
}

/// Value of `[%name …]` inside a comment, e.g. `clk` for `{ [%clk 0:03:00] }`.
pub(crate) fn directive_value<'a>(comment: &'a str, name: &str) -> Option<&'a str> {
    let bytes = comment.as_bytes();
    let name_bytes = name.as_bytes();
    let needle_len = 2 + name_bytes.len();
    if bytes.len() < needle_len {
        return None;
    }
    for i in 0..=bytes.len() - needle_len {
        if bytes[i] == b'['
            && bytes[i + 1] == b'%'
            && bytes[i + 2..i + needle_len].eq_ignore_ascii_case(name_bytes)
        {
            let rest = comment.get(i + needle_len..)?.trim_start();
            let end = rest.find(']')?;
            let value = rest[..end].trim();
            return (!value.is_empty()).then_some(value);
        }
    }
    None
}

/// `H:MM:SS`, `H:MM:SS.f`, `MM:SS` or `SS`, in milliseconds. Clock hours may exceed 23: chess.com
/// daily games count days in the hour field (`15:07:20` is 15 hours).
fn parse_clock(raw: &str) -> Option<u64> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    let parts: Vec<&str> = raw.split(':').collect();
    if parts.len() > 3 {
        return None;
    }
    let mut total_seconds = 0u64;
    for (index, part) in parts.iter().enumerate() {
        let remaining = u32::try_from(parts.len() - 1 - index).ok()?;
        let (whole, fraction) = match part.split_once('.') {
            Some((whole, fraction)) => (whole.trim(), Some(fraction.trim())),
            None => (part.trim(), None),
        };
        let whole: u64 = whole.parse().ok()?;
        let factor = 60u64.checked_pow(remaining)?;
        total_seconds = total_seconds.checked_add(whole.checked_mul(factor)?)?;
        if let Some(fraction) = fraction {
            if remaining != 0 {
                return None;
            }
            return total_seconds
                .checked_mul(1000)?
                .checked_add(fraction_millis(fraction)?);
        }
    }
    total_seconds.checked_mul(1000)
}

fn fraction_millis(digits: &str) -> Option<u64> {
    if digits.is_empty() || !digits.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let taken: String = digits.chars().take(3).collect();
    format!("{taken:0<3}").parse().ok()
}

fn render_movetext(game: &Game, annotations: Option<&[Option<&'static str>]>) -> String {
    let first = game.side_to_move_at_start();
    let start_move = fullmove_number(&game.initial_fen);
    let first_offset = if first == Color::White { 0 } else { 1 };

    let mut tokens: Vec<String> = Vec::new();
    for (index, mv) in game.moves.iter().enumerate() {
        let color = if index % 2 == 0 { first } else { first.other() };
        let number =
            start_move.saturating_add(u32::try_from((index + first_offset) / 2).unwrap_or(0));
        let mut token = String::new();
        match color {
            Color::White => token.push_str(&format!("{number}. ")),
            Color::Black if index == 0 => token.push_str(&format!("{number}... ")),
            Color::Black => {}
        }
        token.push_str(&mv.san);
        if let Some(Some(class)) = annotations.and_then(|classes| classes.get(index))
            && let Some(glyph) = nag_glyph(class)
        {
            token.push_str(glyph);
        }
        if let Some(clock) = mv.clock_ms {
            token.push_str(" {[%clk ");
            token.push_str(&format_clock(clock));
            token.push_str("]}");
        }
        tokens.push(token);
    }
    if tokens.is_empty() {
        return game.result.as_pgn().to_string();
    }

    let mut body = String::new();
    let mut line_len = 0;
    for token in tokens {
        if line_len > 0 {
            if line_len + 1 + token.len() > 80 {
                body.push('\n');
                line_len = 0;
            } else {
                body.push(' ');
                line_len += 1;
            }
        }
        body.push_str(&token);
        line_len += token.len();
    }
    body.push(' ');
    body.push_str(game.result.as_pgn());
    body
}

fn nag_glyph(class: &str) -> Option<&'static str> {
    openply_core::MoveClass::from_id(class).and_then(openply_core::MoveClass::annotation)
}

pub(crate) fn format_clock(ms: u64) -> String {
    let seconds = ms / 1000;
    let fraction = ms % 1000;
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if fraction == 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{hours}:{minutes:02}:{secs:02}.{fraction:03}")
    }
}

fn write_header(out: &mut String, name: &str, value: &str) {
    out.push('[');
    out.push_str(name);
    out.push_str(" \"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' | '\r' => out.push(' '),
            other => out.push(other),
        }
    }
    out.push_str("\"]\n");
}

/// Headers for a game that has no original block (built by an API importer without PGN text): the
/// roster entries the model knows, plus the control, link and opening.
fn write_synthesized_headers(out: &mut String, game: &Game) {
    if let Some(url) = &game.url {
        write_header(out, "Site", url);
    }
    let date = date_string_from_ms(game.started_at.unwrap_or(0))
        .unwrap_or_else(|| UNKNOWN_DATE.to_string());
    write_header(out, "Date", &date);
    write_header(out, "Round", "-");
    write_header(out, "White", &game.white.name);
    write_header(out, "Black", &game.black.name);
    write_header(out, "Result", game.result.as_pgn());
    if !game.time_control.raw.is_empty() {
        write_header(out, "TimeControl", &game.time_control.raw);
    }
    if let Some(termination) = &game.termination {
        write_header(out, "Termination", termination);
    }
    if let Some(opening) = &game.opening {
        if let Some(eco) = &opening.eco {
            write_header(out, "ECO", eco);
        }
        if !opening.name.is_empty() {
            write_header(out, "Opening", &opening.name);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_games_on_the_next_tag_pair() {
        let text = "[Event \"a\"]\n[White \"A\"]\n\n1. e4 1-0\n\n[Event \"b\"]\n[White \"B\"]\n\n1. d4 0-1\n";
        let blocks = split_games(text);
        assert_eq!(blocks.len(), 2);
        assert!(blocks[0].contains("[Event \"a\"]"));
        assert!(blocks[1].contains("[Event \"b\"]"));
    }

    #[test]
    fn splits_games_glued_without_a_blank_line() {
        let text = "[Event \"a\"]\n[White \"A\"]\n\n1. e4 1-0\n[Event \"b\"]\n[White \"B\"]\n\n1. d4 0-1\n";
        assert_eq!(split_games(text).len(), 2);
    }

    #[test]
    fn handles_bom_crlf_and_escape_lines() {
        let text = "\u{feff}% escape\r\n[Event \"a\"]\r\n[White \"A\"]\r\n\r\n1. e4 1-0\r\n";
        let blocks = split_games(text);
        assert_eq!(blocks.len(), 1);
        assert!(!blocks[0].contains('\r'));
        assert!(!blocks[0].contains('%'));
    }

    #[test]
    fn parses_header_lines_with_escapes() {
        assert_eq!(
            parse_header_line("[White \"O\\\"Brien\"]"),
            Some(("White".to_string(), "O\"Brien".to_string()))
        );
        assert_eq!(
            parse_header_line("  [ TimeControl \"180+2\" ]  "),
            Some(("TimeControl".to_string(), "180+2".to_string()))
        );
        assert_eq!(parse_header_line("[not a header]"), None);
        assert_eq!(parse_header_line("1. e4"), None);
    }

    #[test]
    fn finds_the_movetext_start_after_the_headers() {
        let block = "[Event \"a\"]\n\n1. e4 e5 1-0";
        let headers = Headers::scan(block);
        assert_eq!(headers.get("event"), Some("a"));
        assert_eq!(
            &block[headers.movetext_offset..].trim_start(),
            &"1. e4 e5 1-0"
        );
    }

    #[test]
    fn parses_clock_forms() {
        assert_eq!(parse_clock("0:03:00"), Some(180_000));
        assert_eq!(parse_clock("0:09:52.8"), Some(592_800));
        assert_eq!(parse_clock("1:23:45.678"), Some(5_025_678));
        assert_eq!(parse_clock("15:07:20"), Some(54_440_000));
        assert_eq!(parse_clock("3:00"), Some(180_000));
        assert_eq!(parse_clock("180"), Some(180_000));
        assert_eq!(parse_clock("nonsense"), None);
        assert_eq!(parse_clock("1:2:3:4"), None);
        assert_eq!(parse_clock("1:2.5:3"), None);
        assert_eq!(parse_clock(""), None);
    }

    #[test]
    fn finds_directives_inside_comments() {
        assert_eq!(directive_value("[%clk 0:01:02]", "clk"), Some("0:01:02"));
        assert_eq!(directive_value(" [%CLK 0:01:02] ", "clk"), Some("0:01:02"));
        assert_eq!(
            directive_value("[%clk 0:01:02][%emt 0:00:03]", "emt"),
            Some("0:00:03")
        );
        assert_eq!(directive_value("just a note", "clk"), None);
    }

    #[test]
    fn renders_clocks_that_round_trip() {
        for ms in [0u64, 180_000, 592_800, 5_025_678, 54_440_000] {
            assert_eq!(parse_clock(&format_clock(ms)), Some(ms));
        }
    }

    #[test]
    fn maps_classes_to_standard_nags() {
        assert_eq!(nag_glyph("brilliant"), Some("!!"));
        assert_eq!(nag_glyph("blunder"), Some("??"));
        assert_eq!(nag_glyph("inaccuracy"), Some("?!"));
        assert_eq!(nag_glyph("best"), None);
    }

    #[test]
    fn parses_dates_and_times() {
        let headers = Headers::scan(
            "[UTCDate \"2026.11.09\"]\n[UTCTime \"16:37:20\"]\n[Date \"2026.11.09\"]\n",
        );
        let (date, started_at) = parse_date(&headers);
        assert_eq!(date, "2026.11.09");
        // 2026-11-09T16:37:20Z
        assert_eq!(started_at, Some(1_794_242_240_000));
        assert_eq!(
            date_string_from_ms(started_at.expect("started")),
            Some(date)
        );

        // A PGN copied from chess.com has no start time.
        let started = |headers: &str| parse_date(&Headers::scan(headers)).1;
        let midnight = Some(1_798_329_600_000);
        let copied = "[Date \"2026.12.27\"]\n[EndTime \"23:10:02 GMT+0000\"]\n";
        assert_eq!(started(copied), Some(1_798_413_002_000));
        assert_eq!(
            started(&format!("{copied}[UTCTime \"23:05:00\"]\n")),
            Some(1_798_412_700_000)
        );
        assert_eq!(
            started("[Date \"2026.12.27\"]\n[EndTime \"15:10:02 PST\"]\n"),
            midnight
        );
        assert_eq!(started("[Date \"2026.12.27\"]\n"), midnight);
        let bare = "[Date \"2026.12.27\"]\n[EndTime \"23:10:02\"]\n";
        assert_eq!(started(bare), Some(1_798_413_002_000));
        assert_eq!(
            started(&format!("{bare}[StartTime \"23:05:00\"]\n")),
            Some(1_798_412_700_000)
        );
        let over_midnight =
            "[Date \"2026.12.27\"]\n[EndDate \"2026.12.28\"]\n[EndTime \"00:05:00 GMT+0000\"]\n";
        assert_eq!(started(over_midnight), Some(1_798_416_300_000));
        assert_eq!(parse_date(&Headers::scan(over_midnight)).0, "2026.12.27");
        assert_eq!(started(&format!("{bare}[Timezone \"PST\"]\n")), midnight);

        let unknown = Headers::scan("[Date \"????.??.??\"]\n");
        assert_eq!(parse_date(&unknown), (String::new(), None));

        let impossible = Headers::scan("[UTCDate \"2026.02.31\"]\n");
        assert_eq!(parse_date(&impossible), (String::new(), None));
    }

    #[test]
    fn reads_rated_from_the_event_prefix() {
        assert_eq!(
            read_rated(&Headers::scan("[Event \"rated blitz game\"]\n")),
            Some(true)
        );
        assert_eq!(
            read_rated(&Headers::scan("[Event \"Casual Rapid game\"]\n")),
            Some(false)
        );
        assert_eq!(read_rated(&Headers::scan("[Event \"Live Chess\"]\n")), None);
    }

    #[test]
    fn the_standard_start_position_renders_as_the_shared_constant() {
        use openply_core::START_FEN;
        assert_eq!(fen_string(&Chess::default()), START_FEN);
    }
}
