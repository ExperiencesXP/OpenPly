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

use rusqlite::{Connection, ErrorCode, MAIN_DB, OpenFlags};
use serde::{Deserialize, Serialize};

use crate::archive::SCHEMA_VERSION;
use crate::error::{CoreError, Result};

/// The setting row in a backup that holds the preferences chosen when it was made.
/// Archives made before it exists have no separate preference block.
pub const BACKUP_PREFERENCES_KEY: &str = "backup.preferences";

/// How long a restore waits for another connection (the link host) to finish writing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Ends the name of a copy that is still being written.
const PARTIAL: &str = ".partial";
const COPY_PREFIX: &str = ".openply-copy-";
const RANDOM_CHARS: usize = 6;

/// What a backup holds, read without writing to it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BackupInfo {
    /// Schema version of the backup. Older ones are migrated when OpenPly next opens them.
    pub schema_version: i64,
    pub games: u64,
    /// Whether the backup offers preferences to apply separately from the archive.
    #[serde(default)]
    pub has_preferences: bool,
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

/// Read what the backup at `path` holds, after checking that it is intact and not from a newer
/// build. [`validate_backup`] also proves that this build can open it.
pub fn inspect_backup(path: &Path) -> Result<BackupInfo> {
    let conn = open_read_only(path)?;
    let snapshot = conn.unchecked_transaction()?;
    inspect_snapshot(path, &snapshot)
}

/// [`inspect_backup`], then open and migrate a disposable copy. The copy is as large as the
/// backup, so it goes in `scratch` rather than the system's temporary folder, which can be a
/// small one in memory.
pub fn validate_backup(path: &Path, scratch: &Path) -> Result<BackupInfo> {
    let conn = open_read_only(path)?;
    let snapshot = conn.unchecked_transaction()?;
    validate_snapshot(path, &snapshot, scratch)
}

fn validate_snapshot(path: &Path, conn: &Connection, scratch: &Path) -> Result<BackupInfo> {
    let not_archive =
        || CoreError::Invalid(format!("{} is not an OpenPly archive", path.display()));
    let info = inspect_snapshot(path, conn)?;
    // Named like other unfinished copies, so one left by a crash is removed at a later start.
    let copy = tempfile::Builder::new()
        .prefix(COPY_PREFIX)
        .suffix(PARTIAL)
        .rand_bytes(RANDOM_CHARS)
        .tempfile_in(scratch)
        .map_err(CoreError::BackupIo)?
        .into_temp_path();
    conn.backup(MAIN_DB, &copy, rusqlite::backup::NO_PROGRESS)?;
    // Current-version databases skip migrations. Exercise the queries that load
    // Settings and Library too, even for an empty archive.
    let archive = crate::archive::Archive::open(&copy).map_err(|_| not_archive())?;
    archive.get_setting("language").map_err(|_| not_archive())?;
    archive
        .list_games_with_revisions(&crate::archive::GameQuery {
            limit: Some(1),
            ..Default::default()
        })
        .map_err(|_| not_archive())?;
    drop(archive);
    Ok(info)
}

fn inspect_snapshot(path: &Path, conn: &Connection) -> Result<BackupInfo> {
    let not_archive =
        || CoreError::Invalid(format!("{} is not an OpenPly archive", path.display()));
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
    let has_preferences = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            [BACKUP_PREFERENCES_KEY],
            |row| row.get::<_, String>(0),
        )
        .ok()
        .and_then(|raw| serde_json::from_str::<serde_json::Value>(&raw).ok())
        .and_then(|value| value.get("included").and_then(serde_json::Value::as_bool))
        .unwrap_or(false);
    Ok(BackupInfo {
        schema_version,
        games: u64::try_from(games).unwrap_or(0),
        has_preferences,
    })
}

