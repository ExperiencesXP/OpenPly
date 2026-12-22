//! Screenshot provenance: identity across save, restart, deletion, import and backup, the schema 17
//! upgrade, and lookups that cannot be answered. All positions are synthetic.

use std::path::Path;

use openply_core::archive::{
    AnalysisStudy, Archive, SCHEMA_VERSION, StudyMove, StudyTree, mark_pgn_local_only,
    pgn_is_local_only,
};
use openply_core::{Game, GameId, MoveRecord, Platform, START_FEN, Source, backup};
use rusqlite::Connection;

mod common;
use common::game;

const SCREEN: &str = "4k3/8/8/3q4/8/8/3R4/4K3 w - - 0 1";
const AFTER_CAPTURE: &str = "4k3/8/8/3R4/8/8/8/4K3 b - - 0 1";
const SIDE_LINE: &str = "4k3/8/8/3q4/8/3R4/8/4K3 b - - 1 1";
const ELSEWHERE: &str = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1";

/// A game from the set-up position, one capture long.
fn from_screen(id: &str, white: &str) -> Game {
    let mut game = game(id);
    game.external_id = None;
    game.url = None;
    game.source = Source::Pgn;
    game.white.name = white.into();
    game.initial_fen = SCREEN.into();
    game.opening = None;
    game.moves = vec![MoveRecord {
        ply: 1,
        san: "Rxd5".into(),
        uci: "d2d5".into(),
        fen_after: AFTER_CAPTURE.into(),
        clock_ms: None,
        think_ms: None,
    }];
    game
}

/// A practice session that started from a screenshot, as the desktop saves it.
fn screenshot_practice() -> Game {
    let mut game = from_screen("practice:1:screen", "You");
    game.platform = Platform::Practice;
    game.pgn = mark_pgn_local_only("[Event \"OpenPly Practice\"]\n\n1. Rxd5 *\n");
    game
}

/// Someone else's game that happens to use the same position.
fn public_game() -> Game {
    from_screen("chesscom:777", "Ann")
}

fn open(path: &Path) -> Archive {
    Archive::open(path).expect("open archive")
}

fn local(archive: &Archive, id: Option<&str>, fen: &str) -> bool {
    archive.position_is_local_only(id, fen).expect("lookup")
}

fn assert_identity_holds(archive: &Archive) {
    assert!(archive.is_local_only_game("practice:1:screen").unwrap());
    assert!(!archive.is_local_only_game("chesscom:777").unwrap());
    // The public game is identified, so the same position may be looked up for it.
    assert!(!local(archive, Some("chesscom:777"), SCREEN));
    assert!(!local(archive, Some("chesscom:777"), AFTER_CAPTURE));
    // With no game behind it, or one that never reached it, the FEN alone cannot say.
    assert!(local(archive, None, SCREEN));
    assert!(local(archive, Some("chesscom:404"), SCREEN));
    // A screenshot game stays local whatever is being looked up.
    assert!(local(archive, Some("practice:1:screen"), START_FEN));
    assert!(!local(archive, None, START_FEN));
    assert!(!local(archive, None, ELSEWHERE));
}

#[test]
fn identity_survives_saving_and_restarting() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let archive = open(&path);
    archive.upsert_game(&public_game()).unwrap();
    archive.upsert_game(&screenshot_practice()).unwrap();
    assert_identity_holds(&archive);
    drop(archive);
    assert_identity_holds(&open(&path));
}

#[test]
fn a_side_line_of_a_public_game_that_matches_a_screenshot_is_blocked() {
    let dir = tempfile::tempdir().unwrap();
    let archive = open(&dir.path().join("archive.sqlite"));
    archive.upsert_game(&public_game()).unwrap();
    archive
        .mark_local_only_positions(&[ELSEWHERE.to_string()])
        .unwrap();
    assert!(local(&archive, Some("chesscom:777"), ELSEWHERE));
}

#[test]
fn deleting_and_importing_again_keeps_the_mark() {
    let dir = tempfile::tempdir().unwrap();
    let archive = open(&dir.path().join("archive.sqlite"));
    archive.upsert_game(&screenshot_practice()).unwrap();
    let id = GameId("practice:1:screen".into());
    archive.delete_games(std::slice::from_ref(&id)).unwrap();
    assert!(archive.is_local_only_game(id.as_str()).unwrap());
    assert!(local(&archive, None, SCREEN));

    // The same record with its header stripped.
    let mut stripped = screenshot_practice();
    stripped.pgn = String::new();
    archive.upsert_game(&stripped).unwrap();
    assert!(archive.is_local_only_game(id.as_str()).unwrap());

    // The same content under the id a PGN import would give it.
    archive.delete_games(std::slice::from_ref(&id)).unwrap();
    let mut copy = stripped.clone();
    copy.id = GameId("pgn:pasted".into());
    copy.platform = Platform::Unknown;
    let saved = archive.upsert_game(&copy).unwrap();
    assert!(archive.is_local_only_game(saved.game_id.as_str()).unwrap());
}

