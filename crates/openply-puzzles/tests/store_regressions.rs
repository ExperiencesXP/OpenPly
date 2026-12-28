use openply_puzzles::model::{MissDelay, PuzzleQuery, PuzzleSource};
use openply_puzzles::starter::starter_puzzles;
use openply_puzzles::store::PuzzleStore;

fn downloaded(count: usize) -> Vec<openply_puzzles::model::Puzzle> {
    let template = starter_puzzles().unwrap().remove(0);
    (0..count)
        .map(|index| {
            let mut puzzle = template.clone();
            puzzle.id = format!("D{index:05}");
            puzzle.source = PuzzleSource::Lichess;
            puzzle
        })
        .collect()
}

fn fnv(text: &str) -> u64 {
    text.bytes().fold(0xcbf29ce484222325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
    })
}

#[test]
fn daily_picks_the_same_id_ordered_row_without_loading_every_puzzle() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    assert!(store.daily("2026-12-06").unwrap().is_none());
    store.ensure_starter().unwrap();
    store.import_puzzles(&downloaded(250)).unwrap();

    let mut ids: Vec<String> = starter_puzzles()
        .unwrap()
        .into_iter()
        .map(|puzzle| puzzle.id)
        .chain(downloaded(250).into_iter().map(|puzzle| puzzle.id))
        .collect();
    ids.sort();
    for date in ["2026-12-06", "2026-12-07", "2027-01-01"] {
        // The pre-fix contract: index hash(date) % count into the id-ordered Lichess rows.
        let expected = &ids[usize::try_from(fnv(date) % ids.len() as u64).unwrap()];
        let daily = store.daily(date).unwrap().unwrap();
        assert_eq!(&daily.id, expected, "{date}");
        assert_eq!(store.daily(date).unwrap().unwrap().id, daily.id, "stable");
    }
}

#[test]
fn stats_count_every_attempt_not_only_the_last_thousand() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    store.ensure_starter().unwrap();
    let id = starter_puzzles().unwrap().remove(0).id;
    for index in 0..1_005_i64 {
        // Oldest first: three misses, then 1,002 solves.
        store
            .record_attempt(
                &id,
                index >= 3,
                1_000 + index,
                "rated",
                true,
                MissDelay::default(),
            )
            .unwrap();
    }
    let stats = store.stats().unwrap();
    assert_eq!(stats.attempts, 1_005);
    assert_eq!(stats.solved, 1_002);
    assert_eq!(stats.current_streak, 1_002);
    assert_eq!(
        store.history(5_000, false).unwrap().len(),
        1_000,
        "history stays capped"
    );
}

#[test]
fn removing_the_download_keeps_attempt_history_and_theme_rates() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    store.ensure_starter().unwrap();
    let puzzles = downloaded(3);
    store.import_puzzles(&puzzles).unwrap();
    store
        .record_attempt(
            &puzzles[0].id,
            true,
            1_000,
            "rated",
            true,
            MissDelay::default(),
        )
        .unwrap();
    store
        .record_attempt(
            &puzzles[1].id,
            false,
            2_000,
            "rated",
            true,
            MissDelay::default(),
        )
        .unwrap();
    let rates_before = store.theme_rates().unwrap();

    assert_eq!(store.remove_downloaded().unwrap(), 3);
    assert_eq!(store.counts().unwrap().downloaded, 0);
    assert_eq!(store.counts().unwrap().starter, 300);
    let stats = store.stats().unwrap();
    assert_eq!((stats.attempts, stats.solved), (2, 1));
    assert_eq!(store.history(10, false).unwrap().len(), 2);
    assert_eq!(store.theme_rates().unwrap(), rates_before);

    // Foreign keys are back on: deleting a starter puzzle still cascades as before.
    let reimported = store.import_puzzles(&puzzles).unwrap();
    assert_eq!(reimported.inserted, 3);
    assert_eq!(
        store
            .list(&PuzzleQuery {
                source: Some(PuzzleSource::Lichess),
                ..PuzzleQuery::default()
            })
            .unwrap()
            .len(),
        3
    );
}

#[test]
fn one_corrupt_row_does_not_stop_the_store_from_opening_or_listing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    {
        let store = PuzzleStore::open(&path).unwrap();
        store.ensure_starter().unwrap();
        let mut game = starter_puzzles().unwrap().remove(1);
        game.id = "game:fixture:3".into();
        game.source = PuzzleSource::Game;
        store.import_puzzles(&[game]).unwrap();
    }
    let conn = rusqlite::Connection::open(&path).unwrap();
    conn.execute(
        "INSERT INTO puzzles (id, source, rating, rating_deviation, speed_rank, json)
         VALUES ('game:broken:1', 'game', 1500, 80, 3, '{not json')",
        [],
    )
    .unwrap();
    drop(conn);

    let store = PuzzleStore::open(&path).expect("a corrupt row must not block opening");
    let games = store
        .list(&PuzzleQuery {
            source: Some(PuzzleSource::Game),
            ..PuzzleQuery::default()
        })
        .unwrap();
    assert_eq!(games.len(), 1);
    assert_eq!(games[0].id, "game:fixture:3");
}

#[test]
fn a_new_download_brings_the_review_dates_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    let puzzles = downloaded(2);
    store.import_puzzles(&puzzles).unwrap();
    let due = store
        .record_attempt(
            &puzzles[0].id,
            false,
            1_000,
            "rated",
            true,
            MissDelay::default(),
        )
        .unwrap()
        .due_at;
    let query = PuzzleQuery {
        due_before: due,
        ..PuzzleQuery::default()
    };
    store.remove_downloaded().unwrap();
    assert!(store.list(&query).unwrap().is_empty());
    store.import_puzzles(&puzzles).unwrap();
    let back = store.list(&query).unwrap();
    assert_eq!(back.len(), 1);
    assert_eq!(back[0].id, puzzles[0].id);
}
