//! Opening book: the CC0 `lichess-org/chess-openings` dataset and OpenPly's selected
//! continuations, compiled into an index of positions and their recorded next moves.
//!
//! Provenance: the five ECO-volume files `a.tsv` .. `e.tsv` from
//! <https://github.com/lichess-org/chess-openings> at commit
//! `48a8c0e733facfdc9a3723fe882e51ec28014074` (2026-11-20), together with the repository's
//! `COPYING.txt` (CC0 1.0 Universal) and `README.md` in the same directory. The data set is in the
//! public domain; CC0 covers whatever the curation effort earns.
//!
//! Positions are keyed by EPD — the first four FEN fields, board, side to move, castling rights and
//! en passant square — built the way the data set documents it: "en passant field only if legal"
//! (`shakmaty`'s [`EnPassantMode::Legal`]).
//!
//! On a miss, an en passant square recorded by a FEN producer is normalized. A legal en passant
//! capture remains part of the key so distinct positions keep distinct continuations.
//!
//! Several named lines can end in the same position (transpositions). The first entry in file order
//! wins, and the data set's own advice is to play moves *backwards* to find the most specific name;
//! that walk is the caller's job (the import lane names the game), because `lookup` answers for one
//! position, not for a game.

use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use openply_core::{MoveRecord, Opening};
use serde::Serialize;
use shakmaty::fen::{Epd, Fen};
use shakmaty::san::{San, SanPlus};
use shakmaty::{CastlingMode, Chess, EnPassantMode, FromSetup, Position};

const VOLUME_A: &str = include_str!("../data/openings/a.tsv");
const VOLUME_B: &str = include_str!("../data/openings/b.tsv");
const VOLUME_C: &str = include_str!("../data/openings/c.tsv");
const VOLUME_D: &str = include_str!("../data/openings/d.tsv");
const VOLUME_E: &str = include_str!("../data/openings/e.tsv");

/// The five ECO volumes, in the order they are indexed (lower volumes win key collisions).
const VOLUMES: [&str; 5] = [VOLUME_A, VOLUME_B, VOLUME_C, VOLUME_D, VOLUME_E];
const CONTINUATIONS: &str = include_str!("../data/openings/continuations.pgn");
/// The standard start position, as an EPD key.
const START_KEY: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -";
/// Positions tournament games often reach beyond those lines. They count as book for grading only.
const MASTER_POSITIONS: &str = include_str!("../data/openings/master-book.txt");
/// Where Chess.com's Game Review disagrees with both about what is still book.
const GRADING_CORRECTIONS: &str = include_str!("../data/openings/grading-book.txt");

/// Revision stored with every game classification. Reopening an archive with an older or missing
/// value reclassifies its games from their stored positions.
///
pub const OPENING_BOOK_VERSION: &str =
    "lichess-chess-openings-48a8c0e733facfdc9a3723fe882e51ec28014074-3";

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BookMove {
    pub san: String,
    pub uci: String,
}

#[derive(Default)]
struct BookPosition {
    reached: bool,
    named: Option<usize>,
    inherited: Option<usize>,
    next: Vec<BookMove>,
}

struct BookLine {
    steps: Vec<(String, BookMove)>,
    end: String,
}

pub struct OpeningBook {
    positions: HashMap<String, BookPosition>,
    openings: Vec<Opening>,
    graded_as_book: HashSet<&'static str>,
    graded_out_of_book: HashSet<&'static str>,
}

