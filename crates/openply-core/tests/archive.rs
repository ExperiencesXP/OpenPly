//! Archive behaviour: schema versioning, dedupe/merge, every list filter, analysis selection and
//! two handles on one file.

use openply_core::archive::{
    AnalysisStudy, Archive, DecisionEntry, GameQuery, GameSort, OwnerResult, OwnerSide,
    ReviewBookmark, SCHEMA_VERSION, StudyMove, StudySourceGame, StudyTree, UpsertOutcome,
};
use openply_core::{
    AnalysisStatus, Color, GameId, GameOrigin, GameResult, LinkedAccount, Opening, Platform, Speed,
};

mod common;
use common::{DAY, T0, analysis, evals, game, game_evals};

fn open_temp() -> (tempfile::TempDir, Archive) {
    let dir = tempfile::tempdir().expect("temp dir");
    let archive = Archive::open(&dir.path().join("archive.sqlite")).expect("open archive");
    (dir, archive)
}

#[test]
fn schema_version_is_written_and_migrations_are_idempotent() {
    let (dir, archive) = open_temp();
    assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
    drop(archive);

    let reopened = Archive::open(&dir.path().join("archive.sqlite")).expect("reopen");
    assert_eq!(reopened.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(reopened.count_games(&GameQuery::default()).unwrap(), 0);
}

#[test]
fn studies_migrate_persist_update_and_delete_independently_of_games() {
    let (dir, archive) = open_temp();
    let id = archive
        .upsert_game(&game("lichess:source"))
        .unwrap()
        .game_id;
    let path = dir.path().join("archive.sqlite");
    drop(archive);
    {
        let legacy = rusqlite::Connection::open(&path).unwrap();
        legacy
            .execute_batch("DROP TABLE analysis_studies; PRAGMA user_version = 8;")
            .unwrap();
    }

    let archive = Archive::open(&path).unwrap();
    assert!(archive.get_game(&id).unwrap().is_some());
    assert!(archive.analysis_studies().unwrap().is_empty());
    let mut study = AnalysisStudy {
        id: "study-one".into(),
        name: "First title".into(),
        local_only: true,
        source_game: Some(StudySourceGame {
            game_id: id.0,
            ply: Some(0),
        }),
        tree: StudyTree {
            fen: openply_core::START_FEN.into(),
            comment: "Compare two moves".into(),
            moves: vec![
                StudyMove {
                    parent: 0,
                    uci: "e2e4".into(),
                    comment: "Open game".into(),
                },
                StudyMove {
                    parent: 0,
                    uci: "d2d4".into(),
                    comment: "Closed game".into(),
                },
            ],
            selected: 2,
        },
    };
    archive.save_analysis_study(&study, T0).unwrap();
    study.name = "Renamed title".into();
    archive.save_analysis_study(&study, T0 + 1).unwrap();
    drop(archive);

    let reopened = Archive::open(&path).unwrap();
    assert_eq!(reopened.analysis_studies().unwrap(), vec![study.clone()]);
    study.tree.moves[0].parent = 1;
    assert!(reopened.save_analysis_study(&study, T0 + 2).is_err());
    reopened.delete_analysis_study(&study.id).unwrap();
    assert!(reopened.analysis_studies().unwrap().is_empty());
    assert_eq!(reopened.count_games(&GameQuery::default()).unwrap(), 1);
}

#[test]
fn upgrading_a_populated_v7_archive_preserves_user_data() {
    let (dir, archive) = open_temp();
    let path = dir.path().join("archive.sqlite");
    let mut incoming = game("chesscom:upgrade");
    incoming.pgn = "1. e4 e5 2. Nf3 Nc6 *".into();
    let id = archive.upsert_game(&incoming).unwrap().game_id;
    let original = archive.get_game(&id).unwrap().unwrap();
    let mut edited = original.clone();
    edited.pgn = "[White \"Alice\"]\n\n1. e4 e5 2. Nf3 Nc6 *".into();
    archive.save_game_pgn(&original, &edited).unwrap();
    archive.set_favourite(&id, true).unwrap();
    archive
        .set_setting("theme", &serde_json::json!("light"))
        .unwrap();
    let saved_analysis = analysis(id.as_str(), AnalysisStatus::Complete, 18, None, None);
    archive.put_analysis(&saved_analysis).unwrap();
    drop(archive);

    // V8 added this column. Remove it (and the later revision objects, whose triggers read it)
    // so opening the archive must run those migrations.
    {
        let legacy = rusqlite::Connection::open(&path).unwrap();
        legacy
            .execute_batch(
                "DROP TRIGGER games_revision_on_insert;
                 DROP TRIGGER games_revision_on_update;
                 DROP TRIGGER analyses_revision_on_insert;
                 DROP TRIGGER analyses_revision_on_update;
                 DROP TABLE revision_counter;
                 DROP INDEX idx_games_search;
                 ALTER TABLE games DROP COLUMN revision;
                 ALTER TABLE analyses DROP COLUMN revision;
                 ALTER TABLE games DROP COLUMN owner_override;
                 PRAGMA user_version = 7;",
            )
            .unwrap();
    }

    let upgraded = Archive::open(&path).unwrap();
    assert_eq!(upgraded.schema_version().unwrap(), SCHEMA_VERSION);
    let game = upgraded.get_game(&id).unwrap().unwrap();
    assert_eq!(game.pgn, edited.pgn);
    assert!(game.favourite);
    assert_eq!(upgraded.original_pgn(&id).unwrap(), Some(original.pgn));
    assert_eq!(
        upgraded.get_analysis(&id, None).unwrap(),
        Some(saved_analysis)
    );
    assert_eq!(
        upgraded.get_setting("theme").unwrap(),
        Some(serde_json::json!("light"))
    );
    assert_eq!(upgraded.get_game_owner_override(&id).unwrap(), None);
    upgraded
        .set_game_owner_override(&id, Some(OwnerSide::Black))
        .unwrap();
    drop(upgraded);

    let reopened = Archive::open(&path).unwrap();
    assert_eq!(reopened.schema_version().unwrap(), SCHEMA_VERSION);
    assert_eq!(
        reopened.get_game_owner_override(&id).unwrap(),
        Some(OwnerSide::Black)
    );
}

#[test]
fn pgn_edits_keep_the_first_original_and_are_not_merged_away_by_sync() {
    let (dir, archive) = open_temp();
    let mut incoming = game("lichess:original");
    incoming.pgn = "1. e4 e5 2. Nf3 Nc6 *\r\n".into();
    let id = archive.upsert_game(&incoming).unwrap().game_id;
    archive.set_favourite(&id, true).unwrap();
    archive
        .put_analysis(&analysis(
            id.as_str(),
            AnalysisStatus::Complete,
            18,
            None,
            None,
        ))
        .unwrap();
    archive
        .put_evals(&evals(id.as_str(), "stockfish-wasm", 18))
        .unwrap();

    let original = archive.get_game(&id).unwrap().unwrap();
    let mut edited = original.clone();
    edited.white.name = "Display name".into();
    edited.pgn = "[White \"Display name\"]\n\n1. e4 e5 2. Nf3 Nc6 *".into();
    assert!(!archive.save_game_pgn(&original, &edited).unwrap());
    assert!(archive.get_analysis(&id, None).unwrap().is_some());

    let previous = archive.get_game(&id).unwrap().unwrap();
    edited.moves.truncate(2);
    edited.pgn = "[White \"Display name\"]\n\n1. e4 e5 *".into();
    assert!(archive.save_game_pgn(&previous, &edited).unwrap());
    assert!(archive.save_game_pgn(&original, &edited).is_err());
    assert!(archive.get_analysis(&id, None).unwrap().is_none());
    assert!(archive.get_evals(&id, None).unwrap().is_none());
    let link_host = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    let stale_evals = evals(id.as_str(), "stockfish-wasm", 18);
    let stale_analysis = analysis(id.as_str(), AnalysisStatus::Complete, 18, None, None);
    assert!(
        !link_host
            .put_game_analysis(&original, &stale_evals, Some(&stale_analysis))
            .unwrap()
    );
    assert!(archive.get_analysis(&id, None).unwrap().is_none());
    assert!(archive.get_evals(&id, None).unwrap().is_none());
    assert_eq!(archive.upsert_game(&incoming).unwrap().game_id, id);
    drop(archive);

    let reopened = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    let saved = reopened.get_game(&id).unwrap().unwrap();
    assert_eq!(saved.pgn, edited.pgn);
    assert_eq!(saved.white.name, "Display name");
    assert_eq!(saved.moves.len(), 2);
    assert!(saved.favourite);
    assert_eq!(reopened.original_pgn(&id).unwrap(), Some(incoming.pgn));
}

#[test]
fn legacy_sync_cursor_is_retained_and_the_new_checkpoint_is_committed_once() {
    use openply_core::archive::AccountSyncCheckpoint;

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v5.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE accounts (
                platform TEXT NOT NULL, username TEXT NOT NULL, synced_until INTEGER,
                last_sync_at INTEGER, enabled INTEGER NOT NULL, is_owner INTEGER NOT NULL,
                PRIMARY KEY (platform, username)
            );
            INSERT INTO accounts VALUES ('lichess', 'Alice', 1700000000000, 1700100000000, 1, 1);
            PRAGMA user_version = 5;",
        )
        .unwrap();
    }
    let archive = Archive::open(&path).unwrap();
    let account = archive.list_accounts().unwrap().remove(0);
    assert_eq!(account.synced_until, Some(1_700_000_000_000));
    assert_eq!(archive.account_sync_checkpoint(&account).unwrap(), None);

    let checkpoint = AccountSyncCheckpoint {
        through_ms: 1_700_200_000_000,
        pending_game_ids: ["LateAbCd".into()].into(),
        ..AccountSyncCheckpoint::default()
    };
    archive
        .save_account_sync(&account, true, None, &checkpoint)
        .unwrap();
    let stale = AccountSyncCheckpoint {
        through_ms: 1_700_300_000_000,
        ..AccountSyncCheckpoint::default()
    };
    // Two syncs started from the legacy cursor. The later writer cannot discard the first's IDs.
    archive
        .save_account_sync(&account, true, None, &stale)
        .unwrap();
    let reopened = Archive::open(&path).unwrap();
    assert_eq!(
        reopened.account_sync_checkpoint(&account).unwrap(),
        Some(checkpoint.clone())
    );
    assert_eq!(reopened.list_accounts().unwrap(), vec![account.clone()]);

    reopened
        .remove_account(account.platform, &account.username)
        .unwrap();
    archive
        .save_account_sync(&account, true, Some(&checkpoint), &stale)
        .unwrap();
    assert!(reopened.list_accounts().unwrap().is_empty());
}

#[test]
fn old_accounts_migrate_to_owned_and_keep_later_flag_changes() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("old-accounts.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "CREATE TABLE accounts (
                platform TEXT NOT NULL,
                username TEXT NOT NULL,
                synced_until INTEGER,
                last_sync_at INTEGER,
                enabled INTEGER NOT NULL,
                PRIMARY KEY (platform, username)
            );
            INSERT INTO accounts VALUES ('chesscom', 'Alice', NULL, NULL, 1);
            PRAGMA user_version = 2;",
        )
        .unwrap();
    }

    let archive = Archive::open(&path).unwrap();
    assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
    let accounts = archive.list_accounts().unwrap();
    assert_eq!(accounts.len(), 1);
    assert!(
        accounts[0].is_owner,
        "pre-owner-flag accounts were the user's own"
    );
    archive
        .set_account_owner(Platform::ChessCom, "alice", false)
        .unwrap();
    drop(archive);

    let reopened = Archive::open(&path).unwrap();
    assert!(!reopened.list_accounts().unwrap()[0].is_owner);
}

#[test]
fn practice_games_belong_to_their_player_and_carry_their_origin() {
    let (_dir, archive) = open_temp();
    let mut practice = game("practice:1:abc");
    practice.platform = Platform::Practice;
    practice.white.name = "You".into();
    practice.black.name = "OpenPly Engine".into();
    practice.user_color = Some(Color::Black);
    practice.tags = vec!["practice".into()];
    practice.origin = Some(GameOrigin {
        game_id: GameId("lichess:source".into()),
        ply: 17,
        label: "Alice vs Bob".into(),
        short_label: Some("Bob".into()),
    });
    archive.upsert_game(&practice).unwrap();

    let stored = archive.get_game(&practice.id).unwrap().expect("stored");
    assert_eq!(
        stored.user_color,
        Some(Color::Black),
        "the player who started the practice owns that side"
    );
    assert_eq!(stored.origin, practice.origin);

    let rows = archive.list_games(&GameQuery::default()).unwrap();
    assert_eq!(rows[0].owner_side, OwnerSide::Black);
    assert_eq!(rows[0].origin, practice.origin);

    let hidden = GameQuery {
        exclude_tag: Some("practice".into()),
        ..GameQuery::default()
    };
    assert!(archive.list_games(&hidden).unwrap().is_empty());
    assert_eq!(archive.count_games(&hidden).unwrap(), 0);
    let only = GameQuery {
        tag: Some("practice".into()),
        ..GameQuery::default()
    };
    assert_eq!(archive.list_games(&only).unwrap().len(), 1);
}

#[test]
fn legacy_practice_games_migrate_off_the_otb_platform() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("archive.sqlite");
    {
        let archive = Archive::open(&path).unwrap();
        let mut practice = game("practice:legacy");
        practice.platform = Platform::Practice;
        practice.user_color = Some(Color::White);
        practice.tags = vec!["practice".into()];
        archive.upsert_game(&practice).unwrap();
    }

    // Rewrite the row the way the pre-practice-platform build stored it, then roll the version
    // back so the migration runs on reopen.
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute(
            "UPDATE games SET platform = 'otb',
                    game_json = json_set(game_json, '$.platform', 'otb')
             WHERE id = 'practice:legacy'",
            [],
        )
        .unwrap();
        conn.execute_batch("ALTER TABLE accounts DROP COLUMN sync_checkpoint;")
            .unwrap();
        conn.pragma_update(None, "user_version", 3).unwrap();
    }

    let archive = Archive::open(&path).unwrap();
    let stored = archive
        .get_game(&GameId("practice:legacy".into()))
        .unwrap()
        .expect("stored");
    assert_eq!(stored.platform, Platform::Practice);
    let rows = archive.list_games(&GameQuery::default()).unwrap();
    assert_eq!(rows[0].platform, Platform::Practice);
    assert_eq!(
        rows[0].owner_side,
        OwnerSide::White,
        "the stored colour still names the player"
    );
}

#[test]
fn owner_side_is_derived_from_owner_accounts_not_stored_colour() {
    let (_dir, archive) = open_temp();
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "Alice".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .unwrap();

    let mut single = game("chesscom:owner-single");
    single.white.name = "aLiCe".into();
    single.user_color = None;
    let mut both = game("chesscom:owner-both");
    both.black.name = "ALICE".into();
    both.user_color = Some(Color::White);
    let mut wrong_platform = game("lichess:owner-platform");
    wrong_platform.platform = Platform::Lichess;
    wrong_platform.source = openply_core::Source::Lichess;
    wrong_platform.user_color = Some(Color::White);
    let mut neither = game("chesscom:owner-neither");
    neither.white.name = "Carol".into();
    neither.black.name = "Dana".into();
    neither.user_color = Some(Color::White);
    let mut pasted = game("pgn:owner-pasted");
    pasted.source = openply_core::Source::Pgn;
    pasted.user_color = None;
    let mut unknown = game("pgn:owner-unknown");
    unknown.source = openply_core::Source::Pgn;
    unknown.platform = Platform::Unknown;
    unknown.user_color = Some(Color::White);
    for fixture in [&single, &both, &wrong_platform, &neither, &pasted, &unknown] {
        archive.upsert_game(fixture).unwrap();
    }

    let rows = archive.list_games(&GameQuery::default()).unwrap();
    let side = |id: &str| {
        let row = rows.iter().find(|row| row.id.as_str() == id).unwrap();
        (row.owner_side, row.user_color)
    };
    assert_eq!(
        side(single.id.as_str()),
        (OwnerSide::White, Some(Color::White))
    );
    assert_eq!(side(both.id.as_str()), (OwnerSide::Both, None));
    assert_eq!(side(wrong_platform.id.as_str()), (OwnerSide::Neither, None));
    assert_eq!(side(neither.id.as_str()), (OwnerSide::Neither, None));
    assert_eq!(
        side(pasted.id.as_str()),
        (OwnerSide::White, Some(Color::White))
    );
    assert_eq!(side(unknown.id.as_str()), (OwnerSide::Neither, None));
}

#[test]
fn owner_side_rederives_after_flag_changes_and_account_removal() {
    let (_dir, archive) = open_temp();
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "Alice".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .unwrap();
    let stored = game("chesscom:owner-rederive");
    archive.upsert_game(&stored).unwrap();

    archive
        .set_account_owner(Platform::ChessCom, "Alice", false)
        .unwrap();
    let rows = archive.list_games(&GameQuery::default()).unwrap();
    assert_eq!(rows[0].owner_side, OwnerSide::Neither);
    assert_eq!(
        archive.get_game(&stored.id).unwrap().unwrap().user_color,
        None
    );

    archive
        .set_account_owner(Platform::ChessCom, "Alice", true)
        .unwrap();
    let rows = archive.list_games(&GameQuery::default()).unwrap();
    assert_eq!(rows[0].owner_side, OwnerSide::White);
    assert_eq!(
        archive.get_game(&stored.id).unwrap().unwrap().user_color,
        Some(Color::White)
    );

    archive.remove_account(Platform::ChessCom, "Alice").unwrap();
    let rows = archive.list_games(&GameQuery::default()).unwrap();
    assert_eq!(rows[0].owner_side, OwnerSide::Neither);
    assert_eq!(
        archive.get_game(&stored.id).unwrap().unwrap().user_color,
        None
    );
}