/// Replace the contents of the archive at `archive` with the backup at `backup`, after checking
/// the backup with [`validate_backup`]. The archive is migrated the next time it is opened.
pub fn restore_backup(archive: &Path, backup: &Path) -> Result<BackupInfo> {
    // Pin the original snapshot through validation and replacement. The normal
    // startup path can still make a pre-upgrade copy of an older backup.
    let conn = open_read_only(backup)?;
    let snapshot = conn.unchecked_transaction()?;
    let scratch = archive
        .parent()
        .filter(|dir| !dir.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let info = validate_snapshot(backup, &snapshot, scratch)?;
    snapshot.backup(MAIN_DB, archive, rusqlite::backup::NO_PROGRESS)?;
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

/// Save a copy next to an archive that a restore is about to replace.
pub fn copy_before_restore(archive: &Path, now_ms: i64) -> Result<PathBuf> {
    copy_beside(archive, &safety_copy_name(now_ms))
}

/// Write to a uniquely owned file in the destination directory. VACUUM INTO
/// accepts an existing empty file. Only the owner cleans up a failed copy.
fn temporary_copy(source: &Path, dest: &Path) -> Result<tempfile::TempPath> {
    let directory = dest.parent().unwrap_or_else(|| Path::new("."));
    let partial = tempfile::Builder::new()
        .prefix(COPY_PREFIX)
        .rand_bytes(RANDOM_CHARS)
        .suffix(PARTIAL)
        .tempfile_in(directory)
        .map_err(CoreError::BackupIo)?
        .into_temp_path();
    copy_database(source, &partial)?;
    Ok(partial)
}

/// Replace a chosen destination only after a successful copy.
pub fn copy_replacing(source: &Path, dest: &Path) -> Result<()> {
    temporary_copy(source, dest)?
        .persist(dest)
        .map_err(|error| CoreError::BackupIo(error.error))
}

/// Copy the archive to a free variant of `name` next to it. It is written under another name
/// first, so an interrupted copy never looks like a good one.
fn copy_beside(archive: &Path, name: &str) -> Result<PathBuf> {
    let mut partial = temporary_copy(archive, archive)?;
    // Another process may publish the same name between free_path and persist.
    // Retry just publication, keeping our completed copy and never replacing theirs.
    loop {
        let path = free_path(archive, name);
        match partial.persist_noclobber(&path) {
            Ok(()) => return Ok(path),
            Err(error)
                if error.error.kind() == std::io::ErrorKind::AlreadyExists && path.exists() =>
            {
                partial = error.path;
            }
            Err(error) => return Err(CoreError::BackupIo(error.error)),
        }
    }
}

/// A copy that was kept before an upgrade.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct UpgradeCopy {
    pub name: String,
    pub path: String,
    pub bytes: u64,
    pub made_ms: i64,
    pub schema_version: i64,
}

/// The copies kept next to the archive before its upgrades, newest first.
pub fn upgrade_copies(archive: &Path) -> Vec<UpgradeCopy> {
    let mut copies: Vec<UpgradeCopy> = files_beside(archive)
        .filter_map(|path| {
            let name = file_name(&path)?;
            let (schema_version, made_ms) = upgrade_copy(name)?;
            Some(UpgradeCopy {
                name: name.to_string(),
                path: path.display().to_string(),
                bytes: std::fs::metadata(&path).ok()?.len(),
                made_ms,
                schema_version,
            })
        })
        .collect();
    // A copy made in the same second has a number after its name.
    copies.sort_by_key(|copy| std::cmp::Reverse((copy.made_ms, copy.name.len())));
    copies
}

/// Delete the copy called `name` that was kept before an upgrade, and no other file.
pub fn delete_upgrade_copy(archive: &Path, name: &str) -> Result<()> {
    if !upgrade_copies(archive).iter().any(|copy| copy.name == name) {
        return Err(CoreError::NotFound(name.to_string()));
    }
    std::fs::remove_file(archive.with_file_name(name))
        .map_err(|error| CoreError::Invalid(format!("could not delete {name}: {error}")))
}

/// Remove copies next to the archive that were never finished, because the process ended while it
/// wrote them: only files with a name this module gives to one, and none that another process is
/// writing right now. Returns what was removed.
pub fn remove_partial_copies(archive: &Path) -> Vec<PathBuf> {
    let restore = archive.file_name().map(|name| {
        let mut name = name.to_os_string();
        name.push(".restore.partial");
        name
    });
    files_beside(archive)
        .filter(|path| {
            path.file_name() == restore.as_deref()
                || file_name(path)
                    .and_then(|name| name.strip_suffix(PARTIAL))
                    .is_some_and(|name| {
                        name.strip_prefix(COPY_PREFIX).is_some_and(|suffix| {
                            suffix.len() == RANDOM_CHARS
                                && suffix.bytes().all(|c| c.is_ascii_alphanumeric())
                        }) || copy_time(name, "openply-before-restore").is_some()
                            || upgrade_copy(name).is_some()
                    })
        })
        // Writers can briefly release the SQLite lock before publication.
        .filter(|path| {
            path.metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|time| time.elapsed().ok())
                .is_some_and(|age| age >= Duration::from_secs(86_400))
        })
        .filter(|path| !being_written(path))
        .filter(|path| std::fs::remove_file(path).is_ok())
        .collect()
}

