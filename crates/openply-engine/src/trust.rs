//! Which files OpenPly may start as an engine. The app and `openply-mcp` apply the same policy.

use std::path::Path;

use thiserror::Error;

/// Why a file is not started as an engine.
#[derive(Debug, Error)]
pub enum EngineFileError {
    #[error("{0}")]
    Invalid(String),
    #[error("{0}")]
    Engine(String),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

/// Apply the same boundary to actual launch paths (including PATH discovery and restarts).
pub fn check_path(path: &Path, data_dir: &Path) -> Result<(), EngineFileError> {
    let trimmed = path.display();
    if !path.is_absolute() {
        return Err(EngineFileError::Invalid(
            "enter the full path to the engine file, starting at the drive or root folder".into(),
        ));
    }
    let canonical = std::fs::canonicalize(path)
        .map_err(|_| EngineFileError::Invalid(format!("no engine file at {trimmed}")))?;
    let metadata = std::fs::metadata(&canonical)
        .map_err(|_| EngineFileError::Invalid(format!("no engine file at {trimmed}")))?;
    if !metadata.is_file() {
        return Err(EngineFileError::Invalid(format!("{trimmed} is not a file")));
    }
    // Without a data folder (OpenPly never ran here) no file can be inside it.
    let data = match data_dir.canonicalize() {
        Ok(data) => Some(data),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error.into()),
    };
    if let Some(data) = data.filter(|data| {
        canonical.starts_with(data) || path.starts_with(data) || path.starts_with(data_dir)
    }) {
        let managed = data.join(crate::managed::DIRECTORY);
        if canonical.parent() != Some(&managed)
            || path.file_name() != canonical.file_name()
            || path.parent().and_then(Path::file_name) != managed.file_name()
            || path.symlink_metadata()?.is_symlink()
        {
            return Err(EngineFileError::Invalid(
                "an engine cannot be run from OpenPly's data folder".into(),
            ));
        }
        crate::managed::verify_managed(&canonical)?;
    } else if let Ok(temp) = std::env::temp_dir().canonicalize()
        && (canonical.starts_with(&temp) || path.starts_with(&temp))
    {
        return Err(EngineFileError::Invalid(
            "an engine cannot be run from the temporary folder; install it in a folder of its own"
                .into(),
        ));
    }
    if !is_program(&canonical, &metadata) {
        return Err(EngineFileError::Invalid(format!(
            "{trimmed} is not a program OpenPly can start as an engine"
        )));
    }
    Ok(())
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
