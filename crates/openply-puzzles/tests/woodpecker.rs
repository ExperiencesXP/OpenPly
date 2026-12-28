use openply_puzzles::model::PuzzleSource;
use openply_puzzles::starter::starter_puzzles;
use openply_puzzles::store::PuzzleStore;
use openply_puzzles::woodpecker::{WoodpeckerOptions, WoodpeckerProgress};

#[test]
fn fixed_set_survives_removal_reopen_and_cycle_rollover() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let store = PuzzleStore::open(&path).unwrap();
    let mut puzzles = starter_puzzles().unwrap();
    for (i, p) in puzzles.iter_mut().enumerate() {
        p.source = PuzzleSource::Lichess;
        p.rating = if i < 25 { 1300 } else { 2000 };
        p.themes = vec![if i % 2 == 0 { "fork" } else { "pin" }.into()];
    }
    store.import_puzzles(&puzzles).unwrap();
    let mut options = WoodpeckerOptions {
        source: PuzzleSource::Lichess,
        size: 25,
        min_rating: Some(1300),
        max_rating: Some(1300),
        themes: vec!["fork".into()],
    };
    assert!(store.create_woodpecker(&options, &[], 0).is_err());
    assert!(store.woodpecker_sets().unwrap().is_empty());
    options.themes.push("pin".into());
    let mut set = store.create_woodpecker(&options, &[], 1).unwrap();
    store.remove_downloaded().unwrap();
    let mut progress = WoodpeckerProgress {
        set_id: set.id,
        cycle: 1,
        slot: 0,
        elapsed_ms: 500,
        step: 0,
        solved: None,
    };
    store.save_woodpecker(&progress, 2).unwrap();
    drop(store);
    let store = PuzzleStore::open(&path).unwrap();
    let resumed = store.woodpecker_sets().unwrap().remove(0);
    assert_eq!(resumed.puzzle, set.puzzle);
    assert_eq!(resumed.pending_ms, 500);
    assert_eq!(resumed.cycles[0].elapsed_ms, 500);
    assert_eq!(resumed.cycles[0].last_played, None);
    let mut order = vec![];
    for slot in 0..25 {
        assert_eq!(set.puzzle.rating, 1300);
        assert!(!order.contains(&set.puzzle.id));
        order.push(set.puzzle.id.clone());
        progress.slot = slot as u32;
        progress.elapsed_ms = 1000;
        progress.solved = Some(slot != 0);
        set = store.save_woodpecker(&progress, 10 + slot as i64).unwrap();
        assert!(store.save_woodpecker(&progress, 99).is_err());
    }
    assert_eq!(set.cycles.len(), 2);
    assert_eq!(set.cycles[0].solved, 24);
    assert_eq!(set.cycles[0].elapsed_ms, 25_000);
    assert_eq!(set.cycles[0].last_played, Some(34));
    assert_eq!(set.cycles[1].completed, 0);
    assert_eq!(set.cycles[1].elapsed_ms, 0);
    progress.cycle = 2;
    for (slot, id) in order.iter().enumerate() {
        assert_eq!(&set.puzzle.id, id);
        progress.slot = slot as u32;
        set = store.save_woodpecker(&progress, 100).unwrap();
    }
    assert_eq!(set.cycles[2].cycle, 3);
    assert!(store.history(50, false).unwrap().is_empty());
}

#[test]
fn game_set_checkpoints_inside_a_line_without_double_counting() {
    let dir = tempfile::tempdir().unwrap();
    let store = PuzzleStore::open(&dir.path().join("archive.sqlite")).unwrap();
    let mut games = starter_puzzles().unwrap();
    games.retain(|p| p.moves.len() >= 4);
    for p in &mut games {
        p.source = PuzzleSource::Game;
    }
    let mut options = WoodpeckerOptions {
        source: PuzzleSource::Game,
        size: 24,
        min_rating: None,
        max_rating: None,
        themes: vec![],
    };
    assert!(store.create_woodpecker(&options, &games, 0).is_err());
    options.size = 25;
    let set = store.create_woodpecker(&options, &games, 0).unwrap();
    let progress = WoodpeckerProgress {
        set_id: set.id,
        cycle: 1,
        slot: 0,
        step: 1,
        elapsed_ms: 850,
        solved: None,
    };
    for _ in 0..2 {
        let saved = store.save_woodpecker(&progress, 1).unwrap();
        assert_eq!(saved.step, 1);
        assert_eq!(saved.cycles[0].elapsed_ms, 850);
    }
}
