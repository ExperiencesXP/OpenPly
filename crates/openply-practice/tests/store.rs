use openply_core::Color;
use openply_practice::repertoire::{ReviewSchedule, repertoire_from_pgn};
use openply_practice::store::PracticeStore;
use openply_practice::tablebase::TablebaseResponse;

#[test]
fn lesson_results_streaks_and_mastery_survive_reopening() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openply.sqlite");
    {
        let store = PracticeStore::open(&path).unwrap();
        let first = store
            .record_lesson("king-rook-mate", true, 19, 1_000)
            .unwrap();
        assert_eq!(first.current_streak, 1);
        store
            .record_lesson("king-rook-mate", true, 23, 2_000)
            .unwrap();
        let best = store
            .record_lesson("king-rook-mate", true, 15, 3_000)
            .unwrap();
        assert_eq!(best.best_streak, 3);
        assert_eq!(best.best_result.as_deref(), Some("15 plies"));
        let failed = store
            .record_lesson("king-rook-mate", false, 8, 4_000)
            .unwrap();
        assert_eq!(failed.current_streak, 0);
        assert_eq!(failed.best_streak, 3);
        assert_eq!(failed.attempts, 4);
        assert_eq!(failed.completions, 3);
    }
    let reopened = PracticeStore::open(&path).unwrap();
    let progress = reopened.lesson_progress("king-rook-mate").unwrap().unwrap();
    assert_eq!(progress.best_result.as_deref(), Some("15 plies"));
    assert_eq!(progress.completions, 3);
    let categories = reopened.category_mastery().unwrap();
    let basic = categories
        .iter()
        .find(|category| category.category == "basic_mates")
        .unwrap();
    assert_eq!(basic.lessons, 5);
    assert_eq!(basic.completed, 1);
    assert!(basic.mastery > 0.0 && basic.mastery < 100.0);
}

#[test]
fn repertoires_and_due_review_schedules_persist_in_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openply.sqlite");
    let mut repertoire = repertoire_from_pgn(
        "Main line",
        Color::White,
        "[Event \"x\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0",
        12,
    )
    .unwrap();
    repertoire.updated_at = 123;
    let store = PracticeStore::open(&path).unwrap();
    store.put_repertoire(&repertoire).unwrap();
    assert_eq!(store.repertoires().unwrap().len(), 1);
    let loaded = store.get_repertoire(&repertoire.id).unwrap().unwrap();
    assert_eq!(loaded.updated_at, 123);
    let fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -";
    let schedule = ReviewSchedule::new(500).review(false, 500);
    store
        .save_review(&repertoire.id, fen, "e2e4", &schedule)
        .unwrap();
    assert!(store.due_reviews(&repertoire.id, 500).unwrap().is_empty());
    let due = store.due_reviews(&repertoire.id, schedule.due_at).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].uci, "e2e4");
    assert_eq!(due[0].schedule.lapses, 1);
}

#[test]
fn tablebase_results_cache_and_network_opt_in_is_off_by_default() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openply.sqlite");
    let store = PracticeStore::open(&path).unwrap();
    assert!(!store.tablebase_enabled().unwrap());
    store.set_tablebase_enabled(true).unwrap();
    assert!(store.tablebase_enabled().unwrap());
    let response: TablebaseResponse =
        serde_json::from_str(include_str!("../fixtures/tablebase-kr.json")).unwrap();
    store.cache_tablebase("fen-key", &response, 42).unwrap();
    let cached = store.cached_tablebase("fen-key").unwrap().unwrap();
    assert_eq!(cached.dtm, Some(25));
    assert_eq!(cached.moves.len(), 15);
    drop(store);
    assert!(
        PracticeStore::open(&path)
            .unwrap()
            .tablebase_enabled()
            .unwrap()
    );
}

#[test]
fn each_colour_has_its_own_repertoire_and_a_saved_one_keeps_its_id_and_reviews() {
    let pgn = "[Event \"x\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0";
    let build = |color, at| {
        let mut built = repertoire_from_pgn("My lines", color, pgn, 12).unwrap();
        built.updated_at = at;
        built
    };
    let fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -";
    let schedule = ReviewSchedule::new(500).review(true, 500);

    // Saved by an earlier version, when the id did not name the colour.
    let store = PracticeStore::open_in_memory().unwrap();
    let mut old = build(Color::White, 1);
    old.id = "repertoire:pgn:my-lines".into();
    store.put_repertoire(&old).unwrap();
    store.save_review(&old.id, fen, "e2e4", &schedule).unwrap();

    let mut black = build(Color::Black, 2);
    store.refresh_repertoire(&mut black).unwrap();
    assert_ne!(black.id, old.id);
    assert_eq!(store.repertoires().unwrap().len(), 2);
    assert!(store.due_reviews(&black.id, i64::MAX).unwrap().is_empty());

    let mut white = build(Color::White, 3);
    store.refresh_repertoire(&mut white).unwrap();
    assert_eq!(white.id, old.id);
    assert_eq!(store.repertoires().unwrap().len(), 2);
    assert_eq!(
        store.get_repertoire(&old.id).unwrap().unwrap().updated_at,
        3
    );
    assert_eq!(store.due_reviews(&old.id, i64::MAX).unwrap().len(), 1);

    // Without an old row, both colours get new ids and refresh in place.
    let store = PracticeStore::open_in_memory().unwrap();
    for at in [1, 2] {
        for color in [Color::White, Color::Black] {
            store.refresh_repertoire(&mut build(color, at)).unwrap();
        }
    }
    let saved = store.repertoires().unwrap();
    assert_eq!(saved.len(), 2);
    assert!(saved.iter().all(|repertoire| repertoire.updated_at == 2));
}

