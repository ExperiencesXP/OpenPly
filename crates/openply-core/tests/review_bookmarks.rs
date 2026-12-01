//! Review bookmarks: saved positions, notes and named branches live in the archive.

use openply_core::archive::{Archive, ReviewBookmark};
use serde_json::json;

fn open_temp() -> (tempfile::TempDir, Archive) {
    let dir = tempfile::tempdir().expect("temp dir");
    let archive = Archive::open(&dir.path().join("archive.sqlite")).expect("open archive");
    (dir, archive)
}

fn bookmark(game: &str, ply: u32, note: &str) -> ReviewBookmark {
    ReviewBookmark {
        game_id: game.to_string(),
        ply,
        position: format!("Ply {ply}"),
        game: "A – B".to_string(),
        note: note.to_string(),
        branches: None,
    }
}

#[test]
fn bookmarks_round_trip_in_order_with_branches() {
    let (dir, archive) = open_temp();
    assert!(archive.review_bookmarks().unwrap().is_empty());

    let mut with_branch = bookmark("game-1", 12, "Knight trip");
    with_branch.branches = Some(
        json!([{ "id": "b1", "name": "Try Nf5", "rootFen": "x", "moves": [], "createdAt": 1 }]),
    );
    let items = vec![
        bookmark("game-2", 3, "newest"),
        with_branch.clone(),
        bookmark("game-1", 0, ""),
    ];
    archive.replace_review_bookmarks(&items, 1_000).unwrap();
    assert_eq!(archive.review_bookmarks().unwrap(), items);
    drop(archive);

    let reopened = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    assert_eq!(reopened.review_bookmarks().unwrap(), items);
}

#[test]
fn replacing_removes_deleted_bookmarks_and_last_duplicate_wins() {
    let (_dir, archive) = open_temp();
    archive
        .replace_review_bookmarks(&[bookmark("g", 1, "a"), bookmark("g", 2, "b")], 1)
        .unwrap();
    archive
        .replace_review_bookmarks(&[bookmark("g", 2, "first"), bookmark("g", 2, "second")], 2)
        .unwrap();
    let stored = archive.review_bookmarks().unwrap();
    assert_eq!(stored.len(), 1);
    assert_eq!(stored[0].note, "second");
}

#[test]
fn wire_format_matches_the_ui_type() {
    let value = serde_json::to_value(bookmark("g", 4, "n")).unwrap();
    assert_eq!(
        value,
        json!({ "gameId": "g", "ply": 4, "position": "Ply 4", "game": "A – B", "note": "n" })
    );
    let back: ReviewBookmark = serde_json::from_value(json!({
        "gameId": "g", "ply": 4, "position": "p", "game": "g", "note": "", "branches": []
    }))
    .unwrap();
    assert_eq!(back.branches, Some(json!([])));
}

#[test]
fn a_version_4_archive_gains_the_bookmarks_table() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("archive.sqlite");
    drop(Archive::open(&path).unwrap());
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TABLE review_bookmarks; ALTER TABLE accounts DROP COLUMN sync_checkpoint;",
        )
        .unwrap();
        conn.pragma_update(None, "user_version", 4).unwrap();
    }
    let archive = Archive::open(&path).unwrap();
    archive
        .replace_review_bookmarks(&[bookmark("g", 1, "kept")], 1)
        .unwrap();
    assert_eq!(archive.review_bookmarks().unwrap()[0].note, "kept");
}