#[test]
fn an_opponent_sync_colour_hint_does_not_make_the_game_the_owners() {
    let (_dir, archive) = open_temp();
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "Alice".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: false,
        })
        .unwrap();
    let opponent_game = game("chesscom:opponent-sync");
    archive.upsert_game(&opponent_game).unwrap();

    let rows = archive.list_games(&GameQuery::default()).unwrap();
    assert_eq!(rows[0].owner_side, OwnerSide::Neither);
    assert_eq!(rows[0].user_color, None);
    assert_eq!(
        archive
            .count_games(&GameQuery {
                owner_result: Some(OwnerResult::Neither),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                owner_result: Some(OwnerResult::Win),
                ..GameQuery::default()
            })
            .unwrap(),
        0
    );
}

#[test]
fn automatic_imports_respect_deleted_aliases_until_manual_restore() {
    use openply_core::archive::ImportMode;
    let (dir, archive) = open_temp();
    let mut original = game("chesscom:42");
    original.alternate_ids = vec!["pgn:local".into()];
    archive.upsert_game(&original).unwrap();
    drop(archive);
    let path = dir.path().join("archive.sqlite");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("DROP TABLE deleted_game_ids; PRAGMA user_version = 15;")
        .unwrap();
    let archive = Archive::open(&path).unwrap();
    assert_eq!(
        archive.delete_games(&[GameId("pgn:local".into())]).unwrap(),
        1
    );
    drop(archive);
    let archive = Archive::open(&path).unwrap();
    let alternate = game("pgn:local");
    let mut other = game("pgn:new");
    other.alternate_ids.push(original.id.0.clone());
    for incoming in [&original, &alternate, &other] {
        assert_eq!(
            archive
                .import_game(incoming, ImportMode::Automatic)
                .unwrap()
                .outcome,
            UpsertOutcome::Duplicate
        );
        assert!(archive.get_game(&incoming.id).unwrap().is_none());
    }
    assert_eq!(
        archive.upsert_game(&alternate).unwrap().outcome,
        UpsertOutcome::Inserted
    );
    assert_eq!(
        archive.resolve_id(original.id.as_str()).unwrap(),
        Some(alternate.id)
    );
    assert_ne!(
        archive
            .import_game(&original, ImportMode::Automatic)
            .unwrap()
            .outcome,
        UpsertOutcome::Inserted
    );
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);
}

#[test]
fn a_failed_delete_does_not_leave_tombstones() {
    let (dir, archive) = open_temp();
    let stored = game("chesscom:retry");
    archive.upsert_game(&stored).unwrap();
    let db = rusqlite::Connection::open(dir.path().join("archive.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TRIGGER stop_delete BEFORE DELETE ON games
        BEGIN SELECT RAISE(FAIL, 'delete failed'); END;",
    )
    .unwrap();
    assert!(
        archive
            .delete_games(std::slice::from_ref(&stored.id))
            .is_err()
    );
    assert!(archive.get_game(&stored.id).unwrap().is_some());
    let count: i64 = db
        .query_row("SELECT COUNT(*) FROM deleted_game_ids", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn delete_games_removes_the_games_and_what_is_stored_against_them() {
    let (_dir, archive) = open_temp();
    let keep = game("chesscom:keep");
    let first = game("chesscom:delete-one");
    let mut second = game("chesscom:delete-two");
    second.alternate_ids = vec!["lichess:delete-two".into()];
    for fixture in [&keep, &first, &second] {
        archive.upsert_game(fixture).unwrap();
    }
    archive.set_tags(&first.id, &["opening".into()]).unwrap();
    // Saved positions and journal entries keep the id they were saved under, alternates included.
    let bookmark = |game_id: &str| ReviewBookmark {
        game_id: game_id.into(),
        ply: 3,
        position: "Ply 3".into(),
        game: "Alice – Bob".into(),
        note: "Why not Nf3?".into(),
        branches: None,
    };
    archive
        .replace_review_bookmarks(
            &[
                bookmark("chesscom:keep"),
                bookmark("chesscom:delete-one"),
                bookmark("lichess:delete-two"),
            ],
            1,
        )
        .unwrap();
    for (id, game_id) in [
        ("kept", "chesscom:keep"),
        ("first", "chesscom:delete-one"),
        ("second", "lichess:delete-two"),
    ] {
        let entry: DecisionEntry = serde_json::from_value(serde_json::json!({
            "id": id, "gameId": game_id, "ply": 3, "fen": openply_core::START_FEN, "color": "w",
            "userEval": "equal", "candidateUci": "g1f3", "candidateSan": "Nf3", "confidence": 3,
            "reasoning": "Develop first.",
        }))
        .unwrap();
        archive.save_decision_entry(&entry, 1).unwrap();
    }

    let deleted = archive
        .delete_games(&[
            first.id.clone(),
            second.id.clone(),
            GameId("missing".into()),
        ])
        .unwrap();
    assert_eq!(deleted, 2);
    assert!(archive.get_game(&first.id).unwrap().is_none());
    assert!(archive.get_game(&second.id).unwrap().is_none());
    assert!(archive.get_game(&keep.id).unwrap().is_some());
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);
    assert!(archive.library_tags().unwrap().is_empty());
    assert_eq!(
        archive.review_bookmarks().unwrap(),
        [bookmark("chesscom:keep")]
    );
    let journal: Vec<String> = archive
        .list_decision_entries(None)
        .unwrap()
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(journal, ["kept"]);
}

#[test]
fn owner_result_filters_and_colour_filters_use_the_derived_side() {
    let (_dir, archive) = open_temp();
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "Alice".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .unwrap();

    let win = game("chesscom:owner-win");
    let mut loss = game("chesscom:owner-loss");
    loss.white.name = "Bob".into();
    loss.black.name = "Alice".into();
    let mut draw = game("chesscom:owner-draw");
    draw.result = GameResult::Draw;
    let mut both = game("chesscom:owner-both-filter");
    both.black.name = "ALICE".into();
    both.result = GameResult::Draw;
    let mut neither = game("chesscom:owner-neither-filter");
    neither.white.name = "Carol".into();
    neither.black.name = "Dana".into();
    neither.result = GameResult::Draw;
    for fixture in [&win, &loss, &draw, &both, &neither] {
        archive.upsert_game(fixture).unwrap();
    }

    let ids = |owner_result| {
        let mut ids: Vec<String> = archive
            .list_games(&GameQuery {
                owner_result: Some(owner_result),
                ..GameQuery::default()
            })
            .unwrap()
            .into_iter()
            .map(|row| row.id.0)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(ids(OwnerResult::Win), ["chesscom:owner-win"]);
    assert_eq!(ids(OwnerResult::Loss), ["chesscom:owner-loss"]);
    assert_eq!(ids(OwnerResult::Draw), ["chesscom:owner-draw"]);
    assert_eq!(ids(OwnerResult::Both), ["chesscom:owner-both-filter"]);
    assert_eq!(ids(OwnerResult::Neither), ["chesscom:owner-neither-filter"]);
    assert_eq!(
        ids(OwnerResult::Mine),
        [
            "chesscom:owner-both-filter",
            "chesscom:owner-draw",
            "chesscom:owner-loss",
            "chesscom:owner-win",
        ]
    );

    let colour_ids = |user_color| {
        let mut ids: Vec<String> = archive
            .list_games(&GameQuery {
                user_color: Some(user_color),
                ..GameQuery::default()
            })
            .unwrap()
            .into_iter()
            .map(|row| row.id.0)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(
        colour_ids(Color::White),
        ["chesscom:owner-draw", "chesscom:owner-win"]
    );
    assert_eq!(colour_ids(Color::Black), ["chesscom:owner-loss"]);
    assert_eq!(
        archive
            .count_games(&GameQuery {
                result: Some(GameResult::Draw),
                ..GameQuery::default()
            })
            .unwrap(),
        3,
        "the colour-independent Draw filter still includes Both and Neither"
    );
}

#[test]
fn newer_schema_is_rejected() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("future.sqlite");
    {
        let conn = rusqlite::Connection::open(&path).expect("raw open");
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .expect("bump version");
    }
    let error = Archive::open(&path).expect_err("must refuse a newer schema");
    match error {
        openply_core::CoreError::SchemaTooNew { found, supported } => {
            assert_eq!(found, SCHEMA_VERSION + 1);
            assert_eq!(supported, SCHEMA_VERSION);
        }
        other => panic!("unexpected error: {other}"),
    }
}

#[test]
fn a_new_import_timestamp_alone_does_not_write_to_the_archive() {
    let (dir, archive) = open_temp();
    let mut incoming = game("chesscom:repeat");
    archive.upsert_game(&incoming).unwrap();
    // data_version observes commits from the other connection, including rewrites of tags/ids.
    let observer = rusqlite::Connection::open(dir.path().join("archive.sqlite")).unwrap();
    let version = || {
        observer
            .query_row("PRAGMA data_version", [], |row| row.get::<_, i64>(0))
            .unwrap()
    };
    let before = version();
    for offset in [1, 2] {
        incoming.updated_at = T0 + offset;
        incoming.imported_at = T0 + offset;
        assert_eq!(
            archive.upsert_game(&incoming).unwrap().outcome,
            UpsertOutcome::Duplicate
        );
        assert_eq!(version(), before);
    }
    let stored = archive.get_game(&incoming.id).unwrap().unwrap();
    assert_eq!(stored.updated_at, T0);
    assert_eq!(stored.imported_at, T0);

    incoming.tags.push("new".into());
    assert_eq!(
        archive.upsert_game(&incoming).unwrap().outcome,
        UpsertOutcome::Updated
    );
    assert_eq!(
        archive.get_game(&incoming.id).unwrap().unwrap().updated_at,
        T0 + 2
    );
    assert_ne!(version(), before);
}

#[test]
fn insert_then_duplicate_then_updated() {
    let (_dir, archive) = open_temp();

    // A sparse copy arrives first (no clocks, ratings, url or opening: a pruned export).
    let rich = {
        let mut rich = game("chesscom:100");
        rich.tags = vec!["league".into(), "league".into()];
        rich.pgn = "[Event \"Live Chess\"]\n\n1. e4 e5 1-0".into();
        rich
    };
    let mut sparse = rich.clone();
    sparse.moves.iter_mut().for_each(|mov| {
        mov.clock_ms = None;
        mov.think_ms = None;
    });
    sparse.white.rating = None;
    sparse.black.rating = None;
    sparse.url = None;
    sparse.opening = None;
    sparse.pgn = String::new();
    sparse.tags.clear();

    let inserted = archive.upsert_game(&sparse).unwrap();
    assert_eq!(inserted.outcome, UpsertOutcome::Inserted);
    assert_eq!(inserted.game_id, sparse.id);
    assert_eq!(
        archive.get_game(&sparse.id).unwrap().unwrap().moves[0].clock_ms,
        None
    );

    // The richer copy fills only what the stored row lacks.
    let updated = archive.upsert_game(&rich).unwrap();
    assert_eq!(updated.outcome, UpsertOutcome::Updated);
    assert_eq!(updated.game_id, rich.id);

    let stored = archive.get_game(&rich.id).unwrap().expect("stored");
    assert_eq!(stored.moves[0].clock_ms, Some(179_600));
    assert_eq!(stored.moves[0].think_ms, Some(400));
    assert_eq!(stored.white.rating, Some(2000));
    assert_eq!(stored.black.rating, Some(1900));
    assert_eq!(
        stored.url.as_deref(),
        Some("https://www.chess.com/game/live/100")
    );
    assert!(stored.opening.is_some());
    assert_eq!(stored.pgn, rich.pgn);
    assert_eq!(
        stored.tags,
        vec!["league".to_string()],
        "tags union, deduplicated"
    );
    assert_eq!(stored.moves.len(), 4);

    // Nothing left to merge: the same game again is a duplicate.
    assert_eq!(
        archive.upsert_game(&rich).unwrap().outcome,
        UpsertOutcome::Duplicate
    );
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);
}

#[test]
fn dedupes_through_alternate_ids_in_both_directions() {
    let (_dir, archive) = open_temp();

    // 1. Stored under a server id, arriving later as a link-less content id.
    let mut server_id = game("chesscom:200");
    let content_id = openply_core::ids::content_ids_for_game(&server_id);
    assert!(!content_id.is_empty());
    server_id.alternate_ids = content_id.clone();
    archive.upsert_game(&server_id).unwrap();

    let mut link_less = server_id.clone();
    link_less.id = GameId(content_id[0].clone());
    link_less.alternate_ids.clear();
    let outcome = archive.upsert_game(&link_less).unwrap();
    assert_eq!(outcome.outcome, UpsertOutcome::Duplicate);
    assert_eq!(outcome.game_id, GameId("chesscom:200".into()));
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);

    // 2. Stored as a content id, arriving later with a server id that lists it as an alternate.
    let mut content_first = game("chesscom:300");
    content_first.id = GameId("pgn:aaaaaaaaaaaaaaaaaaaaaaaa".into());
    content_first.external_id = None;
    archive.upsert_game(&content_first).unwrap();

    let mut linked = game("chesscom:300");
    linked.alternate_ids = vec!["pgn:aaaaaaaaaaaaaaaaaaaaaaaa".into()];
    let outcome = archive.upsert_game(&linked).unwrap();
    assert_eq!(
        outcome.game_id,
        GameId("pgn:aaaaaaaaaaaaaaaaaaaaaaaa".into())
    );
    assert_eq!(
        outcome.outcome,
        UpsertOutcome::Updated,
        "the server id becomes an alternate of the stored record"
    );
    assert_eq!(
        archive.resolve_id("chesscom:300").unwrap(),
        Some(GameId("pgn:aaaaaaaaaaaaaaaaaaaaaaaa".into()))
    );
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 2);
}

#[test]
fn content_ids_are_registered_on_insert_so_a_later_paste_dedupes() {
    let (_dir, archive) = open_temp();
    let stored = game("chesscom:400");
    archive.upsert_game(&stored).unwrap();

    let content_ids = openply_core::ids::content_ids_for_game(&stored);
    for id in &content_ids {
        assert_eq!(
            archive.resolve_id(id).unwrap(),
            Some(stored.id.clone()),
            "content id {id} resolves"
        );
    }

    let mut paste = stored.clone();
    paste.id = GameId(content_ids[0].clone());
    paste.alternate_ids.clear();
    paste.external_id = None;
    paste.url = None;
    assert_eq!(archive.upsert_game(&paste).unwrap().game_id, stored.id);
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);
}

#[test]
fn a_game_known_only_by_its_date_takes_the_time_of_day() {
    const MIDNIGHT: i64 = 1_798_329_600_000;
    let (_dir, archive) = open_temp();
    let mut dated = game("chesscom:450");
    dated.started_at = Some(MIDNIGHT);
    archive.upsert_game(&dated).unwrap();
    let import = |id: &str, started_at| {
        let mut incoming = game(id);
        incoming.started_at = Some(started_at);
        let outcome = archive.upsert_game(&incoming).unwrap().outcome;
        let stored = archive.get_game(&dated.id).unwrap().unwrap();
        (outcome, stored.started_at)
    };

    let evening = MIDNIGHT + 83_402_000;
    let duplicate = UpsertOutcome::Duplicate;
    // Another date is not the same date with a time.
    let other_day = MIDNIGHT + 3 * 86_400_000 + 5_000;
    assert_eq!(import("chesscom:450", other_day).1, Some(MIDNIGHT));
    assert_eq!(
        import("chesscom:450", evening),
        (UpsertOutcome::Updated, Some(evening))
    );
    // A known time stays, whether the next copy has another time or only the date.
    assert_eq!(
        import("chesscom:450", evening - 1_000),
        (duplicate, Some(evening))
    );
    assert_eq!(import("chesscom:450", MIDNIGHT), (duplicate, Some(evening)));

    // East of UTC the local date can already be the next one.
    let mut local = game("chesscom:451");
    local.started_at = Some(MIDNIGHT + 86_400_000);
    archive.upsert_game(&local).unwrap();
    local.started_at = Some(evening);
    archive.upsert_game(&local).unwrap();
    let stored = archive.get_game(&local.id).unwrap().unwrap();
    assert_eq!(stored.started_at, Some(evening));
}

#[test]
fn two_server_games_with_the_same_moves_stay_two_games() {
    let (_dir, archive) = open_temp();
    let with_content_ids = |id: &str| {
        let mut game = game(id);
        game.alternate_ids = openply_core::ids::content_ids_for_game(&game);
        game
    };
    let first = with_content_ids("chesscom:600");
    let second = with_content_ids("chesscom:601");
    assert_eq!(first.alternate_ids, second.alternate_ids);

    for game in [&first, &second] {
        let stored = archive.upsert_game(game).unwrap();
        assert_eq!(stored.outcome, UpsertOutcome::Inserted);
        assert_eq!(stored.game_id, game.id);
    }
    for game in [&first, &second] {
        let again = archive.upsert_game(game).unwrap();
        assert_eq!(again.outcome, UpsertOutcome::Duplicate);
        assert_eq!(again.game_id, game.id);
    }

    // Deleting one keeps neither the other nor a third one out.
    archive
        .delete_games(std::slice::from_ref(&first.id))
        .unwrap();
    for (id, expected) in [
        ("chesscom:600", UpsertOutcome::Duplicate),
        ("chesscom:601", UpsertOutcome::Duplicate),
        ("chesscom:602", UpsertOutcome::Inserted),
    ] {
        let result = archive.import_game(
            &with_content_ids(id),
            openply_core::archive::ImportMode::Automatic,
        );
        assert_eq!(result.unwrap().outcome, expected, "{id}");
    }
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 2);
}

#[test]
fn a_players_lichess_link_finds_its_own_game_among_equal_ones() {
    let (_dir, archive) = open_temp();
    let with_content_ids = |id: &str| {
        let mut game = game(id);
        game.alternate_ids = openply_core::ids::content_ids_for_game(&game);
        game
    };
    for id in ["lichess:aaaa1111", "lichess:bbbb2222"] {
        archive.upsert_game(&with_content_ids(id)).unwrap();
    }
    let own_link = with_content_ids("lichess:bbbb2222wxyz");
    let found = archive.upsert_game(&own_link).unwrap();
    assert_eq!(found.game_id, GameId("lichess:bbbb2222".into()));
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 2);
}

