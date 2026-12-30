//! Find a usable engine binary: explicit setting, then a bundled sidecar next to the executable,
//! then common install locations and PATH (`stockfish`, `stockfish.exe`). Every candidate is
//! probed with a `uci` handshake before it is offered.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use tokio::io::{AsyncWriteExt, BufReader};
use tokio::time::timeout;

use crate::options::EngineCapabilities;
use crate::process::{command_for, read_line_lossy};
use crate::uci::{EngineMessage, parse_line, parse_option_line};

/// A candidate must answer `uci` with `uciok` within this window.
/// Generous on purpose: the first launch of a large NNUE binary under an antivirus scan or a busy
/// machine can take several seconds, and a too-short probe silently drops a working engine.
const PROBE_TIMEOUT: Duration = Duration::from_secs(8);
/// Local development install (see docs/LANES.md). Scanned in debug builds only: in a release
/// build any local user who can create `C:\\Chess` (the default ACL of `C:\\` allows it) could plant
/// a binary there that every other user's OpenPly would then run.
#[cfg(all(windows, debug_assertions))]
const LOCAL_DEV_ROOT: &str = "C:/Chess/stockfish";
/// How deep the scan of [`LOCAL_DEV_ROOT`] goes before giving up.
#[cfg(all(windows, debug_assertions))]
const MAX_SCAN_DEPTH: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub path: PathBuf,
    pub name: String,
}

/// A discovered UCI engine together with the safe optional capabilities it reported during its
/// startup `uci` handshake.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredCandidate {
    pub candidate: Candidate,
    pub capabilities: EngineCapabilities,
}

pub async fn discover(explicit: Option<&Path>, exe_dir: Option<&Path>) -> Vec<Candidate> {
    discover_filtered(explicit, exe_dir, |_| true).await
}

/// Let the desktop shell enforce its execution policy *before* probing any candidate.
pub async fn discover_filtered(
    explicit: Option<&Path>,
    exe_dir: Option<&Path>,
    allowed: impl Fn(&Path) -> bool,
) -> Vec<Candidate> {
    discover_detailed(explicit, exe_dir, allowed)
        .await
        .into_iter()
        .map(|entry| entry.candidate)
        .collect()
}

/// Like [`discover_filtered`], also returning the safe UCI capabilities each candidate reported.
pub async fn discover_detailed(
    explicit: Option<&Path>,
    exe_dir: Option<&Path>,
    allowed: impl Fn(&Path) -> bool,
) -> Vec<DiscoveredCandidate> {
    let paths = candidate_paths(explicit, exe_dir);

    let mut found = Vec::new();
    for path in paths {
        if allowed(&path)
            && let Some((name, capabilities)) = probe_with_capabilities(&path).await
        {
            found.push(DiscoveredCandidate {
                candidate: Candidate { path, name },
                capabilities,
            });
        }
    }
    found
}

/// Every plausible binary path, in preference order, deduplicated.
fn candidate_paths(explicit: Option<&Path>, exe_dir: Option<&Path>) -> Vec<PathBuf> {
    let mut raw: Vec<PathBuf> = Vec::new();

    if let Some(path) = explicit {
        raw.push(path.to_path_buf());
    }

    // A sidecar shipped next to the app executable.
    if let Some(dir) = exe_dir {
        let mut sidecars = Vec::new();
        scan_dir(dir, 0, &mut sidecars);
        raw.extend(sidecars);
    }

    // The developer install, debug builds only (see [`LOCAL_DEV_ROOT`]).
    #[cfg(all(windows, debug_assertions))]
    {
        let mut local = Vec::new();
        scan_dir(Path::new(LOCAL_DEV_ROOT), MAX_SCAN_DEPTH, &mut local);
        raw.extend(local);
    }

    // Common install locations.
    #[cfg(windows)]
    {
        for root in program_files_roots() {
            scan_dir(&root, 2, &mut raw);
        }
    }

    // GUI launchers often omit games directories and Homebrew from PATH.
    if let Some(path) = std::env::var_os("PATH") {
        add_search_dirs(&mut raw, std::env::split_paths(&path));
    }
    #[cfg(target_os = "linux")]
    add_search_dirs(&mut raw, ["/usr/games", "/usr/local/bin", "/usr/bin"]);
    #[cfg(target_os = "macos")]
    add_search_dirs(&mut raw, ["/opt/homebrew/bin", "/usr/local/bin"]);

    dedupe(raw)
}

