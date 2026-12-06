//! Which files the webview may ask OpenPly to run as a UCI engine.
//!
//! Engine paths reach the shell as plain strings from the settings form (and as the comparison
//! engine of `compare_engines`). Starting a process is the most powerful thing the command surface
//! can do, so a path is only accepted when it is plausibly an engine binary the user installed:
//!
//! * an absolute path to an existing regular file;
//! * not inside OpenPly's own data folder (where downloads land) or the temp folder, so nothing
//!   the app itself fetched can be turned into "an engine";
//! * executable as a program on its own (`.exe` on Windows, an exec bit elsewhere), so script
//!   interpreters are not started through file associations;
//! * and, before it is saved, it answers the UCI handshake ([`probe`]).
//!
//! Paths the discovery scan found (and probed) are accepted as they are.

use std::path::{Path, PathBuf};
use std::time::Duration;

use openply_engine::process::{Engine, EngineConfig};

use crate::error::AppError;

/// How long a new engine path gets to answer `uci` before it is refused.
const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

/// Check the shape of an engine path without running it. Answers the trimmed path as given (the
/// settings keep what the user typed); the checks run on its canonical form.
pub fn check_engine_file(raw: &str, data_dir: &Path) -> Result<PathBuf, AppError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::Invalid(
            "enter the path to the engine file".into(),
        ));
    }
    let path = PathBuf::from(trimmed);
    if !path.is_absolute() {
        return Err(AppError::Invalid(
            "enter the full path to the engine file, starting at the drive or root folder".into(),
        ));
    }
    let canonical = std::fs::canonicalize(&path)
        .map_err(|_| AppError::Invalid(format!("no engine file at {trimmed}")))?;
    let metadata = std::fs::metadata(&canonical)
        .map_err(|_| AppError::Invalid(format!("no engine file at {trimmed}")))?;
    if !metadata.is_file() {
        return Err(AppError::Invalid(format!("{trimmed} is not a file")));
    }
    for (root, what) in [
        (data_dir.to_path_buf(), "OpenPly's data folder"),
        (std::env::temp_dir(), "the temporary folder"),
    ] {
        if let Ok(root) = std::fs::canonicalize(&root)
            && canonical.starts_with(&root)
        {
            return Err(AppError::Invalid(format!(
                "an engine cannot be run from {what}; install it in a folder of its own"
            )));
        }
    }
    if !is_program(&canonical, &metadata) {
        return Err(AppError::Invalid(format!(
            "{trimmed} is not a program OpenPly can start as an engine"
        )));
    }
    Ok(path)
}

#[cfg(windows)]
fn is_program(path: &Path, _metadata: &std::fs::Metadata) -> bool {
    path.extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
}

#[cfg(unix)]
fn is_program(_path: &Path, metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(any(windows, unix)))]
fn is_program(_path: &Path, _metadata: &std::fs::Metadata) -> bool {
    false
}

/// Start the engine, wait for `uciok` and stop it again. `Ok(name)` when it is a UCI engine.
pub async fn probe(path: &Path) -> Result<String, AppError> {
    let config = EngineConfig {
        path: path.to_path_buf(),
        threads: 1,
        hash_mb: 16,
        options: Vec::new(),
    };
    let started = tokio::time::timeout(PROBE_TIMEOUT, Engine::start(config)).await;
    match started {
        Ok(Ok(engine)) => {
            let name = engine.identity().name.clone();
            let _ = engine.shutdown().await;
            Ok(name)
        }
        Ok(Err(error)) => Err(AppError::Engine(format!(
            "{} did not answer as a UCI engine: {error}",
            path.display()
        ))),
        Err(_) => Err(AppError::Engine(format!(
            "{} did not answer as a UCI engine in time",
            path.display()
        ))),
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// A shell script that speaks just enough UCI for `Engine::start`.
    #[cfg(unix)]
    pub(crate) fn fake_engine(dir: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let path = dir.join("fake-engine");
        std::fs::write(
            &path,
            "#!/bin/sh\nwhile read line; do case \"$line\" in\n  uci) echo 'id name Fake Engine'; echo uciok ;;\n  isready) echo readyok ;;\n  quit) exit 0 ;;\nesac; done\n",
        )
        .unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    #[test]
    fn relative_missing_and_directory_paths_are_refused() {
        let data = tempfile::tempdir().unwrap();
        assert!(check_engine_file("", data.path()).is_err());
        assert!(check_engine_file("stockfish", data.path()).is_err());
        let missing = data.path().join("nope").join("stockfish");
        assert!(check_engine_file(&missing.to_string_lossy(), data.path()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn files_in_the_data_folder_or_without_exec_bit_are_refused() {
        use std::os::unix::fs::PermissionsExt;
        // The data folder of this test lives under the temp folder, and so does any tempdir; use
        // a folder under the crate directory for the allowed case.
        let data = tempfile::tempdir().unwrap();
        let downloaded = data.path().join("lichess_db_puzzle.csv.zst");
        std::fs::write(&downloaded, b"MZ").unwrap();
        std::fs::set_permissions(&downloaded, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = check_engine_file(&downloaded.to_string_lossy(), data.path()).unwrap_err();
        assert!(error.to_string().contains("data folder"), "{error}");

        let other = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let plain = other.path().join("stockfish");
        std::fs::write(&plain, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
        let error = check_engine_file(&plain.to_string_lossy(), data.path()).unwrap_err();
        assert!(error.to_string().contains("not a program"), "{error}");

        std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o755)).unwrap();
        let accepted = check_engine_file(&format!("  {}  ", plain.display()), data.path()).unwrap();
        assert_eq!(accepted, plain);
    }

    #[cfg(unix)]
    #[test]
    fn files_in_the_temp_folder_are_refused() {
        use std::os::unix::fs::PermissionsExt;
        let data = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("stockfish");
        std::fs::write(&file, b"#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o755)).unwrap();
        let error = check_engine_file(&file.to_string_lossy(), data.path()).unwrap_err();
        assert!(error.to_string().contains("temporary folder"), "{error}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_probe_accepts_a_uci_engine_and_refuses_anything_else() {
        let dir = tempfile::tempdir().unwrap();
        let engine = fake_engine(dir.path());
        assert_eq!(probe(&engine).await.unwrap(), "Fake Engine");

        use std::os::unix::fs::PermissionsExt;
        let not_an_engine = dir.path().join("not-an-engine");
        std::fs::write(&not_an_engine, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&not_an_engine, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert!(probe(&not_an_engine).await.is_err());
    }
}