#[test]
fn a_game_filed_under_another_one_comes_back_when_imported() {
    let (_dir, archive) = open_temp();
    let mut other = game("chesscom:610");
    other.alternate_ids = vec!["chesscom:611".into()];
    archive.upsert_game(&other).unwrap();

    let missing = game("chesscom:611");
    let stored = archive.upsert_game(&missing).unwrap();
    assert_eq!(stored.outcome, UpsertOutcome::Inserted);
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 2);
    // The other game no longer claims it, so deleting that one leaves this one alone.
    let kept = archive.get_game(&other.id).unwrap().unwrap();
    assert!(!kept.alternate_ids.contains(&"chesscom:611".to_string()));
    assert_eq!(
        archive.resolve_id("chesscom:611").unwrap(),
        Some(missing.id)
    );
}

#[test]
fn a_richer_copy_names_the_players_and_the_platform() {
    let (_dir, archive) = open_temp();
    let rich = game("chesscom:460");
    let mut poor = rich.clone();
    poor.white.name = "?".into();
    poor.platform = Platform::Unknown;
    archive.upsert_game(&poor).unwrap();
    archive.upsert_game(&rich).unwrap();
    let found = archive
        .list_games(&GameQuery {
            player: Some(rich.white.name.clone()),
            platform: Some(Platform::ChessCom),
            ..GameQuery::default()
        })
        .unwrap();
    assert_eq!(found.len(), 1);
}

#[test]
fn get_game_accepts_any_known_id() {
    let (_dir, archive) = open_temp();
    let mut stored = game("chesscom:500");
    stored.alternate_ids = vec!["pgn:bbbbbbbbbbbbbbbbbbbbbbbb".into()];
    archive.upsert_game(&stored).unwrap();

    for id in ["chesscom:500", "pgn:bbbbbbbbbbbbbbbbbbbbbbbb"] {
        let fetched = archive
            .get_game(&GameId(id.into()))
            .unwrap()
            .unwrap_or_else(|| panic!("{id} resolves"));
        assert_eq!(fetched.id, GameId("chesscom:500".into()));
        assert_eq!(fetched.white.name, "Alice");
        assert_eq!(fetched.moves.len(), 4);
        assert_eq!(fetched.time_control.raw, "180+2");
        assert_eq!(fetched.result, GameResult::WhiteWins);
    }
    assert!(
        archive
            .get_game(&GameId("chesscom:999".into()))
            .unwrap()
            .is_none()
    );
    assert!(archive.resolve_id("nope").unwrap().is_none());
}

fn seeded() -> (tempfile::TempDir, Archive) {
    let (dir, archive) = open_temp();
    for (platform, username) in [(Platform::ChessCom, "Alice"), (Platform::Lichess, "alice")] {
        archive
            .upsert_account(&LinkedAccount {
                platform,
                username: username.into(),
                synced_until: None,
                last_sync_at: None,
                enabled: true,
                is_owner: true,
            })
            .unwrap();
    }

    let mut blitz_win = game("chesscom:1");
    blitz_win.tags = vec!["league".into()];
    blitz_win.favourite = true;

    let mut rapid_loss = game("lichess:2");
    rapid_loss.source = openply_core::Source::Lichess;
    rapid_loss.platform = Platform::Lichess;
    rapid_loss.external_id = Some("2".into());
    rapid_loss.url = Some("https://lichess.org/2".into());
    rapid_loss.white.name = "Carol".into();
    rapid_loss.black.name = "alice".into();
    rapid_loss.user_color = Some(Color::Black);
    rapid_loss.result = GameResult::BlackWins;
    rapid_loss.started_at = Some(T0 + 10 * DAY);
    rapid_loss.time_control.speed = Some(Speed::Rapid);
    rapid_loss.time_control.raw = "600+5".into();
    rapid_loss.opening = Some(openply_core::Opening::new(
        Some("B12".into()),
        "Caro-Kann Defence".into(),
        Some(6),
    ));

    let mut daily_draw = game("pgn:3");
    daily_draw.source = openply_core::Source::Pgn;
    daily_draw.platform = Platform::Unknown;
    daily_draw.external_id = None;
    daily_draw.url = None;
    daily_draw.user_color = None;
    daily_draw.white.name = "Dana".into();
    daily_draw.black.name = "Eve".into();
    daily_draw.result = GameResult::Draw;
    daily_draw.started_at = Some(T0 + 20 * DAY);
    daily_draw.time_control.speed = Some(Speed::Daily);
    daily_draw.time_control.raw = "1/86400".into();
    daily_draw.opening = None;
    daily_draw.tags = vec!["review".into()];

    for fixture in [&blitz_win, &rapid_loss, &daily_draw] {
        archive.upsert_game(fixture).unwrap();
    }

    // One analysed game (the rapid loss, user is Black).
    archive
        .put_analysis(&analysis(
            "lichess:2",
            AnalysisStatus::Complete,
            18,
            Some(72.5),
            Some(88.25),
        ))
        .unwrap();

    (dir, archive)
}

#[test]
fn library_tags_match_case_insensitively_and_bulk_edits_roll_back() {
    let (_dir, archive) = seeded();
    let first = GameId("chesscom:1".into());
    let second = GameId("lichess:2".into());
    let both = [first.clone(), second.clone()];
    let first_tags = archive.get_game(&first).unwrap().unwrap().tags;
    let second_tags = archive.get_game(&second).unwrap().unwrap().tags;

    archive.edit_library_tag(&both, " Prep ", true).unwrap();
    archive.edit_library_tag(&both, "prep", true).unwrap();
    assert_eq!(
        archive
            .library_tags()
            .unwrap()
            .iter()
            .filter(|name| *name == "Prep")
            .count(),
        1
    );
    let query = GameQuery {
        tag: Some("PREP".into()),
        unanalysed_only: true,
        ..GameQuery::default()
    };
    assert_eq!(archive.count_games(&query).unwrap(), 1);
    assert_eq!(archive.list_games(&query).unwrap()[0].id, first);
    assert_eq!(
        archive.get_game(&first).unwrap().unwrap().tags,
        [first_tags.clone(), vec!["Prep".into()]].concat()
    );

    let invalid_selection = [first.clone(), GameId("missing".into())];
    assert!(
        archive
            .edit_library_tag(&invalid_selection, "Prep", false)
            .is_err()
    );
    assert!(archive.set_favourites(&invalid_selection, false).is_err());
    assert_eq!(archive.count_games(&query).unwrap(), 1);
    assert!(archive.get_game(&first).unwrap().unwrap().favourite);
    assert!(archive.edit_library_tag(&both, "Practice", true).is_err());

    archive.edit_library_tag(&both, "prep", false).unwrap();
    archive.set_favourites(&both, true).unwrap();
    assert_eq!(archive.get_game(&first).unwrap().unwrap().tags, first_tags);
    assert_eq!(
        archive.get_game(&second).unwrap().unwrap().tags,
        second_tags
    );
    assert_eq!(archive.count_games(&query).unwrap(), 0);
    let favourites = GameQuery {
        favourite_only: true,
        ..GameQuery::default()
    };
    assert_eq!(archive.count_games(&favourites).unwrap(), 2);
}

#[test]
fn named_library_filters_survive_reopening_and_delete_independently() {
    let (dir, archive) = open_temp();
    let filters = serde_json::json!({"speed": "rapid", "colour": "b", "ownerResult": "loss"});
    let other = serde_json::json!({"player": "Alice", "unanalysed": true});
    archive
        .save_library_collection(" Rapid losses as Black ", Some(&filters))
        .unwrap();
    archive
        .save_library_collection("Alice", Some(&other))
        .unwrap();
    drop(archive);
    let archive = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    assert_eq!(
        archive.library_collections().unwrap()["Rapid losses as Black"],
        filters
    );
    archive
        .save_library_collection("Rapid losses as Black", None)
        .unwrap();
    assert_eq!(
        archive.library_collections().unwrap(),
        [("Alice".to_owned(), other)].into()
    );
}

#[test]
fn list_filters_sort_and_page() {
    let (_dir, archive) = seeded();
    let q = GameQuery::default();

    let all = archive.list_games(&q).unwrap();
    assert_eq!(all.len(), 3);
    let ids: Vec<&str> = all.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(
        ids,
        vec!["pgn:3", "lichess:2", "chesscom:1"],
        "newest first"
    );

    let oldest = archive
        .list_games(&GameQuery {
            sort: Some(GameSort::OldestFirst),
            ..GameQuery::default()
        })
        .unwrap();
    assert_eq!(
        oldest.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        vec!["chesscom:1", "lichess:2", "pgn:3"]
    );

    assert_eq!(
        archive
            .list_games(&GameQuery {
                platform: Some(Platform::Lichess),
                ..GameQuery::default()
            })
            .unwrap()
            .iter()
            .map(|row| row.id.as_str())
            .collect::<Vec<_>>(),
        vec!["lichess:2"]
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                speed: Some(Speed::Rapid),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .list_games(&GameQuery {
                user_color: Some(Color::Black),
                ..GameQuery::default()
            })
            .unwrap()[0]
            .id
            .as_str(),
        "lichess:2"
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                result: Some(GameResult::Draw),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    // Case-insensitive substring on either side.
    assert_eq!(
        archive
            .count_games(&GameQuery {
                player: Some("ALIC".into()),
                ..GameQuery::default()
            })
            .unwrap(),
        2
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                player: Some("  eve ".into()),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                player: Some("%".into()),
                ..GameQuery::default()
            })
            .unwrap(),
        0,
        "LIKE wildcards in the needle are literal"
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                opening_eco: Some("b12".into()),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                tag: Some("League".into()),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                favourite_only: true,
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                analysed_only: true,
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                started_after: Some(T0 + 5 * DAY),
                ..GameQuery::default()
            })
            .unwrap(),
        2
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                started_before: Some(T0 + 5 * DAY),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                started_after: Some(T0),
                started_before: Some(T0 + 20 * DAY),
                ..GameQuery::default()
            })
            .unwrap(),
        3,
        "both ends are inclusive"
    );

    let page = archive
        .list_games(&GameQuery {
            limit: Some(1),
            offset: Some(1),
            ..GameQuery::default()
        })
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id.as_str(), "lichess:2");
    assert_eq!(archive.count_games(&q).unwrap(), 3);
}

fn ids(archive: &Archive, query: &GameQuery) -> Vec<String> {
    let rows = archive.list_games(query).unwrap();
    assert_eq!(archive.count_games(query).unwrap(), rows.len() as u64);
    rows.into_iter().map(|row| row.id.0).collect()
}

#[test]
fn opening_search_matches_words_of_the_name_and_the_start_of_the_eco_code() {
    let (_dir, archive) = open_temp();
    for (id, eco, name) in [
        (
            "chesscom:1",
            Some("B90"),
            "Sicilian Defense: Najdorf Variation",
        ),
        (
            "chesscom:2",
            Some("B33"),
            "Sicilian Defense: Sveshnikov Variation",
        ),
        (
            "chesscom:3",
            Some("D85"),
            "Grünfeld Defense: Exchange Variation",
        ),
        ("chesscom:4", Some("E60"), "King\u{2019}s Indian Defense"),
        ("chesscom:5", None, "King's Gambit Accepted"),
    ] {
        let mut fixture = game(id);
        fixture.started_at = Some(T0);
        fixture.opening = Some(Opening::new(eco.map(String::from), name.into(), None));
        archive.upsert_game(&fixture).unwrap();
    }
    let mut unknown = game("chesscom:6");
    unknown.opening = None;
    archive.upsert_game(&unknown).unwrap();

    let found = |text: &str| {
        let query = GameQuery {
            opening: Some(text.into()),
            ..GameQuery::default()
        };
        ids(&archive, &query)
            .iter()
            .map(|id| id.trim_start_matches("chesscom:").to_string())
            .collect::<String>()
    };
    assert_eq!(found("sicilian"), "12");
    assert_eq!(found("Najdorf SICILIAN"), "1", "any order, every word");
    assert_eq!(found("sicilian defence"), "12");
    assert_eq!(found("grunfeld"), "3");
    assert_eq!(found("GRÜNFELD"), "3");
    assert_eq!(found("kings"), "45");
    assert_eq!(found("King's"), "45");
    assert_eq!(found("b90"), "1");
    assert_eq!(found("B9"), "1", "the start of a code");
    assert_eq!(found("b90 sveshnikov"), "");
    assert_eq!(found("100%"), "", "no wildcards");
    assert_eq!(found(" ? ").len(), 6, "no words is no filter");
}

#[test]
fn opponent_rating_uses_the_side_the_owner_did_not_play() {
    let (_dir, archive) = open_temp();
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "Alice".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .unwrap();
    for (id, white, black) in [
        (
            "chesscom:as-white",
            ("Alice", Some(2000)),
            ("Bob", Some(1500)),
        ),
        (
            "chesscom:as-black",
            ("Bob", Some(1600)),
            ("Alice", Some(2000)),
        ),
        ("chesscom:no-rating", ("Alice", Some(2000)), ("Bob", None)),
        ("chesscom:others", ("Carol", Some(2000)), ("Dana", None)),
    ] {
        let mut fixture = game(id);
        fixture.started_at = Some(T0);
        (fixture.white.name, fixture.white.rating) = (white.0.into(), white.1);
        (fixture.black.name, fixture.black.rating) = (black.0.into(), black.1);
        archive.upsert_game(&fixture).unwrap();
    }
    let found = |min, max| {
        ids(
            &archive,
            &GameQuery {
                opponent_rating_min: min,
                opponent_rating_max: max,
                ..GameQuery::default()
            },
        )
    };
    assert_eq!(
        found(Some(1500), Some(1600)),
        ["chesscom:as-black", "chesscom:as-white"],
        "both ends are inclusive"
    );
    assert_eq!(found(None, Some(1599)), ["chesscom:as-white"]);
    assert_eq!(
        found(Some(1601), None),
        ["chesscom:others"],
        "the owner's own 2000 does not count, a game of two others does"
    );
}

#[test]
fn an_archive_without_the_search_index_gains_it_and_is_searchable_before_that() {
    let (dir, archive) = seeded();
    let query = GameQuery {
        opening: Some("caro".into()),
        opponent_rating_min: Some(1),
        ..GameQuery::default()
    };
    let games = archive.list_games(&GameQuery::default()).unwrap();
    drop(archive);
    let path = dir.path().join("archive.sqlite");
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("DROP INDEX idx_games_search;").unwrap();

    // A visitor never writes, so it has to do without the index.
    let visitor = Archive::open_visitor(&path).unwrap();
    assert_eq!(ids(&visitor, &query), ["lichess:2"]);
    drop(visitor);

    let upgraded = Archive::open(&path).unwrap();
    let present: bool = raw
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE name = 'idx_games_search')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(present);
    assert_eq!(ids(&upgraded, &query), ["lichess:2"]);
    assert_eq!(upgraded.list_games(&GameQuery::default()).unwrap(), games);
    assert_eq!(upgraded.schema_version().unwrap(), SCHEMA_VERSION);
}

#[test]
fn opening_date_and_rating_searches_combine_and_page() {
    let (_dir, archive) = seeded();
    let query = GameQuery {
        opening: Some("caro".into()),
        opponent_rating_min: Some(1500),
        started_after: Some(T0 + 10 * DAY),
        started_before: Some(T0 + 11 * DAY - 1),
        platform: Some(Platform::Lichess),
        sort: Some(GameSort::RatingFirst),
        ..GameQuery::default()
    };
    assert_eq!(ids(&archive, &query), ["lichess:2"]);
    let next_page = GameQuery {
        offset: Some(1),
        ..query.clone()
    };
    assert!(archive.list_games(&next_page).unwrap().is_empty());
    let day_before = GameQuery {
        started_after: Some(T0 + 9 * DAY),
        started_before: Some(T0 + 10 * DAY - 1),
        ..query
    };
    assert!(ids(&archive, &day_before).is_empty());

    // A query from a program that does not know the newer filters still loads.
    let old: GameQuery = serde_json::from_str(
        r#"{"opening_eco": "B12", "favourite_only": false, "analysed_only": false}"#,
    )
    .unwrap();
    assert_eq!(ids(&archive, &old), ["lichess:2"]);
}

#[test]
fn summaries_carry_display_fields_and_the_users_accuracy() {
    let (_dir, archive) = seeded();
    let all = archive.list_games(&GameQuery::default()).unwrap();

    let rapid = all
        .iter()
        .find(|row| row.id.as_str() == "lichess:2")
        .unwrap();
    assert_eq!(rapid.platform, Platform::Lichess);
    assert_eq!(rapid.white.name, "Carol");
    assert_eq!(rapid.black.name, "alice");
    assert_eq!(rapid.user_color, Some(Color::Black));
    assert_eq!(rapid.speed, Some(Speed::Rapid));
    assert_eq!(rapid.time_control_raw, "600+5");
    assert_eq!(rapid.ply_count, 4);
    assert_eq!(rapid.opening.as_ref().unwrap().eco.as_deref(), Some("B12"));
    assert!(!rapid.favourite);
    // The user played Black, so Black's headline (Lichess-method) accuracy is shown.
    assert_eq!(rapid.accuracy, Some(88.25));
    assert_eq!(rapid.analysis_depth, Some(18));

    let blitz = all
        .iter()
        .find(|row| row.id.as_str() == "chesscom:1")
        .unwrap();
    assert!(blitz.favourite);
    assert_eq!(blitz.accuracy, None);
    assert_eq!(blitz.analysis_depth, None);
    assert_eq!(blitz.result, GameResult::WhiteWins);

    let daily = all.iter().find(|row| row.id.as_str() == "pgn:3").unwrap();
    assert_eq!(daily.user_color, None);
    assert_eq!(daily.opening, None);
}