/// Whether another connection holds the write lock of the database at `path`.
fn being_written(path: &Path) -> bool {
    let locked = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_WRITE)
        .and_then(|conn| conn.busy_timeout(Duration::ZERO).map(|()| conn))
        .and_then(|conn| conn.execute_batch("BEGIN IMMEDIATE; ROLLBACK;"));
    // A truncated copy may have no valid header. Leave other errors alone.
    locked.is_err_and(|error| error.sqlite_error_code() != Some(ErrorCode::NotADatabase))
}

/// The regular files in the archive's folder.
fn files_beside(archive: &Path) -> impl Iterator<Item = PathBuf> {
    archive
        .parent()
        .and_then(|folder| std::fs::read_dir(folder).ok())
        .into_iter()
        .flatten()
        .filter_map(std::result::Result::ok)
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .map(|entry| entry.path())
}

fn file_name(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()
}

/// Schema version and time (UTC, in Unix milliseconds) in the name of a copy made before an
/// upgrade, or `None` for any other name.
fn upgrade_copy(name: &str) -> Option<(i64, i64)> {
    let version = name
        .strip_prefix("openply-before-upgrade-v")?
        .split_once('-')?
        .0;
    let schema_version = version.parse().ok()?;
    let made = copy_time(name, &format!("openply-before-upgrade-v{schema_version}"))?;
    Some((schema_version, made))
}

/// The time in a name written by [`copy_name`], perhaps numbered by [`free_path`].
fn copy_time(name: &str, prefix: &str) -> Option<i64> {
    let digits = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
    let mut parts = name
        .strip_prefix(prefix)?
        .strip_prefix('-')?
        .strip_suffix(".sqlite")?
        .split('-');
    let (date, time, number) = (parts.next()?, parts.next()?, parts.next());
    let whole = date.len() == 8
        && time.len() == 6
        && digits(date)
        && digits(time)
        && number.is_none_or(|number| !number.is_empty() && digits(number))
        && parts.next().is_none();
    if !whole {
        return None;
    }
    let of = |text: &str, at: usize, length: usize| text[at..at + length].parse::<i64>().ok();
    let days = days_from_civil(of(date, 0, 4)?, of(date, 4, 2)?, of(date, 6, 2)?);
    let seconds = of(time, 0, 2)? * 3600 + of(time, 2, 2)? * 60 + of(time, 4, 2)?;
    Some((days * 86_400 + seconds) * 1000)
}

