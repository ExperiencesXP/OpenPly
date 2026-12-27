//! Regression tests for archive integrity under concurrent connections and for import merges
//! that change what a stored analysis was computed from.

use std::sync::{Arc, Barrier};
use std::time::Duration;

use openply_core::archive::{Archive, GameQuery, UpsertOutcome};
use openply_core::{AnalysisStatus, GameId, GameResult};

mod common;
use common::{analysis, game, game_evals};

fn open_temp() -> (tempfile::TempDir, std::path::PathBuf, Archive) {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("archive.sqlite");
    let archive = Archive::open(&path).expect("open archive");
    (dir, path, archive)
}

/// Another connection holds the write lock for a while and commits a change, as the link host or
/// the practice store does. A deferred read-then-write transaction failed at once with "database
/// is locked" (SQLITE_BUSY_SNAPSHOT); the archive's writers must wait and then succeed.
#[test]
fn writers_wait_for_a_concurrent_writer_instead_of_failing() {
    let (_dir, path, archive) = open_temp();
    archive.upsert_game(&game("chesscom:1")).unwrap();
    let id = GameId("chesscom:1".into());

    type Op = Box<dyn Fn(&Archive)>;
    let ops: Vec<(&str, Op)> = vec![
        (
            "upsert_game",
            Box::new(|a: &Archive| {
                a.upsert_game(&game("chesscom:2")).unwrap();
            }),
        ),
        (
            "set_tags",
            Box::new(|a: &Archive| {
                a.set_tags(&GameId("chesscom:1".into()), &["x".into()])
                    .unwrap();
            }),
        ),
        (
            "set_favourite",
            Box::new(|a: &Archive| {
                a.set_favourite(&GameId("chesscom:1".into()), true).unwrap();
            }),
        ),
        (
            "put_evals_and_analysis",
            Box::new(|a: &Archive| {
                let g = game("chesscom:1");
                a.put_evals_and_analysis(
                    &game_evals(&g, "sf", 18),
                    &analysis("chesscom:1", AnalysisStatus::Complete, 18, None, None),
                )
                .unwrap();
            }),
        ),
    ];

    for (name, op) in ops {
        let locked = Arc::new(Barrier::new(2));
        let other_path = path.clone();
        let other_locked = Arc::clone(&locked);
        let other = std::thread::spawn(move || {
            let conn = rusqlite::Connection::open(&other_path).unwrap();
            conn.execute_batch("BEGIN IMMEDIATE").unwrap();
            conn.execute("UPDATE games SET updated_at = updated_at + 1", [])
                .unwrap();
            other_locked.wait();
            std::thread::sleep(Duration::from_millis(300));
            conn.execute_batch("COMMIT").unwrap();
        });
        locked.wait();
        op(&archive);
        other.join().unwrap();
        assert!(archive.get_game(&id).unwrap().is_some(), "{name}");
    }
}

/// Two processes opening a new archive at once: the loser used to fail with "table games already
/// exists" because the version was read outside the migration's transaction.
#[test]
fn concurrent_first_opens_both_succeed() {
    let dir = tempfile::tempdir().expect("temp dir");
    for round in 0..20 {
        let path = dir.path().join(format!("race-{round}.sqlite"));
        let barrier = Arc::new(Barrier::new(3));
        let openers: Vec<_> = (0..3)
            .map(|_| {
                let path = path.clone();
                let barrier = Arc::clone(&barrier);
                std::thread::spawn(move || {
                    barrier.wait();
                    Archive::open(&path).map(|archive| archive.schema_version().unwrap())
                })
            })
            .collect();
        for opener in openers {
            let version = opener.join().unwrap().expect("every opener succeeds");
            assert_eq!(version, openply_core::archive::SCHEMA_VERSION);
        }
    }
}

