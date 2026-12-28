//! The `--library` tools, against temporary archives only.

mod common;

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use common::{Client, FixedEngine, PGN, evals};
use openply_analysis::{GradeOptions, grade_context, grade_game};
use openply_core::Game;
use openply_core::archive::{Archive, mark_pgn_local_only};
use openply_import::pgn::parse_pgn;
use serde_json::{Value, json};

fn game(pgn: &str) -> Game {
    parse_pgn(pgn, None, 10).remove(0).unwrap()
}

fn archive(dir: &Path) -> Archive {
    Archive::open(&dir.join("openply.sqlite")).unwrap()
}

/// Stores a game played on its own day of March 2026, so every one is different.
fn store(archive: &Archive, pgn: &str, day: u32) -> Game {
    let game = game(&pgn.replace("2026.03.01", &format!("2026.03.{day:02}")));
    archive.upsert_game(&game).unwrap();
    game
}

fn store_analysis(archive: &Archive, game: &Game) {
    let mut evals = evals(game);
    // The long test game ends where it began, not in mate.
    let first = evals.positions[0].clone();
    if let Some(last) = evals.positions.last_mut().filter(|last| {
        last.lines.is_empty() && !game.moves.iter().any(|played| played.san.ends_with('#'))
    }) {
        (last.lines, last.depth) = (first.lines, first.depth);
    }
    let analysis = grade_game(
        game,
        &evals,
        &grade_context(game),
        &GradeOptions::default(),
        10,
    )
    .unwrap();
    archive.put_evals_and_analysis(&evals, &analysis).unwrap();
}

fn ids(list: &Value) -> Vec<String> {
    let games = list["games"].as_array().unwrap();
    games
        .iter()
        .map(|game| game["id"].as_str().unwrap().to_string())
        .collect()
}

#[tokio::test]
async fn games_are_listed_in_small_pages_with_filters() {
    let dir = tempfile::tempdir().unwrap();
    let archive = archive(dir.path());
    let games: Vec<Game> = (1..=12).map(|day| store(&archive, PGN, day)).collect();
    let other = store(&archive, &PGN.replace("Pawn Storm", "Knight Rider"), 20);
    store_analysis(&archive, &other);

    let mut client = Client::start(dir.path(), true, Arc::default()).await;
    let first = client.data("list_games", json!({})).await;
    assert_eq!(ids(&first).len(), 10);
    assert_eq!(first["games"][0]["id"], other.id.as_str());
    assert_eq!(first["games"][0]["black"], "Knight Rider");
    assert_eq!(first["games"][0]["date"], "2026-03-20");
    assert_eq!(first["games"][0]["analysed"], true);
    assert_eq!(first["next_offset"], 10);
    let rest = client.data("list_games", json!({ "offset": 10 })).await;
    assert_eq!(ids(&rest).len(), 3);
    assert_eq!(ids(&rest)[2], games[0].id.as_str());
    assert!(rest["next_offset"].is_null());

    let by_name = client
        .data("list_games", json!({ "player": "knight" }))
        .await;
    assert_eq!(ids(&by_name), [other.id.as_str()]);
    let analysed = client
        .data("list_games", json!({ "analysed_only": true }))
        .await;
    assert_eq!(ids(&analysed), [other.id.as_str()]);
    assert!(
        ids(&client
            .data("list_games", json!({ "platform": "lichess" }))
            .await)
        .is_empty()
    );
    let refusal = client.refusal("list_games", json!({ "limit": 500 })).await;
    assert!(refusal.contains("1 to 25"), "{refusal}");
}