/// Days since 1970-01-01, the inverse of [`crate::ids::civil_from_days`].
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let year = if month <= 2 { year - 1 } else { year };
    let era = year.div_euclid(400);
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    era * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year - 719_468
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
    fn concurrent_upgrades_preserve_each_copy_and_foreign_partial() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_with(dir.path(), "openply.sqlite", 1);
        Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 16)
            .unwrap();
        let foreign = dir
            .path()
            .join(format!("{}.partial", upgrade_copy_name(16, 0)));
        std::fs::write(&foreign, b"another writer").unwrap();
        let barrier = std::sync::Barrier::new(2);
        let (one, two) = std::thread::scope(|scope| {
            let copy = || {
                barrier.wait();
                copy_before_upgrade(&path, 0).unwrap().unwrap()
            };
            let other = scope.spawn(copy);
            (copy(), other.join().unwrap())
        });
        assert_ne!(one, two);
        for p in [one, two] {
            assert_eq!(inspect_backup(&p).unwrap().schema_version, 16);
        }
        assert_eq!(std::fs::read(foreign).unwrap(), b"another writer");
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
    fn plausible_foreign_database_cannot_replace_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_with(dir.path(), "openply.sqlite", 1);
        let foreign = dir.path().join("foreign.sqlite");
        Connection::open(&foreign)
            .unwrap()
            .execute_batch(&format!(
                "CREATE TABLE games(id INTEGER); PRAGMA user_version={SCHEMA_VERSION};"
            ))
            .unwrap();
        assert!(restore_backup(&path, &foreign).is_err());
        Connection::open(&foreign)
            .unwrap()
            .execute_batch("CREATE TABLE settings(key TEXT, value TEXT); PRAGMA user_version=1;")
            .unwrap();
        assert!(validate_backup(&foreign, dir.path()).is_err());
        assert!(
            std::fs::read_dir(dir.path())
                .unwrap()
                .flatten()
                .all(|entry| !entry.file_name().to_string_lossy().starts_with(COPY_PREFIX)),
            "the disposable copy is removed"
        );
        assert_eq!(pending_upgrade(&foreign).unwrap(), Some(1));
        assert_eq!(
            Archive::open(&path)
                .unwrap()
                .get_setting("test.marker")
                .unwrap(),
            Some(json!(1))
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
    fn only_unfinished_copies_are_removed() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive_with(dir.path(), "openply.sqlite", 1);
        let unfinished = [
            "openply-before-upgrade-v16-20261220-153005.sqlite.partial",
            "openply-before-upgrade-v16-20261220-153005-2.sqlite.partial",
            "openply-before-restore-20261220-153005.sqlite.partial",
            "openply.sqlite.restore.partial",
        ];
        let others = [
            "openply.sqlite.partial",
            "openply.sqlite.restore",
            "openply-before-upgrade-v16-20261220-153005.sqlite",
            "openply-before-upgrade-v16-notes.sqlite.partial",
            "openply-before-upgrade-v16-20261220-153005.sqlite.partial.zip",
            "openply-before-upgrade-20261220-153005.sqlite.partial",
            "My backup.sqlite.partial",
            "download.partial",
        ];
        let age = |path: &Path| {
            std::fs::File::options()
                .write(true)
                .open(path)
                .unwrap()
                .set_modified(std::time::SystemTime::now() - Duration::from_secs(172_800))
                .unwrap();
        };
        for name in unfinished.iter().chain(&others) {
            std::fs::write(dir.path().join(name), "half a copy").unwrap();
            age(&dir.path().join(name));
        }
        let folder = "openply-before-upgrade-v17-20261220-153005.sqlite.partial";
        std::fs::create_dir(dir.path().join(folder)).unwrap();
        // One that the link host is writing at this moment.
        let writing = dir
            .path()
            .join("openply-before-upgrade-v16-20261221-080000.sqlite.partial");
        let host = Connection::open(&writing).unwrap();
        host.execute_batch("BEGIN IMMEDIATE; CREATE TABLE t (x)")
            .unwrap();

        age(&writing);
        let mut removed: Vec<_> = remove_partial_copies(&archive)
            .iter()
            .map(|path| file_name(path).unwrap().to_string())
            .collect();
        removed.sort();
        let mut expected = unfinished.map(str::to_string);
        expected.sort();
        assert_eq!(removed, expected);
        for name in others.iter().chain(&[folder, "openply.sqlite"]) {
            assert!(dir.path().join(name).exists(), "{name}");
        }
        assert!(writing.exists());
        host.execute_batch("ROLLBACK").unwrap();
        drop(host);
        age(&writing);
        assert_eq!(remove_partial_copies(&archive), [writing]);
    }

    #[test]
    fn only_a_copy_from_before_an_upgrade_can_be_deleted() {
        let dir = tempfile::tempdir().unwrap();
        let archive = archive_with(dir.path(), "openply.sqlite", 1);
        let older = upgrade_copy_name(14, 1_700_000_000_000);
        let newer = upgrade_copy_name(16, 1_797_780_605_000);
        let restore = safety_copy_name(1_797_780_605_000);
        for name in [&older, &newer, &restore] {
            std::fs::write(dir.path().join(name), "copy").unwrap();
        }
        let copies = upgrade_copies(&archive);
        assert_eq!(copies.len(), 2);
        assert_eq!((&copies[0].name, copies[0].bytes), (&newer, 4));
        assert_eq!(copies[0].made_ms, 1_797_780_605_000);
        assert_eq!((&copies[1].name, copies[1].schema_version), (&older, 14));

        let outside = format!("../{newer}");
        for name in ["openply.sqlite", &restore, &outside, ""] {
            assert!(delete_upgrade_copy(&archive, name).is_err(), "{name}");
        }
        delete_upgrade_copy(&archive, &newer).unwrap();
        assert!(!dir.path().join(&newer).exists());
        assert!(archive.exists() && dir.path().join(&restore).exists());
        assert_eq!(upgrade_copies(&archive), copies[1..]);
    }

    #[test]
    fn the_name_of_a_copy_says_when_it_was_made() {
        for now_ms in [0, 951_782_400_000, 1_797_780_605_000, 4_102_444_799_000] {
            let name = upgrade_copy_name(16, now_ms);
            assert_eq!(upgrade_copy(&name), Some((16, now_ms)), "{name}");
        }
        for name in [
            "openply-before-restore-20261220-153005.sqlite",
            "openply-before-upgrade-v16-20261220-153005-.sqlite",
            "openply-before-upgrade-v16-20261220-153005-2-3.sqlite",
            "openply-before-upgrade-v+16-20261220-153005.sqlite",
        ] {
            assert_eq!(upgrade_copy(name), None, "{name}");
        }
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
