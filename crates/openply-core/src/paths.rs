//! Where OpenPly keeps its data. The desktop app and the `openply-link` native host must open the
//! same archive file, so both resolve it here.

use std::path::PathBuf;

const QUALIFIER: &str = "org";
const ORGANIZATION: &str = "OpenPly";
const APPLICATION: &str = "OpenPly";

/// Environment override for the data directory (tests, portable installs).
pub const DATA_DIR_ENV: &str = "OPENPLY_DATA_DIR";

/// Per-user data directory, e.g. `%APPDATA%\OpenPly\OpenPly\data` on Windows.
pub fn default_data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os(DATA_DIR_ENV) {
        return PathBuf::from(dir);
    }
    directories::ProjectDirs::from(QUALIFIER, ORGANIZATION, APPLICATION)
        .map(|dirs| dirs.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from(".openply"))
}

/// The archive of record: `<data dir>/openply.sqlite`.
pub fn default_archive_path() -> PathBuf {
    default_data_dir().join("openply.sqlite")
}

/// Log directory shared by the app and the link host.
pub fn default_log_dir() -> PathBuf {
    default_data_dir().join("logs")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_lives_in_the_data_dir() {
        assert_eq!(
            default_archive_path().parent(),
            Some(default_data_dir().as_path())
        );
        assert!(default_archive_path().ends_with("openply.sqlite"));
    }
}
