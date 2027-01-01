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
    let mut rows = Vec::new();
    scan_csv(text, |row| {
        rows.push(row);
        Ok(())
    })?;
    Ok(rows)
}

fn scan_csv(
    text: &str,
    mut on_row: impl FnMut(CsvRow) -> Result<(), CsvError>,
) -> Result<(), CsvError> {
    let source = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Every RFC 4180 delimiter (`"`, `,`, `\r`, `\n`) is single-byte ASCII, which never appears
    // inside a multi-byte UTF-8 sequence, so byte offsets at delimiters are always char boundaries.
    let bytes = source.as_bytes();
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut line = 1;
    let mut row_start = 1;
    let mut row_has_content = false;
    let mut in_quotes = false;
    let mut index = 0;
    let mut seg_start = 0;

    let mut push_row = |fields: &mut Vec<String>,
                        field: &mut String,
                        row_has_content: &mut bool,
                        row_start: &mut usize,
                        line: usize|
     -> Result<(), CsvError> {
        let has_content = *row_has_content || !field.is_empty() || !fields.is_empty();
        fields.push(std::mem::take(field));
        if has_content {
            let row = CsvRow {
                line: *row_start,
                fields: std::mem::take(fields),
            };
            on_row(row)?;
        } else {
            fields.clear();
        }
        *row_has_content = false;
        *row_start = line;
        Ok(())
    };

    while index < bytes.len() {
        let byte = bytes[index];
        if in_quotes {
            if byte == b'"' {
                if index > seg_start {
                    field.push_str(&source[seg_start..index]);
                }
                if bytes.get(index + 1) == Some(&b'"') {
                    field.push('"');
                    index += 2;
                    seg_start = index;
                    continue;
                }
                in_quotes = false;
                index += 1;
                seg_start = index;
                continue;
            }
            if byte == b'\n' {
                line += 1;
            }
            index += 1;
            continue;
        }
        match byte {
            b'"' => {
                if index > seg_start {
                    field.push_str(&source[seg_start..index]);
                }
                if !field.is_empty() {
                    return Err(CsvError::Malformed(format!(
                        "unexpected quote inside a field at line {line}"
                    )));
                }
                in_quotes = true;
                row_has_content = true;
                index += 1;
                seg_start = index;
            }
            b',' => {
                if index > seg_start {
                    field.push_str(&source[seg_start..index]);
                }
                row_has_content = true;
                fields.push(std::mem::take(&mut field));
                index += 1;
                seg_start = index;
            }
            b'\r' | b'\n' => {
                if index > seg_start {
                    row_has_content = true;
                    field.push_str(&source[seg_start..index]);
                }
                if byte == b'\r' && bytes.get(index + 1) == Some(&b'\n') {
                    index += 2;
                } else {
                    index += 1;
                }
                seg_start = index;
                line += 1;
                push_row(
                    &mut fields,
                    &mut field,
                    &mut row_has_content,
                    &mut row_start,
                    line,
                )?;
            }
            _ => {
                row_has_content = true;
                index += 1;
            }
        }
    }
    if in_quotes {
        return Err(CsvError::Malformed(format!(
            "unterminated quoted field starting at line {row_start}"
        )));
    }
    if index > seg_start {
        row_has_content = true;
        field.push_str(&source[seg_start..index]);
    }
    if row_has_content || !field.is_empty() || !fields.is_empty() {
        push_row(
            &mut fields,
            &mut field,
            &mut row_has_content,
            &mut row_start,
            line,
        )?;
    }
    Ok(())
}

