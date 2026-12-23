//! The connection check behind Settings: is a browser's registration in order, and does the host it
//! names really start and answer?
//!
//! The check starts the registered program with the arguments the browser would pass, says `hello`
//! and reads one answer. It covers everything on OpenPly's side. Whether the extension is installed
//! and switched on is something only the browser knows; the extension reports its own side.

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::framing;
use crate::manifest::{
    BrowserStatus, BrowserTarget, ChromiumExtensionId, Installer, ManifestFormat, NativeHost,
    OPENPLY_EXTENSION_ID,
};

/// How long the host may take to answer. A cold start with a large archive takes a second or two.
pub const ANSWER_TIMEOUT: Duration = Duration::from_secs(10);

/// What the check found. `code` is stable; the app words it in the user's language.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckResult {
    pub ok: bool,
    /// `ok`, `not_installed`, a [`crate::manifest::Problem`] code, `start_failed`, `no_answer`,
    /// `bad_answer` or `archive_unavailable`.
    pub code: &'static str,
    /// The operating system's own message, when there is one.
    pub detail: Option<String>,
}

impl CheckResult {
    fn failed(code: &'static str, detail: Option<String>) -> CheckResult {
        CheckResult {
            ok: false,
            code,
            detail,
        }
    }
}

/// Checks `browser`'s registration and the host it starts.
pub fn check(installer: &Installer<'_>, browser: BrowserTarget) -> CheckResult {
    let status = installer.status(browser, NativeHost::OpenPly);
    if let Some(problem) = status.problem {
        return CheckResult::failed(problem.code(), None);
    }
    match (&status.program, status.installed) {
        (Some(program), true) => probe(program, &browser_args(&status), ANSWER_TIMEOUT),
        _ => CheckResult::failed("not_installed", None),
    }
}

/// The arguments this browser passes to a native host.
fn browser_args(status: &BrowserStatus) -> Vec<String> {
    match status.browser.format() {
        ManifestFormat::Firefox => vec![
            status.manifest_path.to_string_lossy().into_owned(),
            OPENPLY_EXTENSION_ID.to_string(),
        ],
        ManifestFormat::Chromium => ChromiumExtensionId::pinned()
            .map(|id| id.origin())
            .into_iter()
            .collect(),
    }
}

/// Starts `program`, says hello and reads one answer.
fn probe(program: &Path, args: &[String], timeout: Duration) -> CheckResult {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        command.creation_flags(CREATE_NO_WINDOW);
    }
    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return CheckResult::failed("start_failed", Some(error.to_string())),
    };
    let result = match ask(&mut child, timeout) {
        Ok(Some(hello)) if hello["type"] == "hello" => {
            if hello["features"]["archive"] == true {
                CheckResult {
                    ok: true,
                    code: "ok",
                    detail: None,
                }
            } else {
                CheckResult::failed("archive_unavailable", None)
            }
        }
        Ok(_) => CheckResult::failed("bad_answer", None),
        Err(()) => CheckResult::failed("no_answer", None),
    };
    // The host ends by itself once its input closes; a program that is not the host may not.
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// The first frame, `Ok(None)` for anything that is not one, `Err` when nothing came in time.
fn ask(child: &mut Child, timeout: Duration) -> Result<Option<Value>, ()> {
    let (Some(mut stdin), Some(mut stdout)) = (child.stdin.take(), child.stdout.take()) else {
        return Err(());
    };
    let hello = json!({
        "type": "hello",
        "protocolVersion": crate::protocol::PROTOCOL_VERSION,
        "client": "openply-check",
    });
    // A program that has already ended breaks the pipe; reading below then reports it.
    let _ = framing::write_message(&mut stdin, &hello);
    let (sender, receiver) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = sender.send(framing::read_message(&mut stdout).ok().flatten());
    });
    let answer = receiver.recv_timeout(timeout).map_err(|_| ());
    drop(stdin);
    answer
}
