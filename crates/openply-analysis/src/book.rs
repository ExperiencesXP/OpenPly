//! Opening book: the CC0 `lichess-org/chess-openings` dataset (ECO, name, PGN), vendored under
//! `data/openings/` with its licence notice, compiled into a position -> opening map.
//!
//! Provenance: the five ECO-volume files `a.tsv` .. `e.tsv` from
//! <https://github.com/lichess-org/chess-openings> at commit
//! `48a8c0e733facfdc9a3723fe882e51ec28014074` (2026-11-20), together with the repository's
//! `COPYING.txt` (CC0 1.0 Universal) and `README.md` in the same directory. The data set is in the
//! public domain; CC0 covers whatever the curation effort earns. Vendored files are unmodified
//! apart from nothing at all — they are byte copies.
//!
//! Positions are keyed by EPD — the first four FEN fields, board, side to move, castling rights and
//! en passant square — built the way the data set documents it: "en passant field only if legal"
//! (`shakmaty`'s [`EnPassantMode::Legal`]).
//!
//! A FEN whose producer records an en passant square that no pawn can actually use (a common
//! export bug) would miss that key, so every position is *also* indexed without the en passant
//! field and that index is used as a fallback. The four-field key always wins.
//!
//! Several named lines can end in the same position (transpositions). The first entry in file order
//! wins, and the data set's own advice is to play moves *backwards* to find the most specific name;
//! that walk is the caller's job (the import lane names the game), because `lookup` answers for one
//! position, not for a game.

use std::collections::HashMap;
use std::sync::OnceLock;

use openply_core::{MoveRecord, Opening};
use shakmaty::fen::{Epd, Fen};
use shakmaty::san::San;
use shakmaty::{CastlingMode, Chess, EnPassantMode, FromSetup, Position};

const VOLUME_A: &str = include_str!("../data/openings/a.tsv");
const VOLUME_B: &str = include_str!("../data/openings/b.tsv");
const VOLUME_C: &str = include_str!("../data/openings/c.tsv");
const VOLUME_D: &str = include_str!("../data/openings/d.tsv");
const VOLUME_E: &str = include_str!("../data/openings/e.tsv");

/// The five ECO volumes, in the order they are indexed (lower volumes win key collisions).
const VOLUMES: [&str; 5] = [VOLUME_A, VOLUME_B, VOLUME_C, VOLUME_D, VOLUME_E];

/// Revision stored with every game classification. Reopening an archive with an older or missing
/// value reclassifies its games from their stored positions.
///
/// The `-2` suffix marks the index fix for castling: earlier builds skipped every `O-O`/`O-O-O`
/// token as if it were a result, which dropped or mis-keyed every book line that castles.
pub const OPENING_BOOK_VERSION: &str =
    "lichess-chess-openings-48a8c0e733facfdc9a3723fe882e51ec28014074-2";

pub struct OpeningBook {
    /// EPD (board, turn, castling, en passant) -> index into `openings`.
    by_epd: HashMap<String, usize>,
    /// Same position without the en passant field, as a fallback for sloppy FEN producers.
    by_epd_without_ep: HashMap<String, usize>,
    openings: Vec<Opening>,
}