#[tokio::test]
async fn a_stored_analysis_is_used_and_a_missing_one_is_made_without_storing_it() {
    let dir = tempfile::tempdir().unwrap();
    let archive = archive(dir.path());
    let analysed = store(&archive, PGN, 1);
    store_analysis(&archive, &analysed);
    let fresh = store(&archive, PGN, 2);

    let engine = Arc::<FixedEngine>::default();
    let mut client = Client::start(dir.path(), true, Arc::clone(&engine)).await;
    let stored = client
        .data("get_annotated_game", json!({ "id": analysed.id.as_str() }))
        .await;
    assert_eq!(engine.calls.load(Ordering::SeqCst), 0);
    let made = client
        .data("get_annotated_game", json!({ "id": fresh.id.as_str() }))
        .await;
    assert_eq!(engine.calls.load(Ordering::SeqCst), 1);
    // The coach words each game differently, so only the grades are the same.
    let (stored, made) = (stored["moves"].as_array(), made["moves"].as_array());
    assert_eq!(stored.unwrap().len(), 18);
    for (stored, made) in stored.unwrap().iter().zip(made.unwrap()) {
        for part in ["move", "grade", "eval", "best"] {
            assert_eq!(stored[part], made[part]);
        }
    }
    assert!(archive.get_analysis(&fresh.id, None).unwrap().is_none());
}

#[tokio::test]
async fn games_marked_local_only_are_never_shown() {
    let dir = tempfile::tempdir().unwrap();
    let archive = archive(dir.path());
    let open = store(&archive, PGN, 1);
    let marked = game(&mark_pgn_local_only(
        &PGN.replace("Rook Lifter", "From A Picture"),
    ));
    archive.upsert_game(&marked).unwrap();
    store_analysis(&archive, &marked);
    assert!(archive.is_local_only(&marked).unwrap());

    let mut client = Client::start(dir.path(), true, Arc::default()).await;
    let list = client.data("list_games", json!({})).await;
    assert_eq!(ids(&list), [open.id.as_str()]);
    let refusal = client
        .refusal("get_annotated_game", json!({ "id": marked.id.as_str() }))
        .await;
    let unknown = client
        .refusal("get_annotated_game", json!({ "id": "pgn:unknown" }))
        .await;
    assert_eq!(
        refusal, unknown,
        "the answer does not tell that the game exists"
    );
    assert!(!refusal.contains("From A Picture"));
}

#[tokio::test]
async fn practice_games_and_very_long_games_are_refused() {
    let dir = tempfile::tempdir().unwrap();
    let archive = archive(dir.path());
    let mut practice = game(&PGN.replace("Rook Lifter", "Sparring Partner"));
    practice.tags = vec!["Practice".into()];
    archive.upsert_game(&practice).unwrap();
    store_analysis(&archive, &practice);
    let long = game(&format!(
        "[White \"A\"]\n[Black \"B\"]\n[Result \"1/2-1/2\"]\n\n{}1/2-1/2",
        "Nf3 Nf6 Ng1 Ng8 ".repeat(151)
    ));
    archive.upsert_game(&long).unwrap();
    store_analysis(&archive, &long);

    let mut client = Client::start(dir.path(), true, Arc::default()).await;
    let refusal = client
        .refusal("get_annotated_game", json!({ "id": practice.id.as_str() }))
        .await;
    assert!(refusal.contains("no game with this id"), "{refusal}");
    let refusal = client
        .refusal("get_annotated_game", json!({ "id": long.id.as_str() }))
        .await;
    assert!(refusal.contains("604 half-moves"), "{refusal}");
}

#[tokio::test]
async fn a_link_to_a_local_file_is_not_shown() {
    let dir = tempfile::tempdir().unwrap();
    let archive = archive(dir.path());
    let linked = game(&format!(
        "[Link \"file:///C:/Users/someone/secret.pgn\"]\n{PGN}"
    ));
    assert!(linked.url.is_some());
    archive.upsert_game(&linked).unwrap();
    let mut client = Client::start(dir.path(), true, Arc::default()).await;
    let answer = client
        .data("get_annotated_game", json!({ "id": linked.id.as_str() }))
        .await;
    assert!(!answer.to_string().contains("secret"), "{answer}");
}