#[test]
fn summary_accuracy_falls_back_to_white_when_the_user_is_unknown() {
    let (_dir, archive) = open_temp();
    let mut stored = game("chesscom:7");
    stored.user_color = None;
    archive.upsert_game(&stored).unwrap();
    archive
        .put_analysis(&analysis(
            "chesscom:7",
            AnalysisStatus::Complete,
            16,
            Some(91.0),
            Some(55.0),
        ))
        .unwrap();

    let row = &archive.list_games(&GameQuery::default()).unwrap()[0];
    assert_eq!(row.accuracy, Some(91.0));
}

#[test]
fn analysis_selection_prefers_complete_then_depth() {
    let (_dir, archive) = open_temp();
    let stored = game("chesscom:8");
    archive.upsert_game(&stored).unwrap();

    assert!(archive.get_analysis(&stored.id, None).unwrap().is_none());

    archive
        .put_analysis(&analysis(
            "chesscom:8",
            AnalysisStatus::Partial,
            24,
            Some(60.0),
            Some(61.0),
        ))
        .unwrap();
    let best = archive.get_analysis(&stored.id, None).unwrap().unwrap();
    assert_eq!(best.status, AnalysisStatus::Partial);
    assert_eq!(best.depth, 24);

    // A shallower complete analysis wins over a deeper partial one.
    archive
        .put_analysis(&analysis(
            "chesscom:8",
            AnalysisStatus::Complete,
            12,
            Some(70.0),
            Some(71.0),
        ))
        .unwrap();
    let best = archive.get_analysis(&stored.id, None).unwrap().unwrap();
    assert_eq!(best.status, AnalysisStatus::Complete);
    assert_eq!(best.depth, 12);

    // A deeper complete analysis then replaces it (one row per game + profile).
    archive
        .put_analysis(&analysis(
            "chesscom:8",
            AnalysisStatus::Complete,
            20,
            Some(75.0),
            Some(76.0),
        ))
        .unwrap();
    let best = archive.get_analysis(&stored.id, None).unwrap().unwrap();
    assert_eq!(best.depth, 20);
    assert_eq!(best.accuracy.white.overall, Some(75.0));

    // A different profile is stored separately and selected on request.
    let mut other = analysis(
        "chesscom:8",
        AnalysisStatus::Complete,
        30,
        Some(80.0),
        Some(81.0),
    );
    other.profile = common::profile("stockfish-17");
    archive.put_analysis(&other).unwrap();
    assert_eq!(
        archive
            .get_analysis(&stored.id, Some("stockfish-wasm"))
            .unwrap()
            .unwrap()
            .depth,
        20
    );
    assert_eq!(
        archive
            .get_analysis(&stored.id, Some("stockfish-17"))
            .unwrap()
            .unwrap()
            .depth,
        30
    );
    assert_eq!(
        archive
            .get_analysis(&stored.id, None)
            .unwrap()
            .unwrap()
            .depth,
        30
    );
    assert!(
        archive
            .get_analysis(&GameId("missing".into()), None)
            .unwrap()
            .is_none()
    );
    assert!(
        archive
            .put_analysis(&analysis(
                "missing",
                AnalysisStatus::Complete,
                1,
                None,
                None
            ))
            .is_err()
    );
}

#[test]
fn evals_keep_the_deepest_result_per_profile() {
    let (_dir, archive) = open_temp();
    let stored = game("chesscom:9");
    archive.upsert_game(&stored).unwrap();

    assert!(archive.get_evals(&stored.id, None).unwrap().is_none());

    archive
        .put_evals(&evals("chesscom:9", "stockfish-wasm", 12))
        .unwrap();
    archive
        .put_evals(&evals("chesscom:9", "stockfish-wasm", 20))
        .unwrap();
    // A shallower re-run does not overwrite the deeper result.
    archive
        .put_evals(&evals("chesscom:9", "stockfish-wasm", 14))
        .unwrap();
    let stored_evals = archive.get_evals(&stored.id, None).unwrap().unwrap();
    assert_eq!(stored_evals.positions[0].depth, 20);
    assert_eq!(stored_evals.game_id, stored.id);

    archive
        .put_evals(&evals("chesscom:9", "stockfish-17", 30))
        .unwrap();
    assert_eq!(
        archive
            .get_evals(&stored.id, Some("stockfish-wasm"))
            .unwrap()
            .unwrap()
            .positions[0]
            .depth,
        20
    );
    assert_eq!(
        archive
            .get_evals(&stored.id, None)
            .unwrap()
            .unwrap()
            .positions[0]
            .depth,
        30
    );

    // Evals resolve through alternate ids too.
    let alt = openply_core::ids::content_ids_for_game(&stored)[0].clone();
    assert_eq!(
        archive
            .get_evals(&GameId(alt), None)
            .unwrap()
            .unwrap()
            .positions[0]
            .depth,
        30
    );
}

#[test]
fn favourite_and_tags_persist_and_show_in_summaries() {
    let (_dir, archive) = seeded();
    let id = GameId("chesscom:1".into());

    archive.set_favourite(&id, true).unwrap();
    archive
        .set_tags(&id, &["opening".into(), "league".into(), "opening".into()])
        .unwrap();

    let stored = archive.get_game(&id).unwrap().unwrap();
    assert!(stored.favourite);
    assert_eq!(
        stored.tags,
        vec!["opening".to_string(), "league".to_string()]
    );

    let row = archive
        .list_games(&GameQuery {
            tag: Some("opening".into()),
            ..GameQuery::default()
        })
        .unwrap();
    assert_eq!(row.len(), 1);
    assert!(row[0].favourite);

    archive.set_favourite(&id, false).unwrap();
    assert!(!archive.get_game(&id).unwrap().unwrap().favourite);
    assert_eq!(
        archive
            .count_games(&GameQuery {
                favourite_only: true,
                ..GameQuery::default()
            })
            .unwrap(),
        0
    );

    assert!(
        archive
            .set_favourite(&GameId("missing".into()), true)
            .is_err()
    );
    assert!(archive.set_tags(&GameId("missing".into()), &[]).is_err());
}

#[test]
fn v14_merges_case_variants_per_platform_and_keeps_pending_games() {
    use openply_core::archive::AccountSyncCheckpoint;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("v14.sqlite");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            r#"
        CREATE TABLE accounts (
            platform TEXT NOT NULL, username TEXT NOT NULL, synced_until INTEGER,
            last_sync_at INTEGER, enabled INTEGER NOT NULL, is_owner INTEGER NOT NULL,
            sync_checkpoint TEXT, PRIMARY KEY (platform, username));
        INSERT INTO accounts VALUES
            ('lichess','Alice',10,40,0,1,'{"through_ms":10,"pending_game_ids":["Ab"]}'),
            ('lichess','alice',20,30,1,0,'{"through_ms":20,"pending_game_ids":["aB"]}'),
            ('lichess','ALICE',NULL,NULL,1,0,NULL),
            ('chesscom','Alice',NULL,NULL,1,1,NULL);
        PRAGMA user_version = 14;"#,
        )
        .unwrap();
    let expected = AccountSyncCheckpoint {
        through_ms: 20,
        pending_game_ids: ["Ab".into(), "aB".into()].into(),
        ..AccountSyncCheckpoint::default()
    };
    for _ in 0..2 {
        let archive = Archive::open(&path).unwrap();
        let accounts = archive.list_accounts().unwrap();
        assert_eq!(accounts.len(), 2);
        let mut account = accounts[1].clone();
        assert_eq!(account.username, "Alice");
        assert_eq!(account.synced_until, Some(20));
        assert_eq!(account.last_sync_at, Some(40));
        assert!(account.enabled && account.is_owner);
        account.username = "aLiCe".into();
        account.synced_until = None;
        account.last_sync_at = None;
        archive.upsert_account(&account).unwrap();
        assert_eq!(archive.list_accounts().unwrap(), accounts);
        assert_eq!(
            archive.account_sync_checkpoint(&account).unwrap().as_ref(),
            Some(&expected)
        );
    }
    let archive = Archive::open(&path).unwrap();
    archive.remove_account(Platform::Lichess, "alICE").unwrap();
    let remaining = archive.list_accounts().unwrap();
    assert_eq!(remaining.len(), 1);
    assert_eq!(remaining[0].platform, Platform::ChessCom);
}

#[test]
fn accounts_round_trip() {
    let (_dir, archive) = open_temp();
    assert!(archive.list_accounts().unwrap().is_empty());

    let account = LinkedAccount {
        platform: Platform::ChessCom,
        username: "alice".into(),
        synced_until: Some(T0),
        last_sync_at: Some(T0 + 1000),
        enabled: true,
        is_owner: true,
    };
    archive.upsert_account(&account).unwrap();

    let lichess = LinkedAccount {
        platform: Platform::Lichess,
        username: "Alice".into(),
        synced_until: None,
        last_sync_at: None,
        enabled: false,
        is_owner: true,
    };
    archive.upsert_account(&lichess).unwrap();

    let accounts = archive.list_accounts().unwrap();
    assert_eq!(accounts.len(), 2);
    assert_eq!(accounts[0].platform, Platform::ChessCom);
    assert_eq!(accounts[0], account);

    let mut paused = account.clone();
    paused.enabled = false;
    paused.synced_until = Some(T0 + DAY);
    archive.upsert_account(&paused).unwrap();
    let accounts = archive.list_accounts().unwrap();
    assert_eq!(accounts.len(), 2, "upsert keys on platform + username");
    assert_eq!(accounts[0], paused);

    archive.remove_account(Platform::ChessCom, "alice").unwrap();
    let accounts = archive.list_accounts().unwrap();
    assert_eq!(accounts.len(), 1);
    assert_eq!(accounts[0].platform, Platform::Lichess);
}

#[test]
fn settings_store_json_values() {
    let (_dir, archive) = open_temp();
    assert!(archive.get_setting("theme").unwrap().is_none());

    archive
        .set_setting(
            "theme",
            &serde_json::json!({"name": "walnut", "dark": true}),
        )
        .unwrap();
    assert_eq!(
        archive.get_setting("theme").unwrap().unwrap(),
        serde_json::json!({"name": "walnut", "dark": true})
    );

    archive
        .set_setting("depth", &serde_json::json!(20))
        .unwrap();
    assert_eq!(
        archive.get_setting("depth").unwrap().unwrap(),
        serde_json::json!(20)
    );

    archive
        .set_setting("theme", &serde_json::json!("slate"))
        .unwrap();
    assert_eq!(
        archive.get_setting("theme").unwrap().unwrap(),
        serde_json::json!("slate")
    );
}

#[test]
fn position_cache_stores_json_by_fen_and_survives_reopening() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("positions.sqlite");
    let fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
    let entry = serde_json::json!({"fetched_at_ms": 1234, "lookup": "Miss"});
    {
        let archive = Archive::open(&path).expect("open");
        assert!(archive.get_cached_position(fen).unwrap().is_none());
        archive.put_cached_position(fen, &entry).unwrap();
        assert_eq!(
            archive.get_cached_position(fen).unwrap(),
            Some(entry.clone())
        );
    }
    let reopened = Archive::open(&path).expect("reopen");
    assert_eq!(reopened.get_cached_position(fen).unwrap(), Some(entry));
}

#[test]
fn batched_position_cache_round_trips_many_keys() {
    let (_dir, archive) = open_temp();
    let entries: Vec<(String, serde_json::Value)> = (0..12)
        .map(|i| {
            (
                format!("local:p:fen-{i}"),
                serde_json::json!({ "depth": 18, "i": i }),
            )
        })
        .collect();
    archive.put_cached_positions(&entries).unwrap();

    let keys: Vec<String> = (0..15).map(|i| format!("local:p:fen-{i}")).collect();
    let loaded = archive.get_cached_positions(&keys).unwrap();
    assert_eq!(loaded.len(), 12);
    assert_eq!(loaded["local:p:fen-5"]["i"], 5);
    assert!(!loaded.contains_key("local:p:fen-14"));
}

#[test]
fn put_evals_and_analysis_stores_both_atomically() {
    let (_dir, archive) = open_temp();
    let stored = game("chesscom:atomic");
    archive.upsert_game(&stored).unwrap();

    let e = evals("chesscom:atomic", "stockfish", 18);
    let a = analysis(
        "chesscom:atomic",
        AnalysisStatus::Complete,
        18,
        Some(91.0),
        Some(88.0),
    );
    archive.put_evals_and_analysis(&e, &a).unwrap();

    assert_eq!(
        archive
            .get_evals(&stored.id, None)
            .unwrap()
            .unwrap()
            .positions[0]
            .depth,
        18
    );
    assert_eq!(
        archive
            .get_analysis(&stored.id, None)
            .unwrap()
            .unwrap()
            .depth,
        18
    );
}

#[test]
fn two_handles_share_one_file() {
    let dir = tempfile::tempdir().expect("temp dir");
    let path = dir.path().join("shared.sqlite");
    let writer = Archive::open(&path).expect("first handle");
    let link_host = Archive::open(&path).expect("second handle");

    for index in 0..10 {
        let mut first = game(&format!("chesscom:{index}"));
        first.started_at = Some(T0 + i64::from(index) * DAY / 10);
        writer.upsert_game(&first).unwrap();

        let mut second = game(&format!("lichess:{index}"));
        second.platform = Platform::Lichess;
        second.source = openply_core::Source::Lichess;
        second.external_id = Some(index.to_string());
        second.url = Some(format!("https://lichess.org/{index}"));
        second.started_at = Some(T0 + i64::from(index) * DAY / 10 + 1);
        link_host.upsert_game(&second).unwrap();
    }

    assert_eq!(writer.count_games(&GameQuery::default()).unwrap(), 20);
    assert_eq!(link_host.count_games(&GameQuery::default()).unwrap(), 20);
    assert_eq!(writer.list_games(&GameQuery::default()).unwrap().len(), 20);

    // Writes from the second handle are visible to the first and vice versa.
    assert!(
        writer
            .get_game(&GameId("lichess:9".into()))
            .unwrap()
            .is_some()
    );
    assert!(
        link_host
            .get_game(&GameId("chesscom:9".into()))
            .unwrap()
            .is_some()
    );

    let journal_mode: String = rusqlite::Connection::open(&path)
        .expect("third read-only handle")
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal_mode.to_lowercase(), "wal", "shared file uses WAL");
}

#[test]
fn in_memory_archive_works_without_a_file() {
    let archive = Archive::open_in_memory().expect("memory archive");
    assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
    archive.upsert_game(&game("chesscom:1")).unwrap();
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);
}

#[test]
fn a_stored_game_round_trips_every_field() {
    let (_dir, archive) = open_temp();
    let mut stored = game("pgn:otb-1");
    stored.source = openply_core::Source::Pgn;
    stored.platform = Platform::Otb;
    stored.external_id = None;
    stored.url = None;
    stored.white.name = "Ólafur Þór".into();
    stored.black.name = "Ana María".into();
    stored.white.rating = None;
    stored.black.title = Some("IM".into());
    stored.user_color = Some(Color::Black);
    stored.result = GameResult::Unknown;
    stored.termination = None;
    stored.rated = None;
    stored.started_at = None;
    stored.time_control = openply_core::TimeControl {
        raw: "40/5400+30:1800+30".into(),
        initial_ms: 5_400_000,
        increment_ms: 30_000,
        delay_ms: 5_000,
        delay_kind: openply_core::DelayKind::Bronstein,
        periods: vec![
            openply_core::Period {
                moves: Some(40),
                seconds: 5_400,
            },
            openply_core::Period {
                moves: None,
                seconds: 1_800,
            },
        ],
        daily_seconds_per_move: None,
        speed: None,
        speed_origin: openply_core::SpeedOrigin::Derived,
    };
    stored.opening = Some(openply_core::Opening::new(
        None,
        "Uncommon line".into(),
        None,
    ));
    stored.pgn = "[Event \"Club night\"]\n\n1. e4 e5 *".into();
    stored.tags = vec!["otb".into(), "club".into()];
    stored.favourite = true;
    stored.moves = common::moves();
    stored.imported_at = T0;
    stored.updated_at = T0 + DAY;

    archive.upsert_game(&stored).unwrap();
    let read = archive.get_game(&stored.id).unwrap().expect("stored");

    let mut expected = stored.clone();
    expected.alternate_ids = openply_core::ids::content_ids_for_game(&stored);
    expected.user_color = None;
    assert_eq!(
        read, expected,
        "OTB has no platform account, so its derived owner side is Neither"
    );
}

#[test]
fn only_games_classified_by_another_opening_book_are_listed_for_reclassification() {
    let (_dir, archive) = open_temp();
    let opening = |version: Option<&str>| {
        let opening = Opening::new(Some("C20".into()), "King's Pawn Game".into(), Some(1));
        Some(match version {
            Some(version) => opening.with_book_version(version),
            None => opening,
        })
    };
    for (id, opening) in [
        ("chesscom:current", opening(Some("book-2"))),
        ("chesscom:older", opening(Some("book-1"))),
        ("chesscom:unversioned", opening(None)),
        ("chesscom:unnamed", None),
    ] {
        let mut game = game(id);
        game.opening = opening;
        archive.upsert_game(&game).unwrap();
    }
    let listed = || {
        let mut ids: Vec<_> = archive
            .games_with_other_opening_book("book-2")
            .unwrap()
            .into_iter()
            .map(|id| id.0)
            .collect();
        ids.sort();
        ids
    };
    assert_eq!(
        listed(),
        ["chesscom:older", "chesscom:unnamed", "chesscom:unversioned"]
    );
    archive
        .set_opening(&GameId("chesscom:unnamed".into()), opening(Some("book-2")))
        .unwrap();
    assert_eq!(listed(), ["chesscom:older", "chesscom:unversioned"]);
}

