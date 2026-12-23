//! Whole-archive backups: a consistent single-file copy, a read-only check of a backup, and a
//! restore that replaces the archive's contents in one transaction.
//!
//! Copies use `VACUUM INTO` from a read-only connection, so they are consistent while the app and
//! the link host keep using the archive. A restore uses SQLite's online backup API into the
//! archive itself: other connections see the old archive or the new one, never a mix, and a
//! failed restore leaves the archive as it was.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, MAIN_DB, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::archive::SCHEMA_VERSION;
use crate::error::{CoreError, Result};

/// How long a restore waits for another connection (the link host) to finish writing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Ends the name of a copy that is still being written.
const PARTIAL: &str = ".partial";

/// What a backup holds, read without writing to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInfo {
    /// Schema version of the backup. Older ones are migrated when OpenPly next opens them.
    pub schema_version: i64,
    pub games: u64,
}

/// Write a consistent copy of the database at `source` to `dest`, which must not exist yet. The
/// copy is a single self-contained file (rollback journal, not WAL) that opens anywhere.
pub fn copy_database(source: &Path, dest: &Path) -> Result<()> {
    let dest_str = dest.to_str().ok_or_else(|| {
        CoreError::Invalid(format!(
            "backup path is not valid UTF-8: {}",
            dest.display()
        ))
    })?;
    open_read_only(source)?.execute("VACUUM INTO ?1", [dest_str])?;
    let copy = Connection::open(dest)?;
    copy.query_row("PRAGMA journal_mode = DELETE", [], |row| {
        row.get::<_, String>(0)
    })?;
    Ok(())
}

/// Check that `path` is an intact OpenPly archive this build can open, without writing to it.
pub fn inspect_backup(path: &Path) -> Result<BackupInfo> {
    let not_archive =
        || CoreError::Invalid(format!("{} is not an OpenPly archive", path.display()));
    let conn = open_read_only(path)?;
    let check: String = conn
        .query_row("PRAGMA quick_check", [], |row| row.get(0))
        .map_err(|_| not_archive())?;
    if check != "ok" {
        return Err(CoreError::Invalid(format!(
            "{} is damaged ({check})",
            path.display()
        )));
    }
    let schema_version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
    if schema_version > SCHEMA_VERSION {
        return Err(CoreError::SchemaTooNew {
            found: schema_version,
            supported: SCHEMA_VERSION,
        });
    }
    if schema_version < 1 {
        return Err(not_archive());
    }
    let games: i64 = conn
        .query_row("SELECT COUNT(*) FROM games", [], |row| row.get(0))
        .map_err(|_| not_archive())?;
    Ok(BackupInfo {
        schema_version,
        games: u64::try_from(games).unwrap_or(0),
    })
}

/// Replace the contents of the archive at `archive` with the backup at `backup`, after checking
/// the backup with [`inspect_backup`]. The archive is migrated the next time it is opened.
pub fn restore_backup(archive: &Path, backup: &Path) -> Result<BackupInfo> {
    let info = inspect_backup(backup)?;
    let mut conn = Connection::open(archive)?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    conn.restore(MAIN_DB, backup, rusqlite::backup::NO_PROGRESS)?;
    Ok(info)
}

/// The schema version of the archive at `path` when opening it would upgrade it, read without
/// writing. `None` for a missing, empty, current or newer archive, and for a file that is no
/// database at all: opening that fails and changes nothing.
pub fn pending_upgrade(path: &Path) -> Result<Option<i64>> {
    if !path.is_file() {
        return Ok(None);
    }
    let read = open_read_only(path).and_then(|conn| {
        Ok(conn.query_row("PRAGMA user_version", [], |row| row.get::<_, i64>(0))?)
    });
    let found = match read {
        Ok(found) => found,
        // SQLite cannot always read an archive it cannot write next to. The file itself still says
        // whether there is anything to upgrade.
        Err(error) => match version_in_header(path) {
            Some(found) if (1..SCHEMA_VERSION).contains(&found) => return Err(error),
            _ => return Ok(None),
        },
    };
    Ok((1..SCHEMA_VERSION).contains(&found).then_some(found))
}

/// `user_version` from the header of an SQLite file, or `None` when it is not one.
fn version_in_header(path: &Path) -> Option<i64> {
    let mut header = [0_u8; 64];
    std::fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .ok()?;
    let version = i32::from_be_bytes(header[60..].try_into().ok()?);
    header
        .starts_with(b"SQLite format 3\0")
        .then_some(i64::from(version))
}

