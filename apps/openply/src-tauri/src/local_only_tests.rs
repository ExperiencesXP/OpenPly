//! Every backend lookup that leaves this computer, asked about synthetic screenshot and public
//! positions. No test can reach a provider: answers come from the local cache, or from a request
//! the backend settles without the network.

use openply_cloud::{CachedEntry, CloudEval, CloudPv, EvalCache};
use openply_core::Game;
use openply_engine::analyze::game_positions;

use crate::cloud::{ArchiveCache, seed_for_game_with_positions};
use crate::commands::Backend;
use crate::commands::tests::test_backend;
use crate::error::AppError;
use crate::openings::ExplorerDatabase::Lichess;
use crate::review_tools::ExportPgnOptions;

const SCREEN: &str = "4k3/8/8/3q4/8/8/3R4/4K3 w - - 0 1";
const ELSEWHERE: &str = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1";

fn synthetic(white: &str, marked: bool) -> Game {
    let marker = if marked {
        "[OpenPlyLocalOnly \"1\"]\n"
    } else {
        ""
    };
    let pgn = format!(
        "[Event \"Synthetic\"]\n{marker}[White \"{white}\"]\n[Black \"Ben\"]\n[Result \"*\"]\n\
         [SetUp \"1\"]\n[FEN \"{SCREEN}\"]\n\n1. Rxd5 *"
    );
    openply_import::pgn::parse_pgn(&pgn, None, 10)
        .remove(0)
        .expect("synthetic PGN parses")
}

fn store(backend: &Backend, game: &Game) {
    backend.archive().lock().unwrap().upsert_game(game).unwrap();
}

/// Put a cloud answer in the local cache, so that a lookup which is allowed stays offline.
fn cache(backend: &Backend, fen: &str) {
    // A king step that is legal for whichever side is to move in these positions.
    let step = if fen.contains(" b ") { "e8f8" } else { "e1f1" };
    let entry = CachedEntry::hit(
        CloudEval {
            fen: fen.into(),
            knodes: 1,
            depth: 30,
            pvs: vec![CloudPv {
                moves: step.into(),
                cp: Some(0),
                mate: None,
            }],
            source: None,
        },
        crate::now_ms(),
    );
    ArchiveCache::new(backend.archive()).put(fen, &entry);
}

fn cloud_enabled(backend: &Backend) {
    let mut settings = backend.get_settings();
    settings.cloud_evals = Some(true);
    backend.set_settings(settings, None).unwrap();
}

fn assert_refused(error: AppError) {
    assert!(error.to_string().contains("screenshot"), "{error}");
}

async fn seeded(backend: &Backend, game: &Game) -> usize {
    let positions = game_positions(game).unwrap();
    seed_for_game_with_positions(
        &backend.archive(),
        game,
        &positions,
        &[],
        &backend.get_settings(),
    )
    .await
    .len()
}

#[tokio::test]
async fn lookups_refuse_screenshot_positions_and_allow_identified_public_games() {
    let dir = tempfile::tempdir().unwrap();
    let backend = test_backend(dir.path());
    cloud_enabled(&backend);
    let public = synthetic("Ann", false);
    let shot = synthetic("You", true);
    store(&backend, &public);
    store(&backend, &shot);
    let (public_id, shot_id) = (public.id.as_str(), shot.id.as_str());
    for fen in game_positions(&public).unwrap() {
        cache(&backend, &fen);
    }
    cache(&backend, SCREEN);
    cache(&backend, ELSEWHERE);

    // Cloud evaluation.
    assert_refused(backend.cloud_eval_fen(SCREEN, None).await.unwrap_err());
    assert_refused(
        backend
            .cloud_eval_fen(SCREEN, Some(shot_id))
            .await
            .unwrap_err(),
    );
    assert_refused(backend.review_cloud_eval(shot_id, 0).await.unwrap_err());
    for (fen, game_id) in [(SCREEN, Some(public_id)), (ELSEWHERE, None)] {
        let answer = backend.cloud_eval_fen(fen, game_id).await.unwrap();
        assert!(answer.is_some(), "{fen}");
    }
    let preview = backend.review_cloud_eval(public_id, 0).await.unwrap();
    assert!(preview.is_some());

    // Opening explorer. Without a token the Lichess database is answered without a request.
    for game_id in [None, Some(shot_id)] {
        let answer = backend.opening_explorer(Lichess, SCREEN, game_id).await;
        assert_refused(answer.unwrap_err());
    }
    for (fen, game_id) in [(SCREEN, Some(public_id)), (ELSEWHERE, None)] {
        let answer = backend.opening_explorer(Lichess, fen, game_id).await;
        assert!(answer.unwrap().requires_token, "{fen}");
    }

    // The analysis queue's cloud seeding.
    assert_eq!(seeded(&backend, &shot).await, 0);
    assert!(seeded(&backend, &public).await > 0);
}

#[tokio::test]
async fn lookups_fail_when_the_provenance_record_cannot_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let backend = test_backend(dir.path());
    cloud_enabled(&backend);
    let public = synthetic("Ann", false);
    store(&backend, &public);
    for fen in game_positions(&public).unwrap() {
        cache(&backend, &fen);
    }
    cache(&backend, ELSEWHERE);
    let path = dir.path().join("data").join("openply.sqlite");
    rusqlite::Connection::open(path)
        .unwrap()
        .execute_batch("DROP TABLE local_only_identities; DROP TABLE local_only_positions;")
        .unwrap();

    let id = public.id.as_str();
    assert!(backend.cloud_eval_fen(ELSEWHERE, None).await.is_err());
    assert!(backend.cloud_eval_fen(SCREEN, Some(id)).await.is_err());
    assert!(backend.review_cloud_eval(id, 0).await.is_err());
    assert!(
        backend
            .opening_explorer(Lichess, ELSEWHERE, None)
            .await
            .is_err()
    );
    assert_eq!(seeded(&backend, &public).await, 0);
    assert!(backend.game_is_local_only(id).is_err());
}

#[test]
fn an_export_carries_the_mark_even_when_the_stored_pgn_does_not() {
    let dir = tempfile::tempdir().unwrap();
    let backend = test_backend(dir.path());
    let unmarked = synthetic("You", false);
    store(&backend, &unmarked);
    let export = || {
        backend
            .export_annotated_pgn(&ExportPgnOptions {
                game_id: unmarked.id.0.clone(),
                include_grades: false,
                selected_classes: Vec::new(),
                include_evals: false,
                include_clocks: false,
                include_coach_notes: false,
                variations: Vec::new(),
                notes: Vec::new(),
            })
            .unwrap()
            .pgn
    };
    assert!(!export().contains("OpenPlyLocalOnly"), "ordinary export");

    // A marked copy merges into the stored game, whose PGN stays as it was.
    store(&backend, &synthetic("You", true));
    assert!(export().contains("[OpenPlyLocalOnly \"1\"]"));
}