fn add_search_dirs(out: &mut Vec<PathBuf>, dirs: impl IntoIterator<Item = impl AsRef<Path>>) {
    for dir in dirs {
        // Empty and relative entries would probe programs in the working directory.
        let dir = dir.as_ref();
        if !dir.is_absolute() {
            continue;
        }
        let candidate = dir.join(if cfg!(windows) {
            "stockfish.exe"
        } else {
            "stockfish"
        });
        if candidate.is_file() {
            out.push(candidate);
        }
    }
}

#[cfg(windows)]
fn program_files_roots() -> Vec<PathBuf> {
    let mut roots = Vec::new();
    for key in ["ProgramFiles", "ProgramFiles(x86)", "ProgramW6432"] {
        if let Some(value) = std::env::var_os(key) {
            let path = PathBuf::from(value);
            if path.is_absolute() && path.is_dir() {
                roots.push(path);
            }
        }
    }
    if roots.is_empty() {
        roots.push(PathBuf::from("C:/Program Files"));
        roots.push(PathBuf::from("C:/Program Files (x86)"));
    }
    roots
}

/// Collect `stockfish*` executables under `dir`, descending at most `depth` levels. Directory
/// scans are synchronous on purpose: discovery runs once at startup, before any analysis.
fn scan_dir(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut subdirs = Vec::new();
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        if file_type.is_dir() {
            if depth > 0 {
                subdirs.push(path);
            }
        } else if is_stockfish_binary(&path) {
            files.push(path);
        }
    }
    // Deterministic order: the output must not depend on directory iteration order.
    files.sort();
    subdirs.sort();
    out.extend(files);
    for subdir in subdirs {
        scan_dir(&subdir, depth - 1, out);
    }
}

/// `stockfish*`, and on Windows only executables.
fn is_stockfish_binary(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
        return false;
    };
    let lower = name.to_ascii_lowercase();
    if !lower.starts_with("stockfish") {
        return false;
    }
    #[cfg(windows)]
    {
        lower.ends_with(".exe")
    }
    #[cfg(not(windows))]
    {
        !matches!(
            path.extension().and_then(|ext| ext.to_str()),
            Some("nnue" | "txt" | "md" | "json" | "dll" | "so" | "dylib" | "zip")
        )
    }
}

/// Drop repeated paths, comparing case-insensitively where the filesystem does.
fn dedupe(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for path in paths {
        let key = path_key(&path);
        if seen.insert(key) {
            out.push(path);
        }
    }
    out
}

fn path_key(path: &Path) -> String {
    let resolved = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = resolved.to_string_lossy().replace('\\', "/");
    if cfg!(windows) {
        text.to_ascii_lowercase()
    } else {
        text
    }
}

/// Ask a candidate for its identity. `Some(name)` only when it answered `uciok` in time.
#[cfg(test)]
async fn probe(path: &Path) -> Option<String> {
    probe_with_capabilities(path).await.map(|(name, _)| name)
}