#[test]
fn the_opening_book_check_uses_its_index_and_lists_games_in_stored_order() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let archive = Archive::open(&path).unwrap();
    let versions = [
        Some("book-3"),
        None,
        Some("book-1"),
        Some("book-2"),
        Some("bücher"),
        Some(""),
    ];
    for (index, version) in versions.into_iter().enumerate() {
        let mut game = game(&format!("chesscom:{}", 9 - index));
        game.opening = version.map(|version| {
            Opening::new(None, "King's Pawn Game".into(), Some(1)).with_book_version(version)
        });
        archive.upsert_game(&game).unwrap();
    }
    let listed = |archive: &Archive, book: &str| -> Vec<String> {
        let ids = archive.games_with_other_opening_book(book).unwrap();
        ids.into_iter().map(|id| id.0).collect()
    };
    let others = |own: usize| -> Vec<String> {
        let rest = (0..versions.len()).filter(|index| *index != own);
        rest.map(|index| format!("chesscom:{}", 9 - index))
            .collect()
    };
    assert_eq!(listed(&archive, "book-2"), others(3));
    assert_eq!(listed(&archive, "bücher"), others(4));
    assert_eq!(listed(&archive, "book-4").len(), versions.len());

    // An archive from an older version has no such index: same answer, and opening it adds one.
    drop(archive);
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch("DROP INDEX idx_games_opening_book")
        .unwrap();
    let visitor = Archive::open_visitor(&path).unwrap();
    assert_eq!(listed(&visitor, "book-2"), others(3));
    drop(visitor);
    let archive = Archive::open(&path).unwrap();
    assert_eq!(listed(&archive, "book-2"), others(3));

    let value = "CASE WHEN json_valid(game_json) THEN json_extract(game_json, '$.opening.book_version') END";
    let plan: Vec<String> = rusqlite::Connection::open(&path)
        .unwrap()
        .prepare(&format!(
            "EXPLAIN QUERY PLAN SELECT id FROM games
             WHERE {value} IS NULL OR {value} < ?1 OR {value} > ?1 ORDER BY +rowid"
        ))
        .unwrap()
        .query_map(["book-2"], |row| row.get(3))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    let searches = plan
        .iter()
        .filter(|step| step.contains("idx_games_opening_book"));
    assert_eq!(searches.count(), 3, "{plan:?}");
}

#[test]
fn undated_games_sort_last_and_are_excluded_from_range_filters() {
    let (_dir, archive) = open_temp();

    let mut older = game("chesscom:1");
    older.started_at = Some(T0);
    let mut newer = game("chesscom:2");
    newer.started_at = Some(T0 + DAY);
    let mut undated = game("pgn:3");
    undated.id = GameId("pgn:3".into());
    undated.started_at = None;

    for fixture in [&undated, &newer, &older] {
        archive.upsert_game(fixture).unwrap();
    }

    let ids = |query: &GameQuery| -> Vec<String> {
        archive
            .list_games(query)
            .unwrap()
            .into_iter()
            .map(|row| row.id.0)
            .collect()
    };
    assert_eq!(
        ids(&GameQuery::default()),
        vec!["chesscom:2", "chesscom:1", "pgn:3"]
    );
    assert_eq!(
        ids(&GameQuery {
            sort: Some(GameSort::OldestFirst),
            ..GameQuery::default()
        }),
        vec!["chesscom:1", "chesscom:2", "pgn:3"]
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                started_after: Some(0),
                ..GameQuery::default()
            })
            .unwrap(),
        2
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                started_before: Some(T0 + 10 * DAY),
                ..GameQuery::default()
            })
            .unwrap(),
        2
    );
}

/// Three games that separate the accuracy sort from the rating sort: the user's own side is what
/// both rank, and a game with no analysis and no ratings must land last either way.
fn ranked() -> (tempfile::TempDir, Archive) {
    let (dir, archive) = open_temp();
    for (platform, username) in [(Platform::ChessCom, "Alice"), (Platform::Lichess, "Bob")] {
        archive
            .upsert_account(&LinkedAccount {
                platform,
                username: username.into(),
                synced_until: None,
                last_sync_at: None,
                enabled: true,
                is_owner: true,
            })
            .unwrap();
    }

    // White to play for the archive owner, accuracy 60, own rating 2000.
    let mut own_white = game("chesscom:10");
    own_white.user_color = Some(Color::White);
    own_white.started_at = Some(T0);
    // Black for the archive owner, accuracy 95, own rating 2400.
    let mut own_black = game("lichess:11");
    own_black.platform = Platform::Lichess;
    own_black.source = openply_core::Source::Lichess;
    own_black.user_color = Some(Color::Black);
    own_black.black.rating = Some(2400);
    own_black.started_at = Some(T0 + DAY);
    // No colour and no ratings: the sort must not invent a rank for it.
    let mut unknown = game("pgn:12");
    unknown.id = GameId("pgn:12".into());
    unknown.user_color = None;
    unknown.white.name = "Carol".into();
    unknown.black.name = "Dana".into();
    unknown.white.rating = None;
    unknown.black.rating = None;
    unknown.started_at = Some(T0 + 2 * DAY);

    for fixture in [&own_white, &own_black, &unknown] {
        archive.upsert_game(fixture).unwrap();
    }
    archive
        .put_analysis(&analysis(
            "chesscom:10",
            AnalysisStatus::Complete,
            18,
            Some(60.0),
            Some(40.0),
        ))
        .unwrap();
    archive
        .put_analysis(&analysis(
            "lichess:11",
            AnalysisStatus::Complete,
            18,
            Some(50.0),
            Some(95.0),
        ))
        .unwrap();

    (dir, archive)
}

#[test]
fn the_sort_names_are_the_wire_names() {
    for (sort, name) in [
        (GameSort::NewestFirst, "newest_first"),
        (GameSort::OldestFirst, "oldest_first"),
        (GameSort::AccuracyFirst, "accuracy_first"),
        (GameSort::RatingFirst, "rating_first"),
    ] {
        assert_eq!(serde_json::to_value(sort).unwrap(), name);
        let parsed: GameSort = serde_json::from_str(&format!("\"{name}\"")).unwrap();
        assert_eq!(parsed, sort);
    }
    assert!(
        serde_json::from_str::<GameSort>("\"opponent_first\"").is_err(),
        "an undeclared sort stays a wire error"
    );
}

#[test]
fn accuracy_sort_ranks_the_archive_owners_side_and_puts_unknowns_last() {
    let (_dir, archive) = ranked();
    let ids: Vec<String> = archive
        .list_games(&GameQuery {
            sort: Some(GameSort::AccuracyFirst),
            ..GameQuery::default()
        })
        .unwrap()
        .into_iter()
        .map(|row| row.id.0)
        .collect();
    assert_eq!(
        ids,
        vec!["lichess:11", "chesscom:10", "pgn:12"],
        "95 (black) before 60 (white): the user's side decides, not white's"
    );
}

#[test]
fn rating_sort_ranks_the_archive_owners_rating_and_puts_unknowns_last() {
    let (_dir, archive) = ranked();
    let ids: Vec<String> = archive
        .list_games(&GameQuery {
            sort: Some(GameSort::RatingFirst),
            ..GameQuery::default()
        })
        .unwrap()
        .into_iter()
        .map(|row| row.id.0)
        .collect();
    assert_eq!(
        ids,
        vec!["lichess:11", "chesscom:10", "pgn:12"],
        "2400 (black) before 2000 (white); the game without ratings goes last"
    );
}

#[test]
fn owner_sorts_use_derived_sides_and_white_for_both_and_neither() {
    let (_dir, archive) = open_temp();
    for username in ["Alice", "Bob"] {
        archive
            .upsert_account(&LinkedAccount {
                platform: Platform::ChessCom,
                username: username.into(),
                synced_until: None,
                last_sync_at: None,
                enabled: true,
                is_owner: true,
            })
            .unwrap();
    }
    let mut both = game("chesscom:owner-sort-both");
    both.user_color = Some(Color::Black);
    both.white.rating = Some(1000);
    both.black.rating = Some(3000);
    both.started_at = Some(T0);
    let mut neither = game("chesscom:owner-sort-neither");
    neither.white.name = "Carol".into();
    neither.black.name = "Dana".into();
    neither.user_color = Some(Color::Black);
    neither.white.rating = Some(1500);
    neither.black.rating = Some(2500);
    neither.started_at = Some(T0 + DAY);
    for fixture in [&both, &neither] {
        archive.upsert_game(fixture).unwrap();
    }
    archive
        .put_analysis(&analysis(
            both.id.as_str(),
            AnalysisStatus::Complete,
            18,
            Some(60.0),
            Some(10.0),
        ))
        .unwrap();
    archive
        .put_analysis(&analysis(
            neither.id.as_str(),
            AnalysisStatus::Complete,
            18,
            Some(50.0),
            Some(99.0),
        ))
        .unwrap();

    let ids = |sort| {
        archive
            .list_games(&GameQuery {
                sort: Some(sort),
                ..GameQuery::default()
            })
            .unwrap()
            .into_iter()
            .map(|row| row.id.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(GameSort::AccuracyFirst),
        ["chesscom:owner-sort-both", "chesscom:owner-sort-neither"],
        "Both and Neither retain the unknown-side white accuracy fallback"
    );
    assert_eq!(
        ids(GameSort::RatingFirst),
        ["chesscom:owner-sort-neither", "chesscom:owner-sort-both"],
        "Both and Neither retain the unknown-side white rating fallback"
    );
}

#[test]
fn games_containing_a_placement_are_listed_newest_first() {
    let (_dir, archive) = open_temp();
    let after_nc6 = "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R";
    for (id, started_at, plies) in [
        ("chesscom:old", Some(T0), 4),
        ("chesscom:undated", None, 4),
        ("chesscom:new", Some(T0 + DAY), 4),
        ("chesscom:short", Some(T0 + 2 * DAY), 3),
    ] {
        let mut game = game(id);
        game.started_at = started_at;
        game.moves.truncate(plies);
        archive.upsert_game(&game).unwrap();
    }
    let ids = |placement| {
        archive
            .games_containing_placement(placement)
            .unwrap()
            .into_iter()
            .map(|id| id.0)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        ids(after_nc6),
        ["chesscom:new", "chesscom:old", "chesscom:undated"]
    );
    assert_eq!(
        ids("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR").len(),
        4,
        "the start position counts too"
    );
    assert!(ids("8/8/8/4k3/8/4K3/8/8").is_empty());
}

#[test]
fn the_new_sorts_still_page_and_filter() {
    let (_dir, archive) = ranked();
    let page = archive
        .list_games(&GameQuery {
            sort: Some(GameSort::AccuracyFirst),
            limit: Some(1),
            offset: Some(1),
            ..GameQuery::default()
        })
        .unwrap();
    assert_eq!(page.len(), 1);
    assert_eq!(page[0].id.0, "chesscom:10");
    assert_eq!(
        archive
            .count_games(&GameQuery {
                platform: Some(Platform::Lichess),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
}

#[test]
fn per_game_owner_override_takes_precedence_and_survives_reimport_and_pgn_edit() {
    let (_dir, archive) = open_temp();
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "Alice".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .unwrap();

    // OTB / pasted game has no linked account match by default -> Neither.
    let mut otb = game("otb:club-round-1");
    otb.platform = Platform::Otb;
    otb.white.name = "Me OTB".into();
    otb.black.name = "Club Rival".into();
    otb.result = GameResult::BlackWins;
    archive.upsert_game(&otb).unwrap();

    assert_eq!(archive.get_game_owner_override(&otb.id).unwrap(), None);
    assert_eq!(
        archive.get_game_owner_side(&otb.id).unwrap(),
        Some(OwnerSide::Neither)
    );
    assert_eq!(archive.get_game(&otb.id).unwrap().unwrap().user_color, None);

    // Mark Black as ourselves -> user_color = Black, owner_result = Win (Black won).
    let eff = archive
        .set_game_owner_override(&otb.id, Some(OwnerSide::Black))
        .unwrap();
    assert_eq!(eff, OwnerSide::Black);
    assert_eq!(
        archive.get_game_owner_override(&otb.id).unwrap(),
        Some(OwnerSide::Black)
    );
    assert_eq!(
        archive.get_game(&otb.id).unwrap().unwrap().user_color,
        Some(Color::Black)
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                owner_result: Some(OwnerResult::Win),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        archive
            .count_games(&GameQuery {
                user_color: Some(Color::Black),
                ..GameQuery::default()
            })
            .unwrap(),
        1
    );

    // Re-importing or editing PGN preserves the explicit per-game override.
    let mut reimported = otb.clone();
    reimported.white.rating = Some(1900);
    archive.upsert_game(&reimported).unwrap();
    assert_eq!(
        archive.get_game_owner_override(&otb.id).unwrap(),
        Some(OwnerSide::Black)
    );
    assert_eq!(
        archive.get_game(&otb.id).unwrap().unwrap().user_color,
        Some(Color::Black)
    );

    let stored = archive.get_game(&otb.id).unwrap().unwrap();
    let mut edited = stored.clone();
    edited.pgn = format!("{}\n", stored.pgn);
    archive.save_game_pgn(&stored, &edited).unwrap();
    assert_eq!(
        archive.get_game_owner_override(&otb.id).unwrap(),
        Some(OwnerSide::Black)
    );

    // Account-matched game can also be overridden to Neither and restored to Auto (None).
    let synced = game("chesscom:override-test");
    archive.upsert_game(&synced).unwrap();
    assert_eq!(
        archive.get_game(&synced.id).unwrap().unwrap().user_color,
        Some(Color::White)
    );
    assert_eq!(
        archive
            .set_game_owner_override(&synced.id, Some(OwnerSide::Neither))
            .unwrap(),
        OwnerSide::Neither
    );
    assert_eq!(
        archive.get_game(&synced.id).unwrap().unwrap().user_color,
        None
    );
    assert_eq!(
        archive.set_game_owner_override(&synced.id, None).unwrap(),
        OwnerSide::White
    );
    assert_eq!(
        archive.get_game(&synced.id).unwrap().unwrap().user_color,
        Some(Color::White)
    );
}

fn revision_of(archive: &Archive, id: &GameId) -> openply_core::archive::GameRevision {
    archive
        .list_games_with_revisions(&GameQuery::default())
        .unwrap()
        .into_iter()
        .find(|(summary, _)| summary.id == *id)
        .map(|(_, revision)| revision)
        .expect("listed")
}

#[test]
fn game_revisions_change_with_content_and_only_with_content() {
    let (dir, archive) = open_temp();
    let stored = game("chesscom:rev");
    let id = archive.upsert_game(&stored).unwrap().game_id;
    let first = revision_of(&archive, &id);
    assert!(first.game > 0);
    assert_eq!(first.analysis, None);

    // A sync that finds the same game rewrites an identical row: the revision holds.
    assert_eq!(
        archive.upsert_game(&stored).unwrap().outcome,
        UpsertOutcome::Duplicate
    );
    assert_eq!(revision_of(&archive, &id), first);

    archive.set_favourite(&id, true).unwrap();
    let favourite = revision_of(&archive, &id);
    assert!(favourite.game > first.game);

    archive
        .set_game_owner_override(&id, Some(OwnerSide::Black))
        .unwrap();
    let overridden = revision_of(&archive, &id);
    assert!(overridden.game > favourite.game);

    // Another game's change does not touch this one.
    archive.upsert_game(&game("chesscom:rev-other")).unwrap();
    assert_eq!(revision_of(&archive, &id), overridden);

    drop(archive);
    let reopened = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
    assert_eq!(revision_of(&reopened, &id), overridden);
}

#[test]
fn analysis_revisions_follow_the_row_the_review_reads() {
    let (_dir, archive) = open_temp();
    let id = archive
        .upsert_game(&game("chesscom:rev-analysis"))
        .unwrap()
        .game_id;
    let partial = analysis(id.as_str(), AnalysisStatus::Partial, 12, Some(60.0), None);
    archive.put_analysis(&partial).unwrap();
    let first = revision_of(&archive, &id).analysis.expect("analysed");

    archive.put_analysis(&partial).unwrap();
    assert_eq!(revision_of(&archive, &id).analysis, Some(first));

    let complete = analysis(id.as_str(), AnalysisStatus::Complete, 18, Some(70.0), None);
    archive.put_analysis(&complete).unwrap();
    let second = revision_of(&archive, &id).analysis.unwrap();
    assert!(second > first);

    // Two equally good analyses from different engines: the list and the review agree on one.
    let mut tied = complete.clone();
    tied.profile = common::profile("aaa-engine");
    tied.accuracy.white.overall = Some(80.0);
    archive.put_analysis(&tied).unwrap();
    let (summary, revision) = archive
        .list_games_with_revisions(&GameQuery::default())
        .unwrap()
        .into_iter()
        .find(|(summary, _)| summary.id == id)
        .unwrap();
    let best = archive.get_analysis(&id, None).unwrap().unwrap();
    assert_eq!(best.profile.id, "aaa-engine");
    assert_eq!(summary.accuracy, Some(80.0));
    assert!(revision.analysis.unwrap() > second);
}

#[test]
fn a_v8_archive_gains_revisions_and_its_rows_start_at_zero() {
    let (dir, archive) = open_temp();
    let id = archive.upsert_game(&game("chesscom:v8")).unwrap().game_id;
    archive
        .put_analysis(&analysis(
            id.as_str(),
            AnalysisStatus::Complete,
            18,
            Some(70.0),
            None,
        ))
        .unwrap();
    drop(archive);
    let path = dir.path().join("archive.sqlite");
    {
        // Back to the v8 layout: no counter, no triggers, no revision columns.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(
            "DROP TRIGGER games_revision_on_insert;
             DROP TRIGGER games_revision_on_update;
             DROP TRIGGER analyses_revision_on_insert;
             DROP TRIGGER analyses_revision_on_update;
             DROP TABLE revision_counter;
             ALTER TABLE games DROP COLUMN revision;
             ALTER TABLE analyses DROP COLUMN revision;
             PRAGMA user_version = 8;",
        )
        .unwrap();
    }
    let archive = Archive::open(&path).unwrap();
    assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
    let migrated = revision_of(&archive, &id);
    assert_eq!(migrated.game, 0);
    assert_eq!(migrated.analysis, Some(0));
    archive.set_favourite(&id, true).unwrap();
    assert!(revision_of(&archive, &id).game > 0);
}

/// An archived game with a complete analysis and full evals for every position.
fn analysed_game(archive: &Archive, id: &str) -> openply_core::Game {
    let mut incoming = game(id);
    incoming.pgn = "1. e4 e5 2. Nf3 Nc6 *".into();
    let id = archive.upsert_game(&incoming).unwrap().game_id;
    let stored = archive.get_game(&id).unwrap().unwrap();
    archive
        .put_evals_and_analysis(
            &game_evals(&stored, "stockfish-17", 18),
            &analysis(id.as_str(), AnalysisStatus::Complete, 18, None, None),
        )
        .unwrap();
    stored
}

fn record(ply: u16, san: &str, uci: &str, fen_after: &str) -> openply_core::MoveRecord {
    openply_core::MoveRecord {
        ply,
        san: san.into(),
        uci: uci.into(),
        fen_after: fen_after.into(),
        clock_ms: None,
        think_ms: None,
    }
}

#[test]
fn a_late_move_correction_keeps_the_evals_of_the_unchanged_prefix() {
    let (_dir, archive) = open_temp();
    let stored = analysed_game(&archive, "chesscom:prefix");

    // The scoresheet said 2...Nc6, the game went 2...d6.
    let mut edited = stored.clone();
    edited.moves[3] = record(
        4,
        "d6",
        "d7d6",
        "rnbqkbnr/ppp2ppp/3p4/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 0 3",
    );
    edited.pgn = "1. e4 e5 2. Nf3 d6 *".into();
    let outcome = archive
        .save_game_pgn_with_outcome(&stored, &edited)
        .unwrap();
    assert!(outcome.invalidated);
    assert!(!outcome.positions_unchanged);
    assert_eq!(outcome.preserved_plies, 3);
    assert_eq!(outcome.retained_positions, 4);

    // The graded analysis and the game-shaped evals are gone; the prefix seeds the next run.
    assert!(archive.get_analysis(&stored.id, None).unwrap().is_none());
    assert!(archive.get_evals(&stored.id, None).unwrap().is_none());
    let retained = archive.get_retained_evals(&stored.id).unwrap();
    let mut fens: Vec<&str> = retained.iter().map(|eval| eval.fen.as_str()).collect();
    fens.sort();
    let mut expected: Vec<&str> = std::iter::once(openply_core::START_FEN)
        .chain(stored.moves[..3].iter().map(|m| m.fen_after.as_str()))
        .collect();
    expected.sort();
    assert_eq!(fens, expected);
    assert!(retained.iter().all(|eval| eval.depth == 18));

    // Storing a full run for the edited moves supersedes what was kept.
    let current = archive.get_game(&stored.id).unwrap().unwrap();
    archive
        .put_evals(&game_evals(&current, "stockfish-17", 12))
        .unwrap();
    assert!(archive.get_retained_evals(&stored.id).unwrap().is_empty());
}

#[test]
fn a_reordered_game_keeps_the_positions_it_still_reaches() {
    let (_dir, archive) = open_temp();
    let stored = analysed_game(&archive, "chesscom:transposed");

    // 1. Nf3 Nc6 2. e4 e5 reaches the stored game's final position by another move order.
    let mut edited = stored.clone();
    edited.moves = vec![
        record(
            1,
            "Nf3",
            "g1f3",
            "rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R b KQkq - 1 1",
        ),
        record(
            2,
            "Nc6",
            "b8c6",
            "r1bqkbnr/pppppppp/2n5/8/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 2 2",
        ),
        record(
            3,
            "e4",
            "e2e4",
            "r1bqkbnr/pppppppp/2n5/8/4P3/5N2/PPPP1PPP/RNBQKB1R b KQkq - 0 2",
        ),
        record(
            4,
            "e5",
            "e7e5",
            "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 0 3",
        ),
    ];
    edited.pgn = "1. Nf3 Nc6 2. e4 e5 *".into();
    let outcome = archive
        .save_game_pgn_with_outcome(&stored, &edited)
        .unwrap();
    assert!(outcome.invalidated);
    assert_eq!(outcome.preserved_plies, 0);
    // The start position (by index) and the final position (by transposition).
    assert_eq!(outcome.retained_positions, 2);
    let fens: Vec<String> = archive
        .get_retained_evals(&stored.id)
        .unwrap()
        .into_iter()
        .map(|eval| eval.fen)
        .collect();
    assert!(fens.contains(&openply_core::START_FEN.to_string()));
    assert!(fens.contains(&stored.moves[3].fen_after));
}

#[test]
fn a_second_edit_before_reanalysis_filters_what_the_first_kept() {
    let (_dir, archive) = open_temp();
    let stored = analysed_game(&archive, "chesscom:twice");

    let mut first = stored.clone();
    first.moves.truncate(3);
    first.pgn = "1. e4 e5 2. Nf3 *".into();
    let outcome = archive.save_game_pgn_with_outcome(&stored, &first).unwrap();
    assert_eq!(outcome.retained_positions, 4);

    let previous = archive.get_game(&stored.id).unwrap().unwrap();
    let mut second = previous.clone();
    second.moves.truncate(1);
    second.pgn = "1. e4 *".into();
    let outcome = archive
        .save_game_pgn_with_outcome(&previous, &second)
        .unwrap();
    assert!(outcome.invalidated);
    assert_eq!(outcome.preserved_plies, 1);
    assert_eq!(outcome.retained_positions, 2);
    assert_eq!(archive.get_retained_evals(&stored.id).unwrap().len(), 2);
}

#[test]
fn a_new_start_position_keeps_only_positions_the_game_still_reaches() {
    let (_dir, archive) = open_temp();
    let stored = analysed_game(&archive, "chesscom:setup");

    // The game is re-entered from after 1. e4 e5 (a set-up position), with the same moves after.
    let mut edited = stored.clone();
    edited.initial_fen = stored.moves[1].fen_after.clone();
    edited.moves = vec![
        record(1, "Nf3", "g1f3", &stored.moves[2].fen_after),
        record(2, "Nc6", "b8c6", &stored.moves[3].fen_after),
    ];
    edited.pgn = "[SetUp \"1\"]\n\n2. Nf3 Nc6 *".into();
    let outcome = archive
        .save_game_pgn_with_outcome(&stored, &edited)
        .unwrap();
    assert!(outcome.invalidated);
    assert_eq!(outcome.preserved_plies, 0);
    assert_eq!(outcome.retained_positions, 3);
}

#[test]
fn a_clock_or_rating_correction_keeps_the_evals_in_place() {
    let (_dir, archive) = open_temp();
    let stored = analysed_game(&archive, "chesscom:clocks");

    let mut edited = stored.clone();
    edited.moves[2].clock_ms = Some(170_000);
    edited.black.rating = Some(1950);
    edited.pgn = "1. e4 e5 2. Nf3 { [%clk 0:02:50] } Nc6 *".into();
    let outcome = archive
        .save_game_pgn_with_outcome(&stored, &edited)
        .unwrap();
    assert!(outcome.invalidated);
    assert!(outcome.positions_unchanged);
    assert_eq!(outcome.preserved_plies, 4);
    assert_eq!(outcome.retained_positions, 0);
    // Grades depend on clocks and ratings, evaluations do not.
    assert!(archive.get_analysis(&stored.id, None).unwrap().is_none());
    let evals = archive.get_evals(&stored.id, None).unwrap().unwrap();
    assert_eq!(evals.positions.len(), 5);
    assert!(archive.get_retained_evals(&stored.id).unwrap().is_empty());
}

#[test]
fn v13_gains_empty_woodpecker_tables_without_changing_games() {
    let (dir, archive) = open_temp();
    let id = archive.upsert_game(&game("chesscom:v13")).unwrap().game_id;
    let original = archive.get_game(&id).unwrap();
    drop(archive);
    let path = dir.path().join("archive.sqlite");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP TABLE woodpecker_results;
         DROP TABLE woodpecker_cycles;
         DROP TABLE woodpecker_items;
         DROP TABLE woodpecker_sets;
         PRAGMA user_version = 13;",
        )
        .unwrap();
    for _ in 0..2 {
        let archive = Archive::open(&path).unwrap();
        assert_eq!(archive.schema_version().unwrap(), SCHEMA_VERSION);
        assert_eq!(archive.get_game(&id).unwrap(), original);
        let conn = rusqlite::Connection::open(&path).unwrap();
        let count: i64 = conn
            .query_row("SELECT COUNT(*) FROM woodpecker_sets", [], |row| row.get(0))
            .unwrap();
        assert_eq!(count, 0);
    }
}

#[test]
fn an_archive_without_summary_indexes_gains_them_and_tolerates_an_unreadable_analysis() {
    let (dir, archive) = open_temp();
    for id in ["chesscom:good", "chesscom:broken"] {
        archive.upsert_game(&game(id)).unwrap();
        archive
            .put_analysis(&analysis(id, AnalysisStatus::Complete, 18, None, None))
            .unwrap();
    }
    let expected = archive.list_games(&GameQuery::default()).unwrap();
    let stale = archive.list_stale_analyses("another-version").unwrap();
    assert!(expected.iter().all(|row| row.analysis_depth == Some(18)));
    assert_eq!(stale.len(), 2);
    drop(archive);

    // As an older build left it, with one row whose JSON was cut short.
    let path = dir.path().join("archive.sqlite");
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "DROP INDEX idx_analyses_summary;
         DROP INDEX idx_games_origin;
         UPDATE analyses SET json = substr(json, 1, 40) WHERE game_id = 'chesscom:broken';",
    )
    .unwrap();

    let reopened = Archive::open(&path).unwrap();
    let indexes: i64 = raw
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND name IN ('idx_analyses_summary', 'idx_games_origin')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(indexes, 2);
    for (row, before) in reopened
        .list_games(&GameQuery::default())
        .unwrap()
        .iter()
        .zip(&expected)
    {
        if row.id.as_str() == "chesscom:good" {
            assert_eq!(row, before);
        } else {
            assert_eq!((row.accuracy, row.analysis_depth), (None, None));
        }
    }
    let rows = reopened.list_stale_analyses("another-version").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].game_id.as_str(), "chesscom:good");
}

