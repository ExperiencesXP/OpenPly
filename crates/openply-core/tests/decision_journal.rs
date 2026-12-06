//! Decision journal: persistent pre-reveal assessments paired with post-reveal coach comparisons.

use openply_core::archive::{Archive, DecisionEntry};
use serde_json::json;

fn open_temp() -> (tempfile::TempDir, Archive) {
    let dir = tempfile::tempdir().expect("temp dir");
    let archive = Archive::open(&dir.path().join("archive.sqlite")).expect("open archive");
    (dir, archive)
}

fn sample_entry(
    id: &str,
    game_id: &str,
    ply: u32,
    confidence: u8,
    missed_defense: bool,
) -> DecisionEntry {
    DecisionEntry {
        id: id.to_string(),
        game_id: game_id.to_string(),
        ply,
        fen: openply_core::START_FEN.to_string(),
        color: "w".to_string(),
        user_eval: "better".to_string(),
        candidate_uci: "e2e4".to_string(),
        candidate_san: "e4".to_string(),
        confidence,
        reasoning: "Control the center and open lines.".to_string(),
        tags: vec!["center".to_string(), "defense".to_string()],
        revealed_at: Some(2_000),
        engine_best_uci: Some("d2d4".to_string()),
        engine_best_san: Some("d4".to_string()),
        engine_eval_cp: Some(-120),
        engine_eval_label: Some("worse".to_string()),
        played_uci: Some("e2e4".to_string()),
        played_san: Some("e4".to_string()),
        played_class: Some("mistake".to_string()),
        coach_summary: Some("Missed defensive resource d4.".to_string()),
        matched_best: Some(false),
        eval_accurate: Some(false),
        missed_defense,
        created_at: 1_000,
        updated_at: 2_000,
    }
}

#[test]
fn decision_entries_round_trip_filter_by_game_and_delete() {
    let (dir, archive) = open_temp();
    assert!(archive.list_decision_entries(None).unwrap().is_empty());

    let mut e1 = sample_entry("g1:12", "g1", 12, 5, true);
    e1.created_at = 1_000;
    let mut e2 = sample_entry("g2:20", "g2", 20, 3, false);
    e2.created_at = 2_000;

    archive.save_decision_entry(&e1, 1_000).unwrap();
    archive.save_decision_entry(&e2, 2_000).unwrap();

    // Newest first when listing all entries.
    assert_eq!(
        archive.list_decision_entries(None).unwrap(),
        vec![e2.clone(), e1.clone()]
    );
    assert_eq!(
        archive.list_decision_entries(Some("g1")).unwrap(),
        vec![e1.clone()]
    );
    drop(archive);

    let reopened = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    assert_eq!(
        reopened.list_decision_entries(None).unwrap(),
        vec![e2.clone(), e1.clone()]
    );

    reopened.delete_decision_entry("g1:12").unwrap();
    assert_eq!(reopened.list_decision_entries(None).unwrap(), vec![e2]);
}

#[test]
fn wire_format_matches_the_ui_type() {
    let e = sample_entry("g1:12", "g1", 12, 4, true);
    let val = serde_json::to_value(&e).unwrap();
    assert_eq!(val["id"], json!("g1:12"));
    assert_eq!(val["gameId"], json!("g1"));
    assert_eq!(val["userEval"], json!("better"));
    assert_eq!(val["candidateUci"], json!("e2e4"));
    assert_eq!(val["candidateSan"], json!("e4"));
    assert_eq!(val["missedDefense"], json!(true));
}

#[test]
fn a_version_8_archive_gains_the_decision_journal_table() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("archive.sqlite");
    drop(Archive::open(&path).unwrap());
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch("DROP TABLE decision_journal;").unwrap();
        conn.pragma_update(None, "user_version", 8).unwrap();
    }
    let archive = Archive::open(&path).unwrap();
    let e = sample_entry("g1:8", "g1", 8, 4, false);
    archive.save_decision_entry(&e, 1_000).unwrap();
    assert_eq!(archive.list_decision_entries(None).unwrap(), vec![e]);
}
