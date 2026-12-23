//! Training results: saved once, summed with the totals from before they were saved, and gone with
//! the game they came from.

mod common;

use std::collections::BTreeMap;
use std::path::Path;

use openply_core::GameId;
use openply_core::archive::{
    Archive, SCHEMA_VERSION, TrainingBaseline, TrainingResult, TrainingSection, TrainingTotals,
};
use openply_core::backup::{copy_database, inspect_backup, restore_backup};
use rusqlite::Connection;
use serde_json::json;

fn details(parts: &[(&str, f64)]) -> BTreeMap<String, f64> {
    parts.iter().map(|(k, v)| (k.to_string(), *v)).collect()
}

fn clock(id: &str, game_id: Option<&str>, score: f64) -> TrainingResult {
    TrainingResult {
        id: id.into(),
        section: TrainingSection::Clock,
        drill_id: format!("drill:{id}"),
        game_id: game_id.map(Into::into),
        ply: game_id.map(|_| 12),
        solved: None,
        score: Some(score),
        elapsed_ms: None,
        details: details(&[("move", score), ("time", 50.0)]),
        finished_at: 1_000,
    }
}

fn shield(id: &str, solved: bool) -> TrainingResult {
    TrainingResult {
        section: TrainingSection::BlunderShield,
        solved: Some(solved),
        score: None,
        elapsed_ms: Some(4_000),
        details: BTreeMap::new(),
        ..clock(id, None, 0.0)
    }
}

fn baseline() -> TrainingBaseline {
    TrainingBaseline {
        completed: 10,
        score_sum: 700.0,
        best_score: 95.0,
        details: details(&[("move", 600.0), ("time", 800.0)]),
    }
}

fn totals(archive: &Archive) -> TrainingTotals {
    archive.training_totals(TrainingSection::Clock).unwrap()
}

/// Turn an archive back into one written by an older build.
fn downgrade(path: &Path, version: i64) {
    let conn = Connection::open(path).unwrap();
    conn.execute_batch("DROP TABLE training_results; DROP TABLE training_baselines;")
        .unwrap();
    conn.pragma_update(None, "user_version", version).unwrap();
}

#[test]
fn a_result_counts_once_and_survives_a_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let archive = Archive::open(&path).unwrap();
    assert_eq!(totals(&archive), TrainingTotals::default());

    assert!(
        archive
            .record_training_result(&clock("a", None, 80.0))
            .unwrap()
    );
    // A retry, even with other contents, is the same result.
    assert!(
        archive
            .record_training_result(&clock("a", None, 10.0))
            .unwrap()
    );
    archive
        .record_training_result(&clock("b", None, 40.0))
        .unwrap();
    for (id, solved) in [("s1", true), ("s2", false), ("s3", true)] {
        archive.record_training_result(&shield(id, solved)).unwrap();
    }
    drop(archive);

    let archive = Archive::open(&path).unwrap();
    assert_eq!(
        totals(&archive),
        TrainingTotals {
            completed: 2,
            undated: 0,
            solved: 0,
            score_sum: 120.0,
            best_score: 80.0,
            details: details(&[("move", 120.0), ("time", 100.0)]),
        }
    );
    let shield = archive
        .training_totals(TrainingSection::BlunderShield)
        .unwrap();
    assert_eq!((shield.completed, shield.solved), (3, 2));
    assert_eq!(
        archive
            .training_totals(TrainingSection::Calculation)
            .unwrap(),
        TrainingTotals::default()
    );
}

#[test]
fn earlier_totals_are_carried_over_once_and_stay_marked_as_undated() {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    archive
        .record_training_result(&clock("a", None, 100.0))
        .unwrap();
    assert!(
        archive
            .import_training_baseline(TrainingSection::Clock, &baseline())
            .unwrap()
    );
    assert!(
        !archive
            .import_training_baseline(TrainingSection::Clock, &baseline())
            .unwrap()
    );
    assert_eq!(
        totals(&archive),
        TrainingTotals {
            completed: 11,
            undated: 10,
            solved: 0,
            score_sum: 800.0,
            best_score: 100.0,
            details: details(&[("move", 700.0), ("time", 850.0)]),
        }
    );
}