/// 1. f3 e5 2. g4 Qh4#: the last position has no legal move.
fn mated_game(id: &str) -> openply_core::Game {
    let mut game = game(id);
    game.moves = [
        (
            "f3",
            "f2f3",
            "rnbqkbnr/pppppppp/8/8/8/5P2/PPPPP1PP/RNBQKBNR b KQkq - 0 1",
        ),
        (
            "e5",
            "e7e5",
            "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w KQkq - 0 2",
        ),
        (
            "g4",
            "g2g4",
            "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2",
        ),
        (
            "Qh4#",
            "d8h4",
            "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3",
        ),
    ]
    .into_iter()
    .zip(1..)
    .map(|((san, uci, fen), ply)| openply_core::MoveRecord {
        ply,
        san: san.into(),
        uci: uci.into(),
        fen_after: fen.into(),
        clock_ms: None,
        think_ms: None,
    })
    .collect();
    game
}

fn mated_evals(game: &openply_core::Game, profile: &str, depth: u16) -> openply_core::GameEvals {
    let mut evals = game_evals(game, profile, depth);
    let last = evals.positions.last_mut().unwrap();
    last.depth = 0;
    last.lines.clear();
    evals
}

#[test]
fn a_shallower_pass_does_not_replace_a_deeper_one_in_a_game_that_ends_in_mate() {
    let (dir, archive) = open_temp();
    let game = mated_game("chesscom:700");
    archive.upsert_game(&game).unwrap();
    let depth = || {
        let evals = archive.get_evals(&game.id, None).unwrap().unwrap();
        evals.positions[0].depth
    };
    archive.put_evals(&mated_evals(&game, "sf", 20)).unwrap();
    archive.put_evals(&mated_evals(&game, "sf", 12)).unwrap();
    assert_eq!(depth(), 20);

    // A run that was cut short is still the shallowest of all.
    let mut partial = mated_evals(&game, "sf", 30);
    partial.positions[2].depth = 0;
    partial.positions[2].lines.clear();
    archive.put_evals(&partial).unwrap();
    assert_eq!(depth(), 20);

    // Earlier versions stored 0 for such a game: neither a shallower pass nor another profile's
    // shallower row may win over it, and a deeper pass still replaces it.
    let conn = rusqlite::Connection::open(dir.path().join("archive.sqlite")).unwrap();
    conn.execute("UPDATE evals SET depth = 0", []).unwrap();
    archive.put_evals(&mated_evals(&game, "other", 14)).unwrap();
    assert_eq!(depth(), 20);
    archive.put_evals(&mated_evals(&game, "sf", 12)).unwrap();
    assert_eq!(depth(), 20);
    archive.put_evals(&mated_evals(&game, "sf", 24)).unwrap();
    assert_eq!(depth(), 24);
}

#[test]
fn a_visitor_lists_an_archive_without_the_summary_indexes() {
    let (dir, archive) = seeded();
    let expected = archive.list_games(&GameQuery::default()).unwrap();
    drop(archive);
    let path = dir.path().join("archive.sqlite");
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute_batch("DROP INDEX idx_games_origin; DROP INDEX idx_analyses_summary;")
        .unwrap();
    for reader in [
        Archive::open_visitor(&path).unwrap(),
        Archive::open_read_only(&path, 0).unwrap(),
    ] {
        assert_eq!(reader.list_games(&GameQuery::default()).unwrap(), expected);
        let listed = reader
            .list_games_with_revisions(&GameQuery::default())
            .unwrap();
        assert_eq!(listed.len(), expected.len());
    }
}

#[test]
fn a_known_time_control_fills_an_unknown_one_and_its_think_times() {
    use openply_core::timecontrol::parse_pgn_time_control;
    let (_dir, archive) = open_temp();
    let known = game("chesscom:710");
    let mut unknown = known.clone();
    unknown.time_control = parse_pgn_time_control("?");
    // What earlier versions derived from the clocks without a control.
    unknown.moves[0].think_ms = Some(0);
    unknown.moves[1].think_ms = Some(0);
    archive.upsert_game(&unknown).unwrap();

    archive.upsert_game(&known).unwrap();
    let stored = archive.get_game(&known.id).unwrap().unwrap();
    assert_eq!(stored.time_control, known.time_control);
    assert_eq!(stored.moves[0].think_ms, Some(2_400));
    assert_eq!(stored.moves[1].think_ms, Some(3_600));

    // The unknown one never comes back.
    archive.upsert_game(&unknown).unwrap();
    let stored = archive.get_game(&known.id).unwrap().unwrap();
    assert_eq!(stored.time_control, known.time_control);
}

#[test]
fn a_recorded_think_time_does_not_protect_the_invented_ones_beside_it() {
    use openply_core::timecontrol::parse_pgn_time_control;
    let (_dir, archive) = open_temp();
    let known = game("chesscom:711");
    let mut unknown = known.clone();
    unknown.time_control = parse_pgn_time_control("?");
    unknown.moves[0].think_ms = Some(0);
    unknown.moves[1].think_ms = Some(3_100);
    archive.upsert_game(&unknown).unwrap();

    archive.upsert_game(&known).unwrap();
    let stored = archive.get_game(&known.id).unwrap().unwrap();
    assert_eq!(stored.moves[0].think_ms, Some(2_400), "worked out again");
    assert_eq!(stored.moves[1].think_ms, Some(3_100), "recorded, so kept");
}

#[test]
fn the_platforms_speed_replaces_a_derived_one_and_keeps_the_analysis() {
    use openply_core::{Speed, SpeedOrigin};
    let (_dir, archive) = open_temp();
    let stated = game("chesscom:711");
    let mut derived = stated.clone();
    derived.time_control.speed = Some(Speed::Rapid);
    derived.time_control.speed_origin = SpeedOrigin::Derived;
    archive.upsert_game(&derived).unwrap();
    archive
        .put_analysis(&analysis(
            "chesscom:711",
            AnalysisStatus::Complete,
            18,
            None,
            None,
        ))
        .unwrap();
    archive.upsert_game(&stated).unwrap();
    archive.upsert_game(&derived).unwrap();
    let stored = archive.get_game(&stated.id).unwrap().unwrap();
    assert_eq!(stored.time_control, stated.time_control);
    assert!(archive.get_analysis(&stated.id, None).unwrap().is_some());

    // The extension calls every ultrabullet game bullet.
    let mut ultra = game("lichess:abcd7777");
    ultra.platform = openply_core::Platform::Lichess;
    let mut pushed = ultra.clone();
    ultra.time_control.speed = Some(Speed::UltraBullet);
    ultra.time_control.speed_origin = SpeedOrigin::Derived;
    pushed.time_control.speed = Some(Speed::Bullet);
    archive.upsert_game(&ultra).unwrap();
    archive.upsert_game(&pushed).unwrap();
    let stored = archive.get_game(&ultra.id).unwrap().unwrap();
    assert_eq!(stored.time_control.speed, Some(Speed::UltraBullet));
}

#[test]
fn a_deleted_lichess_game_stays_deleted_under_either_of_its_ids() {
    use openply_core::archive::ImportMode;
    for (stored, incoming) in [
        ("lichess:abcd1234", "lichess:abcd1234wxyz"),
        ("lichess:abcd1234wxyz", "lichess:abcd1234"),
    ] {
        for legacy in [false, true] {
            let (dir, archive) = open_temp();
            archive.upsert_game(&game(stored)).unwrap();
            archive.delete_games(&[GameId(stored.into())]).unwrap();
            if legacy {
                // Earlier versions recorded only the id the game was stored under.
                rusqlite::Connection::open(dir.path().join("archive.sqlite"))
                    .unwrap()
                    .execute("DELETE FROM deleted_game_ids WHERE id != ?1", [stored])
                    .unwrap();
            }
            // A different result, so only the server id can tell.
            let mut again = game(incoming);
            again.result = openply_core::GameResult::Unknown;
            let result = archive.import_game(&again, ImportMode::Automatic).unwrap();
            assert_eq!(result.outcome, UpsertOutcome::Duplicate, "{incoming}");
            let mut other = game("lichess:abcd9999");
            other.result = openply_core::GameResult::Unknown;
            let result = archive.import_game(&other, ImportMode::Automatic).unwrap();
            assert_eq!(result.outcome, UpsertOutcome::Inserted);
        }
    }
}