impl OpeningBook {
    /// The bundled book (built once, cached).
    pub fn bundled() -> &'static OpeningBook {
        static BOOK: OnceLock<OpeningBook> = OnceLock::new();
        BOOK.get_or_init(|| OpeningBook::build(&VOLUMES))
    }

    /// Opening for a position (EPD key: first four FEN fields), if it is a named book position.
    pub fn lookup(&self, fen: &str) -> Option<&Opening> {
        let key = epd_key(fen, 4)?;
        let index = self
            .by_epd
            .get(&key)
            .or_else(|| epd_key(fen, 3).and_then(|short| self.by_epd_without_ep.get(&short)))?;
        self.openings.get(*index)
    }

    /// Whether the position after a move is still in the book.
    pub fn contains(&self, fen: &str) -> bool {
        self.lookup(fen).is_some()
    }

    /// Name a game by its deepest named position, walking backwards as the upstream data set
    /// recommends. Unlike opening-phase detection this deliberately crosses unnamed intermediate
    /// positions: a Najdorf reached through an unnamed capture sequence is still a Najdorf.
    pub fn classify(&self, initial_fen: &str, moves: &[MoveRecord]) -> Option<Opening> {
        for (index, mv) in moves.iter().enumerate().rev() {
            if let Some(found) = self.lookup(&mv.fen_after) {
                let mut opening = found.clone();
                opening.book_plies = Some(u16::try_from(index + 1).unwrap_or(u16::MAX));
                return Some(opening);
            }
        }
        self.lookup(initial_fen).cloned().map(|mut opening| {
            opening.book_plies = Some(0);
            opening
        })
    }

    /// Opening at one stepped-to review position. The returned `book_plies` is the book line's
    /// depth; game-level [`OpeningBook::classify`] replaces it with the game's matching ply.
    pub fn at(&self, fen: &str) -> Option<Opening> {
        self.lookup(fen).cloned()
    }

    /// Number of named book positions in the bundled data set (one per opening line).
    pub fn len(&self) -> usize {
        self.openings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.openings.is_empty()
    }

    /// Book depth of a game: how many of its plies, counted from the start, leave the position in
    /// the book. This is the "book depth (in moves)" the opening report shows.
    pub fn book_plies(&self, after_fens: &[String]) -> u16 {
        self.first_deviation(after_fens)
            .map_or(after_fens.len() as u16, |ply| ply - 1)
    }

    /// First ply (1-based) whose after-position is not a named book position, if any.
    pub fn first_deviation(&self, after_fens: &[String]) -> Option<u16> {
        after_fens
            .iter()
            .position(|fen| !self.contains(fen))
            .map(|index| index as u16 + 1)
    }

    fn build(sources: &[&str]) -> OpeningBook {
        let mut book = OpeningBook {
            by_epd: HashMap::new(),
            by_epd_without_ep: HashMap::new(),
            openings: Vec::new(),
        };
        let start = Chess::default();
        for source in sources {
            for line in source.lines() {
                let mut fields = line.split('\t');
                let (Some(eco), Some(name), Some(pgn)) =
                    (fields.next(), fields.next(), fields.next())
                else {
                    continue;
                };
                if eco == "eco" || eco.is_empty() || name.is_empty() {
                    continue;
                }
                let Some((position, plies)) = play_pgn(&start, pgn) else {
                    continue;
                };
                let opening = Opening::new(Some(eco.to_string()), name.to_string(), Some(plies))
                    .with_book_version(OPENING_BOOK_VERSION);
                let index = book.openings.len();
                book.openings.push(opening);
                let (with_ep, without_ep) = keys_of(&position);
                book.by_epd.entry(with_ep).or_insert(index);
                book.by_epd_without_ep.entry(without_ep).or_insert(index);
            }
        }
        book
    }
}

/// Play a book line and return the final position and how many plies it took.
fn play_pgn(start: &Chess, pgn: &str) -> Option<(Chess, u16)> {
    let mut position = start.clone();
    for token in pgn.split_whitespace() {
        if !is_move_token(token) {
            continue;
        }
        let san = San::from_ascii(token.as_bytes()).ok()?;
        let mv = san.to_move(&position).ok()?;
        position = position.play(mv).ok()?;
        if position.is_game_over() {
            // A line that ends the game is not an opening position.
            return None;
        }
    }
    if position == *start {
        return None;
    }
    Some((position, u16::try_from(pgn_plies(pgn)?).ok()?))
}

fn pgn_plies(pgn: &str) -> Option<usize> {
    let count = pgn
        .split_whitespace()
        .filter(|token| is_move_token(token))
        .count();
    (count > 0).then_some(count)
}

/// Whether a PGN token is a move. Move numbers ("1.", "12...") and game results ("1-0", "0-1",
/// "1/2-1/2", "*") are not; castling ("O-O", "O-O-O", also written with zeros) is.
fn is_move_token(token: &str) -> bool {
    !(token.contains('.') || matches!(token, "1-0" | "0-1" | "1/2-1/2" | "*"))
}

