use openply_puzzles::model::{PuzzleQuery, PuzzleSource};
use openply_puzzles::starter::starter_puzzles;
use openply_puzzles::store::PuzzleStore;

const DAY: i64 = 86_400_000;

fn puzzle(index: usize) -> openply_puzzles::model::Puzzle {
    starter_puzzles().unwrap().remove(index)
}

#[test]
fn imports_queries_and_deduplicates_puzzles() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    let puzzle = puzzle(40);
    let theme = puzzle.themes[0].clone();
    assert_eq!(
        store
            .import_puzzles(std::slice::from_ref(&puzzle))
            .unwrap()
            .inserted,
        1
    );
    assert_eq!(
        store
            .import_puzzles(std::slice::from_ref(&puzzle))
            .unwrap()
            .duplicates,
        1
    );

    let found = store
        .list(&PuzzleQuery {
            theme: Some(theme),
            ..PuzzleQuery::default()
        })
        .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, puzzle.id);
    assert_eq!(store.get(&puzzle.id).unwrap().unwrap(), puzzle);
    assert_eq!(store.counts().unwrap().total, 1);
}

#[test]
fn attempts_update_glicko_history_theme_rates_and_the_review_schedule() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    let mut puzzle = puzzle(80);
    puzzle.id = "game:fixture:8".into();
    puzzle.source = PuzzleSource::Game;
    store.import_puzzles(std::slice::from_ref(&puzzle)).unwrap();

    let mut due_query = PuzzleQuery {
        source: Some(PuzzleSource::Game),
        due_before: Some(1_000),
        ..PuzzleQuery::default()
    };
    assert!(store.list(&due_query).unwrap().is_empty());
    due_query.include_unseen = true;
    assert_eq!(store.list(&due_query).unwrap(), vec![puzzle.clone()]);

    let first = store
        .record_attempt(&puzzle.id, false, 1_000, "mistakes")
        .unwrap();
    assert!(first.rating.rating < 1500.0);
    assert_eq!(first.due_at, Some(1_000 + DAY));
    assert!(store.list(&due_query).unwrap().is_empty());
    let second = store
        .record_attempt(&puzzle.id, false, 2_000, "mistakes")
        .unwrap();
    assert_eq!(second.due_at, Some(2_000 + 3 * DAY));
    let due = store
        .list(&PuzzleQuery {
            source: Some(PuzzleSource::Game),
            due_before: Some(2_000 + 3 * DAY),
            ..PuzzleQuery::default()
        })
        .unwrap();
    assert_eq!(due.len(), 1);
    let third = store
        .record_attempt(&puzzle.id, true, 3_000, "mistakes")
        .unwrap();
    assert_eq!(third.due_at, Some(3_000 + 21 * DAY));

    let history = store.history(10).unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(history[0].played_at, 3_000);
    assert!(history[0].solved);
    let rates = store.theme_rates().unwrap();
    assert_eq!(rates[0].attempts, 3);
    assert_eq!(rates[0].solved, 1);
    assert_eq!(store.stats().unwrap().current_streak, 1);
}

#[test]
fn daily_is_deterministic_and_full_database_removal_keeps_the_starter() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    assert_eq!(store.ensure_starter().unwrap(), 300);
    let a = store.daily("2026-11-25").unwrap().unwrap();
    let b = store.daily("2026-11-25").unwrap().unwrap();
    assert_eq!(a.id, b.id);

    let mut downloaded = puzzle(1);
    downloaded.id = "downloaded-only".into();
    downloaded.source = PuzzleSource::Lichess;
    store.import_puzzles(&[downloaded]).unwrap();
    assert_eq!(store.remove_downloaded().unwrap(), 1);
    assert_eq!(store.counts().unwrap().starter, 300);
    assert_eq!(store.counts().unwrap().downloaded, 0);
}

#[test]
fn exact_lookup_and_spaced_recall_for_starter_misses() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    let puzzles = starter_puzzles().unwrap();
    store.import_puzzles(&puzzles).unwrap();
    let id = &puzzles.last().unwrap().id;
    let mut query = PuzzleQuery {
        id: Some(id.clone()),
        limit: 1,
        ..PuzzleQuery::default()
    };
    assert_eq!(&store.list(&query).unwrap()[0].id, id);
    let miss = store.record_attempt(id, false, 0, "today").unwrap();
    assert_eq!(miss.due_at, Some(DAY));
    query.unscheduled = true;
    assert!(store.list(&query).unwrap().is_empty());
    query.unscheduled = false;
    query.due_before = Some(DAY - 1);
    assert!(store.list(&query).unwrap().is_empty());
    query.due_before = Some(DAY);
    assert_eq!(store.list(&query).unwrap().len(), 1);
    store.record_attempt(id, true, DAY, "today").unwrap();
    assert!(store.list(&query).unwrap().is_empty());
}
