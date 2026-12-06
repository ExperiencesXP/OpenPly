//! Resumable review sessions: per-game examined key moments, variations, and coach explanations
//! persist in the archive and surface in game summaries & queries, distinct from engine analysis.

use openply_core::archive::{Archive, GameQuery, ReviewProgress, ReviewStatus};
use serde_json::json;

mod common;
use common::game;

fn open_temp() -> (tempfile::TempDir, Archive) {
    let dir = tempfile::tempdir().expect("temp dir");
    let archive = Archive::open(&dir.path().join("archive.sqlite")).expect("open archive");
    (dir, archive)
}

fn progress(game_id: &str, status: ReviewStatus, plies: Vec<u32>, total: u32) -> ReviewProgress {
    ReviewProgress {
        game_id: game_id.to_string(),
        status,
        key_moments_total: total,
        examined_plies: plies,
        examined_variations: vec!["12:best".to_string(), "12:show".to_string()],
        examined_explanations: vec![12],
        last_ply: Some(12),
        updated_at: 1_000,
    }
}

#[test]
fn review_progress_round_trips_and_resets() {
    let (dir, archive) = open_temp();
    assert!(archive.get_review_progress("g1").unwrap().is_none());
    assert!(archive.list_review_progress().unwrap().is_empty());

    let p = progress("g1", ReviewStatus::InReview, vec![12, 18], 5);
    archive.save_review_progress(&p, 1_000).unwrap();
    assert_eq!(archive.get_review_progress("g1").unwrap(), Some(p.clone()));
    assert_eq!(archive.list_review_progress().unwrap(), vec![p.clone()]);
    drop(archive);

    let reopened = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    assert_eq!(reopened.get_review_progress("g1").unwrap(), Some(p));

    reopened.delete_review_progress("g1").unwrap();
    assert!(reopened.get_review_progress("g1").unwrap().is_none());
}

#[test]
fn list_games_and_count_games_surface_and_filter_review_status() {
    let (_dir, archive) = open_temp();
    let g_unreviewed = archive
        .upsert_game(&game("lichess:unreviewed"))
        .unwrap()
        .game_id;
    let g_in_review = archive
        .upsert_game(&game("lichess:in-review"))
        .unwrap()
        .game_id;
    let g_reviewed = archive
        .upsert_game(&game("lichess:reviewed"))
        .unwrap()
        .game_id;

    archive
        .save_review_progress(
            &progress(g_in_review.as_str(), ReviewStatus::InReview, vec![8, 14], 4),
            10,
        )
        .unwrap();
    archive
        .save_review_progress(
            &progress(
                g_reviewed.as_str(),
                ReviewStatus::Reviewed,
                vec![5, 10, 15],
                3,
            ),
            20,
        )
        .unwrap();

    let all = archive.list_games(&GameQuery::default()).unwrap();
    assert_eq!(all.len(), 3);
    let by_id = |id: &str| all.iter().find(|g| g.id.as_str() == id).unwrap();
    assert_eq!(
        by_id(g_unreviewed.as_str()).review_status,
        ReviewStatus::Unreviewed
    );
    assert_eq!(by_id(g_unreviewed.as_str()).review_examined_count, 0);
    assert_eq!(
        by_id(g_in_review.as_str()).review_status,
        ReviewStatus::InReview
    );
    assert_eq!(by_id(g_in_review.as_str()).review_examined_count, 2);
    assert_eq!(by_id(g_in_review.as_str()).review_total_count, 4);
    assert_eq!(
        by_id(g_reviewed.as_str()).review_status,
        ReviewStatus::Reviewed
    );
    assert_eq!(by_id(g_reviewed.as_str()).review_examined_count, 3);

    for (status, expected_id) in [
        (ReviewStatus::Unreviewed, g_unreviewed.as_str()),
        (ReviewStatus::InReview, g_in_review.as_str()),
        (ReviewStatus::Reviewed, g_reviewed.as_str()),
    ] {
        let q = GameQuery {
            review_status: Some(status),
            ..Default::default()
        };
        let rows = archive.list_games(&q).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id.as_str(), expected_id);
        assert_eq!(archive.count_games(&q).unwrap(), 1);
    }
}

#[test]
fn wire_format_matches_the_ui_type() {
    let p = progress("g1", ReviewStatus::InReview, vec![12], 3);
    let val = serde_json::to_value(&p).unwrap();
    assert_eq!(
        val,
        json!({
            "gameId": "g1",
            "status": "in_review",
            "keyMomentsTotal": 3,
            "examinedPlies": [12],
            "examinedVariations": ["12:best", "12:show"],
            "examinedExplanations": [12],
            "lastPly": 12,
            "updatedAt": 1000
        })
    );
}

#[test]
fn a_version_8_archive_gains_the_review_progress_table() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("archive.sqlite");
    drop(Archive::open(&path).unwrap());
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("DROP TABLE review_progress;").unwrap();
        conn.pragma_update(None, "user_version", 8).unwrap();
    }
    let archive = Archive::open(&path).unwrap();
    let p = progress("g1", ReviewStatus::Reviewed, vec![4], 1);
    archive.save_review_progress(&p, 500).unwrap();
    assert_eq!(archive.get_review_progress("g1").unwrap(), Some(p));
}
