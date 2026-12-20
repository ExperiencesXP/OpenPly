//! Which files the webview may ask OpenPly to run as a UCI engine.
//!
//! Engine paths reach the shell as plain strings from the settings form (and as the comparison
//! engine of `compare_engines`). Starting a process is the most powerful thing the command surface
//! can do, so a path is only accepted when it is plausibly an engine binary the user installed:
//!
//! * an absolute path to an existing regular file;
//! * not inside OpenPly's own data folder (where downloads land) or the temp folder, except for
//!   the exact managed Stockfish file, checked on every start against a compiled digest (or, for
//!   a release newer than the compiled catalog, the digest recorded when it was installed);
//! * executable as a program on its own (`.exe` on Windows, an exec bit elsewhere), so script
//!   interpreters are not started through file associations;
//! * and, before it is saved, it answers the UCI handshake ([`probe`]).
//!
//! Discovery also applies this policy before it probes a candidate.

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
    check_path(Path::new(trimmed), data_dir)?;
    Ok(PathBuf::from(trimmed))
}

/// Apply the same boundary to actual launch paths (including PATH discovery and restarts).
pub fn check_path(path: &Path, data_dir: &Path) -> Result<(), AppError> {
    let trimmed = path.display();
    if !path.is_absolute() {
        return Err(AppError::Invalid(
            "enter the full path to the engine file, starting at the drive or root folder".into(),
        ));
    }
    let canonical = std::fs::canonicalize(path)
        .map_err(|_| AppError::Invalid(format!("no engine file at {trimmed}")))?;
    let metadata = std::fs::metadata(&canonical)
        .map_err(|_| AppError::Invalid(format!("no engine file at {trimmed}")))?;
    if !metadata.is_file() {
        return Err(AppError::Invalid(format!("{trimmed} is not a file")));
    }
    let data = data_dir.canonicalize()?;
    if canonical.starts_with(&data) || path.starts_with(&data) || path.starts_with(data_dir) {
        let managed = data.join(crate::engine_install::DIRECTORY);
        if canonical.parent() != Some(&managed)
            || path.file_name() != canonical.file_name()
            || path.parent().and_then(Path::file_name) != managed.file_name()
            || path.symlink_metadata()?.is_symlink()
        {
            return Err(AppError::Invalid(
                "an engine cannot be run from OpenPly's data folder".into(),
            ));
        }
        crate::engine_install::verify_managed(&canonical)?;
    } else if let Ok(temp) = std::env::temp_dir().canonicalize()
        && (canonical.starts_with(&temp) || path.starts_with(&temp))
    {
        return Err(AppError::Invalid(
            "an engine cannot be run from the temporary folder; install it in a folder of its own"
                .into(),
        ));
    }
    if !is_program(&canonical, &metadata) {
        return Err(AppError::Invalid(format!(
            "{trimmed} is not a program OpenPly can start as an engine"
        )));
    }
    Ok(())
}

/// Hashing a managed NNUE binary reads over 100 MiB. Keep it off async workers.
pub async fn checked_launch(path: PathBuf, data: PathBuf) -> Result<PathBuf, AppError> {
    tokio::task::spawn_blocking(move || {
        check_path(&path, &data)?;
        Ok(path)
    })
    .await
    .map_err(|e| AppError::Engine(e.to_string()))?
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
    #[test]
    fn managed_directory_and_file_symlinks_cannot_bypass_the_boundary() {
        use std::os::unix::fs::symlink;
        let data = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let other = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let external = fake_engine(other.path());
        let managed = data.path().join(crate::engine_install::DIRECTORY);
        symlink(other.path(), &managed).unwrap();
        assert!(check_path(&managed.join("fake-engine"), data.path()).is_err());
        std::fs::remove_file(&managed).unwrap();
        std::fs::create_dir(&managed).unwrap();
        let file = managed.join("stockfish");
        symlink(&external, &file).unwrap();
        assert!(check_path(&file, data.path()).is_err());
        let alias = other.path().join("stockfish");
        symlink(fake_engine(&managed), &alias).unwrap();
        assert!(check_path(&alias, data.path()).is_err());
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
