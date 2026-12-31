//! The log files and the diagnostics text of the real program: nothing private in them, panics
//! recorded, a start that survives an unusable log folder, and a host whose stdout is only the
//! protocol.

use std::path::Path;
use std::process::{Command, Output, Stdio};
use std::sync::Arc;

use openply_app::commands::Backend;
use openply_app::diagnostics;
use openply_app::engine::EngineState;
use openply_app::queue::{AnalyseRequest, AnalysisProgress, EventSink, Runner};
use openply_core::archive::Archive;
use openply_core::{GameEvals, Platform};
use openply_engine::EngineError;
use openply_engine::analyze::Progress;
use openply_import::pgn::parse_pgn;
use openply_link::framing;
use openply_link::logging::{self, KEEP, MAX_FILE_BYTES};
use tokio::sync::{mpsc, watch};

struct IdleRunner;
impl Runner for IdleRunner {
    fn analyse<'a>(
        &'a self,
        _request: AnalyseRequest<'a>,
        _progress: mpsc::UnboundedSender<Progress>,
        _cancel: watch::Receiver<bool>,
    ) -> openply_app::queue::BoxFuture<'a, Result<GameEvals, EngineError>> {
        Box::pin(async { Err(EngineError::Cancelled) })
    }
}

struct Silent;
impl EventSink for Silent {
    fn analysis_progress(&self, _progress: &AnalysisProgress) {}
}

/// Set for the process that [`planted_run`] does its work in.
const CHILD: &str = "OPENPLY_TEST_DIAGNOSTICS_CHILD";

const API_KEY: &str = "plainlookingkey";
const COACH_ENV: &str = "plantedcoachenv";
const OPENAI_ENV: &str = "plantedopenaienv";
const TOKEN: &str = "lip_plantedToken123";
const SYNC_TOKEN: &str = "planted-sync-token-456";
const ACCOUNT: &str = "Quuxmeister";
/// Not registered with the redaction, unlike a linked account.
const UNLINKED: &str = "Zyxplayer";
const WHITE: &str = "Anna Plantedwhite";
const BLACK: &str = "Bert Plantedblack";
const FEN: &str = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
const QUESTION: &str = "Should I sacrifice the exchange here?";
const PGN: &str = "[White \"Anna Plantedwhite\"]\n[Black \"Bert Plantedblack\"]\n\
                   [Link \"https://www.chess.com/game/live/987654321012\"]\n\n\
                   1. e4 e5 2. Nf3 Nc6 1-0\n";

