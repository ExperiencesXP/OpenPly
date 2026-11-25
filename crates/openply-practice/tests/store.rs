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