impl OpeningBook {
    /// The bundled book (built once, cached).
    pub fn bundled() -> &'static OpeningBook {
        static BOOK: OnceLock<OpeningBook> = OnceLock::new();
        BOOK.get_or_init(|| {
            let mut book = OpeningBook::build(&VOLUMES, CONTINUATIONS);
            book.graded_as_book
                .extend(MASTER_POSITIONS.lines().filter(|row| !row.starts_with('#')));
            for row in GRADING_CORRECTIONS.lines() {
                if let Some(key) = row.strip_prefix('+') {
                    book.graded_as_book.insert(key);
                } else if let Some(key) = row.strip_prefix('-')
                    && !book.graded_as_book.remove(key)
                {
                    book.graded_out_of_book.insert(key);
                }
            }
            book
        })
    }

    /// Opening for a position (EPD key: first four FEN fields), if it is a named book position.
    pub fn lookup(&self, fen: &str) -> Option<&Opening> {
        self.openings.get(self.position(fen)?.named?)
    }

    /// Whether the position after a move is still in the book.
    pub fn contains(&self, fen: &str) -> bool {
        self.position(fen).is_some_and(|position| position.reached)
    }

    /// Whether this position belongs to the book moves are graded against. A move is `Book` when the
    /// positions before and after it both do, so a game that transposes back into the opening is in
    /// book again from its second move there, as in Chess.com's reviews.
    ///
    /// The opening data exists to name openings; [`contains`](Self::contains) answers for that, for
    /// the explorer and for the end of the opening phase. Grading asks what Chess.com's review
    /// calls Book, which reaches further than the named lines: positions that tournament games often
    /// reach count too, and the ones where a review is known to differ are corrected first. The
    /// start position belongs to it, though no line has to reach it.
    pub fn grades_as_book(&self, fen: &str) -> bool {
        let Some(key) = epd_key(fen) else {
            return false;
        };
        // The corrections use the same "en passant only if legal" keys as the opening data.
        let normalized = (!key.ends_with(" -"))
            .then(|| epd_key(&normalize_fen(fen)))
            .flatten();
        let key = normalized.as_deref().unwrap_or(&key);
        !self.graded_out_of_book.contains(key)
            && (key == START_KEY || self.graded_as_book.contains(key) || self.contains(fen))
    }

    /// Recorded next moves at this position, including through transpositions.
    pub fn continuations(&self, fen: &str) -> &[BookMove] {
        self.position(fen).map_or(&[], |position| &position.next)
    }

    fn position(&self, fen: &str) -> Option<&BookPosition> {
        let key = epd_key(fen)?;
        self.positions.get(&key).or_else(|| {
            if key.ends_with(" -") {
                return None;
            }
            self.positions.get(&epd_key(&normalize_fen(fen))?)
        })
    }

    /// Name a game by its deepest named position, even after a transposition back into the
    /// book. Report the consecutive book depth from the start of the game.
    pub fn classify(&self, initial_fen: &str, moves: &[MoveRecord]) -> Option<Opening> {
        let mut opening = moves
            .iter()
            .rev()
            .find_map(|mv| self.lookup(&mv.fen_after))
            .cloned()
            .or_else(|| self.at(initial_fen))?;
        let depth = moves
            .iter()
            .take_while(|mv| self.contains(&mv.fen_after))
            .count();
        opening.book_plies = Some(u16::try_from(depth).unwrap_or(u16::MAX));
        Some(opening)
    }

    /// Opening at one review position, with the most recent named ancestor for unnamed steps.
    /// The returned `book_plies` is the named position's depth in its representative line.
    pub fn at(&self, fen: &str) -> Option<Opening> {
        let position = self.position(fen)?;
        self.openings
            .get(position.named.or(position.inherited)?)
            .cloned()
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

    /// First ply (1-based) whose after-position is outside the book, if any.
    pub fn first_deviation(&self, after_fens: &[String]) -> Option<u16> {
        after_fens
            .iter()
            .position(|fen| !self.contains(fen))
            .map(|index| index as u16 + 1)
    }

    fn build(sources: &[&str], continuations: &str) -> OpeningBook {
        let mut book = OpeningBook {
            positions: HashMap::new(),
            openings: Vec::new(),
            graded_as_book: HashSet::new(),
            graded_out_of_book: HashSet::new(),
        };
        let mut lines = Vec::new();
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
                let Some(line) = play_pgn(&start, pgn) else {
                    continue;
                };
                let plies = u16::try_from(line.steps.len()).expect("opening line fits in u16");
                let opening = Opening::new(Some(eco.to_string()), name.to_string(), Some(plies))
                    .with_book_version(OPENING_BOOK_VERSION);
                let index = book.openings.len();
                book.openings.push(opening);
                book.positions
                    .entry(line.end.clone())
                    .or_default()
                    .named
                    .get_or_insert(index);
                lines.push(line);
            }
        }
        lines.extend(continuation_rows(continuations).filter_map(|pgn| play_pgn(&start, pgn)));
        for line in lines {
            let mut last_named = None;
            for (ply, (key, next)) in line.steps.into_iter().enumerate() {
                let position = book.positions.entry(key).or_default();
                if ply > 0 {
                    position.reached = true;
                }
                last_named = position.named.or(last_named);
                position.inherited = position.inherited.or(last_named);
                if !position.next.iter().any(|entry| entry.uci == next.uci) {
                    position.next.push(next);
                }
            }
            let position = book.positions.entry(line.end).or_default();
            position.reached = true;
            position.inherited = position.inherited.or(last_named);
        }
        for position in book.positions.values_mut() {
            position.next.sort_unstable_by(|a, b| a.san.cmp(&b.san));
        }
        book
    }
}