/// The part that runs in its own process, because logging and the panic hook are set up once.
#[tokio::test]
async fn planted_run() {
    if std::env::var_os(CHILD).is_none() {
        return;
    }
    diagnostics::init_logging();
    let path = openply_core::paths::default_archive_path();
    let game = parse_pgn(PGN, Some(Platform::ChessCom), 1)
        .remove(0)
        .unwrap();
    let id = game.id.0.clone();
    Archive::open(&path).unwrap().upsert_game(&game).unwrap();
    let store = Arc::new(openply_app::secrets::MemoryStore::default());
    let backend = Backend::open_with_vault(
        &path,
        Arc::new(EngineState::new()),
        Box::new(IdleRunner),
        1,
        16,
        Arc::new(Silent),
        openply_app::secrets::SecretVault::with_store(Box::new(store)),
    )
    .unwrap();
    let mut settings = backend.get_settings();
    settings.coach_ai_api_key = Some(API_KEY.to_string());
    settings.lichess_explorer_token = Some(TOKEN.to_string());
    settings.lichess_sync_token = Some(SYNC_TOKEN.to_string());
    backend.set_settings(settings, None).unwrap();
    backend.add_account(Platform::ChessCom, ACCOUNT).unwrap();

    // Every kind of secret as a field, in an error and in a message.
    tracing::warn!(game = %id, white = WHITE, black = %BLACK, fen = FEN, pgn = PGN, question = QUESTION, "planted fields");
    let home = directories_home();
    for secret in [
        API_KEY,
        TOKEN,
        SYNC_TOKEN,
        COACH_ENV,
        OPENAI_ENV,
        ACCOUNT,
        FEN,
        PGN,
        id.as_str(),
        home.as_str(),
    ] {
        tracing::warn!(error = %format!("could not use {secret}"), "planted error");
        tracing::warn!("planted message about {secret}");
    }
    tracing::error!(error = ?Err::<(), _>(QUESTION), "planted debug output");
    for error in [
        backend.get_game("chesscom:987654321099").err(),
        backend.get_game(WHITE).err(),
    ]
    .into_iter()
    .flatten()
    {
        tracing::warn!(%error, "planted lookup");
    }
    for player in [WHITE, BLACK] {
        // `Debug` output quotes strings, which is how names reach a panic message.
        let result: Result<(), String> = std::hint::black_box(Err(format!("no games by {player}")));
        let _ = std::thread::Builder::new()
            .name("planted-thread".into())
            .spawn(move || result.unwrap())
            .unwrap()
            .join();
    }
    let _ = tokio::spawn(async { panic!("planted task panic for {ACCOUNT}") }).await;

    // A chess site that hangs up: the log names the site and the cause, not the player.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || listener.incoming().for_each(drop));
    openply_import::chesscom::ChessComClient::with_base_url(&base)
        .sync_finished_games(UNLINKED, None, 1, &mut |_| {})
        .await
        .unwrap_err();

    let text = diagnostics::text(&backend, logging::logs());
    std::fs::write(path.with_file_name("shown.txt"), text).unwrap();
}

fn directories_home() -> String {
    std::env::var(if cfg!(windows) { "USERPROFILE" } else { "HOME" }).unwrap()
}

fn run_planted(data: &Path) -> Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["planted_run", "--exact", "--nocapture"])
        .env(CHILD, "1")
        .env("OPENPLY_COACH_AI_API_KEY", COACH_ENV)
        .env("OPENAI_API_KEY", OPENAI_ENV)
        .env("OPENPLY_DATA_DIR", data)
        .env("OPENPLY_NO_KEYCHAIN", "1")
        .env("OPENPLY_LOG", "trace")
        .output()
        .unwrap()
}

#[track_caller]
fn assert_private(text: &str) {
    let lower = text.to_lowercase();
    let home = directories_home().to_lowercase();
    for secret in [
        API_KEY,
        TOKEN,
        SYNC_TOKEN,
        COACH_ENV,
        OPENAI_ENV,
        ACCOUNT,
        UNLINKED,
        "plantedwhite",
        "plantedblack",
        "987654321012",
        "987654321099",
        "rnbqkbnr",
        "nf3",
        "sacrifice",
        &home,
        &home.replace('\\', "/"),
    ] {
        assert!(
            !lower.contains(&secret.to_lowercase()),
            "{secret:?} is in:\n{text}"
        );
    }
}

#[test]
fn planted_secrets_reach_neither_the_log_nor_the_diagnostics() {
    let data = tempfile::tempdir().unwrap();
    let output = run_planted(data.path());
    assert!(output.status.success(), "{output:?}");

    let log = std::fs::read_to_string(data.path().join("logs").join("openply.log")).unwrap();
    assert_private(&log);
    for expected in [
        "archive opened",
        "planted fields game=[redacted] white=[redacted]",
        "planted error error=could not use [redacted]",
        "ERROR panic: thread 'planted-thread' panicked at ",
        "planted task panic for [redacted]",
    ] {
        assert!(log.contains(expected), "{expected:?} is missing in:\n{log}");
    }

    let shown = std::fs::read_to_string(data.path().join("shown.txt")).unwrap();
    assert_private(&shown);
    for expected in [
        "Version: 0.",
        "Commit: ",
        "OS: ",
        "Archive schema: ",
        "Games: 1\n",
        "Engine: none found",
        "Analysis queue: not paused, 0 active, 0 waiting",
        "Log files: written",
        "planted task panic for [redacted]",
        "could not be reached (Dropped) provider=Chess.com error=127.0.0.1: error sending request: ",
    ] {
        assert!(
            shown.contains(expected),
            "{expected:?} is missing in:\n{shown}"
        );
    }
}

