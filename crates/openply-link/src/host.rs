//! Running as the native-messaging host.
//!
//! Two programs do this: the `openply-link` binary, and the desktop app itself, which a browser may
//! start directly so an installed app needs no second program. Browsers pass the calling extension
//! as an argument, and that is how the app tells such a start from a normal one.

use std::sync::Arc;

use crate::backend::LiveBackend;
use crate::logging;
use crate::manifest::{self, ChromiumExtensionId, EXTENSION_ID, OPENPLY_EXTENSION_ID};
use crate::server;

/// Whether these arguments (without the program name) are a browser starting a native host.
///
/// Chromium browsers pass the caller's origin first (`chrome-extension://<32 letters a-p>/`, and,
/// on Windows, a window handle after it). Firefox passes the path of the host manifest and then
/// the caller's id.
pub fn started_by_browser(args: &[String]) -> bool {
    match args {
        [origin, ..] if ChromiumExtensionId::from_origin(origin).is_some() => true,
        [manifest, id, ..] => {
            manifest.ends_with(".json")
                && [OPENPLY_EXTENSION_ID, EXTENSION_ID].contains(&id.as_str())
        }
        _ => false,
    }
}

/// Speaks native messaging on stdin/stdout until the browser closes the pipe. Logs go to files
/// only: stdout is the protocol, and browsers show stderr as errors. `OPENPLY_LINK_LOG` overrides
/// the filter.
pub fn serve() -> Result<(), Box<dyn std::error::Error>> {
    logging::init(
        &openply_core::paths::default_log_dir(),
        &logging::Options {
            name: logging::HOST_LOG,
            filter_env: "OPENPLY_LINK_LOG",
            filter: "info",
            stderr: false,
        },
    );
    serve_logged().inspect_err(|error| tracing::error!(%error, "Ply Link stopped"))
}

fn serve_logged() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = manifest::data_dir();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn started(args: &[&str]) -> bool {
        let args: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        started_by_browser(&args)
    }

    #[test]
    fn a_browser_start_is_told_from_a_normal_one() {
        let valid_origin = ChromiumExtensionId::pinned().unwrap().origin();
        assert!(started(&[&valid_origin]));
        assert!(started(&[&valid_origin, "--parent-window=0"]));
        assert!(started(&["/x/openply_link.json", OPENPLY_EXTENSION_ID]));
        assert!(started(&["/x/openply_link.json", EXTENSION_ID]));
        assert!(!started(&["chrome-extension://"]));
        assert!(!started(&["chrome-extension://abc/"]));
        assert!(!started(&[
            "chrome-extension://bgoidknfdhghjoalddjpgemgnloibjde"
        ]));
        assert!(!started(&[
            "chrome-extension://zzzzzzzzzzzzzzzzzzzzzzzzzzzzzzzz/"
        ]));
        assert!(!started(&[]));
        assert!(!started(&["openply://game/chesscom:1"]));
        assert!(!started(&["/x/openply_link.json", "other@example.com"]));
        assert!(!started(&["game.pgn", OPENPLY_EXTENSION_ID]));
    }
}