#[test]
fn a_game_stored_under_a_players_link_answers_to_its_public_id() {
    let (dir, archive) = open_temp();
    let own = GameId("lichess:abcd1234wxyz".into());
    archive.upsert_game(&game(own.as_str())).unwrap();
    assert_eq!(
        archive.resolve_id("lichess:abcd1234").unwrap(),
        Some(own.clone())
    );

    // A row from an earlier version has no such alias, and gains it from the next import.
    rusqlite::Connection::open(dir.path().join("archive.sqlite"))
        .unwrap()
        .execute_batch("DELETE FROM game_alt_ids;")
        .unwrap();
    let mut public = game("lichess:abcd1234");
    public.result = openply_core::GameResult::Unknown;
    assert_eq!(archive.upsert_game(&public).unwrap().game_id, own);
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);
}

#[test]
fn think_times_that_follow_from_the_clocks_keep_the_analysis() {
    let (_dir, archive) = open_temp();
    let timed = game("chesscom:712");
    let mut pushed = timed.clone();
    for record in &mut pushed.moves {
        record.think_ms = None;
    }
    let mut again = pushed.clone();
    again.moves[0].think_ms = Some(2_400);
    again.moves[1].think_ms = Some(3_600);
    archive.upsert_game(&pushed).unwrap();
    archive
        .put_analysis(&analysis(
            "chesscom:712",
            AnalysisStatus::Complete,
            18,
            None,
            None,
        ))
        .unwrap();
    archive.upsert_game(&again).unwrap();
    let stored = archive.get_game(&timed.id).unwrap().unwrap();
    assert_eq!(stored.moves[0].think_ms, Some(2_400));
    assert!(archive.get_analysis(&timed.id, None).unwrap().is_some());
}

#[test]
fn a_game_with_only_a_date_is_found_by_that_date_in_every_time_zone() {
    let (_dir, archive) = open_temp();
    let mut dated = game("chesscom:720");
    dated.started_at = Some(T0 - T0 % DAY);
    archive.upsert_game(&dated).unwrap();
    let mut timed = game("chesscom:721");
    timed.moves.pop();
    timed.started_at = Some(T0 - T0 % DAY + 1_000);
    archive.upsert_game(&timed).unwrap();
    let day = T0 - T0 % DAY;
    // The same calendar day five hours west of UTC starts at 05:00 UTC.
    let found = |shift: i64| {
        let query = GameQuery {
            started_after: Some(day + shift),
            started_before: Some(day + shift + DAY - 1),
            date_only_from: Some(day),
            date_only_to: Some(day),
            ..GameQuery::default()
        };
        archive
            .list_games(&query)
            .unwrap()
            .into_iter()
            .map(|row| row.id.as_str().to_string())
            .collect::<Vec<_>>()
    };
    let hour = 3_600_000;
    assert_eq!(
        found(5 * hour),
        ["chesscom:720"],
        "the other began the evening before"
    );
    assert_eq!(found(-9 * hour).len(), 2);
    assert_eq!(found(0).len(), 2);
}

#[test]
fn invented_think_times_are_cleared_once_and_recorded_ones_stay() {
    use openply_core::timecontrol::parse_pgn_time_control;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let known = game("chesscom:730");
    let mut unknown = game("chesscom:731");
    unknown.time_control = parse_pgn_time_control("?");
    unknown.moves[0].think_ms = Some(0);
    unknown.moves[1].think_ms = Some(3_100);
    {
        let archive = Archive::open(&path).unwrap();
        archive.upsert_game(&known).unwrap();
        archive.upsert_game(&unknown).unwrap();
    }
    let think = |id: &openply_core::GameId| {
        let archive = Archive::open(&path).unwrap();
        let stored = archive.get_game(id).unwrap().unwrap();
        stored
            .moves
            .iter()
            .map(|record| record.think_ms)
            .collect::<Vec<_>>()
    };
    // The marker is there since the archive was made: nothing is touched twice.
    assert_eq!(think(&unknown.id)[0], Some(0));
    // An archive from before has no marker.
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("DELETE FROM settings WHERE key LIKE 'maintenance.%'", [])
        .unwrap();
    let cleared = think(&unknown.id);
    assert_eq!(cleared[0], None);
    assert_eq!(cleared[1], Some(3_100), "recorded, so kept");
    let kept: Vec<_> = known.moves.iter().map(|record| record.think_ms).collect();
    assert_eq!(think(&known.id), kept);
}

#[test]
fn chesscom_games_filed_under_another_come_back_with_the_next_sync() {
    use openply_core::archive::AccountSyncCheckpoint;
    use openply_core::archive::ImportMode;
    use openply_core::{LinkedAccount, Platform};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let named = |id: &str, white: &str| {
        let mut game = game(id);
        game.white.name = white.into();
        game
    };
    // As an earlier version left it: "1" is where the uuids of both games start.
    let mut kept = named("chesscom:189000000009", "Anna");
    let misfiled = named("chesscom:190000000001", "Berta");
    kept.alternate_ids = vec![
        "chesscom:1".into(),
        "chesscom:1c000000-0000-11f2-8000-000000000001".into(),
        misfiled.id.0.clone(),
    ];
    let mut deleted = named("chesscom:189000000001", "Clara");
    deleted.alternate_ids = vec!["chesscom:21".into(), "chesscom:189000000002".into()];
    let account = LinkedAccount {
        platform: Platform::ChessCom,
        username: "example".into(),
        synced_until: None,
        last_sync_at: None,
        enabled: true,
        is_owner: true,
    };
    let checkpoint = AccountSyncCheckpoint {
        through_ms: 5,
        ..AccountSyncCheckpoint::default()
    };
    {
        let archive = Archive::open(&path).unwrap();
        archive.upsert_game(&kept).unwrap();
        archive.upsert_game(&deleted).unwrap();
        archive
            .delete_games(std::slice::from_ref(&deleted.id))
            .unwrap();
        archive
            .save_account_sync(&account, false, None, &checkpoint)
            .unwrap();
    }
    rusqlite::Connection::open(&path)
        .unwrap()
        .execute("DELETE FROM settings WHERE key LIKE 'maintenance.%'", [])
        .unwrap();

    let archive = Archive::open(&path).unwrap();
    assert_eq!(archive.account_sync_checkpoint(&account).unwrap(), None);
    assert_eq!(archive.resolve_id("chesscom:1").unwrap(), None);
    assert_eq!(archive.resolve_id(misfiled.id.as_str()).unwrap(), None);
    let mut skipped = named("chesscom:189000000002", "Dora");
    skipped.alternate_ids = vec!["chesscom:21c00000-0000-11f2-8000-000000000003".into()];
    for game in [&misfiled, &skipped, &kept, &deleted] {
        archive.import_game(game, ImportMode::Automatic).unwrap();
    }
    for back in [&kept, &misfiled, &skipped] {
        let stored = archive.get_game(&back.id).unwrap().unwrap();
        assert_eq!(
            (&stored.id, &stored.white.name),
            (&back.id, &back.white.name)
        );
    }
    assert!(
        archive.get_game(&deleted.id).unwrap().is_none(),
        "deleted by the user, so it stays away"
    );
    // Once: the next sync goes on from where this one ended.
    archive
        .save_account_sync(&account, true, None, &checkpoint)
        .unwrap();
    drop(archive);
    let archive = Archive::open(&path).unwrap();
    assert_eq!(
        archive.account_sync_checkpoint(&account).unwrap(),
        Some(checkpoint)
    );
}

#[test]
fn chesscom_live_and_daily_with_same_number_stay_separate_and_keep_legacy_ids_working() {
    use openply_core::archive::ImportMode;
    use openply_core::timecontrol::parse_pgn_time_control;

    let make_live = |number: &str, white: &str, uuid: &str| {
        let mut g = game(&format!("chesscom:{number}"));
        g.white.name = white.into();
        g.black.name = "Bob".into();
        g.external_id = Some(number.into());
        g.url = Some(format!("https://www.chess.com/game/live/{number}"));
        g.alternate_ids = vec![format!("chesscom:{uuid}")];
        g
    };
    let make_daily = |id: &str, number: &str, white: &str, uuid: &str| {
        let mut g = game(id);
        g.white.name = white.into();
        g.black.name = "Carol".into();
        g.external_id = Some(number.into());
        g.url = Some(format!("https://www.chess.com/game/daily/{number}"));
        g.time_control = parse_pgn_time_control("1/259200");
        g.time_control.speed = Some(Speed::Daily);
        g.alternate_ids = vec![format!("chesscom:{uuid}")];
        g
    };

    // 1. Fresh archive: live and daily with the same number stay separate in both insertion orders,
    //    and deleting one does not block automatic re-import of the other.
    for daily_first in [false, true] {
        let (_dir, archive) = open_temp();
        let live = make_live("13172", "Alice", "10000000-0000-11f2-8000-000000000001");
        let daily = make_daily(
            "chesscom:daily-13172",
            "13172",
            "Dana",
            "20000000-0000-11f2-8000-000000000002",
        );
        if daily_first {
            assert_eq!(
                archive.upsert_game(&daily).unwrap().outcome,
                UpsertOutcome::Inserted
            );
            // An older browser extension sending bare `chesscom:13172` still resolves when only daily exists.
            assert_eq!(
                archive.resolve_id("chesscom:13172").unwrap(),
                Some(daily.id.clone())
            );
            assert_eq!(
                archive.upsert_game(&live).unwrap().outcome,
                UpsertOutcome::Inserted
            );
        } else {
            assert_eq!(
                archive.upsert_game(&live).unwrap().outcome,
                UpsertOutcome::Inserted
            );
            // Only live exists: daily id must not resolve to the live game.
            assert_eq!(archive.resolve_id("chesscom:daily-13172").unwrap(), None);
            assert_eq!(
                archive.upsert_game(&daily).unwrap().outcome,
                UpsertOutcome::Inserted
            );
        }

        assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 2);
        assert_eq!(
            archive.get_game(&live.id).unwrap().unwrap().white.name,
            "Alice"
        );
        assert_eq!(
            archive.get_game(&daily.id).unwrap().unwrap().white.name,
            "Dana"
        );
        // Independent analyses stay on their respective games.
        archive
            .put_analysis(&analysis(
                live.id.as_str(),
                AnalysisStatus::Complete,
                16,
                Some(90.0),
                None,
            ))
            .unwrap();
        archive
            .put_analysis(&analysis(
                daily.id.as_str(),
                AnalysisStatus::Complete,
                20,
                Some(72.0),
                None,
            ))
            .unwrap();
        assert_eq!(
            archive.get_analysis(&live.id, None).unwrap().unwrap().depth,
            16
        );
        assert_eq!(
            archive
                .get_analysis(&daily.id, None)
                .unwrap()
                .unwrap()
                .depth,
            20
        );

        // Deleting live does not remove daily or block automatic re-import of daily.
        assert_eq!(
            archive
                .delete_games(std::slice::from_ref(&live.id))
                .unwrap(),
            1
        );
        assert!(archive.get_game(&daily.id).unwrap().is_some());
        assert_eq!(
            archive
                .import_game(&live, ImportMode::Automatic)
                .unwrap()
                .outcome,
            UpsertOutcome::Duplicate
        );
        assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);

        // Deleting daily does not block manual restore of live, and vice versa.
        assert_eq!(
            archive
                .delete_games(std::slice::from_ref(&daily.id))
                .unwrap(),
            1
        );
        assert_eq!(
            archive
                .import_game(&daily, ImportMode::Automatic)
                .unwrap()
                .outcome,
            UpsertOutcome::Duplicate
        );
        assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 0);
    }

    // 2. Legacy archive where daily 13172 was already stored as bare `chesscom:13172`:
    //    existing id, analysis and tags stay intact; re-syncing daily merges in place;
    //    new daily id resolves to it; importing live 13172 keeps both; deleting legacy daily
    //    does not block automatic import of live 13172.
    {
        let (_dir, archive) = open_temp();
        let legacy_daily = make_daily(
            "chesscom:13172",
            "13172",
            "Dana",
            "20000000-0000-11f2-8000-000000000002",
        );
        archive.upsert_game(&legacy_daily).unwrap();
        archive
            .put_analysis(&analysis(
                "chesscom:13172",
                AnalysisStatus::Complete,
                18,
                Some(88.0),
                None,
            ))
            .unwrap();
        assert_eq!(
            archive.resolve_id("chesscom:daily-13172").unwrap(),
            Some(GameId("chesscom:13172".into()))
        );

        // Re-syncing daily with the new id merges into the existing legacy row.
        let resync_daily = make_daily(
            "chesscom:daily-13172",
            "13172",
            "Dana",
            "20000000-0000-11f2-8000-000000000002",
        );
        let merged = archive
            .import_game(&resync_daily, ImportMode::Automatic)
            .unwrap();
        assert_eq!(merged.game_id.as_str(), "chesscom:13172");
        assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 1);
        assert_eq!(
            archive
                .get_analysis(&GameId("chesscom:13172".into()), None)
                .unwrap()
                .unwrap()
                .depth,
            18
        );

        // Importing live 13172 stores it alongside legacy daily 13172 under `chesscom:live-13172`.
        let live = make_live("13172", "Alice", "10000000-0000-11f2-8000-000000000001");
        let inserted = archive.import_game(&live, ImportMode::Automatic).unwrap();
        assert_eq!(inserted.outcome, UpsertOutcome::Inserted);
        assert_eq!(inserted.game_id.as_str(), "chesscom:live-13172");
        assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 2);
        // Re-syncing live 13172 dedupes onto `chesscom:live-13172`.
        let again = archive.import_game(&live, ImportMode::Automatic).unwrap();
        assert_eq!(again.outcome, UpsertOutcome::Duplicate);
        assert_eq!(again.game_id.as_str(), "chesscom:live-13172");

        // Deleting legacy daily does not block automatic import of live on a fresh live sync.
        assert_eq!(
            archive
                .delete_games(&[GameId("chesscom:13172".into())])
                .unwrap(),
            1
        );
        assert_eq!(
            archive
                .import_game(&resync_daily, ImportMode::Automatic)
                .unwrap()
                .outcome,
            UpsertOutcome::Duplicate
        );
        assert!(
            archive
                .get_game(&GameId("chesscom:live-13172".into()))
                .unwrap()
                .is_some()
        );

        // Manually restoring daily stores it as `chesscom:daily-13172`; when both `live-` and
        // `daily-` exist without a bare row, bare `chesscom:13172` prefers the live game.
        let restored = archive
            .import_game(&resync_daily, ImportMode::Manual)
            .unwrap();
        assert_eq!(restored.outcome, UpsertOutcome::Inserted);
        assert_eq!(restored.game_id.as_str(), "chesscom:daily-13172");
        assert_eq!(
            archive.resolve_id("chesscom:13172").unwrap(),
            Some(GameId("chesscom:live-13172".into()))
        );
        assert_eq!(
            archive.resolve_id("chesscom:daily-13172").unwrap(),
            Some(GameId("chesscom:daily-13172".into()))
        );
    }

    // 4. Pre-update deleted daily game tombstone (bare `chesscom:13172` plus daily's content hash
    //    and uuid): manually importing live 13172 does not copy daily's aliases onto live and
    //    keeps daily blocked from automatic re-import.
    {
        let (dir, archive) = open_temp();
        let daily_uuid = "20000000-0000-11f2-8000-000000000011";
        let daily = make_daily("chesscom:daily-13172", "13172", "Dana", daily_uuid);
        let live = make_live("13172", "Alice", "10000000-0000-11f2-8000-000000000010");
        drop(archive);

        let conn = rusqlite::Connection::open(dir.path().join("archive.sqlite")).unwrap();
        conn.execute(
            "INSERT INTO deleted_game_ids (id, game_id) VALUES ('chesscom:13172', 'chesscom:13172')",
            [],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO deleted_game_ids (id, game_id) VALUES (?1, 'chesscom:13172')",
            [format!("chesscom:{daily_uuid}")],
        )
        .unwrap();
        for hash in openply_core::ids::content_ids_for_game(&daily) {
            conn.execute(
                "INSERT INTO deleted_game_ids (id, game_id) VALUES (?1, 'chesscom:13172')",
                [hash],
            )
            .unwrap();
        }
        drop(conn);

        let archive = Archive::open(&dir.path().join("archive.sqlite")).unwrap();
        let res = archive.import_game(&live, ImportMode::Manual).unwrap();
        assert_eq!(res.outcome, UpsertOutcome::Inserted);
        assert_eq!(
            archive
                .resolve_id(&format!("chesscom:{daily_uuid}"))
                .unwrap(),
            None
        );
        // Daily still stays deleted on automatic sync via its content/uuid tombstones.
        assert_eq!(
            archive
                .import_game(&daily, ImportMode::Automatic)
                .unwrap()
                .outcome,
            UpsertOutcome::Duplicate
        );
    }

    // 3. Pre-update collided archive: live `chesscom:13172` previously absorbed daily 13172's
    //    uuid and content hash into its `alternate_ids`. Re-importing daily separates them
    //    and reclaims daily's uuid for the daily row.
    {
        let (_dir, archive) = open_temp();
        let daily_uuid = "20000000-0000-11f2-8000-000000000009";
        let daily = make_daily("chesscom:daily-13172", "13172", "Dana", daily_uuid);
        let mut collided_live = make_live("13172", "Alice", "10000000-0000-11f2-8000-000000000008");
        collided_live
            .alternate_ids
            .push(format!("chesscom:{daily_uuid}"));
        collided_live
            .alternate_ids
            .extend(openply_core::ids::content_ids_for_game(&daily));
        archive.upsert_game(&collided_live).unwrap();

        let res = archive.import_game(&daily, ImportMode::Automatic).unwrap();
        assert_eq!(res.outcome, UpsertOutcome::Inserted);
        assert_eq!(res.game_id.as_str(), "chesscom:daily-13172");
        assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 2);
        assert_eq!(
            archive
                .resolve_id(&format!("chesscom:{daily_uuid}"))
                .unwrap(),
            Some(GameId("chesscom:daily-13172".into()))
        );
    }
}

