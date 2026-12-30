//! What a user can attach to a bug report: the log files ([`openply_link::logging`]) and a short
//! text about this installation. The text is shown in Settings before it is copied, and nothing is
//! sent anywhere.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;

use openply_core::archive::GameQuery;
use openply_link::logging::{self, Logs};
use openply_link::redact::{protect, redact};
use tauri::State;

use crate::commands::Backend;
use crate::error::AppError;
use crate::settings::Settings;
use crate::updater::BuildInfo;

/// Warnings and errors the copied text ends with.
const RECENT_WARNINGS: usize = 20;

/// Log to files and stderr, and record panics. `OPENPLY_LOG` overrides the filter.
pub fn init_logging() {
    logging::init(
        &log_dir(),
        &logging::Options {
            name: logging::APP_LOG,
            filter_env: "OPENPLY_LOG",
            filter: "info,openply_app=debug",
            stderr: true,
        },
    );
}

fn log_dir() -> PathBuf {
    let dir = openply_core::paths::default_log_dir();
    // The file manager does not start in our working directory.
    std::path::absolute(&dir).unwrap_or(dir)
}

/// Keep saved keys and tokens out of the logs, whatever they look like.
pub(crate) fn protect_secrets(settings: &Settings) {
    use crate::coach_ai::{COACH_AI_API_KEY_ENV, OPENAI_API_KEY_ENV};
    protect(
        [COACH_AI_API_KEY_ENV, OPENAI_API_KEY_ENV]
            .into_iter()
            .filter_map(|name| std::env::var(name).ok()),
    );
    protect(
        [
            &settings.coach_ai_api_key,
            &settings.update_github_token,
            &settings.lichess_explorer_token,
            &settings.lichess_sync_token,
        ]
        .into_iter()
        .flatten(),
    );
}

/// The text for a bug report. In English, for whoever reads the report.
pub fn text(backend: &Backend, logs: Option<&Logs>) -> String {
    let build = BuildInfo::current();
    let mut out = String::from("OpenPly diagnostics\n");
    let mut row = |name: &str, value: String| {
        let _ = writeln!(out, "{name}: {}", redact(&value));
    };
    row("Version", build.version);
    row(
        "Commit",
        format!(
            "{}{}",
            build.git_short_sha.as_deref().unwrap_or("unknown"),
            if build.git_dirty { " (modified)" } else { "" }
        ),
    );
    row("Installed as", format!("{:?}", build.install_kind));
    row("OS", format!("{} ({})", os_version(), build.target_arch));
    row(
        "WebView",
        tauri::webview_version().unwrap_or_else(|error| format!("unknown ({error})")),
    );
    let schema = {
        let archive = backend.archive();
        let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
        archive.schema_version()
    };
    row("Archive schema", or_error(schema));
    row("Games", or_error(backend.count_games(GameQuery::default())));
    row("Engine", engine(backend));
    let queue = backend.analysis_queue();
    row(
        "Analysis queue",
        format!(
            "{}, {} active, {} waiting",
            if queue.paused { "paused" } else { "not paused" },
            queue
                .active_games
                .len()
                .max(usize::from(queue.active.is_some())),
            queue.queued_count
        ),
    );
    row(
        "Log files",
        match logs.map(Logs::problem) {
            Some(None) => "written".to_string(),
            Some(Some(problem)) => format!("not written ({problem})"),
            None => "off".to_string(),
        },
    );
    let warnings = logs.map_or(Vec::new(), |logs| logs.recent_warnings(RECENT_WARNINGS));
    out.push_str("\nRecent warnings and errors:\n");
    if warnings.is_empty() {
        out.push_str("none\n");
    }
    for warning in warnings {
        out.push_str(&warning);
        out.push('\n');
    }
    out
}

fn or_error<T: ToString, E: std::fmt::Display>(value: Result<T, E>) -> String {
    value.map_or_else(
        |error| format!("unavailable ({error})"),
        |value| value.to_string(),
    )
}

fn engine(backend: &Backend) -> String {
    let report = backend.engine_status();
    let engine = &report.engine;
    let Some(path) = &engine.path else {
        return "none found".to_string();
    };
    // The running engine names itself; otherwise the discovery scan asked it.
    let name = engine.name.as_deref().or_else(|| {
        engine
            .candidates
            .iter()
            .find(|candidate| candidate.path == *path)
            .map(|candidate| candidate.name.as_str())
    });
    format!(
        "{}, {}, {} threads, {} MB hash{}",
        name.unwrap_or("unknown name"),
        if engine.running { "running" } else { "idle" },
        engine.threads,
        engine.hash_mb,
        if report.configured_unavailable {
            ", the engine chosen in Settings is missing"
        } else {
            ""
        }
    )
}

#[cfg(windows)]
fn os_version() -> String {
    let version = windows_version::OsVersion::current();
    // Windows 11 still reports itself as 10.0; the build number tells them apart.
    let name = if version.build >= 22000 { "11" } else { "10" };
    format!(
        "Windows {name}, {}.{}.{}",
        version.major, version.minor, version.build
    )
}

#[cfg(target_os = "macos")]
fn os_version() -> String {
    let version = Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string())
        .filter(|version| !version.is_empty());
    format!(
        "macOS {}",
        version.as_deref().unwrap_or("(unknown version)")
    )
}

#[cfg(not(any(windows, target_os = "macos")))]
fn os_version() -> String {
    let release = std::fs::read_to_string("/etc/os-release").unwrap_or_default();
    release
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))
        .map_or(std::env::consts::OS, |name| name.trim_matches('"'))
        .to_string()
}

/// Show a folder in the file manager.
fn open_folder(dir: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    open_with_os(&dir.display().to_string())
}

/// Hand a folder path or a checked web address to the desktop's own opener.
pub(crate) fn open_with_os(target: &str) -> std::io::Result<()> {
    #[cfg(windows)]
    let mut command = {
        use std::os::windows::process::CommandExt;
        let root = std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
        let mut command = Command::new(Path::new(&root).join("explorer.exe"));
        // Always quoted: Explorer splits an unquoted path at commas. Neither a path nor a parsed
        // URL can hold a quote.
        command.raw_arg(format!("\"{target}\""));
        command
    };
    #[cfg(not(windows))]
    let mut command = {
        let opener = if cfg!(target_os = "macos") {
            "/usr/bin/open"
        } else {
            "xdg-open"
        };
        let mut command = Command::new(opener);
        command.arg(target);
        command
    };
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    // Explorer's exit code says nothing about success, so only collect it.
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// The exact text Settings shows and copies.
#[tauri::command(rename_all = "snake_case")]
pub async fn diagnostics_text(state: State<'_, Arc<Backend>>) -> Result<String, AppError> {
    crate::ipc::blocking(state.inner(), |backend| Ok(text(backend, logging::logs()))).await
}

#[tauri::command(rename_all = "snake_case")]
pub async fn open_log_folder() -> Result<(), AppError> {
    tauri::async_runtime::spawn_blocking(|| {
        let dir = logging::logs().map_or_else(log_dir, |logs| logs.dir().to_path_buf());
        open_folder(&dir).map_err(|error| {
            AppError::Invalid(format!("could not open {}: {error}", dir.display()))
        })
    })
    .await
    .map_err(|error| AppError::Invalid(error.to_string()))?
}