/// The 4-field EPD and the same key without the en passant field.
fn keys_of(position: &Chess) -> (String, String) {
    let epd = Epd::from_position(position, EnPassantMode::Legal).to_string();
    let short = match epd.rsplit_once(' ') {
        Some((head, _ep)) => head.to_string(),
        None => epd.clone(),
    };
    (epd, short)
}

/// The first `fields` whitespace-separated fields of a FEN, or `None` if it has fewer.
fn epd_key(fen: &str, fields: usize) -> Option<String> {
    let mut parts: Vec<&str> = fen.split_whitespace().take(fields).collect();
    if parts.len() < fields {
        return None;
    }
    parts.truncate(fields);
    Some(parts.join(" "))
}

/// Rewrite a FEN with the en passant field only where an en passant capture is legal, which is the
/// convention the bundled data set uses. Returns the input unchanged when it cannot be parsed.
pub fn normalize_fen(fen: &str) -> String {
    match Fen::from_ascii(fen.as_bytes()) {
        Ok(parsed) => match Chess::from_setup(parsed.into_setup(), CastlingMode::Standard) {
            Ok(position) => Fen::from_position(&position, EnPassantMode::Legal).to_string(),
            Err(_) => fen.to_string(),
        },
        Err(_) => fen.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Play SAN moves from the standard start and return every after-position FEN plus the final.
    fn play(sans: &[&str]) -> (Vec<String>, Chess) {
        let mut position = Chess::default();
        let mut fens = Vec::new();
        for san in sans {
            let san = San::from_ascii(san.as_bytes()).expect("test SAN parses");
            let mv = san.to_move(&position).expect("test move is legal");
            position = position.play(mv).expect("test move plays");
            fens.push(Fen::from_position(&position, EnPassantMode::Legal).to_string());
        }
        (fens, position)
    }

    #[test]
    fn bundled_book_is_the_full_data_set() {
        let book = OpeningBook::bundled();
        // The data set has one line per named opening, a little under four thousand of them.
        assert!(book.len() > 3000, "book has only {} entries", book.len());
        assert!(!book.is_empty());
    }

    #[test]
    fn sicilian_is_recognised_after_one_move() {
        let (fens, _) = play(&["e4", "c5"]);
        let opening = OpeningBook::bundled().lookup(&fens[1]).expect("in book");
        assert_eq!(opening.eco.as_deref(), Some("B20"));
        assert_eq!(opening.name, "Sicilian Defense");
        assert_eq!(opening.book_plies, Some(2));
    }

    #[test]
    fn book_moves_deeper_into_a_line() {
        // Every ply of the Ruy Lopez is a named position.
        let (fens, _) = play(&["e4", "e5", "Nf3", "Nc6", "Bb5", "a6"]);
        let book = OpeningBook::bundled();
        assert!(fens.iter().all(|fen| book.contains(fen)));
        let opening = book.lookup(&fens[5]).expect("Morphy Defense is named");
        assert_eq!(opening.name, "Ruy Lopez: Morphy Defense");
        assert_eq!(opening.eco.as_deref(), Some("C70"));
        assert_eq!(opening.book_plies, Some(6));
        assert_eq!(book.lookup(&fens[0]).unwrap().name, "King's Pawn Game");
        assert_eq!(book.lookup(&fens[4]).unwrap().name, "Ruy Lopez");
    }

    #[test]
    fn an_unnamed_position_is_not_in_the_book() {
        let (fens, _) = play(&["a3", "h6", "h3", "a6", "a4", "h5"]);
        let book = OpeningBook::bundled();
        assert!(book.lookup(&fens[5]).is_none());
        assert!(!book.contains(&fens[5]));
    }

    #[test]
    fn book_depth_counts_the_leading_book_plies() {
        let book = OpeningBook::bundled();
        let (fens, _) = play(&["e4", "e5", "Nf3", "Nc6", "Bb5", "a6"]);
        assert_eq!(book.book_plies(&fens), 6);
        assert_eq!(book.first_deviation(&fens), None);

        // 1.e4, 1...c5 and 2.a3 (Mengarini) are named; 2...h6 is not.
        let (fens, _) = play(&["e4", "c5", "a3", "h6", "h3", "a6"]);
        assert_eq!(book.book_plies(&fens), 3);
        assert_eq!(book.first_deviation(&fens), Some(4));
    }

    #[test]
    fn book_depth_stops_where_the_data_has_no_name() {
        // The Najdorf reaches B90 after 5...a6, but the position after 4.Nxd4 is unnamed in the
        // data set, so a straight book run by position ends at ply 6. This is the documented
        // behaviour of "book depth" (consecutive named positions from the start), not a bug.
        let book = OpeningBook::bundled();
        let (fens, _) = play(&[
            "e4", "c5", "Nf3", "d6", "d4", "cxd4", "Nxd4", "Nf6", "Nc3", "a6",
        ]);
        assert_eq!(book.book_plies(&fens), 6);
        assert_eq!(book.first_deviation(&fens), Some(7));
        let opening = book.lookup(&fens[9]).expect("Najdorf is named");
        assert_eq!(opening.eco.as_deref(), Some("B90"));
        assert_eq!(opening.name, "Sicilian Defense: Najdorf Variation");
    }

    #[test]
    fn a_bogus_en_passant_field_still_matches() {
        // After 1.e4 no pawn can capture on e3, so the book key has "-"; the FEN below claims e3,
        // which some exporters do. The three-field fallback must still find the opening.
        let fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1";
        assert!(OpeningBook::bundled().contains(fen));
        assert!(OpeningBook::bundled().contains(&normalize_fen(fen)));
    }

    #[test]
    fn keys_use_the_en_passant_only_when_legal() {
        // After 1.e4 e5 2.e5? no: use 1.e4 a6 2.e5 d5, where d6xe5 is legal, so the ep square is
        // recorded; after 1.e4 alone it is not.
        let (fens, _) = play(&["e4"]);
        let key = epd_key(&fens[0], 4).unwrap();
        assert!(key.ends_with(" -"), "{key}");

        let (fens, _) = play(&["e4", "a6", "e5", "d5"]);
        let key = epd_key(&fens[3], 4).unwrap();
        assert!(key.ends_with(" d6"), "{key}");
        assert_eq!(keys_of(&parse(&fens[3])).0, key);
    }

    fn parse(fen: &str) -> Chess {
        Chess::from_setup(
            Fen::from_ascii(fen.as_bytes()).unwrap().into_setup(),
            CastlingMode::Standard,
        )
        .unwrap()
    }

    #[test]
    fn epd_keys_take_the_first_fields() {
        let fen = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";
        assert_eq!(
            epd_key(fen, 4).unwrap(),
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -"
        );
        assert_eq!(
            epd_key(fen, 3).unwrap(),
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq"
        );
        assert_eq!(epd_key("8/8/8/8/8/8/8/8 w", 4), None);
    }

    /// Every row of the bundled data set must be findable at the position its PGN reaches, with
    /// its own ply count, except lines that end the game (Fool's Mate and the Sea-Cadet Mate).
    #[test]
    fn every_data_set_row_is_found_at_its_own_position() {
        let book = OpeningBook::bundled();
        let mut rows = 0;
        let mut game_over = 0;
        for source in VOLUMES {
            for line in source.lines().skip(1) {
                let mut fields = line.split('\t');
                let (Some(_eco), Some(name), Some(pgn)) =
                    (fields.next(), fields.next(), fields.next())
                else {
                    continue;
                };
                rows += 1;
                let mut position = Chess::default();
                let mut plies = 0u16;
                for token in pgn.split_whitespace().filter(|token| !token.contains('.')) {
                    let san = San::from_ascii(token.as_bytes()).expect("data set SAN parses");
                    let mv = san.to_move(&position).expect("data set move is legal");
                    position = position.play(mv).expect("data set move plays");
                    plies += 1;
                }
                if position.is_game_over() {
                    game_over += 1;
                    continue;
                }
                let fen = Fen::from_position(&position, EnPassantMode::Legal).to_string();
                let found = book
                    .lookup(&fen)
                    .unwrap_or_else(|| panic!("{name} ({pgn}) is not in the book"));
                // Transpositions share a key and the first row wins, so only the depth of the
                // row's own position is compared when the names agree.
                if found.name == name {
                    assert_eq!(found.book_plies, Some(plies), "{name} ({pgn})");
                }
            }
        }
        assert!(rows > 3800, "only {rows} rows read");
        assert_eq!(
            game_over, 2,
            "Fool's Mate and the Sea-Cadet Mate end the game"
        );
        assert_eq!(book.len(), rows - game_over);
    }

    #[test]
    fn castling_lines_are_indexed_after_the_castle() {
        let book = OpeningBook::bundled();
        let (fens, _) = play(&["e4", "e5", "Nf3", "Nc6", "Bb5", "Nf6", "O-O"]);
        let berlin = book.lookup(&fens[6]).expect("4.O-O Berlin is named");
        assert_eq!(berlin.name, "Ruy Lopez: Berlin Defense");
        assert_eq!(berlin.book_plies, Some(7));
        // Without the castles this position used to be mis-named "Wahls Defense".
        let (fens, _) = play(&["Nf3", "Nf6", "g3", "g6", "Bg2", "Bg7", "d3", "d5"]);
        assert_ne!(
            book.lookup(&fens[7]).map(|o| o.name.as_str()),
            Some("King's Indian Attack: Wahls Defense")
        );
        assert!(is_move_token("O-O") && is_move_token("O-O-O"));
        assert!(!is_move_token("1-0") && !is_move_token("1/2-1/2") && !is_move_token("12..."));
    }

    #[test]
    fn pgn_move_numbers_are_skipped() {
        assert_eq!(pgn_plies("1. e4 c5 2. Nf3"), Some(3));
        assert_eq!(pgn_plies("1... e5"), Some(1));
        assert_eq!(pgn_plies(""), None);
    }

    #[test]
    fn game_classification_uses_the_deepest_position_not_a_contiguous_move_run() {
        let (fens, _) = play(&[
            "e4", "c5", "Nf3", "d6", "d4", "cxd4", "Nxd4", "Nf6", "Nc3", "a6",
        ]);
        let moves: Vec<openply_core::MoveRecord> = fens
            .into_iter()
            .enumerate()
            .map(|(index, fen_after)| openply_core::MoveRecord {
                ply: index as u16 + 1,
                san: String::new(),
                uci: String::new(),
                fen_after,
                clock_ms: None,
                think_ms: None,
            })
            .collect();
        let opening = OpeningBook::bundled()
            .classify(openply_core::START_FEN, &moves)
            .expect("the Najdorf position names the game despite the earlier unnamed position");
        assert_eq!(opening.eco.as_deref(), Some("B90"));
        assert_eq!(opening.name, "Sicilian Defense: Najdorf Variation");
        assert_eq!(opening.family, "Sicilian Defense");
        assert_eq!(opening.variation.as_deref(), Some("Najdorf Variation"));
        assert_eq!(opening.book_plies, Some(10));
        assert_eq!(opening.book_version.as_deref(), Some(OPENING_BOOK_VERSION));
    }

    #[test]
    fn game_classification_is_move_order_independent() {
        let moves_for = |sans: &[&str]| {
            let (fens, _) = play(sans);
            fens.into_iter()
                .enumerate()
                .map(|(index, fen_after)| openply_core::MoveRecord {
                    ply: index as u16 + 1,
                    san: String::new(),
                    uci: String::new(),
                    fen_after,
                    clock_ms: None,
                    think_ms: None,
                })
                .collect::<Vec<_>>()
        };
        let direct = moves_for(&["e4", "e5", "Nf3", "Nc6", "Bb5", "a6"]);
        let transposed = moves_for(&["Nf3", "e5", "e4", "Nc6", "Bb5", "a6"]);
        let a = OpeningBook::bundled()
            .classify(openply_core::START_FEN, &direct)
            .unwrap();
        let b = OpeningBook::bundled()
            .classify(openply_core::START_FEN, &transposed)
            .unwrap();
        assert_eq!(a, b);
        assert_eq!(a.name, "Ruy Lopez: Morphy Defense");
        assert_eq!(a.book_plies, Some(6));
    }
}
