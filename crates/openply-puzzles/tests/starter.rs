use openply_puzzles::csv::solver_start;
use openply_puzzles::model::PuzzleSource;
use openply_puzzles::starter::{select_starter_set, starter_puzzles};

#[test]
fn starter_selection_is_deterministic_and_deduplicated() {
    let mut puzzles = starter_puzzles()
        .unwrap()
        .into_iter()
        .take(80)
        .collect::<Vec<_>>();
    let selected = select_starter_set(&puzzles, 24);
    puzzles.reverse();
    let again = select_starter_set(&puzzles, 24);
    let ids = selected.iter().map(|p| p.id.as_str()).collect::<Vec<_>>();
    let again_ids = again.iter().map(|p| p.id.as_str()).collect::<Vec<_>>();
    assert_eq!(ids, again_ids);
    assert_eq!(selected.len(), 24);
    let mut unique = ids.clone();
    unique.sort_unstable();
    unique.dedup();
    assert_eq!(unique.len(), 24);
}

#[test]
fn the_bundled_starter_set_is_300_legal_puzzles_across_ratings_and_themes() {
    let puzzles = starter_puzzles().unwrap();
    assert_eq!(puzzles.len(), 300);
    assert!(
        puzzles
            .iter()
            .all(|p| p.source == PuzzleSource::LichessStarter)
    );
    for puzzle in &puzzles {
        solver_start(puzzle).unwrap_or_else(|error| panic!("{}: {error}", puzzle.id));
    }
    for (low, high) in [
        (0, 1199),
        (1200, 1499),
        (1500, 1799),
        (1800, 2199),
        (2200, 10_000),
    ] {
        assert!(
            puzzles.iter().any(|p| (low..=high).contains(&p.rating)),
            "missing rating band {low}-{high}"
        );
    }
    for theme in [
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
    ] {
        assert!(
            puzzles
                .iter()
                .any(|p| p.themes.iter().any(|candidate| candidate == theme)),
            "missing theme {theme}"
        );
    }
}