fn continuation_rows(source: &str) -> impl Iterator<Item = &str> {
    source
        .lines()
        .map(str::trim)
        .filter(|row| !row.is_empty() && !row.starts_with('#'))
}

/// Replay the whole line before indexing it, so invalid rows cannot leave partial entries.
fn play_pgn(start: &Chess, pgn: &str) -> Option<BookLine> {
    let mut position = start.clone();
    let mut steps = Vec::new();
    for token in pgn.split_whitespace() {
        if !is_move_token(token) {
            continue;
        }
        let san = San::from_ascii(token.as_bytes()).ok()?;
        let mv = san.to_move(&position).ok()?;
        steps.push((
            key_of(&position),
            BookMove {
                san: SanPlus::from_move(position.clone(), mv).to_string(),
                uci: mv.to_uci(CastlingMode::Standard).to_string(),
            },
        ));
        position = position.play(mv).ok()?;
        if position.is_game_over() {
            // A line that ends the game is not an opening position.
            return None;
        }
    }
    (!steps.is_empty()).then(|| BookLine {
        steps,
        end: key_of(&position),
    })
}

/// Whether a PGN token is a move. Move numbers ("1.", "12...") and game results ("1-0", "0-1",
/// "1/2-1/2", "*") are not; castling ("O-O", "O-O-O", also written with zeros) is.
fn is_move_token(token: &str) -> bool {
    !(token.contains('.') || matches!(token, "1-0" | "0-1" | "1/2-1/2" | "*"))
}

fn key_of(position: &Chess) -> String {
    Epd::from_position(position, EnPassantMode::Legal).to_string()
}