#[test]
fn indexed_listing_and_counts_match_unindexed_visitor_and_upgrade_old_search_index() {
    let (dir, archive) = open_temp();
    let path = dir.path().join("archive.sqlite");
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "Alice".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .unwrap();

    // Mix of timestamps, tied timestamps, NULL timestamps, tags (including mixed case),
    // ratings (including NULL), openings, and analyses.
    struct Spec {
        id: &'static str,
        started_at: Option<i64>,
        white_rating: Option<u16>,
        black_rating: Option<u16>,
        tags: &'static [&'static str],
        accuracy: Option<f64>,
    }
    let specs = [
        Spec {
            id: "chesscom:a",
            started_at: Some(T0 + 3 * DAY),
            white_rating: Some(1500),
            black_rating: Some(1600),
            tags: &[],
            accuracy: Some(91.0),
        },
        Spec {
            id: "chesscom:b",
            started_at: Some(T0 + 3 * DAY),
            white_rating: Some(1500),
            black_rating: Some(1400),
            tags: &["practice"],
            accuracy: None,
        },
        Spec {
            id: "chesscom:c",
            started_at: Some(T0 + DAY),
            white_rating: Some(1500),
            black_rating: Some(1900),
            tags: &["Practice", "PRACTICE"],
            accuracy: Some(75.0),
        },
        Spec {
            id: "chesscom:d",
            started_at: Some(T0 + 2 * DAY),
            white_rating: Some(1700),
            black_rating: None,
            tags: &["tactics"],
            accuracy: Some(84.0),
        },
        Spec {
            id: "chesscom:e",
            started_at: None,
            white_rating: Some(1500),
            black_rating: Some(1550),
            tags: &[],
            accuracy: None,
        },
        Spec {
            id: "chesscom:f",
            started_at: None,
            white_rating: None,
            black_rating: Some(1800),
            tags: &["tactics"],
            accuracy: None,
        },
    ];
    for spec in specs {
        let mut g = game(spec.id);
        g.started_at = spec.started_at;
        g.white.name = "Alice".into();
        g.white.rating = spec.white_rating;
        g.black.name = "Bob".into();
        g.black.rating = spec.black_rating;
        g.tags = spec.tags.iter().map(|t| (*t).to_string()).collect();
        archive.upsert_game(&g).unwrap();
        if let Some(acc) = spec.accuracy {
            archive
                .put_analysis(&analysis(
                    spec.id,
                    AnalysisStatus::Complete,
                    18,
                    Some(acc),
                    Some(70.0),
                ))
                .unwrap();
        }
    }

    let queries = [
        GameQuery {
            limit: Some(3),
            offset: Some(0),
            ..GameQuery::default()
        },
        GameQuery {
            limit: Some(3),
            offset: Some(3),
            ..GameQuery::default()
        },
        GameQuery {
            exclude_tag: Some("practice".into()),
            sort: Some(GameSort::NewestFirst),
            limit: Some(10),
            offset: Some(0),
            ..GameQuery::default()
        },
        GameQuery {
            exclude_tag: Some("practice".into()),
            sort: Some(GameSort::OldestFirst),
            limit: Some(10),
            offset: Some(0),
            ..GameQuery::default()
        },
        GameQuery {
            exclude_tag: Some("practice".into()),
            sort: Some(GameSort::RatingFirst),
            limit: Some(10),
            offset: Some(0),
            ..GameQuery::default()
        },
        GameQuery {
            exclude_tag: Some("practice".into()),
            sort: Some(GameSort::AccuracyFirst),
            limit: Some(10),
            offset: Some(0),
            ..GameQuery::default()
        },
        GameQuery {
            exclude_tag: Some("practice".into()),
            opponent_rating_min: Some(1500),
            opponent_rating_max: Some(1900),
            limit: Some(10),
            offset: Some(0),
            ..GameQuery::default()
        },
        GameQuery {
            tag: Some("tactics".into()),
            limit: Some(10),
            offset: Some(0),
            ..GameQuery::default()
        },
    ];

    let indexed_results: Vec<_> = queries
        .iter()
        .map(|q| {
            (
                archive.list_games(q).unwrap(),
                archive.count_games(q).unwrap(),
            )
        })
        .collect();
    // Tie-breaking & NULL-last sanity checks.
    assert_eq!(
        indexed_results[2]
            .0
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["chesscom:a", "chesscom:d", "chesscom:e", "chesscom:f"]
    );
    assert_eq!(indexed_results[2].1, 4);
    assert_eq!(
        indexed_results[3]
            .0
            .iter()
            .map(|r| r.id.as_str())
            .collect::<Vec<_>>(),
        ["chesscom:d", "chesscom:a", "chesscom:e", "chesscom:f"]
    );
    drop(archive);

    // Drop the new indexes and put back the old 0.3.0-4 idx_games_search layout.
    let raw = rusqlite::Connection::open(&path).unwrap();
    raw.execute_batch(
        "DROP INDEX idx_games_search;
         DROP INDEX idx_games_oldest;
         DROP INDEX idx_tags_lower_tag;
         CREATE INDEX idx_games_search ON games(started_at, opening_eco, white_rating, id);",
    )
    .unwrap();
    let visitor = Archive::open_visitor(&path).unwrap();
    for (query, (expected_rows, expected_count)) in queries.iter().zip(&indexed_results) {
        assert_eq!(visitor.list_games(query).unwrap(), *expected_rows);
        assert_eq!(visitor.count_games(query).unwrap(), *expected_count);
    }
    drop(visitor);

    // Reopening upgrades the legacy idx_games_search and creates the missing indexes.
    let upgraded = Archive::open(&path).unwrap();
    let sql: String = raw
        .query_row(
            "SELECT sql FROM sqlite_master WHERE type = 'index' AND name = 'idx_games_search'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(
        sql.contains("started_at DESC, id ASC"),
        "expected upgraded idx_games_search, got: {sql}"
    );
    let extra_indexes: i64 = raw
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master
             WHERE type = 'index' AND name IN ('idx_games_oldest', 'idx_tags_lower_tag')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(extra_indexes, 2);
    for (query, (expected_rows, expected_count)) in queries.iter().zip(&indexed_results) {
        assert_eq!(upgraded.list_games(query).unwrap(), *expected_rows);
        assert_eq!(upgraded.count_games(query).unwrap(), *expected_count);
    }
}

#[test]
fn timed_evals_and_analyses_stay_consistent_across_option_changes_and_equal_depth_engine_switches()
{
    let archive = Archive::open_in_memory().unwrap();
    let g = game("chesscom:timed-consistency");
    archive.upsert_game(&g).unwrap();

    // 1. Old depth-24 evals under original options (weights_hash "opts-a").
    let mut old_evals = game_evals(&g, "stockfish", 24);
    old_evals.profile.weights_hash = "opts-a".into();
    let mut old_analysis = analysis(
        g.id.as_str(),
        AnalysisStatus::Complete,
        24,
        Some(88.0),
        Some(82.0),
    );
    old_analysis.profile = old_evals.profile.clone();
    old_analysis.search_ms = None;
    archive
        .put_evals_and_analysis(&old_evals, &old_analysis)
        .unwrap();

    // Changing UCI/Syzygy options (weights_hash "opts-b") and running Time mode at d16 / 8 s
    // MUST replace the stale old-options d24 evals row so evals and analyses agree.
    let mut new_opts_evals = game_evals(&g, "stockfish", 16);
    new_opts_evals.profile.weights_hash = "opts-b".into();
    for pos in &mut new_opts_evals.positions {
        pos.search_ms = Some(8_000);
    }
    let mut new_opts_analysis = analysis(
        g.id.as_str(),
        AnalysisStatus::Complete,
        16,
        Some(88.0),
        Some(82.0),
    );
    new_opts_analysis.profile = new_opts_evals.profile.clone();
    new_opts_analysis.search_ms = Some(8_000);
    archive
        .put_evals_and_analysis(&new_opts_evals, &new_opts_analysis)
        .unwrap();

    let got_evals = archive.get_evals(&g.id, None).unwrap().unwrap();
    assert_eq!(got_evals.profile.weights_hash, "opts-b");
    assert_eq!(got_evals.positions[0].depth, 16);
    assert_eq!(got_evals.positions[0].search_ms, Some(8_000));
    let got_analysis = archive.get_analysis(&g.id, None).unwrap().unwrap();
    assert_eq!(got_analysis.depth, 16);
    assert_eq!(got_analysis.search_ms, Some(8_000));

    // 2. Equal-depth switch to another engine profile whose id sorts AFTER an untimed one:
    // the timed analysis and evals must win in get_analysis, list_games, and get_evals.
    let g2 = game("chesscom:engine-tie");
    archive.upsert_game(&g2).unwrap();
    let alpha_evals = game_evals(&g2, "alpha-engine", 16);
    let mut alpha_analysis = analysis(
        g2.id.as_str(),
        AnalysisStatus::Complete,
        16,
        Some(88.0),
        Some(82.0),
    );
    alpha_analysis.profile = alpha_evals.profile.clone();
    alpha_analysis.search_ms = None;
    archive
        .put_evals_and_analysis(&alpha_evals, &alpha_analysis)
        .unwrap();

    let mut zeta_evals = game_evals(&g2, "zeta-engine", 16);
    for pos in &mut zeta_evals.positions {
        pos.search_ms = Some(8_000);
    }
    let mut zeta_analysis = analysis(
        g2.id.as_str(),
        AnalysisStatus::Complete,
        16,
        Some(88.0),
        Some(82.0),
    );
    zeta_analysis.profile = zeta_evals.profile.clone();
    zeta_analysis.search_ms = Some(8_000);
    archive
        .put_evals_and_analysis(&zeta_evals, &zeta_analysis)
        .unwrap();

    let best_analysis = archive.get_analysis(&g2.id, None).unwrap().unwrap();
    assert_eq!(best_analysis.profile.id, "zeta-engine");
    assert_eq!(best_analysis.search_ms, Some(8_000));
    let best_evals = archive.get_evals(&g2.id, None).unwrap().unwrap();
    assert_eq!(best_evals.profile.id, "zeta-engine");
    assert_eq!(best_evals.positions[0].search_ms, Some(8_000));
    let listed = archive.list_games(&GameQuery::default()).unwrap();
    let row = listed.iter().find(|r| r.id == g2.id).unwrap();
    assert_eq!(row.analysis_depth, Some(16));
    assert_eq!(row.analysis_search_ms, Some(8_000));
}

/// Versions up to 0.3.0-4 gave a game pasted with a uuid link the digits the uuid starts with as
/// its own id, and filed every later game whose uuid starts alike as a copy of it.
#[test]
fn games_filed_under_a_uuid_number_come_back_with_the_next_sync() {
    use openply_core::archive::{AccountSyncCheckpoint, ImportMode};
    use openply_core::ids::content_ids_for_game;
    use openply_core::{Game, LinkedAccount, Platform};
    let named = |id: &str, white: &str| {
        let mut game = game(id);
        game.white.name = white.into();
        game
    };
    let uuid = |first: &str| format!("{first}-0000-11f2-8000-000000000001");
    let account = LinkedAccount {
        platform: Platform::ChessCom,
        username: "example".into(),
        synced_until: None,
        last_sync_at: None,
        enabled: true,
        is_owner: true,
    };
    let checkpoint = AccountSyncCheckpoint {
        through_ms: 5,
        ..AccountSyncCheckpoint::default()
    };
    // With and without the marker of the earlier repair, which could not see these games.
    for earlier_repair_ran in [true, false] {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("archive.sqlite");
        let berta = named("chesscom:190000000002", "Berta");
        let dora = named("chesscom:190000000004", "Dora");
        let mut anna = named("chesscom:1", "Anna");
        anna.url = Some(format!(
            "https://www.chess.com/game/live/{}",
            uuid("1c000000")
        ));
        anna.alternate_ids = [content_ids_for_game(&anna), content_ids_for_game(&berta)].concat();
        let mut clara = named("chesscom:2", "Clara");
        clara.alternate_ids = [content_ids_for_game(&clara), content_ids_for_game(&dora)].concat();
        let pasted = {
            let archive = Archive::open(&path).unwrap();
            archive.upsert_game(&anna).unwrap();
            archive.upsert_game(&clara).unwrap();
            archive
                .put_analysis(&analysis(
                    "chesscom:1",
                    AnalysisStatus::Complete,
                    18,
                    None,
                    None,
                ))
                .unwrap();
            archive
                .delete_games(std::slice::from_ref(&clara.id))
                .unwrap();
            archive
                .save_account_sync(&account, false, None, &checkpoint)
                .unwrap();
            archive.get_game(&anna.id).unwrap().unwrap()
        };
        let forget = |like: &str| {
            let conn = rusqlite::Connection::open(&path).unwrap();
            conn.execute("DELETE FROM settings WHERE key LIKE ?1", [like])
                .unwrap();
            conn
        };
        forget("maintenance.uuid%");
        if !earlier_repair_ran {
            forget("maintenance.%");
        }
        // A note can carry an id that led to the game only through the misfiled copy.
        forget("-")
            .execute(
                "INSERT INTO review_bookmarks
                     (game_id, ply, sort_order, position, game, note, updated_at)
                 VALUES (?1, 1, 0, '{}', '{}', 'my note', 1)",
                [&content_ids_for_game(&berta)[0]],
            )
            .unwrap();

        // The sync knows every game by its real number, and links it by uuid besides.
        let synced = |game: &Game, number: &str, first: &str| {
            let mut game = game.clone();
            game.id = GameId(format!("chesscom:{number}"));
            game.url = Some(format!("https://www.chess.com/game/live/{number}"));
            game.alternate_ids = content_ids_for_game(&game);
            game.alternate_ids.push(format!("chesscom:{}", uuid(first)));
            game
        };
        let month = [
            synced(&anna, "190000000001", "1c000000"),
            synced(&berta, "190000000002", "1d000000"),
            synced(&clara, "190000000003", "2c000000"),
            synced(&dora, "190000000004", "2d000000"),
        ];
        let names = |archive: &Archive| {
            let mut names: Vec<String> = archive
                .list_games(&GameQuery::default())
                .unwrap()
                .into_iter()
                .map(|summary| summary.white.name)
                .collect();
            names.sort();
            names
        };
        for run in 0..3 {
            let archive = Archive::open(&path).unwrap();
            assert_eq!(
                archive.account_sync_checkpoint(&account).unwrap(),
                None,
                "run {run}: every month is read again"
            );
            if run == 0 {
                assert_eq!(names(&archive), ["Anna"]);
                let kept = archive.get_game(&anna.id).unwrap().unwrap();
                assert_eq!((&kept.pgn, &kept.moves), (&pasted.pgn, &pasted.moves));
            }
            for game in &month {
                archive.import_game(game, ImportMode::Automatic).unwrap();
            }
            assert_eq!(
                names(&archive),
                ["Anna", "Berta", "Dora"],
                "run {run}: Clara was deleted by the user"
            );
            assert_eq!(
                archive.resolve_id("chesscom:190000000001").unwrap(),
                Some(anna.id.clone()),
                "the pasted game is the one on the server, not a second one"
            );
            assert!(archive.get_analysis(&anna.id, None).unwrap().is_some());
            let noted: (String, String) = forget("-")
                .query_row("SELECT game_id, note FROM review_bookmarks", [], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .unwrap();
            assert_eq!(noted, ("chesscom:1".into(), "my note".into()));
            archive
                .save_account_sync(&account, true, None, &checkpoint)
                .unwrap();
            drop(archive);
            let archive = Archive::open(&path).unwrap();
            assert_eq!(
                archive.account_sync_checkpoint(&account).unwrap(),
                Some(checkpoint.clone()),
                "the repair runs once"
            );
            drop(archive);
            // Running it again by force changes nothing but the next sync.
            forget("maintenance.%")
                .execute("UPDATE accounts SET sync_checkpoint = NULL", [])
                .unwrap();
        }
    }
}

#[test]
fn an_edited_game_is_known_by_its_new_text_as_well() {
    use openply_core::archive::ImportMode;
    use openply_core::ids::content_ids_for_game;
    let (_dir, archive) = open_temp();
    let as_pasted = |white: &str| {
        let mut game = game("pending");
        game.white.name = white.into();
        game.id = GameId(content_ids_for_game(&game)[0].clone());
        game.external_id = None;
        game.url = None;
        game.alternate_ids = Vec::new();
        game
    };
    let original = as_pasted("Alice");
    let id = archive.upsert_game(&original).unwrap().game_id;
    let stored = archive.get_game(&id).unwrap().unwrap();
    let mut edited = stored.clone();
    edited.white.name = "Carol".into();
    edited.pgn = "[White \"Carol\"]\n\n1. e4 e5 2. Nf3 Nc6 *".into();
    archive.save_game_pgn(&stored, &edited).unwrap();

    for copy in [as_pasted("Carol"), original.clone()] {
        assert_eq!(archive.upsert_game(&copy).unwrap().game_id, id);
    }
    archive.delete_games(std::slice::from_ref(&id)).unwrap();
    archive
        .import_game(&as_pasted("Carol"), ImportMode::Automatic)
        .unwrap();
    assert_eq!(archive.count_games(&GameQuery::default()).unwrap(), 0);
}
