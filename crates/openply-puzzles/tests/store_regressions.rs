use openply_core::{Color, MoveClass, Speed};
use openply_puzzles::model::{
    MissDelay, PuzzleOrigin, PuzzleQuery, PuzzleSource, PuzzleTimeControl,
};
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

/// Game puzzles of four speeds, unscheduled until an attempt schedules them.
fn game_puzzles() -> Vec<openply_puzzles::model::Puzzle> {
    let template = starter_puzzles().unwrap().remove(0);
    [Speed::Rapid, Speed::Blitz, Speed::Bullet, Speed::Classical]
        .into_iter()
        .enumerate()
        .map(|(index, speed)| {
            let mut puzzle = template.clone();
            puzzle.id = format!("game:g{index}:10");
            puzzle.source = PuzzleSource::Game;
            puzzle.rating = 1500 - i32::try_from(index).unwrap() * 100;
            puzzle.origin = Some(PuzzleOrigin {
                game_id: format!("g{index}"),
                ply: 10,
                opponent: "Rival".into(),
                player_color: Color::White,
                mistake_class: MoveClass::Blunder,
                time_control: Some(PuzzleTimeControl {
                    raw: "600+0".into(),
                    initial_ms: 600_000,
                    increment_ms: 0,
                    speed: Some(speed),
                }),
                blunder_cause: None,
            });
            puzzle
        })
        .collect()
}

#[test]
fn due_and_unseen_puzzles_are_listed_once_each_in_order() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("puzzles.sqlite")).unwrap();
    store.import_puzzles(&downloaded(20)).unwrap();
    store.import_puzzles(&game_puzzles()).unwrap();
    let attempt = |id: &str, solved: bool| {
        store
            .record_attempt(id, solved, 1_000, "rated", true, MissDelay::default())
            .unwrap()
            .due_at
            .unwrap()
    };
    attempt("D00007", false);
    let due = attempt("game:g1:10", false);
    assert!(attempt("game:g0:10", true) > due);
    let list = |query: PuzzleQuery| -> Vec<String> {
        let found = store.list(&query).unwrap();
        found.into_iter().map(|puzzle| puzzle.id).collect()
    };
    let query = PuzzleQuery {
        due_before: Some(due),
        include_unseen: true,
        limit: 50,
        ..PuzzleQuery::default()
    };
    // By speed rank: classical (unseen), blitz (due), bullet (unseen), downloaded (due).
    let expected = ["game:g3:10", "game:g1:10", "game:g2:10", "D00007"];
    assert_eq!(list(query.clone()), expected);
    assert_eq!(
        list(PuzzleQuery {
            include_unseen: false,
            ..query.clone()
        }),
        ["game:g1:10", "D00007"]
    );
    assert_eq!(
        list(PuzzleQuery {
            due_before: Some(due - 1),
            ..query
        }),
        ["game:g3:10", "game:g2:10"]
    );
}

#[test]
fn opening_a_store_repairs_wrong_speed_ranks_and_otherwise_writes_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("puzzles.sqlite");
    drop(openply_core::archive::Archive::open(&path).unwrap());
    let store = PuzzleStore::open(&path).unwrap();
    store.import_puzzles(&game_puzzles()).unwrap();
    drop(store);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let ranks = || -> Vec<i32> {
        conn.prepare("SELECT speed_rank FROM puzzles ORDER BY id")
            .unwrap()
            .query_map([], |row| row.get(0))
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap()
    };
    // Changes whenever another connection commits a write.
    let version = || -> i64 {
        conn.query_row("PRAGMA data_version", [], |row| row.get(0))
            .unwrap()
    };
    let before = version();
    drop(PuzzleStore::open(&path).unwrap());
    assert_eq!(version(), before);

    // As left behind by an upgrade that was cut short.
    conn.execute("UPDATE puzzles SET speed_rank = 3", [])
        .unwrap();
    drop(PuzzleStore::open(&path).unwrap());
    assert_eq!(ranks(), [0, 1, 2, 0]);
}
