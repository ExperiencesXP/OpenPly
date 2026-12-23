//! Running as the native-messaging host.
//!
//! Two programs do this: the `openply-link` binary, and the desktop app itself, which a browser may
//! start directly so an installed app needs no second program. Browsers pass the calling extension
//! as an argument, and that is how the app tells such a start from a normal one.

use std::io::Write;
use std::path::Path;
use std::sync::{Arc, Mutex};

use crate::backend::LiveBackend;
use crate::manifest::{self, EXTENSION_ID, OPENPLY_EXTENSION_ID};
use crate::server;

/// Whether these arguments (without the program name) are a browser starting a native host.
///
/// Chromium browsers pass the caller's origin first (and, on Windows, a window handle after it).
/// Firefox passes the path of the host manifest and then the caller's id.
pub fn started_by_browser(args: &[String]) -> bool {
    match args {
        [origin, ..] if origin.starts_with("chrome-extension://") => true,
        [manifest, id, ..] => {
            manifest.ends_with(".json")
                && [OPENPLY_EXTENSION_ID, EXTENSION_ID].contains(&id.as_str())
        }
        _ => false,
    }
}

/// Speaks native messaging on stdin/stdout until the browser closes the pipe.
pub fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = manifest::data_dir();
    init_logging(&data_dir.join("logs").join("link.log"));
    tracing::info!(version = crate::PROTOCOL_VERSION, "starting Ply Link");
    let config_path = data_dir.join("engines.json");
    let backend = LiveBackend::open(&data_dir, &config_path)?;
    server::run(
        Arc::new(backend),
        std::io::stdin().lock(),
        std::io::stdout(),
    )?;
    Ok(())
}

/// A writer that appends to one log file from any thread.
struct FileWriter(Arc<Mutex<std::fs::File>>);

impl Write for FileWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        let mut file = match self.0.lock() {
            Ok(file) => file,
            Err(poisoned) => poisoned.into_inner(),
        };
        file.write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        let mut file = match self.0.lock() {
            Ok(file) => file,
            Err(poisoned) => poisoned.into_inner(),
        };
        file.flush()
    }
}

/// Logs go to a file, never to stdout (the protocol owns that) and never to stderr unless the
/// browser is showing it. `OPENPLY_LINK_LOG` overrides the filter (default `info`).
fn init_logging(path: &Path) {
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let file = match std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)
    {
        Ok(file) => Arc::new(Mutex::new(file)),
        Err(_) => return,
    };
    let filter = std::env::var("OPENPLY_LINK_LOG").unwrap_or_else(|_| "info".to_string());
    let filter = tracing_subscriber::EnvFilter::try_new(&filter)
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_ansi(false)
        .with_writer(move || FileWriter(Arc::clone(&file)))
        .try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn started(args: &[&str]) -> bool {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        started_by_browser(&args)
    }

    #[test]
    fn a_browser_start_is_told_from_a_normal_one() {
        assert!(started(&["chrome-extension://abc/"]));
        assert!(started(&["chrome-extension://abc/", "--parent-window=0"]));
        assert!(started(&["/x/openply_link.json", OPENPLY_EXTENSION_ID]));
        assert!(started(&["/x/openply_link.json", EXTENSION_ID]));
        assert!(!started(&[]));
        assert!(!started(&["openply://game/chesscom:1"]));
        assert!(!started(&["/x/openply_link.json", "other@example.com"]));
        assert!(!started(&["game.pgn", OPENPLY_EXTENSION_ID]));
    }
}