pub fn parse_lichess_csv(text: &str) -> Result<PuzzleCsvResult, CsvError> {
    let mut columns: Option<Result<ColumnIndices, CsvError>> = None;
    let mut result = PuzzleCsvResult {
        puzzles: Vec::new(),
        errors: Vec::new(),
    };
    scan_csv(text, |row| {
        match &columns {
            None => {
                columns = Some(column_indices(&row.fields));
            }
            Some(Ok(cols)) => match puzzle_from_fields(&row.fields, cols, row.line) {
                Ok(puzzle) => result.puzzles.push(puzzle),
                Err(message) => result.errors.push(PuzzleRowError {
                    line: row.line,
                    message,
                }),
            },
            // Keep scanning so a CSV syntax error elsewhere still takes precedence, matching `parse_csv`.
            Some(Err(_)) => {}
        }
        Ok(())
    })?;
    match columns {
        None => Err(CsvError::Malformed("the file is empty".to_string())),
        Some(Err(err)) => Err(err),
        Some(Ok(_)) => Ok(result),
    }
}

struct ColumnIndices {
    puzzle_id: usize,
    fen: usize,
    moves: usize,
    rating: usize,
    rating_deviation: usize,
    popularity: usize,
    nb_plays: usize,
    themes: usize,
    game_url: Option<usize>,
    opening_tags: Option<usize>,
    daily_date: Option<usize>,
}

fn column_indices(header: &[String]) -> Result<ColumnIndices, CsvError> {
    let mut found = [None; LICHESS_PUZZLE_COLUMNS.len()];
    for (slot, name) in LICHESS_PUZZLE_COLUMNS.iter().enumerate() {
        found[slot] = header
            .iter()
            .position(|column| column.trim().eq_ignore_ascii_case(name));
    }
    for (slot, required) in REQUIRED_COLUMNS.iter().enumerate() {
        if found[slot].is_none() {
            return Err(CsvError::Malformed(format!(
                "missing required column \"{required}\""
            )));
        }
    }
    Ok(ColumnIndices {
        puzzle_id: found[0].unwrap(),
        fen: found[1].unwrap(),
        moves: found[2].unwrap(),
        rating: found[3].unwrap(),
        rating_deviation: found[4].unwrap(),
        popularity: found[5].unwrap(),
        nb_plays: found[6].unwrap(),
        themes: found[7].unwrap(),
        game_url: found[8],
        opening_tags: found[9],
        daily_date: found[10],
    })
}

fn field_at(fields: &[String], index: usize) -> &str {
    fields.get(index).map(String::as_str).unwrap_or("").trim()
}

fn opt_field_at(fields: &[String], index: Option<usize>) -> &str {
    index.map_or("", |i| field_at(fields, i))
}

fn integer(fields: &[String], index: usize, name: &str, line: usize) -> Result<i64, String> {
    let raw = field_at(fields, index);
    raw.parse::<i64>()
        .map_err(|_| format!("line {line}: {name} is not an integer"))
}

fn puzzle_from_fields(
    fields: &[String],
    columns: &ColumnIndices,
    line: usize,
) -> Result<Puzzle, String> {
    let id = field_at(fields, columns.puzzle_id).to_string();
    if id.is_empty() {
        return Err(format!("line {line}: missing puzzle id"));
    }
    let fen = field_at(fields, columns.fen).to_string();
    let raw_moves = field_at(fields, columns.moves);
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

    let rating = integer(fields, columns.rating, "rating", line)?;
    let rating_deviation = integer(fields, columns.rating_deviation, "ratingdeviation", line)?;
    let popularity = integer(fields, columns.popularity, "popularity", line)?;
    let plays = integer(fields, columns.nb_plays, "nbplays", line)?;
    if rating <= 0 || rating_deviation < 0 || plays < 0 {
        return Err(format!("line {line}: puzzle {id} has an invalid statistic"));
    }
    let game_url = opt_field_at(fields, columns.game_url);
    if !game_url.is_empty() && !game_url.starts_with("https://") {
        return Err(format!("line {line}: puzzle {id} has a non-HTTPS game URL"));
    }
    let daily_date = opt_field_at(fields, columns.daily_date);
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
        themes: words(field_at(fields, columns.themes)),
        game_url: (!game_url.is_empty()).then(|| game_url.to_string()),
        opening_tags: words(opt_field_at(fields, columns.opening_tags)),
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
