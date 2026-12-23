//! `openply-link` — the Ply Link native-messaging host.
//!
//! Started by the browser with no arguments: speaks framed JSON on stdin/stdout and logs to a file
//! under the OS data directory (never stdout, which belongs to the protocol). The install and
//! uninstall subcommands are only ever run by the app's settings UI, on explicit user action.

use std::path::PathBuf;

use openply_link::check;
use openply_link::host;
use openply_link::manifest::{
    BrowserTarget, ChromiumExtensionId, HostManifest, Installer, NativeHost,
};

const USAGE: &str = "\
openply-link - Ply Link native-messaging host for OpenPly

usage:
  openply-link                       speak native messaging on stdin/stdout (the browser starts this)
  openply-link --install [options]   register the host for the current user
  openply-link --uninstall [options] remove the registration
  openply-link --print-manifest [options]
                                     write the manifest JSON to stdout
  openply-link --status [--legacy]   list each browser's registration
  openply-link --check [--browser <id>]
                                     test the registration by starting the host as the browser does
  openply-link --help                this text

options:
  --legacy                 use the OpenSkak 1.0.0 name (openskak_desktop) instead of openply_link
  --browser <id>           firefox (default), chrome, edge, brave or chromium
  --extension-id <id>      a second Chromium extension to allow besides OpenPly's own, such as
                           OpenSkak (32 letters a-p); required with --legacy
";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        // Help is a user request, not protocol traffic.
        print!("{USAGE}");
        return;
    }
    let command = [
        "--print-manifest",
        "--install",
        "--uninstall",
        "--status",
        "--check",
    ]
    .into_iter()
    .find(|flag| args.iter().any(|arg| arg == flag));
    let Some(command) = command else {
        if let Err(error) = host::serve() {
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
        "--check" => {
            let result = check::check(&installer, browser);
            let line = format!("{}: {}", browser.label(), result.code);
            match result.detail {
                Some(detail) => eprintln!("{line} ({detail})"),
                None => eprintln!("{line}"),
            }
            if !result.ok {
                std::process::exit(1);
            }
        }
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

fn executable_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("openply-link"))
}
