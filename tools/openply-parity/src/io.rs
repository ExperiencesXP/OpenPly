use std::path::{Path, PathBuf};

pub(crate) fn read_json<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let raw = std::fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    serde_json::from_str(&raw).map_err(|error| format!("cannot parse {}: {error}", path.display()))
}

pub(crate) fn write_json<T: serde::Serialize>(path: &Path, value: &T) -> Result<(), String> {
    let mut raw = serde_json::to_string_pretty(value)
        .map_err(|error| format!("cannot serialize {}: {error}", path.display()))?;
    raw.push('\n');
    write_atomic(path, raw.as_bytes())
}

pub(crate) fn write_atomic(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let parent = path
        .parent()
        .ok_or_else(|| format!("{} has no parent directory", path.display()))?;
    std::fs::create_dir_all(parent)
        .map_err(|error| format!("cannot create {}: {error}", parent.display()))?;
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or_else(|| format!("{} has no UTF-8 file name", path.display()))?;
    let temporary = parent.join(format!(".{name}.tmp-{}", std::process::id()));
    if temporary.exists() {
        std::fs::remove_file(&temporary)
            .map_err(|error| format!("cannot remove stale {}: {error}", temporary.display()))?;
    }
    std::fs::write(&temporary, bytes)
        .map_err(|error| format!("cannot write {}: {error}", temporary.display()))?;
    // `rename` replaces an existing destination in one step on every supported platform (POSIX
    // rename(2); MoveFileExW with MOVEFILE_REPLACE_EXISTING on Windows), so the previous file is
    // never deleted first and a crash leaves either the old or the new contents in place.
    std::fs::rename(&temporary, path).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        format!(
            "cannot rename {} to {}: {error}",
            temporary.display(),
            path.display()
        )
    })
}

pub(crate) fn game_dirs(root: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(root)
        .map_err(|error| format!("cannot read corpus {}: {error}", root.display()))?;
    let mut dirs = entries
        .map(|entry| {
            entry
                .map(|entry| entry.path())
                .map_err(|error| format!("cannot read corpus entry: {error}"))
        })
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .filter(|path| path.is_dir() && path.join("labels.json").is_file())
        .collect::<Vec<_>>();
    dirs.sort();
    Ok(dirs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_atomic_replaces_an_existing_file_without_leaving_a_temporary() {
        let dir = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("openply-parity-atomic-{}", std::process::id()));
        let path = dir.join("evals.json");
        write_atomic(&path, b"old").expect("first write");
        write_atomic(&path, b"new").expect("replacing write");
        assert_eq!(std::fs::read(&path).expect("read back"), b"new");
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .expect("list directory")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(leftovers, vec![std::ffi::OsString::from("evals.json")]);
    }

    #[test]
    fn a_failed_rename_keeps_the_previous_file() {
        let dir = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("openply-parity-atomic-fail-{}", std::process::id()));
        // A non-empty directory at the destination cannot be replaced by a file.
        let path = dir.join("report.json");
        std::fs::create_dir_all(path.join("keep")).expect("blocking directory");
        assert!(write_atomic(&path, b"new").is_err());
        let still_there = path.join("keep").is_dir();
        let leftovers = std::fs::read_dir(&dir).expect("list directory").count();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(still_there, "the old destination was not deleted");
        assert_eq!(leftovers, 1, "the temporary file was cleaned up");
    }
}