#[test]
fn rename_and_delete_repertoire_preserve_reviews_other_colours_and_games() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openply.sqlite");
    let pgn = "[Event \"x\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0";
    let fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq -";
    let schedule = ReviewSchedule::new(500).review(true, 500);

    // Seed an archived game in the same SQLite file to verify deletion never touches games.
    let game = openply_import::pgn::parse_pgn(pgn, None, 10)
        .remove(0)
        .unwrap();
    {
        let archive = openply_core::archive::Archive::open(&path).unwrap();
        archive.upsert_game(&game).unwrap();
    }

    let store = PracticeStore::open(&path).unwrap();
    let mut white_a = repertoire_from_pgn("Italian", Color::White, pgn, 12).unwrap();
    white_a.updated_at = 10;
    let mut white_b = repertoire_from_pgn("London", Color::White, pgn, 12).unwrap();
    white_b.updated_at = 20;
    let mut black = repertoire_from_pgn("Sicilian", Color::Black, pgn, 12).unwrap();
    black.updated_at = 30;
    store.put_repertoire(&white_a).unwrap();
    store.put_repertoire(&white_b).unwrap();
    store.put_repertoire(&black).unwrap();
    store
        .save_review(&white_a.id, fen, "e2e4", &schedule)
        .unwrap();
    store
        .save_review(&black.id, fen, "e7e5", &schedule)
        .unwrap();

    // Validation: empty, too long (Unicode code points), duplicate same colour, unknown id.
    assert!(store.rename_repertoire(&white_a.id, "   ").is_err());
    assert!(
        store
            .rename_repertoire(&white_a.id, &"é".repeat(81))
            .is_err()
    );
    assert!(store.rename_repertoire(&white_a.id, "london").is_err());
    assert!(store.rename_repertoire("missing", "Ruy Lopez").is_err());

    // Allowed: 80 Unicode chars, own casing change, and sharing a name with the opposite colour.
    let eighty = "é".repeat(80);
    let renamed_long = store.rename_repertoire(&white_a.id, &eighty).unwrap();
    assert_eq!(renamed_long.name, eighty);
    let renamed_self = store.rename_repertoire(&white_a.id, "  italian  ").unwrap();
    assert_eq!(renamed_self.name, "italian");
    let renamed_shared = store.rename_repertoire(&white_a.id, "  Sicilian ").unwrap();
    assert_eq!(renamed_shared.id, white_a.id);
    assert_eq!(renamed_shared.name, "Sicilian");
    assert_eq!(renamed_shared.updated_at, 10);
    assert_eq!(store.due_reviews(&white_a.id, i64::MAX).unwrap().len(), 1);

    // Delete removes the repertoire and all its reviews atomically, leaving others and games.
    assert!(store.delete_repertoire(&white_a.id).unwrap());
    assert!(!store.delete_repertoire(&white_a.id).unwrap());
    assert!(store.get_repertoire(&white_a.id).unwrap().is_none());
    assert!(store.due_reviews(&white_a.id, i64::MAX).unwrap().is_empty());
    assert_eq!(store.due_reviews(&black.id, i64::MAX).unwrap().len(), 1);
    assert_eq!(store.repertoires().unwrap().len(), 2);
    // A review arriving after the deletion is refused and leaves no orphan row.
    assert!(
        store
            .save_review(&white_a.id, fen, "e2e4", &schedule)
            .is_err()
    );

    drop(store);
    let reopened = PracticeStore::open(&path).unwrap();
    assert_eq!(reopened.repertoires().unwrap().len(), 2);
    let conn = rusqlite::Connection::open(&path).unwrap();
    let orphans: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM practice_reviews WHERE repertoire_id = ?1",
            [&white_a.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(orphans, 0);
    let archive = openply_core::archive::Archive::open(&path).unwrap();
    assert!(archive.get_game(&game.id).unwrap().is_some());
}