/// Save a copy next to an archive that opening it would upgrade, because older versions refuse to
/// open an upgraded one. Call it before [`crate::archive::Archive::open`] in every process that may
/// be the first to open the archive after an update, and do not open the archive when it fails
/// unless the user has agreed to go on without a copy. `None` when there is nothing to upgrade.
pub fn copy_before_upgrade(archive: &Path, now_ms: i64) -> Result<Option<PathBuf>> {
    let Some(schema_version) = pending_upgrade(archive)? else {
        return Ok(None);
    };
    copy_beside(archive, &upgrade_copy_name(schema_version, now_ms)).map(Some)
}

/// Copy the archive to a free variant of `name` next to it. It is written under another name
/// first, so an interrupted copy never looks like a good one.
fn copy_beside(archive: &Path, name: &str) -> Result<PathBuf> {
    let path = free_path(archive, name);
    let mut partial = path.clone().into_os_string();
    partial.push(PARTIAL);
    let partial = PathBuf::from(partial);
    let copied = copy_database(archive, &partial).and_then(|()| {
        std::fs::rename(&partial, &path).map_err(|error| {
            CoreError::Invalid(format!("could not keep {}: {error}", path.display()))
        })
    });
    if let Err(error) = copied {
        let _ = std::fs::remove_file(&partial);
        return Err(error);
    }
    Ok(path)
}

/// Write everything in the write-ahead log into the archive file and empty the log, while other
/// connections may still be open. `false` when one of them is using it.
///
/// Call it when the app closes. The process ends without closing its connections, which leaves
/// `openply.sqlite-wal` behind, and SQLite replays that log into whatever file is named
/// `openply.sqlite`. A user who puts an older copy there would get a corrupt archive.
pub fn empty_write_ahead_log(archive: &Path) -> Result<bool> {
    if !archive.is_file() {
        return Ok(true);
    }
    let conn = Connection::open(archive)?;
    conn.busy_timeout(Duration::from_secs(1))?;
    let busy: i64 = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    Ok(busy == 0)
}

/// `name` next to the archive, numbered when it is taken.
pub fn free_path(archive: &Path, name: &str) -> PathBuf {
    let first = archive.with_file_name(name);
    if !first.exists() {
        return first;
    }
    let stem = name.trim_end_matches(".sqlite");
    (2..)
        .map(|n| archive.with_file_name(format!("{stem}-{n}.sqlite")))
        .find(|path| !path.exists())
        .unwrap_or(first)
}

/// File name for the copy of the archive saved before a schema upgrade, e.g.
/// `openply-before-upgrade-v16-20261220-153000.sqlite` (UTC).
pub fn upgrade_copy_name(schema_version: i64, now_ms: i64) -> String {
    copy_name(&format!("upgrade-v{schema_version}"), now_ms)
}

/// File name for the copy of the archive saved before a restore, e.g.
/// `openply-before-restore-20261220-153000.sqlite` (UTC).
pub fn safety_copy_name(now_ms: i64) -> String {
    copy_name("restore", now_ms)
}

fn copy_name(before: &str, now_ms: i64) -> String {
    let (year, month, day, of_day) = utc(now_ms);
    format!(
        "openply-before-{before}-{year:04}{month:02}{day:02}-{:02}{:02}{:02}.sqlite",
        of_day / 3600,
        of_day % 3600 / 60,
        of_day % 60
    )
}

/// A file name to offer for a new backup, e.g. `OpenPly backup 2026-12-20.sqlite` (UTC date).
pub fn backup_file_name(now_ms: i64) -> String {
    let (year, month, day, _) = utc(now_ms);
    format!("OpenPly backup {year:04}-{month:02}-{day:02}.sqlite")
}

/// Year, month, day and second of the day, in UTC.
fn utc(now_ms: i64) -> (i64, u32, u32, i64) {
    let secs = now_ms.div_euclid(1000);
    let (year, month, day) = crate::ids::civil_from_days(secs.div_euclid(86_400));
    (year, month, day, secs.rem_euclid(86_400))
}

