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

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Help,
    Serve,
    Command {
        command: &'static str,
        host: NativeHost,
        browser: BrowserTarget,
        extension: Option<ChromiumExtensionId>,
    },
}

fn parse_cli(args: &[String]) -> Result<Action, String> {
    if args.is_empty() || host::started_by_browser(args) {
        return Ok(Action::Serve);
    }
    if args.iter().any(|arg| arg == "--help" || arg == "-h") {
        return Ok(Action::Help);
    }

    let mut command: Option<&'static str> = None;
    let mut host = NativeHost::OpenPly;
    let mut browser = BrowserTarget::Firefox;
    let mut extension: Option<ChromiumExtensionId> = None;

    let mut i = 0;
    while i < args.len() {
        let arg = args[i].as_str();
        match arg {
            "--print-manifest" | "--install" | "--uninstall" | "--status" | "--check" => {
                let flag = match arg {
                    "--print-manifest" => "--print-manifest",
                    "--install" => "--install",
                    "--uninstall" => "--uninstall",
                    "--status" => "--status",
                    "--check" => "--check",
                    _ => unreachable!(),
                };
                if let Some(prev) = command
                    && prev != flag
                {
                    return Err(format!("cannot combine {prev} and {flag}"));
                }
                command = Some(flag);
                i += 1;
            }
            "--legacy" => {
                host = NativeHost::LegacyCompat;
                i += 1;
            }
            "--browser" => {
                let value = args
                    .get(i + 1)
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| "--browser needs a value".to_string())?;
                browser = BrowserTarget::from_id(value).ok_or_else(|| {
                    format!(
                        "unknown browser {value:?}: use firefox, chrome, edge, brave or chromium"
                    )
                })?;
                i += 2;
            }
            "--extension-id" => {
                let value = args
                    .get(i + 1)
                    .filter(|v| !v.starts_with("--"))
                    .ok_or_else(|| "--extension-id needs a value".to_string())?;
                extension =
                    Some(ChromiumExtensionId::parse(value).map_err(|error| error.to_string())?);
                i += 2;
            }
            other => {
                return Err(format!(
                    "unknown argument {other:?}; run `openply-link --help` for usage"
                ));
            }
        }
    }

    let Some(command) = command else {
        return Err("missing command; run `openply-link --help` for usage".to_string());
    };
    Ok(Action::Command {
        command,
        host,
        browser,
        extension,
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let action = parse_cli(&args).unwrap_or_else(|error| fail(&error));
    let (command, host, browser, extension) = match action {
        Action::Help => {
            // Help is a user request, not protocol traffic.
            print!("{USAGE}");
            return;
        }
        Action::Serve => {
            if let Err(error) = host::serve() {
                // stderr goes to the browser's log; stdout is protocol-only.
                eprintln!("openply-link failed: {error}");
                std::process::exit(1);
            }
            return;
        }
        Action::Command {
            command,
            host,
            browser,
            extension,
        } => (command, host, browser, extension),
    };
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

fn fail(message: &str) -> ! {
    eprintln!("{message}");
    std::process::exit(1);
}

fn executable_path() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("openply-link"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_link::manifest::OPENPLY_EXTENSION_ID;

    fn vec_args(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn empty_or_browser_args_enter_serve_mode() {
        assert_eq!(parse_cli(&vec_args(&[])), Ok(Action::Serve));
        let origin = ChromiumExtensionId::pinned().unwrap().origin();
        assert_eq!(
            parse_cli(&vec_args(&[&origin, "--parent-window=0"])),
            Ok(Action::Serve)
        );
        assert_eq!(
            parse_cli(&vec_args(&["/x/openply_link.json", OPENPLY_EXTENSION_ID])),
            Ok(Action::Serve)
        );
    }

    #[test]
    fn unknown_flags_are_rejected_instead_of_waiting_on_stdin() {
        assert!(parse_cli(&vec_args(&["--bogus"])).is_err());
        assert!(parse_cli(&vec_args(&["--status", "--bogus"])).is_err());
        assert!(parse_cli(&vec_args(&["--browser", "chrome"])).is_err());
        assert!(parse_cli(&vec_args(&["chrome-extension://abc/"])).is_err());
    }

    #[test]
    fn parses_known_commands_and_options() {
        assert_eq!(parse_cli(&vec_args(&["--help"])), Ok(Action::Help));
        assert_eq!(
            parse_cli(&vec_args(&["--install", "--browser", "chrome"])),
            Ok(Action::Command {
                command: "--install",
                host: NativeHost::OpenPly,
                browser: BrowserTarget::Chrome,
                extension: None,
            })
        );
    }
}