#[test]
fn an_exported_header_marks_the_game_in_another_archive() {
    let dir = tempfile::tempdir().unwrap();
    let archive = open(&dir.path().join("other.sqlite"));
    let mut copy = screenshot_practice();
    copy.id = GameId("pgn:elsewhere".into());
    copy.platform = Platform::Unknown;
    assert!(pgn_is_local_only(&copy.pgn));
    archive.upsert_game(&copy).unwrap();
    assert!(archive.is_local_only_game("pgn:elsewhere").unwrap());
    assert!(local(&archive, None, SCREEN));
}

#[test]
fn a_marked_copy_marks_the_game_already_stored() {
    let dir = tempfile::tempdir().unwrap();
    let archive = open(&dir.path().join("archive.sqlite"));
    let mut unmarked = screenshot_practice();
    unmarked.pgn = String::new();
    archive.upsert_game(&unmarked).unwrap();
    assert!(!archive.is_local_only_game("practice:1:screen").unwrap());
    archive.upsert_game(&screenshot_practice()).unwrap();
    assert!(archive.is_local_only_game("practice:1:screen").unwrap());
}

#[test]
fn backup_and_restore_keep_the_mark() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let copy = dir.path().join("backup.sqlite");
    let archive = open(&path);
    archive.upsert_game(&public_game()).unwrap();
    archive.upsert_game(&screenshot_practice()).unwrap();
    drop(archive);
    backup::copy_database(&path, &copy).unwrap();

    let restored = dir.path().join("restored.sqlite");
    drop(open(&restored));
    backup::restore_backup(&restored, &copy).unwrap();
    assert_identity_holds(&open(&restored));
}

#[test]
fn a_saved_screenshot_study_records_every_line() {
    let dir = tempfile::tempdir().unwrap();
    let archive = open(&dir.path().join("archive.sqlite"));
    let mut study = AnalysisStudy {
        id: "study".into(),
        name: "Synthetic".into(),
        source_game: None,
        local_only: false,
        tree: StudyTree {
            fen: SCREEN.into(),
            comment: String::new(),
            moves: ["d2d5", "d2d3"]
                .map(|uci| StudyMove {
                    parent: 0,
                    uci: uci.into(),
                    comment: String::new(),
                })
                .to_vec(),
            selected: 0,
        },
    };
    archive.save_analysis_study(&study, 1).unwrap();
    assert!(
        !local(&archive, None, SCREEN),
        "an ordinary study is not marked"
    );

    study.local_only = true;
    archive.save_analysis_study(&study, 2).unwrap();
    for fen in [SCREEN, AFTER_CAPTURE, SIDE_LINE] {
        assert!(local(&archive, None, fen), "{fen}");
    }
    archive.delete_analysis_study("study").unwrap();
    assert!(local(&archive, None, SIDE_LINE));
}

#[test]
fn upgrading_from_schema_16_marks_what_can_still_be_identified() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let archive = open(&path);
    archive.upsert_game(&public_game()).unwrap();
    // As the released build saved it: no header and no provenance record.
    let mut practice = screenshot_practice();
    practice.pgn = String::new();
    archive.upsert_game(&practice).unwrap();
    archive
        .save_analysis_study(
            &AnalysisStudy {
                id: "study".into(),
                name: "Synthetic".into(),
                source_game: None,
                local_only: true,
                tree: StudyTree {
                    fen: SCREEN.into(),
                    comment: String::new(),
                    moves: Vec::new(),
                    selected: 0,
                },
            },
            1,
        )
        .unwrap();
    drop(archive);
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "DROP TABLE local_only_identities;
             DROP TABLE local_only_positions;
             PRAGMA user_version = 16;",
        )
        .unwrap();

    let upgraded = open(&path);
    // 0.2.0 supports 16 and refuses anything newer.
    assert_eq!(upgraded.schema_version().unwrap(), SCHEMA_VERSION);
    assert!(SCHEMA_VERSION > 16);
    assert_identity_holds(&upgraded);
    assert_eq!(upgraded.count_games(&Default::default()).unwrap(), 2);
}

#[test]
fn a_lookup_that_cannot_be_answered_is_an_error_not_a_public_position() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("archive.sqlite");
    let archive = open(&path);
    archive.upsert_game(&public_game()).unwrap();
    Connection::open(&path)
        .unwrap()
        .execute_batch("DROP TABLE local_only_identities; DROP TABLE local_only_positions;")
        .unwrap();

    assert!(archive.position_is_local_only(None, ELSEWHERE).is_err());
    assert!(
        archive
            .position_is_local_only(Some("chesscom:777"), SCREEN)
            .is_err()
    );
    assert!(archive.is_local_only_game("chesscom:777").is_err());
    assert!(archive.is_local_only(&public_game()).is_err());
    assert!(
        archive
            .mark_local_only_positions(&[SCREEN.to_string()])
            .is_err()
    );
    assert!(archive.upsert_game(&screenshot_practice()).is_err());
}