fn open_read_only(path: &Path) -> Result<Connection> {
    if !path.is_file() {
        return Err(CoreError::NotFound(path.display().to_string()));
    }
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    conn.busy_timeout(BUSY_TIMEOUT)?;
    Ok(conn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::archive::Archive;
    use serde_json::json;

    fn archive_with(dir: &Path, name: &str, marker: i64) -> std::path::PathBuf {
        let path = dir.join(name);
        Archive::open(&path)
            .unwrap()
            .set_setting("test.marker", &json!(marker))
            .unwrap();
        path
    }

    #[test]
    fn a_copy_is_a_self_contained_archive_made_while_the_archive_is_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_with(dir.path(), "openply.sqlite", 1);
        let live = Archive::open(&path).unwrap();
        live.set_setting("test.marker", &json!(2)).unwrap();

        let copy = dir.path().join("backup.sqlite");
        copy_database(&path, &copy).unwrap();
        assert!(!dir.path().join("backup.sqlite-wal").exists());
        let info = inspect_backup(&copy).unwrap();
        assert_eq!(info.schema_version, SCHEMA_VERSION);
        assert_eq!(info.games, 0);
        assert_eq!(
            Archive::open(&copy)
                .unwrap()
                .get_setting("test.marker")
                .unwrap(),
            Some(json!(2))
        );
        // `VACUUM INTO` never overwrites.
        assert!(copy_database(&path, &copy).is_err());
    }

    #[test]
    fn inspecting_refuses_what_is_not_a_usable_archive() {
        let dir = tempfile::tempdir().unwrap();
        let garbage = dir.path().join("garbage.sqlite");
        std::fs::write(&garbage, vec![7_u8; 8192]).unwrap();
        let err = inspect_backup(&garbage).unwrap_err();
        assert!(err.to_string().contains("not an OpenPly archive"), "{err}");

        let empty = dir.path().join("empty.sqlite");
        Connection::open(&empty)
            .unwrap()
            .execute_batch("CREATE TABLE t (x)")
            .unwrap();
        let err = inspect_backup(&empty).unwrap_err();
        assert!(err.to_string().contains("not an OpenPly archive"), "{err}");

        let newer = archive_with(dir.path(), "newer.sqlite", 1);
        Connection::open(&newer)
            .unwrap()
            .pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        assert!(matches!(
            inspect_backup(&newer),
            Err(CoreError::SchemaTooNew { .. })
        ));

        assert!(matches!(
            inspect_backup(&dir.path().join("missing.sqlite")),
            Err(CoreError::NotFound(_))
        ));
    }

    #[test]
    fn only_an_older_archive_is_waiting_for_an_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_with(dir.path(), "openply.sqlite", 1);
        assert_eq!(pending_upgrade(&path).unwrap(), None);
        assert_eq!(version_in_header(&path), Some(SCHEMA_VERSION));
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 16)
            .unwrap();
        assert_eq!(pending_upgrade(&path).unwrap(), Some(16));

        // Not a database: opening it fails, so there is nothing to protect with a copy.
        let garbage = dir.path().join("garbage.sqlite");
        std::fs::write(&garbage, vec![7_u8; 8192]).unwrap();
        assert_eq!(pending_upgrade(&garbage).unwrap(), None);
        assert_eq!(version_in_header(&garbage), None);
    }

    #[test]
    fn a_restore_replaces_the_archive_seen_by_open_connections() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_with(dir.path(), "openply.sqlite", 1);
        let backup_source = archive_with(dir.path(), "other.sqlite", 7);
        let backup = dir.path().join("backup.sqlite");
        copy_database(&backup_source, &backup).unwrap();

        let other_connection = Archive::open(&path).unwrap();
        let info = restore_backup(&path, &backup).unwrap();
        assert_eq!(info.schema_version, SCHEMA_VERSION);
        assert_eq!(
            other_connection.get_setting("test.marker").unwrap(),
            Some(json!(7))
        );
        assert_eq!(
            Archive::open(&path)
                .unwrap()
                .get_setting("test.marker")
                .unwrap(),
            Some(json!(7))
        );
    }

    #[test]
    fn a_refused_restore_leaves_the_archive_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_with(dir.path(), "openply.sqlite", 1);
        let garbage = dir.path().join("garbage.sqlite");
        std::fs::write(&garbage, b"not a database at all").unwrap();
        assert!(restore_backup(&path, &garbage).is_err());
        assert_eq!(
            Archive::open(&path)
                .unwrap()
                .get_setting("test.marker")
                .unwrap(),
            Some(json!(1))
        );
    }

    #[test]
    fn safety_copies_are_named_by_utc_time() {
        // 2026-12-20T15:30:05Z
        assert_eq!(
            safety_copy_name(1_797_780_605_000),
            "openply-before-restore-20261220-153005.sqlite"
        );
        assert_eq!(
            backup_file_name(1_797_780_605_000),
            "OpenPly backup 2026-12-20.sqlite"
        );
    }
}
