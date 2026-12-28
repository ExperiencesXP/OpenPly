use openply_puzzles::model::{MissDelay, PuzzleQuery, PuzzleSource};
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
        .record_attempt(
            &puzzle.id,
            false,
            1_000,
            "mistakes",
            true,
            MissDelay::default(),
        )
        .unwrap();
    assert!(first.rating.rating < 1500.0);
    assert_eq!(first.due_at, Some(1_000 + DAY));
    assert!(store.list(&due_query).unwrap().is_empty());
    let second = store
        .record_attempt(
            &puzzle.id,
            false,
            2_000,
            "mistakes",
            true,
            MissDelay::default(),
        )
        .unwrap();
    assert_eq!(second.due_at, Some(2_000 + DAY));
    let due = store
        .list(&PuzzleQuery {
            source: Some(PuzzleSource::Game),
            due_before: Some(2_000 + DAY),
            ..PuzzleQuery::default()
        })
        .unwrap();
    assert_eq!(due.len(), 1);
    let third = store
        .record_attempt(
            &puzzle.id,
            true,
            3_000,
            "mistakes",
            true,
            MissDelay::default(),
        )
        .unwrap();
    assert_eq!(third.due_at, Some(3_000 + 21 * DAY));

    let history = store.history(10, false).unwrap();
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
    let miss = store
        .record_attempt(id, false, 0, "today", true, MissDelay::default())
        .unwrap();
    assert_eq!(miss.due_at, Some(DAY));
    query.unscheduled = true;
    assert!(store.list(&query).unwrap().is_empty());
    query.unscheduled = false;
    query.due_before = Some(DAY - 1);
    assert!(store.list(&query).unwrap().is_empty());
    query.due_before = Some(DAY);
    assert_eq!(store.list(&query).unwrap().len(), 1);
    store
        .record_attempt(id, true, DAY, "today", true, MissDelay::default())
        .unwrap();
    assert!(store.list(&query).unwrap().is_empty());
}

#[test]
fn every_miss_waits_the_chosen_days_whatever_the_speed_or_earlier_misses() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    let puzzle = puzzle(80);
    store.import_puzzles(std::slice::from_ref(&puzzle)).unwrap();
    let miss = |at: i64, delay| {
        let outcome = store.record_attempt(&puzzle.id, false, at, "themes", false, delay);
        outcome.unwrap().due_at.unwrap() - at
    };
    let two = MissDelay::new(2, None).unwrap();
    for at in 0..6 {
        assert_eq!(miss(at, two), 2 * DAY);
    }
    let range = MissDelay::new(2, Some(4)).unwrap();
    let mut seen: Vec<i64> = (100..160).map(|at| miss(at, range) / DAY).collect();
    seen.sort_unstable();
    seen.dedup();
    assert_eq!(seen, [2, 3, 4], "both ends and the day between are used");
    // The setting is about misses: a solved public puzzle still retires.
    let solved = store
        .record_attempt(&puzzle.id, true, 200, "themes", false, range)
        .unwrap();
    assert_eq!(solved.due_at, None);
}

#[test]
fn a_miss_delay_is_whole_days_within_a_year_and_in_order() {
    let read = |json: &str| serde_json::from_str::<MissDelay>(json).ok();
    assert_eq!(read(r#"{"days":1}"#), Some(MissDelay::default()));
    assert_eq!(read(r#"{"days":1,"up_to":null}"#), MissDelay::new(1, None));
    assert_eq!(
        read(r#"{"days":3,"up_to":365}"#),
        MissDelay::new(3, Some(365))
    );
    assert!(MissDelay::new(3, Some(3)).is_some());
    for json in [
        r#"{"days":0}"#,
        r#"{"days":366}"#,
        r#"{"days":1.5}"#,
        r#"{"days":3,"up_to":2}"#,
        r#"{"days":3,"up_to":366}"#,
    ] {
        assert_eq!(read(json), None, "{json}");
    }
}

#[test]
fn an_unrated_attempt_counts_for_everything_but_the_rating() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    let puzzle = puzzle(80);
    store.import_puzzles(std::slice::from_ref(&puzzle)).unwrap();
    let play = |solved, at, mode: &str, rated| {
        store
            .record_attempt(&puzzle.id, solved, at, mode, rated, MissDelay::default())
            .unwrap()
    };
    let earned = play(true, 1_000, "rated", false).rating;
    assert!(earned.rating > 1500.0, "the Rated mode always counts");

    let miss = play(false, 2_000, "rush", false);
    assert_eq!(miss.rating, earned);
    assert_eq!(miss.due_at, Some(2_000 + DAY));
    assert_eq!(play(true, 3_000, "rush", false).rating, earned);
    let stats = store.stats().unwrap();
    assert_eq!(stats.rating, earned);
    assert_eq!((stats.attempts, stats.solved), (3, 2));
    assert_eq!((stats.rated_attempts, stats.current_streak), (1, 1));
    assert_eq!(store.theme_rates().unwrap()[0].attempts, 3);
    let history = store.history(10, false).unwrap();
    assert_eq!(
        history.iter().map(|a| a.rated).collect::<Vec<_>>(),
        [false, false, true]
    );
    assert_eq!(history[0].rating_before, history[0].rating_after);

    let next = play(true, 4_000, "rush", true).rating;
    assert!(next.rating > earned.rating);
    // The chart asks for these alone: unrated ones neither show nor push rated ones out.
    let rated = store.history(2, true).unwrap();
    assert_eq!(
        rated.iter().map(|a| a.played_at).collect::<Vec<_>>(),
        [4_000, 1_000]
    );
}

#[test]
fn an_archive_from_before_unrated_attempts_keeps_its_history_rating_and_schedule() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let puzzle = puzzle(80);
    PuzzleStore::open(&path)
        .unwrap()
        .import_puzzles(std::slice::from_ref(&puzzle))
        .unwrap();
    let old = rusqlite::Connection::open(&path).unwrap();
    old.execute_batch(&format!(
        "ALTER TABLE puzzle_attempts DROP COLUMN rated;
         INSERT INTO puzzle_attempts (puzzle_id, mode, solved, played_at, rating_before,
             rating_after, deviation_after, volatility_after)
         VALUES ('{id}', 'rush', 0, 1000, 1500, 1450, 180, 0.06);
         INSERT INTO puzzle_rating VALUES (1, 1450, 180, 0.06, 1000);
         INSERT INTO puzzle_review VALUES ('{id}', {due}, 3, 1000);",
        id = puzzle.id,
        due = 1_000 + 7 * DAY,
    ))
    .unwrap();
    drop(old);

    for _ in 0..2 {
        let store = PuzzleStore::open(&path).unwrap();
        let stats = store.stats().unwrap();
        assert_eq!(stats.rating.rating, 1450.0);
        assert_eq!((stats.attempts, stats.rated_attempts), (1, 1));
        assert!(store.history(10, true).unwrap()[0].rated);
        let due = |at| {
            let query = PuzzleQuery {
                due_before: Some(at),
                ..PuzzleQuery::default()
            };
            store.list(&query).unwrap().len()
        };
        assert_eq!((due(7 * DAY), due(1_000 + 7 * DAY)), (0, 1));
    }
}
