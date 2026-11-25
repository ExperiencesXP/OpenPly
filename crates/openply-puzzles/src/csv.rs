use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, FromSetup, Position};
use thiserror::Error;

use crate::model::{Puzzle, PuzzleConvention, PuzzleSource};

pub const LICHESS_PUZZLE_URL: &str = "https://database.lichess.org/lichess_db_puzzle.csv.zst";
pub const LICHESS_PUZZLE_LICENCE: &str =
    "Database exports are released under the Creative Commons CC0 license.";
pub const LICHESS_PUZZLE_COLUMNS: [&str; 11] = [
    "puzzleid",
    "fen",
    "moves",
    "rating",
    "ratingdeviation",
    "popularity",
    "nbplays",
    "themes",
    "gameurl",
    "openingtags",
    "dailydate",
];
const REQUIRED_COLUMNS: [&str; 8] = [
    "puzzleid",
    "fen",
    "moves",
    "rating",
    "ratingdeviation",
    "popularity",
    "nbplays",
    "themes",
];

#[derive(Debug, Error)]
pub enum CsvError {
    #[error("CSV: {0}")]
    Malformed(String),
    #[error("CSV I/O: {0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CsvRow {
    pub line: usize,
    pub fields: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuzzleRowError {
    pub line: usize,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PuzzleCsvResult {
    pub puzzles: Vec<Puzzle>,
    pub errors: Vec<PuzzleRowError>,
}

/// RFC 4180 reader, ported from OpenSkak's `services/puzzles.ts`: quoted fields, doubled quotes,
/// CRLF/LF records, newlines inside quotes, blank-line skipping and a UTF-8 BOM.
pub fn parse_csv(text: &str) -> Result<Vec<CsvRow>, CsvError> {
    let source = text.strip_prefix('\u{feff}').unwrap_or(text);
    let chars: Vec<char> = source.chars().collect();
    let mut rows = Vec::new();
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut line = 1;
    let mut row_start = 1;
    let mut row_has_content = false;
    let mut in_quotes = false;
    let mut index = 0;

    let push_row = |rows: &mut Vec<CsvRow>,
                    fields: &mut Vec<String>,
                    field: &mut String,
                    row_has_content: &mut bool,
                    row_start: &mut usize,
                    line: usize| {
        let has_content = *row_has_content || !field.is_empty() || !fields.is_empty();
        fields.push(std::mem::take(field));
        if has_content {
            rows.push(CsvRow {
                line: *row_start,
                fields: std::mem::take(fields),
            });
        } else {
            fields.clear();
        }
        *row_has_content = false;
        *row_start = line;
    };

    while index < chars.len() {
        let character = chars[index];
        if in_quotes {
            if character == '"' {
                if chars.get(index + 1) == Some(&'"') {
                    field.push('"');
                    index += 2;
                    continue;
                }
                in_quotes = false;
                index += 1;
                continue;
            }
            if character == '\n' {
                line += 1;
            }
            field.push(character);
            index += 1;
            continue;
        }
        match character {
            '"' => {
                if !field.is_empty() {
                    return Err(CsvError::Malformed(format!(
                        "unexpected quote inside a field at line {line}"
                    )));
                }
                in_quotes = true;
                row_has_content = true;
                index += 1;
            }
            ',' => {
                row_has_content = true;
                fields.push(std::mem::take(&mut field));
                index += 1;
            }
            '\r' | '\n' => {
                if character == '\r' && chars.get(index + 1) == Some(&'\n') {
                    index += 2;
                } else {
                    index += 1;
                }
                line += 1;
                push_row(
                    &mut rows,
                    &mut fields,
                    &mut field,
                    &mut row_has_content,
                    &mut row_start,
                    line,
                );
            }
            _ => {
                row_has_content = true;
                field.push(character);
                index += 1;
            }
        }
    }
    if in_quotes {
        return Err(CsvError::Malformed(format!(
            "unterminated quoted field starting at line {row_start}"
        )));
    }
    if row_has_content || !field.is_empty() || !fields.is_empty() {
        push_row(
            &mut rows,
            &mut fields,
            &mut field,
            &mut row_has_content,
            &mut row_start,
            line,
        );
    }
    Ok(rows)
}

pub fn parse_lichess_csv(text: &str) -> Result<PuzzleCsvResult, CsvError> {
    let rows = parse_csv(text)?;
    let header = rows
        .first()
        .ok_or_else(|| CsvError::Malformed("the file is empty".to_string()))?;
    let columns = column_map(&header.fields)?;
    let mut result = PuzzleCsvResult {
        puzzles: Vec::new(),
        errors: Vec::new(),
    };
    for row in rows.iter().skip(1) {
        match puzzle_from_fields(&row.fields, &columns, row.line) {
            Ok(puzzle) => result.puzzles.push(puzzle),
            Err(message) => result.errors.push(PuzzleRowError {
                line: row.line,
                message,
            }),
        }
    }
    Ok(result)
}

fn column_map(header: &[String]) -> Result<Vec<(String, usize)>, CsvError> {
    let mut columns = Vec::new();
    for name in LICHESS_PUZZLE_COLUMNS {
        if let Some(index) = header
            .iter()
            .position(|column| column.trim().eq_ignore_ascii_case(name))
        {
            columns.push((name.to_string(), index));
        }
    }
    for required in REQUIRED_COLUMNS {
        if !columns.iter().any(|(name, _)| name == required) {
            return Err(CsvError::Malformed(format!(
                "missing required column \"{required}\""
            )));
        }
    }
    Ok(columns)
}

fn column<'a>(fields: &'a [String], columns: &[(String, usize)], name: &str) -> &'a str {
    columns
        .iter()
        .find(|(column, _)| column == name)
        .and_then(|(_, index)| fields.get(*index))
        .map(String::as_str)
        .unwrap_or("")
        .trim()
}

