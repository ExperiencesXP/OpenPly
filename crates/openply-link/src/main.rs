//! `openply-link` — the Ply Link native-messaging host.
//!
//! Started by Firefox with no arguments: speaks framed JSON on stdin/stdout and logs to a file
//! under the OS data directory (never stdout, which belongs to the protocol). The install and
//! uninstall subcommands are only ever run by the app's settings UI, on explicit user action.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use openply_link::backend::LiveBackend;
use openply_link::manifest::{self, HostManifest, NativeHost};
use openply_link::server;

const USAGE: &str = "\
openply-link - Ply Link native-messaging host for OpenSkak and OpenPly

usage:
  openply-link                       speak native messaging on stdin/stdout (Firefox starts this)
  openply-link --install [--legacy]   register the host for the current user
  openply-link --uninstall [--legacy] remove the registration
  openply-link --print-manifest [--legacy]
                                     write the Firefox manifest JSON to stdout
  openply-link --help                 this text
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        // Help is a user request, not protocol traffic.
        print!("{USAGE}");
        return;
    }
    let legacy = args.iter().any(|arg| arg == "--legacy");
    let host = if legacy {
        NativeHost::LegacyCompat
    } else {
        NativeHost::OpenPly
    };
    if args.iter().any(|arg| arg == "--print-manifest") {
        let manifest = HostManifest::new(host, &executable_path());
        print!("{}", manifest.to_json_pretty());
        return;
    }
    if args.iter().any(|arg| arg == "--install") {
        match manifest::install(host, &executable_path()) {
            Ok(report) => {
                eprintln!(
                    "registered {} as a Firefox native-messaging host ({})",
                    host.name(),
                    report.manifest_path.display()
                );
                if let Some(key) = report.registry_key {
                    eprintln!("registry key: {key}");
                }
            }
            Err(error) => {
                eprintln!("could not register {}: {error}", host.name());
                std::process::exit(1);
            }
        }
        return;
    }
    if args.iter().any(|arg| arg == "--uninstall") {
        match manifest::uninstall(host) {
            Ok(()) => eprintln!("removed the {} registration", host.name()),
            Err(error) => {
                eprintln!("could not remove {}: {error}", host.name());
                std::process::exit(1);
            }
        }
        return;
    }
    if let Err(error) = serve() {
        // stderr goes to the browser's log; stdout is protocol-only.
        eprintln!("openply-link failed: {error}");
        std::process::exit(1);
    }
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