#[test]
fn importing_under_a_name_that_was_changed_keeps_the_renamed_repertoire() {
    let dir = tempfile::tempdir().unwrap();
    let store = PracticeStore::open(&dir.path().join("practice.sqlite")).unwrap();
    let import = |pgn: &str| {
        let mut repertoire = repertoire_from_pgn("My main lines", Color::White, pgn, 12).unwrap();
        store.refresh_repertoire(&mut repertoire).unwrap();
        repertoire
    };
    let first = import("[Event \"A\"]\n\n1. e4 e5 *\n");
    store.rename_repertoire(&first.id, "Open games").unwrap();
    let second = import("[Event \"B\"]\n\n1. d4 d5 *\n");
    assert_ne!(first.id, second.id);
    let kept = store.get_repertoire(&first.id).unwrap().unwrap();
    assert_eq!(kept.name, "Open games");
    assert_eq!(kept.positions, first.positions);

    // The same name again still refreshes the one that has it now.
    let third = import("[Event \"C\"]\n\n1. c4 c5 *\n");
    assert_eq!(third.id, second.id);
    assert_eq!(store.repertoires().unwrap().len(), 2);
}

#[test]
fn due_reviews_uses_due_index_and_preserves_exact_boundary_and_ordering() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("due_index.sqlite");
    let store = PracticeStore::open(&path).unwrap();
    let rep = repertoire_from_pgn("Übung", Color::White, "[Event \"x\"]\n\n1. e4 e5 *", 8).unwrap();
    store.put_repertoire(&rep).unwrap();

    for (fen, uci, due_at) in [
        ("z-fen", "a1a2", 1_000),
        ("a-fen", "b1b2", 1_000),
        ("a-fen", "a1a2", 999),
        ("m-fen", "c1c2", 1_001),
    ] {
        let mut sched = ReviewSchedule::new(0);
        sched.due_at = due_at;
        store.save_review(&rep.id, fen, uci, &sched).unwrap();
    }

    let due = store.due_reviews(&rep.id, 1_000).unwrap();
    let keys: Vec<(&str, &str)> = due
        .iter()
        .map(|item| (item.fen.as_str(), item.uci.as_str()))
        .collect();
    assert_eq!(
        keys,
        vec![("a-fen", "a1a2"), ("a-fen", "b1b2"), ("z-fen", "a1a2")]
    );
    assert!(store.due_reviews(&rep.id, 998).unwrap().is_empty());

    drop(store);

    // Simulate an existing v0.3.0-5 archive (practice_reviews table without idx_practice_reviews_due)
    // and confirm reopening recreates the index safely with identical query results.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute("DROP INDEX IF EXISTS idx_practice_reviews_due", [])
            .unwrap();
    }
    let upgraded = PracticeStore::open(&path).unwrap();
    assert_eq!(upgraded.due_reviews(&rep.id, 1_000).unwrap(), due);
    drop(upgraded);

    let conn = rusqlite::Connection::open(&path).unwrap();
    let plan: Vec<String> = conn
        .prepare(
            "EXPLAIN QUERY PLAN SELECT fen, uci, json FROM practice_reviews
             WHERE repertoire_id = ?1
               AND CASE
                   WHEN json_valid(json) AND typeof(json_extract(json, '$.due_at')) = 'integer'
                       THEN json_extract(json, '$.due_at')
                   ELSE -9223372036854775808
               END <= ?2
             ORDER BY fen, uci",
        )
        .unwrap()
        .query_map((&rep.id, 1_000i64), |row| row.get::<_, String>(3))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert!(
        plan.iter()
            .any(|step| step.contains("idx_practice_reviews_due")),
        "expected idx_practice_reviews_due in plan: {plan:?}"
    );

    // Malformed/non-integer rows still surface as decode errors rather than being silently skipped.
    for (fen, bad_json) in [
        ("bad-json-fen", "{corrupt"),
        ("missing-due-fen", "{\"interval_days\":1}"),
        (
            "string-due-fen",
            "{\"due_at\":\"2026-01-01T00:00:00Z\",\"interval_days\":1}",
        ),
    ] {
        conn.execute(
            "INSERT INTO practice_reviews (repertoire_id, fen, uci, json) VALUES (?1, ?2, 'e2e4', ?3)",
            (&rep.id, fen, bad_json),
        )
        .unwrap();
        let reopened = PracticeStore::open(&path).unwrap();
        assert!(
            reopened.due_reviews(&rep.id, i64::MIN).is_err(),
            "expected decode error for {fen}"
        );
        drop(reopened);
        conn.execute(
            "DELETE FROM practice_reviews WHERE repertoire_id = ?1 AND fen = ?2",
            (&rep.id, fen),
        )
        .unwrap();
    }
}
