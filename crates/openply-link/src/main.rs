//! `openply-link` — the Ply Link native-messaging host.
//!
//! Started by the browser with no arguments: speaks framed JSON on stdin/stdout and logs to a file
//! under the OS data directory (never stdout, which belongs to the protocol). The install and
//! uninstall subcommands are only ever run by the app's settings UI, on explicit user action.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openply_link::backend::LiveBackend;
use openply_link::manifest::{
    self, BrowserTarget, ChromiumExtensionId, HostManifest, Installer, NativeHost,
};
use openply_link::server;

const USAGE: &str = "\
openply-link - Ply Link native-messaging host for OpenSkak and OpenPly

usage:
  openply-link                       speak native messaging on stdin/stdout (the browser starts this)
  openply-link --install [options]   register the host for the current user
  openply-link --uninstall [options] remove the registration
  openply-link --print-manifest [options]
                                     write the manifest JSON to stdout
  openply-link --status [--legacy]   list each browser's registration
  openply-link --help                this text

options:
  --legacy                 use the OpenSkak 1.0.0 name (openskak_desktop) instead of openply_link
  --browser <id>           firefox (default), chrome, edge, brave or chromium
  --extension-id <id>      the OpenSkak Chromium extension id (32 letters a-p); required for a
                           Chromium browser until a published id is pinned
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        // Help is a user request, not protocol traffic.
        print!("{USAGE}");
        return;
    }
    let command = ["--print-manifest", "--install", "--uninstall", "--status"]
        .into_iter()
        .find(|flag| args.iter().any(|arg| arg == flag));
    let Some(command) = command else {
        if let Err(error) = serve() {
            // stderr goes to the browser's log; stdout is protocol-only.
            eprintln!("openply-link failed: {error}");
            std::process::exit(1);
        }
        return;
    };
    let host = if args.iter().any(|arg| arg == "--legacy") {
        NativeHost::LegacyCompat
    } else {
        NativeHost::OpenPly
    };
    let browser = match option_value(&args, "--browser") {
        None => BrowserTarget::Firefox,
        Some(id) => BrowserTarget::from_id(id).unwrap_or_else(|| {
            fail(&format!(
                "unknown browser {id:?}: use firefox, chrome, edge, brave or chromium"
            ))
        }),
    };
    let extension = option_value(&args, "--extension-id").map(|text| {
        ChromiumExtensionId::parse(text).unwrap_or_else(|error| fail(&error.to_string()))
    });
    let installer = Installer::current();
    match command {
        "--print-manifest" => {
            match HostManifest::for_browser(browser, host, &executable_path(), extension.as_ref()) {
                Ok(manifest) => print!("{}", manifest.to_json_pretty()),
                Err(error) => fail(&error.to_string()),
            }
        }
        "--install" => {
            match installer.install(browser, host, &executable_path(), extension.as_ref()) {
                Ok(report) => {
                    eprintln!(
                        "registered {} as a {} native-messaging host ({})",
                        host.name(),
                        browser.label(),
                        report.manifest_path.display()
                    );
                    if let Some(key) = report.registry_key {
                        eprintln!("registry key: {key}");
                    }
                }
                Err(error) => fail(&format!(
                    "could not register {} for {}: {error}",
                    host.name(),
                    browser.label()
                )),
            }
        }
        "--uninstall" => match installer.uninstall(browser, host) {
            Ok(()) => eprintln!(
                "removed the {} registration for {}",
                host.name(),
                browser.label()
            ),
            Err(error) => fail(&format!(
                "could not remove {} for {}: {error}",
                host.name(),
                browser.label()
            )),
        },
        _ => {
            for status in installer.statuses(host) {
                let state = if status.installed {
                    "installed"
                } else if status.problem.is_some() {
                    "broken"
                } else {
                    "not installed"
                };
                eprintln!(
                    "{:<9} {:<13} {}{}{}",
                    status.browser.id(),
                    state,
                    status.manifest_path.display(),
                    if status.detected {
                        ""
                    } else {
                        " (browser not detected)"
                    },
                    status
                        .problem
                        .map(|problem| format!(" - {problem}"))
                        .unwrap_or_default()
                );
            }
        }
    }
}

/// The value after `flag`, as in `--browser chrome`.
fn option_value<'a>(args: &'a [String], flag: &str) -> Option<&'a str> {
    let index = args.iter().position(|arg| arg == flag)?;
    match args.get(index + 1) {
        Some(value) if !value.starts_with("--") => Some(value),
        _ => fail(&format!("{flag} needs a value")),
    }
}

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn serve() -> Result<(), Box<dyn std::error::Error>> {
    let data_dir = manifest::data_dir();
    init_logging(&data_dir.join("logs").join("link.log"));
    tracing::info!(
        version = openply_link::PROTOCOL_VERSION,
        "starting Ply Link"
    );
    let config_path = data_dir.join("engines.json");
    let backend = LiveBackend::open(&data_dir, &config_path)?;
    server::run(
        Arc::new(backend),
        std::io::stdin().lock(),
        std::io::stdout(),
    )?;
    Ok(())
}

fn executable_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("openply-link"))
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