#[tokio::test]
async fn unfinished_games_are_neither_listed_nor_annotated() {
    let dir = tempfile::tempdir().unwrap();
    let archive = archive(dir.path());
    let pgn = PGN.replace("0-1", "*");
    let unfinished = store(&archive, &pgn, 1);

    let engine = Arc::<FixedEngine>::default();
    let mut client = Client::start(dir.path(), true, Arc::clone(&engine)).await;
    assert!(ids(&client.data("list_games", json!({})).await).is_empty());
    let refusal = client
        .refusal(
            "get_annotated_game",
            json!({ "id": unfinished.id.as_str() }),
        )
        .await;
    assert!(refusal.contains("not finished"), "{refusal}");
    assert_eq!(engine.calls.load(Ordering::SeqCst), 0);
}

/// Reads leave the database file and its pending changes exactly as they are.
#[tokio::test]
async fn the_library_is_only_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("openply.sqlite");
    let writer = archive(dir.path());
    let game = store(&writer, PGN, 1);
    store_analysis(&writer, &game);
    // The app is open: its latest changes are still in the write-ahead log.
    let wal = dir.path().join("openply.sqlite-wal");
    let before = (std::fs::read(&path).unwrap(), std::fs::read(&wal).unwrap());
    assert!(!before.1.is_empty());

    let mut client = Client::start(dir.path(), true, Arc::default()).await;
    client.data("list_games", json!({})).await;
    client
        .data("get_annotated_game", json!({ "id": game.id.as_str() }))
        .await;
    assert!(before == (std::fs::read(&path).unwrap(), std::fs::read(&wal).unwrap()));

    // And with the app closed, this server is the last to let go of the database.
    drop(writer);
    let before = std::fs::read(&path).unwrap();
    client
        .data("get_annotated_game", json!({ "id": game.id.as_str() }))
        .await;
    assert!(before == std::fs::read(&path).unwrap());

    let visitor = Archive::open_visitor(&path).unwrap();
    assert!(visitor.set_favourite(&game.id, true).is_err());
}

#[tokio::test]
async fn an_archive_of_another_version_or_none_at_all_is_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::start(dir.path(), true, Arc::default()).await;
    let refusal = client.refusal("list_games", json!({})).await;
    assert!(refusal.contains("no OpenPly library"), "{refusal}");
    assert!(!dir.path().join("openply.sqlite").exists());

    let version = archive(dir.path()).schema_version().unwrap();
    let path = dir.path().join("openply.sqlite");
    for (other, reason) in [
        (version + 1, "newer OpenPly"),
        (version - 1, "older OpenPly"),
    ] {
        let connection = rusqlite::Connection::open(&path).unwrap();
        connection
            .pragma_update(None, "user_version", other)
            .unwrap();
        drop(connection);
        let refusal = client.refusal("list_games", json!({})).await;
        assert!(refusal.contains(reason), "{refusal}");
        assert!(!refusal.contains(&*dir.path().to_string_lossy()));
        let connection = rusqlite::Connection::open(&path).unwrap();
        let found: i64 = connection
            .query_row("PRAGMA user_version", [], |row| row.get(0))
            .unwrap();
        assert_eq!(found, other);
        // Annotating a game still works, with the default settings.
        drop(connection);
        client.data("annotate_game", json!({ "pgn": PGN })).await;
    }
}

/// Without `--library` the app's settings still shape the review, and nothing else is read.
#[tokio::test]
async fn the_coach_and_grading_settings_of_the_app_apply() {
    let dir = tempfile::tempdir().unwrap();
    let mut client = Client::start(dir.path(), false, Arc::default()).await;
    let default = client.data("annotate_game", json!({ "pgn": PGN })).await;
    let archive = archive(dir.path());
    archive
        .set_setting("coach.persona", &json!("competitor"))
        .unwrap();
    archive
        .set_setting("accuracy_method", &json!("chess_com_style"))
        .unwrap();
    let changed = client.data("annotate_game", json!({ "pgn": PGN })).await;
    assert_eq!(default["analysis"]["accuracy_method"], "lichess");
    assert_eq!(changed["analysis"]["accuracy_method"], "chess_com_style");
    assert_ne!(default["moves"], changed["moves"]);
    let classic = client
        .data(
            "annotate_game",
            json!({ "pgn": PGN, "personality": "classic" }),
        )
        .await;
    assert_eq!(classic["moves"], default["moves"]);
}