/// Ask a candidate for its identity and safe UCI capabilities. `Some((name, capabilities))` only
/// when it answered `uciok` in time.
pub async fn probe_with_capabilities(path: &Path) -> Option<(String, EngineCapabilities)> {
    if !path.is_file() {
        return None;
    }
    let mut command = command_for(path);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut child = command.spawn().ok()?;

    let mut stdin = child.stdin.take()?;
    let stdout = child.stdout.take()?;

    let answer = timeout(PROBE_TIMEOUT, async move {
        if stdin.write_all(b"uci\n").await.is_err() || stdin.flush().await.is_err() {
            return None;
        }
        // Lossy and length-capped, like the engine session: a non-UTF-8 `info string` before
        // `uciok` must not hide a working engine.
        let mut reader = BufReader::new(stdout);
        let mut buffer = Vec::new();
        let mut name: Option<String> = None;
        let mut capabilities = EngineCapabilities::default();
        while let Ok(Some(line)) = read_line_lossy(&mut reader, &mut buffer).await {
            if let Some(opt) = parse_option_line(&line) {
                capabilities.record_uci_option(
                    &opt.name,
                    &opt.kind,
                    opt.default.as_deref(),
                    opt.min,
                    opt.max,
                    &opt.vars,
                );
                continue;
            }
            match parse_line(&line) {
                EngineMessage::Id { name: key, value } if key == "name" => {
                    if !value.trim().is_empty() {
                        name = Some(value);
                    }
                }
                EngineMessage::UciOk => return Some((name, capabilities)),
                _ => {}
            }
        }
        // The stream ended without `uciok`: not a UCI engine (or not one that starts).
        None
    })
    .await;

    // Always reap the probe process: a stockfish that is left running would sit on the CPU.
    let _ = child.kill().await;

    let (reported_name, capabilities) = answer.ok().flatten()?;
    let name = reported_name.unwrap_or_else(|| {
        path.file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unknown engine".to_string())
    });
    Some((name, capabilities))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn recognises_stockfish_binaries_only() {
        let dir = temp_dir();
        let real = dir.path().join("stockfish-windows-x86-64-avx2.exe");
        std::fs::write(&real, b"").unwrap();
        assert!(is_stockfish_binary(&real));

        let notes = dir.path().join("stockfish-notes.txt");
        std::fs::write(&notes, b"").unwrap();
        #[cfg(windows)]
        assert!(!is_stockfish_binary(&notes));
        #[cfg(not(windows))]
        assert!(!is_stockfish_binary(&notes));

        let other = dir.path().join("fairy-stockfish.exe");
        std::fs::write(&other, b"").unwrap();
        assert!(!is_stockfish_binary(&other));

        assert!(!is_stockfish_binary(
            &dir.path().join("stockfish-missing.exe")
        ));
    }

    #[test]
    fn scan_dir_finds_binaries_and_respects_depth() {
        let dir = temp_dir();
        let top = dir.path().join("stockfish.exe");
        std::fs::write(&top, b"").unwrap();
        let deep_dir = dir.path().join("a").join("b").join("c").join("d");
        std::fs::create_dir_all(&deep_dir).unwrap();
        let deep = deep_dir.join("stockfish-deep.exe");
        std::fs::write(&deep, b"").unwrap();

        let mut found = Vec::new();
        scan_dir(dir.path(), 1, &mut found);
        assert_eq!(found, vec![top.clone()]);

        let mut deeper = Vec::new();
        scan_dir(dir.path(), 4, &mut deeper);
        assert_eq!(deeper.len(), 2);
        assert!(deeper.contains(&deep));
    }

    #[test]
    fn search_dirs_skip_relative_entries_and_keep_priority() {
        let dir = temp_dir();
        let name = if cfg!(windows) {
            "stockfish.exe"
        } else {
            "stockfish"
        };
        let engine = dir.path().join(name);
        std::fs::write(&engine, b"").unwrap();
        let mut paths = Vec::new();
        add_search_dirs(
            &mut paths,
            [Path::new(""), Path::new("."), dir.path(), dir.path()],
        );
        assert_eq!(dedupe(paths), vec![engine]);
    }

    #[test]
    fn dedupe_keeps_the_first_occurrence() {
        let dir = temp_dir();
        let file = dir.path().join("stockfish.exe");
        std::fs::write(&file, b"").unwrap();
        let dotted = dir.path().join(".").join("stockfish.exe");
        let unique = dir.path().join("other.exe");
        let paths = dedupe(vec![file.clone(), dotted, unique.clone(), file.clone()]);
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0], file);
        assert_eq!(paths[1], unique);
    }

    #[test]
    fn explicit_paths_come_first_and_survive_scanning() {
        let dir = temp_dir();
        let explicit = dir.path().join("stockfish-custom.exe");
        std::fs::write(&explicit, b"").unwrap();
        let sidecar = dir.path().join("stockfish.exe");
        std::fs::write(&sidecar, b"").unwrap();

        let paths = candidate_paths(Some(&explicit), Some(dir.path()));
        assert_eq!(paths.first(), Some(&explicit));
        assert!(paths.contains(&sidecar));
    }

    #[tokio::test]
    async fn a_file_that_is_not_an_engine_is_not_offered() {
        let dir = temp_dir();
        let fake = dir.path().join("stockfish-fake.exe");
        std::fs::write(&fake, b"this is not an executable at all").unwrap();
        let found = discover(Some(&fake), Some(dir.path())).await;
        // Other candidates (a development install, PATH) may exist; the fake must not be one.
        assert!(
            !found.iter().any(|candidate| candidate.path == fake),
            "{found:?}"
        );
        // A path that does not exist is not offered either.
        let missing = dir.path().join("stockfish-missing.exe");
        let found = discover(Some(&missing), None).await;
        assert!(!found.iter().any(|candidate| candidate.path == missing));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_non_utf8_banner_does_not_hide_an_engine() {
        use std::os::unix::fs::PermissionsExt;

        let dir = temp_dir();
        let script = dir.path().join("stockfish-latin1");
        std::fs::write(
            &script,
            "#!/bin/sh\nread line\nprintf 'info string caf\\351\\nid name Fake Fish\\nuciok\\n'\n",
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(probe(&script).await.as_deref(), Some("Fake Fish"));
    }

    #[tokio::test]
    async fn engine_without_id_name_falls_back_to_file_stem() {
        let dir = temp_dir();
        #[cfg(windows)]
        let script = {
            let p = dir.path().join("stockfish-nameless.cmd");
            std::fs::write(&p, "@echo off\r\necho uciok\r\n").unwrap();
            p
        };
        #[cfg(unix)]
        let script = {
            use std::os::unix::fs::PermissionsExt;
            let p = dir.path().join("stockfish-nameless");
            std::fs::write(&p, "#!/bin/sh\nread line\nprintf 'uciok\\n'\n").unwrap();
            std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
            p
        };
        assert_eq!(probe(&script).await.as_deref(), Some("stockfish-nameless"));
    }

    #[tokio::test]
    async fn finds_the_configured_local_stockfish() {
        let Some(path) = std::env::var_os("OPENPLY_TEST_STOCKFISH") else {
            println!("skipping: OPENPLY_TEST_STOCKFISH is not set (no local Stockfish configured)");
            return;
        };
        let path = PathBuf::from(path);
        if !path.is_file() {
            println!(
                "skipping: OPENPLY_TEST_STOCKFISH points at {} which is not a file",
                path.display()
            );
            return;
        }
        let found = discover(Some(&path), None).await;
        assert!(!found.is_empty(), "the explicit path must be offered");
        assert_eq!(found[0].path, path);
        assert!(
            found[0].name.to_lowercase().contains("stockfish"),
            "{found:?}"
        );
        // Deduplication: the explicit path is not offered twice even if it also sits on the scan.
        assert_eq!(
            found
                .iter()
                .filter(|candidate| candidate.path == path)
                .count(),
            1
        );

        // A development install under C:/Chess/stockfish is found without any explicit setting
        // (debug builds only; release builds never scan it).
        #[cfg(all(windows, debug_assertions))]
        {
            let canonical = std::fs::canonicalize(&path).unwrap();
            if canonical
                .to_string_lossy()
                .to_ascii_lowercase()
                .replace('\\', "/")
                .starts_with("c:/chess/stockfish")
            {
                let scanned = discover(None, None).await;
                assert!(
                    scanned
                        .iter()
                        .any(|candidate| std::fs::canonicalize(&candidate.path)
                            .map(|found| found == canonical)
                            .unwrap_or(false)),
                    "{scanned:?}"
                );
            }
        }
    }
}
