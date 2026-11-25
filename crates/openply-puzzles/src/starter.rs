use std::collections::HashSet;

use crate::csv::{CsvError, parse_lichess_csv};
use crate::model::{Puzzle, PuzzleSource};

pub const STARTER_COUNT: usize = 300;
pub const STARTER_CSV: &str = include_str!("../data/lichess-starter.csv");
const THEMES: [&str; 12] = [
    "mateIn1",
    "mateIn2",
    "fork",
    "pin",
    "skewer",
    "hangingPiece",
    "backRankMate",
    "discoveredAttack",
    "deflection",
    "trappedPiece",
    "endgame",
    "opening",
];
const BANDS: [(i32, i32); 5] = [
    (0, 1199),
    (1200, 1499),
    (1500, 1799),
    (1800, 2199),
    (2200, 10_000),
];

/// Parse the bundled CC0 rows and mark them separately from a later full-database import.
pub fn starter_puzzles() -> Result<Vec<Puzzle>, CsvError> {
    let mut parsed = parse_lichess_csv(STARTER_CSV)?;
    if !parsed.errors.is_empty() {
        return Err(CsvError::Malformed(format!(
            "bundled starter set has {} invalid rows",
            parsed.errors.len()
        )));
    }
    if parsed.puzzles.len() != STARTER_COUNT {
        return Err(CsvError::Malformed(format!(
            "bundled starter set has {} puzzles, expected {STARTER_COUNT}",
            parsed.puzzles.len()
        )));
    }
    for puzzle in &mut parsed.puzzles {
        puzzle.source = PuzzleSource::LichessStarter;
    }
    Ok(parsed.puzzles)
}

/// Deterministic, rating/theme-stratified selection used by starter-set tooling and tests.
pub fn select_starter_set(input: &[Puzzle], count: usize) -> Vec<Puzzle> {
    if count == 0 {
        return Vec::new();
    }
    let per_pair = count.div_ceil(THEMES.len() * BANDS.len()).max(1);
    let mut selected = Vec::new();
    let mut seen = HashSet::new();
    for theme in THEMES {
        for (low, high) in BANDS {
            let mut candidates = input
                .iter()
                .filter(|puzzle| {
                    (low..=high).contains(&puzzle.rating)
                        && puzzle.themes.iter().any(|candidate| candidate == theme)
                })
                .collect::<Vec<_>>();
            candidates.sort_by_key(|puzzle| (stable_hash(&puzzle.id), puzzle.id.as_str()));
            for puzzle in candidates.into_iter().take(per_pair) {
                if seen.insert(puzzle.id.clone()) {
                    selected.push(puzzle.clone());
                }
            }
        }
    }
    if selected.len() < count {
        let mut remainder = input.iter().collect::<Vec<_>>();
        remainder.sort_by_key(|puzzle| (stable_hash(&puzzle.id), puzzle.id.as_str()));
        for puzzle in remainder {
            if seen.insert(puzzle.id.clone()) {
                selected.push(puzzle.clone());
            }
            if selected.len() == count {
                break;
            }
        }
    }
    selected.truncate(count);
    selected.sort_by_key(|puzzle| (puzzle.rating, stable_hash(&puzzle.id), puzzle.id.clone()));
    selected
}

/// Stable FNV-1a, unlike a randomly seeded process hasher.
fn stable_hash(id: &str) -> u64 {
    id.bytes().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
}