#[test]
fn deleting_a_game_deletes_its_results_and_a_late_one_is_not_stored() {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    // Recorded under an id the archive learned only later to be the same game.
    archive
        .record_training_result(&clock("early", Some("pgn:alias"), 10.0))
        .unwrap();
    let mut game = common::game("chesscom:42");
    game.alternate_ids = vec!["pgn:alias".into()];
    archive.upsert_game(&game).unwrap();
    archive.upsert_game(&common::game("chesscom:43")).unwrap();
    for (id, game_id) in [
        ("primary", Some("chesscom:42")),
        ("alias", Some("pgn:alias")),
        ("other", Some("chesscom:43")),
        ("curated", None),
    ] {
        archive
            .record_training_result(&clock(id, game_id, 50.0))
            .unwrap();
    }
    archive
        .import_training_baseline(TrainingSection::Clock, &baseline())
        .unwrap();
    assert_eq!(totals(&archive).completed, 15);

    assert_eq!(
        archive.delete_games(&[GameId("pgn:alias".into())]).unwrap(),
        1
    );
    assert_eq!(totals(&archive).completed, 12);
    for id in ["chesscom:42", "pgn:alias"] {
        assert!(
            !archive
                .record_training_result(&clock("late", Some(id), 50.0))
                .unwrap()
        );
    }
    assert_eq!(totals(&archive).completed, 12);
}

#[test]
fn impossible_results_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let archive = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    let ok = clock("a", None, 50.0);
    for bad in [
        TrainingResult {
            id: " ".into(),
            ..ok.clone()
        },
        TrainingResult {
            drill_id: String::new(),
            ..ok.clone()
        },
        TrainingResult {
            score: Some(101.0),
            ..ok.clone()
        },
        TrainingResult {
            score: Some(-1.0),
            ..ok.clone()
        },
        TrainingResult {
            score: Some(f64::NAN),
            ..ok.clone()
        },
        TrainingResult {
            details: details(&[("move", f64::INFINITY)]),
            ..ok.clone()
        },
        TrainingResult {
            elapsed_ms: Some(-1),
            ..ok.clone()
        },
        TrainingResult {
            finished_at: 0,
            ..ok.clone()
        },
    ] {
        assert!(archive.record_training_result(&bad).is_err(), "{bad:?}");
    }
    let bad = TrainingBaseline {
        score_sum: f64::NAN,
        ..baseline()
    };
    assert!(
        archive
            .import_training_baseline(TrainingSection::Clock, &bad)
            .is_err()
    );
    assert_eq!(totals(&archive), TrainingTotals::default());
}

#[test]
fn older_archives_gain_the_tables_and_keep_their_games() {
    // 16 is 0.2.0; 17 is a build with screenshot provenance only.
    for version in [16, 17] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.sqlite");
        let archive = Archive::open(&path).unwrap();
        archive.upsert_game(&common::game("chesscom:42")).unwrap();
        drop(archive);
        downgrade(&path, version);

        for _ in 0..2 {
            let archive = Archive::open(&path).unwrap();
            assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
            assert_eq!(archive.count_games(&Default::default()).unwrap(), 1);
            archive
                .record_training_result(&clock("a", Some("chesscom:42"), 60.0))
                .unwrap();
            assert_eq!(totals(&archive).completed, 1);
        }
    }
}

#[test]
fn a_partial_archive_without_games_is_upgraded_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let conn = Connection::open(&path).unwrap();
    conn.pragma_update(None, "user_version", 17).unwrap();
    drop(conn);
    let archive = Archive::open(&path).unwrap();
    assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
    archive
        .record_training_result(&clock("a", None, 60.0))
        .unwrap();
    assert_eq!(totals(&archive).completed, 1);
}

#[test]
fn backups_carry_results_and_an_older_backup_can_take_the_earlier_totals_again() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let (new, old) = (dir.path().join("new.sqlite"), dir.path().join("old.sqlite"));
    let archive = Archive::open(&path).unwrap();
    copy_database(&path, &old).unwrap();
    downgrade(&old, 16);
    archive
        .record_training_result(&clock("a", None, 60.0))
        .unwrap();
    archive
        .import_training_baseline(TrainingSection::Clock, &baseline())
        .unwrap();
    drop(archive);
    copy_database(&path, &new).unwrap();
    assert_eq!(inspect_backup(&new).unwrap().schema_version, SCHEMA_VERSION);

    restore_backup(&path, &old).unwrap();
    let archive = Archive::open(&path).unwrap();
    assert_eq!(totals(&archive), TrainingTotals::default());
    assert!(
        archive
            .import_training_baseline(TrainingSection::Clock, &baseline())
            .unwrap()
    );
    drop(archive);

    restore_backup(&path, &new).unwrap();
    assert_eq!(totals(&Archive::open(&path).unwrap()).completed, 11);
}

#[test]
fn wire_format_matches_the_ui_type() {
    let result: TrainingResult = serde_json::from_value(json!({
        "id": "a", "section": "blunder_shield", "drill_id": "d", "finished_at": 5
    }))
    .unwrap();
    assert_eq!(result.section, TrainingSection::BlunderShield);
    assert_eq!((result.solved, result.score), (None, None));
    assert_eq!(
        serde_json::to_value(TrainingTotals::default()).unwrap(),
        json!({
            "completed": 0, "undated": 0, "solved": 0, "score_sum": 0.0, "best_score": 0.0,
            "details": {}
        })
    );
}