fn integer(
    fields: &[String],
    columns: &[(String, usize)],
    name: &str,
    line: usize,
) -> Result<i64, String> {
    let raw = column(fields, columns, name);
    raw.parse::<i64>()
        .map_err(|_| format!("line {line}: {name} is not an integer"))
}

fn puzzle_from_fields(
    fields: &[String],
    columns: &[(String, usize)],
    line: usize,
) -> Result<Puzzle, String> {
    let id = column(fields, columns, "puzzleid").to_string();
    if id.is_empty() {
        return Err(format!("line {line}: missing puzzle id"));
    }
    let fen = column(fields, columns, "fen").to_string();
    let raw_moves = column(fields, columns, "moves");
    if raw_moves.is_empty() {
        return Err(format!("line {line}: puzzle {id} has no moves"));
    }
    let moves: Vec<String> = raw_moves.split_whitespace().map(str::to_string).collect();
    if moves.len() < 2 {
        return Err(format!(
            "line {line}: puzzle {id} needs an opponent setup move and a solver move"
        ));
    }
    replay(&fen, &moves).map_err(|error| format!("line {line}: puzzle {id}: {error}"))?;

    let rating = integer(fields, columns, "rating", line)?;
    let rating_deviation = integer(fields, columns, "ratingdeviation", line)?;
    let popularity = integer(fields, columns, "popularity", line)?;
    let plays = integer(fields, columns, "nbplays", line)?;
    if rating <= 0 || rating_deviation < 0 || plays < 0 {
        return Err(format!("line {line}: puzzle {id} has an invalid statistic"));
    }
    let game_url = column(fields, columns, "gameurl");
    if !game_url.is_empty() && !game_url.starts_with("https://") {
        return Err(format!("line {line}: puzzle {id} has a non-HTTPS game URL"));
    }
    let daily_date = column(fields, columns, "dailydate");
    let daily_date = if daily_date.is_empty() {
        None
    } else {
        Some(
            daily_date
                .parse::<i64>()
                .map_err(|_| format!("line {line}: puzzle {id} has a non-integer daily date"))?,
        )
    };
    Ok(Puzzle {
        id,
        fen,
        moves,
        convention: PuzzleConvention::OpponentFirst,
        rating: i32::try_from(rating).map_err(|_| format!("line {line}: rating is too large"))?,
        rating_deviation: i32::try_from(rating_deviation)
            .map_err(|_| format!("line {line}: rating deviation is too large"))?,
        popularity: i32::try_from(popularity)
            .map_err(|_| format!("line {line}: popularity is too large"))?,
        plays: u64::try_from(plays).unwrap_or(0),
        themes: words(column(fields, columns, "themes")),
        game_url: (!game_url.is_empty()).then(|| game_url.to_string()),
        opening_tags: words(column(fields, columns, "openingtags")),
        source: PuzzleSource::Lichess,
        origin: None,
        accepted_moves: Vec::new(),
        daily_date,
    })
}

fn words(raw: &str) -> Vec<String> {
    raw.split_whitespace().map(str::to_string).collect()
}

pub fn position(fen: &str) -> Result<Chess, String> {
    let fen = Fen::from_ascii(fen.as_bytes()).map_err(|error| format!("invalid FEN: {error}"))?;
    Chess::from_setup(fen.into_setup(), CastlingMode::Standard)
        .map_err(|error| format!("illegal FEN: {error}"))
}

pub fn play(position: &Chess, uci: &str) -> Result<Chess, String> {
    let uci = UciMove::from_ascii(uci.as_bytes())
        .map_err(|error| format!("invalid UCI move {uci}: {error}"))?;
    let mv = uci
        .to_move(position)
        .map_err(|_| format!("move {uci} is illegal in this position"))?;
    position
        .clone()
        .play(mv)
        .map_err(|error| format!("could not play {uci}: {error}"))
}

pub fn replay(fen: &str, moves: &[String]) -> Result<Chess, String> {
    let mut board = position(fen)?;
    for mv in moves {
        board = play(&board, mv)?;
    }
    Ok(board)
}

pub fn solver_start(puzzle: &Puzzle) -> Result<(Chess, Vec<String>, Vec<String>), String> {
    let mut board = position(&puzzle.fen)?;
    let mut solver = Vec::new();
    let mut opponent = Vec::new();
    let mut solver_to_move = puzzle.convention == PuzzleConvention::SolverFirst;
    let mut start = None;
    for mv in &puzzle.moves {
        let before = board.clone();
        board = play(&board, mv)?;
        if solver_to_move {
            solver.push(mv.clone());
            start.get_or_insert(before);
        } else {
            opponent.push(mv.clone());
        }
        solver_to_move = !solver_to_move;
    }
    if solver.is_empty() {
        return Err(format!("puzzle {} has no solver move", puzzle.id));
    }
    Ok((
        start.unwrap_or_else(|| position(&puzzle.fen).unwrap_or(board)),
        solver,
        opponent,
    ))
}