fn epd_key(fen: &str) -> Option<String> {
    let mut fields = fen.split_whitespace();
    let (board, turn, castling, ep) = (
        fields.next()?,
        fields.next()?,
        fields.next()?,
        fields.next()?,
    );
    Some(format!("{board} {turn} {castling} {ep}"))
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
    fn book_depth_crosses_unnamed_positions_in_the_najdorf() {
        let book = OpeningBook::bundled();
        let (fens, _) = play(&[
            "e4", "c5", "Nf3", "d6", "d4", "cxd4", "Nxd4", "Nf6", "Nc3", "a6",
        ]);
        assert!(book.lookup(&fens[6]).is_none());
        assert!(book.at(&fens[6]).is_some());
        assert_eq!(book.book_plies(&fens), 10);
        assert_eq!(book.first_deviation(&fens), None);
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
    fn grading_corrections_are_legal_positions_that_change_the_answer() {
        let book = OpeningBook::bundled();
        assert!(book.graded_as_book.len() > 20_000 && book.graded_out_of_book.len() > 50);
        for key in &book.graded_as_book {
            let fen = format!("{key} 0 1");
            assert_eq!(epd_key(&normalize_fen(&fen)).as_deref(), Some(*key));
            assert!(!book.contains(&fen) && book.grades_as_book(&fen), "{key}");
        }
        for key in &book.graded_out_of_book {
            let fen = format!("{key} 0 1");
            assert!(book.contains(&fen) && !book.grades_as_book(&fen), "{key}");
        }
    }

    #[test]
    fn grading_ignores_a_bogus_en_passant_field() {
        let book = OpeningBook::bundled();
        let key = book
            .graded_out_of_book
            .iter()
            .find(|key| key.contains("/4P3/") && key.contains(" b ") && key.ends_with(" -"))
            .expect("a corrected position with a pawn on e4");
        assert!(!book.grades_as_book(&format!("{} e3 0 1", key.trim_end_matches(" -"))));
        assert!(book.grades_as_book("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1"));
        assert!(!book.grades_as_book("not a position"));
        assert!(book.grades_as_book(openply_core::START_FEN));
    }

    #[test]
    fn keys_use_the_en_passant_only_when_legal() {
        // After 1.e4 e5 2.e5? no: use 1.e4 a6 2.e5 d5, where d6xe5 is legal, so the ep square is
        // recorded; after 1.e4 alone it is not.
        let (fens, _) = play(&["e4"]);
        let key = epd_key(&fens[0]).unwrap();
        assert!(key.ends_with(" -"), "{key}");

        let (fens, _) = play(&["e4", "a6", "e5", "d5"]);
        let key = epd_key(&fens[3]).unwrap();
        assert!(key.ends_with(" d6"), "{key}");
        assert_eq!(key_of(&parse(&fens[3])), key);
        let book = OpeningBook::build(&[], "1. e4 a6 2. e5 d5 3. exd6");
        assert!(
            book.continuations(&fens[3])
                .iter()
                .any(|mv| mv.uci == "e5d6")
        );
        let without_ep = fens[3].replace(" d6 ", " - ");
        assert!(book.continuations(&without_ep).is_empty());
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
            epd_key(fen).unwrap(),
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -"
        );
        assert_eq!(epd_key("8/8/8/8/8/8/8/8 w"), None);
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
                for token in pgn.split_whitespace().filter(|token| is_move_token(token)) {
                    let san = San::from_ascii(token.as_bytes()).expect("data set SAN parses");
                    let mv = san.to_move(&position).expect("data set move is legal");
                    if !pgn.ends_with('#') {
                        assert!(
                            book.continuations(&key_of(&position)).iter().any(|next| {
                                next.uci == mv.to_uci(CastlingMode::Standard).to_string()
                            }),
                            "missing move {token} in {name} ({pgn})"
                        );
                    }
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
        let start = Chess::default();
        assert_eq!(play_pgn(&start, "1. e4 c5 2. Nf3").unwrap().steps.len(), 3);
        assert!(play_pgn(&start, "").is_none());
    }

    #[test]
    fn game_classification_can_name_a_position_after_a_move_order_deviation() {
        let (fens, _) = play(&[
            "e4", "c5", "Nf3", "a6", "d4", "cxd4", "Nxd4", "Nf6", "Nc3", "d6",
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
            .expect("the Najdorf position names the game after the move order deviation");
        assert_eq!(opening.eco.as_deref(), Some("B90"));
        assert_eq!(opening.name, "Sicilian Defense: Najdorf Variation");
        assert_eq!(opening.family, "Sicilian Defense");
        assert_eq!(opening.variation.as_deref(), Some("Najdorf Variation"));
        assert!(opening.book_plies.unwrap() < 10);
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
        assert_eq!(a.name, b.name);
        assert_eq!(a.name, "Ruy Lopez: Morphy Defense");
        assert_eq!(a.book_plies, Some(6));
    }

    #[test]
    fn supplemental_lines_extend_the_bundled_book() {
        let book = OpeningBook::bundled();
        let upstream = OpeningBook::build(&VOLUMES, "");
        for pgn in continuation_rows(CONTINUATIONS) {
            let line =
                play_pgn(&Chess::default(), pgn).unwrap_or_else(|| panic!("invalid line: {pgn}"));
            assert!(line.steps.len() >= 22, "{pgn}");
            assert!(book.contains(&line.end), "{pgn}");
            assert!(!upstream.contains(&line.end), "already covered: {pgn}");
            for (key, mv) in line.steps {
                assert!(book.continuations(&key).contains(&mv), "{pgn}");
            }
        }
        let (fens, _) = play(&[
            "e4", "c5", "Nf3", "d6", "d4", "cxd4", "Nxd4", "Nf6", "Nc3", "a6",
        ]);
        let choices = book.continuations(&fens[9]);
        for san in ["Be2", "Be3", "Bg5"] {
            assert_eq!(choices.iter().filter(|mv| mv.san == san).count(), 1);
        }
    }
}
