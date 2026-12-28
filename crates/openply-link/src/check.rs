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
        Ok(Some(hello)) => classify_hello(&hello),
        Ok(None) => CheckResult::failed("bad_answer", None),
        Err(()) => CheckResult::failed("no_answer", None),
    };
    // The host ends by itself once its input closes; a program that is not the host may not.
    let _ = child.kill();
    let _ = child.wait();
    result
}

/// Checks a `hello` frame against the protocol and host version expected by this OpenPly build.
fn classify_hello(hello: &Value) -> CheckResult {
    if hello["type"].as_str() != Some("hello") {
        return CheckResult::failed("bad_answer", None);
    }
    if hello["host"].as_str() != Some(crate::protocol::HOST_NAME) {
        return CheckResult::failed(
            "bad_answer",
            Some(format!(
                "unexpected host {:?}",
                hello["host"].as_str().unwrap_or("")
            )),
        );
    }
    let expected_protocol = u64::from(crate::protocol::PROTOCOL_VERSION);
    match hello["protocolVersion"].as_u64() {
        Some(version) if version == expected_protocol => {}
        Some(version) => {
            return CheckResult::failed(
                "bad_answer",
                Some(format!(
                    "host speaks protocol v{version}, expected v{expected_protocol}"
                )),
            );
        }
        None => {
            return CheckResult::failed("bad_answer", Some("missing protocolVersion".to_string()));
        }
    }
    let expected_host_version = crate::protocol::HOST_VERSION;
    match hello["hostVersion"].as_str() {
        Some(version) if version == expected_host_version => {}
        Some(version) => {
            return CheckResult::failed(
                "bad_answer",
                Some(format!(
                    "outdated host version {version}, expected {expected_host_version}"
                )),
            );
        }
        None => {
            return CheckResult::failed("bad_answer", Some("missing hostVersion".to_string()));
        }
    }
    match hello["features"]["archive"].as_bool() {
        Some(true) => CheckResult {
            ok: true,
            code: "ok",
            detail: None,
        },
        Some(false) => CheckResult::failed("archive_unavailable", None),
        None => CheckResult::failed("bad_answer", Some("missing features.archive".to_string())),
    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_host_hello_reports_ok_or_archive_unavailable() {
        let ok = json!({
            "type": "hello",
            "host": crate::protocol::HOST_NAME,
            "protocolVersion": crate::protocol::PROTOCOL_VERSION,
            "hostVersion": crate::protocol::HOST_VERSION,
            "features": { "archive": true }
        });
        assert_eq!(classify_hello(&ok).code, "ok");
        assert!(classify_hello(&ok).ok);

        let no_archive = json!({
            "type": "hello",
            "host": crate::protocol::HOST_NAME,
            "protocolVersion": crate::protocol::PROTOCOL_VERSION,
            "hostVersion": crate::protocol::HOST_VERSION,
            "features": { "archive": false }
        });
        assert_eq!(classify_hello(&no_archive).code, "archive_unavailable");
        assert!(!classify_hello(&no_archive).ok);
    }

    #[test]
    fn outdated_host_is_bad_answer_not_archive_unavailable_or_ok() {
        // An older v1 host has no `features.archive` and must not be reported as archive_unavailable.
        let v1 = json!({
            "type": "hello",
            "host": crate::protocol::HOST_NAME,
            "protocolVersion": 1,
            "hostVersion": crate::protocol::HOST_VERSION,
        });
        let result = classify_hello(&v1);
        assert!(!result.ok);
        assert_eq!(result.code, "bad_answer");

        // An older v2 host with `features.archive: true` must not be reported as ok.
        let old_v2 = json!({
            "type": "hello",
            "host": crate::protocol::HOST_NAME,
            "protocolVersion": crate::protocol::PROTOCOL_VERSION,
            "hostVersion": "0.0.1-outdated",
            "features": { "archive": true }
        });
        let result = classify_hello(&old_v2);
        assert!(!result.ok);
        assert_eq!(result.code, "bad_answer");
    }
}
