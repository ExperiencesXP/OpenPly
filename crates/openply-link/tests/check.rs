//! The connection check against the real `openply-link` binary and against programs that are not it.
#![cfg(unix)]

use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use openply_link::check::check;
use openply_link::manifest::{
    BrowserTarget, Installer, MemoryRegistry, NativeHost, Platform, UserDirs,
};

fn result(root: &Path, program: &Path) -> (bool, &'static str) {
    let registry = MemoryRegistry::new();
    let installer = Installer::new(Platform::Linux, UserDirs::under(root), &registry);
    let mut last = (false, "");
    for browser in [BrowserTarget::Firefox, BrowserTarget::Chromium] {
        installer
            .install(browser, NativeHost::OpenPly, program, None)
            .unwrap();
        let found = check(&installer, browser);
        last = (found.ok, found.code);
    }
    last
}

fn script(root: &Path, body: &str) -> PathBuf {
    let path = root.join("program");
    std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    path
}

#[test]
fn a_program_that_is_not_the_host_is_explained() {
    let dir = tempfile::tempdir().unwrap();
    let registry = MemoryRegistry::new();
    let installer = Installer::new(Platform::Linux, UserDirs::under(dir.path()), &registry);
    assert_eq!(
        check(&installer, BrowserTarget::Chrome).code,
        "not_installed"
    );
    assert_eq!(
        result(dir.path(), &dir.path().join("gone")).1,
        "program_missing"
    );
    assert_eq!(
        result(dir.path(), &script(dir.path(), "exit 0")),
        (false, "bad_answer")
    );
    let plain = dir.path().join("plain");
    std::fs::write(&plain, "not a program").unwrap();
    assert_eq!(result(dir.path(), &plain).1, "start_failed");
}

#[test]
fn the_real_host_passes_and_reports_an_unusable_archive() {
    let dir = tempfile::tempdir().unwrap();
    let host = env!("CARGO_BIN_EXE_openply-link");
    let data = dir.path().join("data");
    // A wrapper sets the data directory, which keeps this test away from the real one.
    let wrapper = script(
        dir.path(),
        &format!("OPENPLY_DATA_DIR='{}' exec '{host}' \"$@\"", data.display()),
    );
    if cfg!(target_os = "linux") {
        assert_eq!(result(dir.path(), &wrapper), (true, "ok"));
        let archive = find(&data, "openply.sqlite").expect("the host opened its archive");
        for extra in ["-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{extra}", archive.display()));
        }
        std::fs::write(
            &archive,
            "this is not a database, and it is long enough to tell",
        )
        .unwrap();
        assert_eq!(result(dir.path(), &wrapper), (false, "archive_unavailable"));
    }
}

fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            find(&path, name)
        } else {
            (path.file_name()? == name).then_some(path)
        }
    })
}