#[test]
fn completing_a_truncated_copy_drops_the_stale_analysis_and_refreshes_the_pgn() {
    let (_dir, _path, archive) = open_temp();
    let mut full = game("chesscom:42");
    full.pgn =
        "[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0".into();
    let mut truncated = full.clone();
    truncated.moves.truncate(2);
    truncated.result = GameResult::Unknown;
    truncated.pgn = "[White \"Alice\"]\n[Black \"Bob\"]\n[Result \"*\"]\n\n1. e4 e5 *".into();

    assert_eq!(
        archive.upsert_game(&truncated).unwrap().outcome,
        UpsertOutcome::Inserted
    );
    archive
        .put_evals_and_analysis(
            &game_evals(&truncated, "sf", 20),
            &analysis(
                "chesscom:42",
                AnalysisStatus::Complete,
                20,
                Some(91.0),
                None,
            ),
        )
        .unwrap();

    assert_eq!(
        archive.upsert_game(&full).unwrap().outcome,
        UpsertOutcome::Updated
    );
    let stored = archive.get_game(&full.id).unwrap().unwrap();
    assert_eq!(stored.moves.len(), 4);
    assert_eq!(stored.pgn, full.pgn, "the PGN text follows the moves");
    assert_eq!(stored.result, GameResult::WhiteWins);
    assert!(
        archive.get_analysis(&full.id, None).unwrap().is_none(),
        "an analysis of the first two plies no longer describes the game"
    );
    // The evaluations of the unchanged prefix are kept to seed the next run.
    assert!(archive.get_evals(&full.id, None).unwrap().is_none());
    assert_eq!(archive.get_retained_evals(&full.id).unwrap().len(), 3);
}

#[test]
fn a_result_can_arrive_without_another_move() {
    let (_dir, _path, archive) = open_temp();
    let mut full = game("chesscom:45");
    full.pgn = "[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0".into();
    let mut live = full.clone();
    live.result = GameResult::Unknown;
    live.termination = None;
    live.pgn = "[Result \"*\"]\n\n1. e4 e5 2. Nf3 {my note} Nc6 *".into();
    archive.upsert_game(&live).unwrap();
    archive.upsert_game(&full).unwrap();
    let stored = archive.get_game(&full.id).unwrap().unwrap();
    assert_eq!(stored.result, GameResult::WhiteWins);
    assert_eq!(stored.pgn, live.pgn, "preserve the annotated source");
    assert_eq!(
        archive.upsert_game(&full).unwrap().outcome,
        UpsertOutcome::Duplicate
    );
}

#[test]
fn completing_a_game_preserves_clocks_missing_from_the_longer_copy() {
    let (_dir, _path, archive) = open_temp();
    let mut live = game("chesscom:46");
    live.moves.truncate(2);
    let mut full = game("chesscom:46");
    full.moves[0].clock_ms = None;
    full.moves[0].think_ms = None;
    archive.upsert_game(&live).unwrap();
    archive.upsert_game(&full).unwrap();
    let stored = archive.get_game(&full.id).unwrap().unwrap();
    assert_eq!(stored.moves.len(), full.moves.len());
    assert_eq!(stored.moves[0], live.moves[0]);
}

#[test]
fn matching_san_after_a_divergence_does_not_transfer_clocks_or_result() {
    let (_dir, _path, archive) = open_temp();
    let mut live = game("chesscom:47");
    live.moves.truncate(2);
    live.moves[1].clock_ms = None;
    live.result = GameResult::Unknown;
    let mut other = game("chesscom:47");
    other.moves.truncate(2);
    other.moves[0].san = "d4".into();
    other.moves[0].uci = "d2d4".into();
    other.moves[0].fen_after = other.moves[0]
        .fen_after
        .replace("4P3", "3P4")
        .replace("PPPP1PPP", "PPP1PPPP");
    other.moves[1].fen_after = other.moves[1]
        .fen_after
        .replace("4P3", "3P4")
        .replace("PPPP1PPP", "PPP1PPPP");
    archive.upsert_game(&live).unwrap();
    archive.upsert_game(&other).unwrap();
    let stored = archive.get_game(&live.id).unwrap().unwrap();
    assert_eq!(stored.moves[1].clock_ms, None);
    assert_eq!(stored.result, GameResult::Unknown);
}

#[test]
fn filling_in_clocks_or_ratings_drops_the_analysis_but_keeps_the_evals() {
    let (_dir, _path, archive) = open_temp();
    let full = game("chesscom:43");
    let mut bare = full.clone();
    bare.white.rating = None;
    for record in &mut bare.moves {
        record.clock_ms = None;
        record.think_ms = None;
    }
    archive.upsert_game(&bare).unwrap();
    archive
        .put_evals_and_analysis(
            &game_evals(&bare, "sf", 20),
            &analysis(
                "chesscom:43",
                AnalysisStatus::Complete,
                20,
                Some(91.0),
                None,
            ),
        )
        .unwrap();

    assert_eq!(
        archive.upsert_game(&full).unwrap().outcome,
        UpsertOutcome::Updated
    );
    assert!(archive.get_analysis(&full.id, None).unwrap().is_none());
    assert_eq!(
        archive
            .get_evals(&full.id, None)
            .unwrap()
            .expect("positions are unchanged, so the evals stay")
            .positions
            .len(),
        5
    );

    // A second identical import changes nothing, so a fresh analysis survives it.
    archive
        .put_evals_and_analysis(
            &game_evals(&full, "sf", 20),
            &analysis(
                "chesscom:43",
                AnalysisStatus::Complete,
                20,
                Some(91.0),
                None,
            ),
        )
        .unwrap();
    assert_eq!(
        archive.upsert_game(&full).unwrap().outcome,
        UpsertOutcome::Duplicate
    );
    assert!(archive.get_analysis(&full.id, None).unwrap().is_some());
}