#[test]
fn the_app_works_without_a_usable_log_folder() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("logs"), "in the way").unwrap();
    let output = run_planted(data.path());
    assert!(output.status.success(), "{output:?}");
    let shown = std::fs::read_to_string(data.path().join("shown.txt")).unwrap();
    assert_private(&shown);
    assert!(shown.contains("Log files: not written ("), "{shown}");
    // From memory.
    assert!(shown.contains("planted task panic"), "{shown}");
}

/// Starts the app as a browser would, sends `frames`, and returns the answers. Fails when stdout
/// holds anything else.
fn host_answers(data: &Path, frames: &[&[u8]]) -> Vec<serde_json::Value> {
    use std::io::Write;
    let mut child = Command::new(env!("CARGO_BIN_EXE_openply-app"))
        .arg("chrome-extension://abcdefghijklmnopabcdefghijklmnop/")
        .env("OPENPLY_DATA_DIR", data)
        .env("OPENPLY_NO_KEYCHAIN", "1")
        .env("OPENPLY_LOG", "trace")
        .env("OPENPLY_LINK_LOG", "trace")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    for frame in frames {
        stdin
            .write_all(&u32::try_from(frame.len()).unwrap().to_le_bytes())
            .unwrap();
        stdin.write_all(frame).unwrap();
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    assert!(output.status.success(), "{output:?}");
    let mut rest = output.stdout.as_slice();
    let mut answers = Vec::new();
    while let Some(answer) = framing::read_message(&mut rest).expect("only whole frames") {
        answers.push(answer);
    }
    answers
}

const HELLO: &[u8] = br#"{"type":"hello","protocolVersion":2,"client":"test"}"#;

#[test]
fn the_host_logs_to_its_own_file_and_never_to_stdout() {
    let data = tempfile::tempdir().unwrap();
    let logs = data.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    // The log of older versions named games and had no limit.
    std::fs::write(logs.join("link.log"), "game=chesscom:1").unwrap();
    let answers = host_answers(data.path(), &[HELLO, b"not json"]);
    assert_eq!(answers.len(), 2, "{answers:?}");
    let log = std::fs::read_to_string(logs.join("openply-link.log")).unwrap();
    assert!(log.contains("starting Ply Link"), "{log}");
    assert!(log.contains("stdin closed"), "{log}");
    assert!(!logs.join("openply.log").exists());
    assert!(!logs.join("link.log").exists());
}

#[test]
fn the_host_answers_without_a_usable_log_folder() {
    let data = tempfile::tempdir().unwrap();
    std::fs::write(data.path().join("logs"), "in the way").unwrap();
    assert_eq!(host_answers(data.path(), &[HELLO]).len(), 1);
}

#[test]
fn hosts_running_at_the_same_time_share_a_full_log_within_the_limit() {
    let data = tempfile::tempdir().unwrap();
    let logs = data.path().join("logs");
    std::fs::create_dir_all(&logs).unwrap();
    let full = "x".repeat(usize::try_from(MAX_FILE_BYTES).unwrap() - 100);
    for name in [
        "openply-link.log",
        "openply-link.1.log",
        "openply-link.2.log",
    ] {
        std::fs::write(logs.join(name), &full).unwrap();
    }
    std::thread::scope(|scope| {
        for _ in 0..3 {
            scope.spawn(|| host_answers(data.path(), &[HELLO]));
        }
    });
    let total: u64 = std::fs::read_dir(&logs)
        .unwrap()
        .map(|entry| entry.unwrap().metadata().unwrap().len())
        .sum();
    assert!(total <= MAX_FILE_BYTES * KEEP as u64, "{total}");
    let log = std::fs::read_to_string(logs.join("openply-link.log")).unwrap();
    assert!(log.contains("starting Ply Link"));
}