#[test]
fn a_matching_id_from_a_different_game_does_not_replace_the_moves() {
    let (_dir, _path, archive) = open_temp();
    let mut stored = game("chesscom:777");
    stored.moves.truncate(2);
    archive.upsert_game(&stored).unwrap();

    // Same server id (a crafted `[Link]`), longer moves with the same prefix, other players.
    let mut forged = game("chesscom:777");
    forged.white.name = "Mallory".into();
    archive.upsert_game(&forged).unwrap();
    assert_eq!(
        archive.get_game(&stored.id).unwrap().unwrap().moves.len(),
        2
    );

    // Same players but another start position.
    let mut forged = game("chesscom:777");
    forged.initial_fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR b KQkq - 0 1".into();
    archive.upsert_game(&forged).unwrap();
    assert_eq!(
        archive.get_game(&stored.id).unwrap().unwrap().moves.len(),
        2
    );

    // Conflicting decisive results.
    let mut forged = game("chesscom:777");
    forged.result = GameResult::BlackWins;
    archive.upsert_game(&forged).unwrap();
    assert_eq!(
        archive.get_game(&stored.id).unwrap().unwrap().moves.len(),
        2
    );

    // The genuine full copy (names differing only in case) still completes the game.
    let mut genuine = game("chesscom:777");
    genuine.white.name = "alice".into();
    archive.upsert_game(&genuine).unwrap();
    assert_eq!(
        archive.get_game(&stored.id).unwrap().unwrap().moves.len(),
        4
    );
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);
}

#[test]
fn sync_ratings_invalidate_an_in_flight_grade() {
    let (_dir, _path, archive) = open_temp();
    let mut sparse = game("chesscom:45");
    sparse.white.rating = None;
    archive.upsert_game(&sparse).unwrap();
    let mut rated = sparse.clone();
    rated.white.rating = Some(1800);
    archive.upsert_game(&rated).unwrap();
    assert_eq!(
        archive.get_game(&rated.id).unwrap().unwrap().white.rating,
        Some(1800)
    );
    let stale = analysis(rated.id.as_str(), AnalysisStatus::Complete, 18, None, None);
    assert!(
        !archive
            .put_game_analysis(&sparse, &game_evals(&sparse, "sf", 18), Some(&stale))
            .unwrap()
    );
    assert!(archive.get_analysis(&rated.id, None).unwrap().is_none());
    assert!(archive.get_evals(&rated.id, Some("sf")).unwrap().is_some());
}

#[test]
fn an_analysis_of_a_truncated_copy_is_not_stored_on_the_completed_game() {
    let (_dir, _path, archive) = open_temp();
    let full = game("chesscom:44");
    let mut truncated = full.clone();
    truncated.moves.truncate(2);
    archive.upsert_game(&truncated).unwrap();
    // A job starts on the truncated copy; meanwhile an import completes the game.
    archive.upsert_game(&full).unwrap();
    let stale = game_evals(&truncated, "sf", 18);
    assert!(
        !archive
            .put_game_analysis(
                &truncated,
                &stale,
                Some(&analysis(
                    "chesscom:44",
                    AnalysisStatus::Complete,
                    18,
                    None,
                    None
                )),
            )
            .unwrap()
    );
    assert!(archive.get_analysis(&full.id, None).unwrap().is_none());

    // A job on the current positions is stored even when the copy it ran on lacked clocks.
    let mut clockless = full.clone();
    for record in &mut clockless.moves {
        record.clock_ms = None;
    }
    assert!(
        archive
            .put_game_analysis(
                &clockless,
                &game_evals(&full, "sf", 18),
                Some(&analysis(
                    "chesscom:44",
                    AnalysisStatus::Complete,
                    18,
                    None,
                    None
                )),
            )
            .unwrap()
    );
    assert!(archive.get_analysis(&full.id, None).unwrap().is_some());
}
