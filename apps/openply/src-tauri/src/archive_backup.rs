//! Backup and restore of the whole archive (Settings → Backup).
//!
//! A backup is a consistent single-file copy of `openply.sqlite`, made while OpenPly runs. A
//! restore never swaps files under an open archive: the chosen backup is checked and copied next
//! to the archive as `openply.sqlite.restore`, and the next start applies it before anything opens
//! the archive, after saving the current archive as a safety copy in the same folder. The outcome
//! is kept in `restore-result.json` until the user dismisses it in Settings.

use std::path::{Path, PathBuf};

use openply_core::CoreError;
use openply_core::backup::{self, BackupInfo, UpgradeCopy};
use serde::{Deserialize, Serialize};

use crate::error::AppError;

const RESULT_FILE: &str = "restore-result.json";
/// The names of the upgrade copies the user has been told about.
const NOTICED_FILE: &str = "upgrade-copies-noticed.json";

/// A backup written by [`write_backup`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupSaved {
    pub path: String,
    pub bytes: u64,
}

/// What the last staged restore did, shown once in Settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RestoreResult {
    pub ok: bool,
    pub at_ms: i64,
    pub games: Option<u64>,
    /// The archive as it was before the restore.
    pub safety_copy: Option<String>,
    /// On an unsuccessful result, None means startup was interrupted and
    /// the outcome is unknown. The UI must not promise the archive is unchanged.
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupStatus {
    /// The backup that the next start will restore.
    pub restore_pending: Option<BackupInfo>,
    pub last_restore: Option<RestoreResult>,
    /// Copies kept before an upgrade, newest first. The app or the link host may have made them.
    pub upgrade_copies: Vec<UpgradeCopy>,
    /// The newest of them, until the user has been told about it.
    pub upgrade_notice: Option<UpgradeCopy>,
}

/// `name` with `suffix` appended, next to it: `openply.sqlite` → `openply.sqlite.restore`.
fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    name.push(suffix);
    path.with_file_name(name)
}

pub fn staged_path(archive: &Path) -> PathBuf {
    with_suffix(archive, ".restore")
}

fn attempted_path(archive: &Path) -> PathBuf {
    with_suffix(archive, ".restore-attempted")
}

fn remove_if_present(path: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

// Never clear the guard while the original trigger could still be present.
fn clear_attempt(archive: &Path) -> std::io::Result<()> {
    remove_if_present(&staged_path(archive))?;
    remove_if_present(&with_suffix(archive, ".restore-applying"))?;
    remove_if_present(&attempted_path(archive))
}

fn result_path(archive: &Path) -> PathBuf {
    archive.with_file_name(RESULT_FILE)
}

fn backup_error(error: CoreError) -> AppError {
    match error {
        CoreError::NotFound(path) => AppError::Invalid(format!("{path} does not exist")),
        CoreError::Invalid(reason) => AppError::Invalid(reason),
        other => AppError::Archive(other.to_string()),
    }
}

/// Copy the archive to `dest`, replacing a file the user chose to overwrite only once the copy
/// is complete.
pub fn write_backup(archive: &Path, dest: &Path) -> Result<BackupSaved, AppError> {
    if same_file(archive, dest) {
        return Err(AppError::Invalid(
            "choose a different file: that is the archive OpenPly is using".to_string(),
        ));
    }
    backup::copy_replacing(archive, dest).map_err(backup_error)?;
    Ok(BackupSaved {
        path: dest.display().to_string(),
        bytes: std::fs::metadata(dest)?.len(),
    })
}

/// Check `source` and copy it next to the archive, ready for the next start to restore.
pub fn stage_restore(archive: &Path, source: &Path) -> Result<BackupInfo, AppError> {
    if same_file(archive, source) {
        return Err(AppError::Invalid(
            "that is the archive OpenPly is using; choose a backup file".to_string(),
        ));
    }
    let staged = staged_path(archive);
    let scratch = staged.parent().unwrap_or(Path::new("."));
    let info = backup::validate_backup(source, scratch).map_err(backup_error)?;
    if attempted_path(archive).try_exists()? {
        clear_attempt(archive)?;
    }
    backup::copy_replacing(source, &staged).map_err(backup_error)?;
    Ok(info)
}

/// Forget a staged restore.
pub fn cancel_restore(archive: &Path) -> Result<(), AppError> {
    match std::fs::remove_file(staged_path(archive)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

pub fn status(archive: &Path) -> BackupStatus {
    let staged = staged_path(archive);
    let upgrade_copies = backup::upgrade_copies(archive);
    let noticed = noticed_copies(archive);
    BackupStatus {
        upgrade_notice: upgrade_copies
            .first()
            .filter(|copy| !noticed.contains(&copy.name))
            .cloned(),
        upgrade_copies,
        restore_pending: (staged.is_file()
            && !attempted_path(archive).try_exists().unwrap_or(true))
        .then(|| backup::inspect_backup(&staged).ok())
        .flatten(),
        last_restore: std::fs::read(result_path(archive))
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok()),
    }
}

fn noticed_copies(archive: &Path) -> Vec<String> {
    std::fs::read(archive.with_file_name(NOTICED_FILE))
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

/// Remember that the user has been told about the copies there are.
pub fn dismiss_upgrade_notice(archive: &Path) -> Result<(), AppError> {
    let names: Vec<String> = backup::upgrade_copies(archive)
        .into_iter()
        .map(|copy| copy.name)
        .collect();
    std::fs::write(
        archive.with_file_name(NOTICED_FILE),
        serde_json::json!(names).to_string(),
    )?;
    Ok(())
}

/// Delete one copy that was kept before an upgrade. Only ever at the user's request.
pub fn delete_upgrade_copy(archive: &Path, name: &str) -> Result<(), AppError> {
    backup::delete_upgrade_copy(archive, name).map_err(backup_error)
}

pub fn dismiss_result(archive: &Path) -> Result<(), AppError> {
    match std::fs::remove_file(result_path(archive)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Restore a staged backup. Runs at startup before anything opens the archive and never stops the
/// start: a failed restore leaves the archive as it was and is reported in Settings.
pub fn apply_staged_restore(archive: &Path, now_ms: i64) -> Option<RestoreResult> {
    restore_with_cleanup(archive, now_ms, |path| std::fs::remove_file(path))
}

fn restore_with_cleanup(
    archive: &Path,
    now_ms: i64,
    cleanup: impl FnOnce(&Path) -> std::io::Result<()>,
) -> Option<RestoreResult> {
    let staged = staged_path(archive);
    let applying = with_suffix(archive, ".restore-applying");
    let attempted = attempted_path(archive);
    // The guard is independent of the result, which the user can dismiss.
    // Even a Windows sharing violation on the first rename consumes this attempt.
    if attempted.try_exists().ok()? || applying.is_file() {
        let reported = std::fs::read(&attempted).is_ok_and(|bytes| bytes == b"reported");
        let interrupted = (!reported).then_some(RestoreResult {
            ok: false,
            at_ms: now_ms,
            games: None,
            safety_copy: None,
            error: None,
        });
        if let Some(result) = &interrupted {
            record_result(archive, result);
        }
        if let Err(error) = clear_attempt(archive) {
            tracing::warn!(%error, "could not clean up a consumed restore");
        }
        return interrupted;
    }
    if !staged.is_file() {
        return None;
    }
    // If even the guard cannot be created, leave the request pending. No
    // restore has started and no terminal result can safely be announced.
    if let Err(error) = std::fs::File::create_new(&attempted) {
        tracing::warn!(%error, "could not claim the pending restore");
        return None;
    }
    let mut safety_copy = None;
    let outcome = std::fs::rename(&staged, &applying)
        .map_err(AppError::from)
        .and_then(|()| {
            let result = apply(archive, &applying, now_ms, &mut safety_copy);
            if result.is_err() {
                let _ = std::fs::rename(&applying, with_suffix(archive, ".restore-failed"));
            }
            result
        });
    let result = match outcome {
        Ok(info) => {
            if let Err(error) = cleanup(&applying) {
                tracing::warn!(%error, "could not remove the consumed backup");
            }
            tracing::info!(games = info.games, "restored the archive from a backup");
            RestoreResult {
                ok: true,
                at_ms: now_ms,
                games: Some(info.games),
                safety_copy: safety_copy.map(|p| p.display().to_string()),
                error: None,
            }
        }
        Err(error) => {
            tracing::error!(%error, "could not restore the archive from a backup");
            RestoreResult {
                ok: false,
                at_ms: now_ms,
                games: None,
                safety_copy: safety_copy.map(|p| p.display().to_string()),
                error: Some(error.to_string()),
            }
        }
    };
    record_result(archive, &result);
    if !staged.try_exists().unwrap_or(true) && !applying.try_exists().unwrap_or(true) {
        let _ = std::fs::remove_file(attempted);
    }
    Some(result)
}

fn record_result(archive: &Path, result: &RestoreResult) {
    if let Ok(json) = serde_json::to_vec_pretty(result) {
        if let Err(error) = std::fs::write(result_path(archive), json) {
            tracing::warn!(%error, "could not record the restore result");
        } else {
            // Preserve a known outcome across a failed cleanup or dismissal.
            let _ = std::fs::write(attempted_path(archive), b"reported");
        }
    }
}

fn apply(
    archive: &Path,
    staged: &Path,
    now_ms: i64,
    safety_copy: &mut Option<PathBuf>,
) -> Result<BackupInfo, AppError> {
    if archive.is_file() {
        *safety_copy = Some(backup::copy_before_restore(archive, now_ms).map_err(backup_error)?);
    }
    // Facts cached from the replaced archive can carry the same revisions as the restored one.
    for suffix in [".insights-cache", ".insights-cache-journal"] {
        match std::fs::remove_file(with_suffix(archive, suffix)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                tracing::warn!(%error, "could not remove the Insights cache before a restore");
            }
            _ => {}
        }
    }
    backup::restore_backup(archive, staged).map_err(backup_error)
}

/// Room to leave beside a copy, for the upgrade itself and the first start after it.
const SPARE_BYTES: u64 = 16 * 1024 * 1024;

/// Why the copy before an upgrade could not be made. The app words it in the user's language.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CopyFailureReason {
    DiskFull,
    /// The folder or its files cannot be written.
    NotWritable,
    Other,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CopyFailure {
    pub reason: CopyFailureReason,
    pub folder: String,
    /// What the copy and the upgrade take, and what the disk has.
    pub needed_bytes: Option<u64>,
    pub free_bytes: Option<u64>,
    /// How much more room it takes, when the disk is too full.
    pub missing_bytes: Option<u64>,
    /// The technical message.
    pub detail: String,
}

impl CopyFailure {
    fn new(archive: &Path, error: &CoreError) -> CopyFailure {
        let folder = archive.parent().unwrap_or(Path::new("."));
        // The log can hold pages that are not in the archive file yet.
        let size = |path: &Path| std::fs::metadata(path).map_or(0, |file| file.len());
        CopyFailure::with_space(
            folder,
            error,
            size(archive) + size(&with_suffix(archive, "-wal")),
            fs4::available_space(folder).ok(),
        )
    }

    fn with_space(
        folder: &Path,
        error: &CoreError,
        archive_bytes: u64,
        free: Option<u64>,
    ) -> CopyFailure {
        use rusqlite::ErrorCode::{CannotOpen, DiskFull, PermissionDenied, ReadOnly};
        let code = match error {
            CoreError::Db(error) => error.sqlite_error_code(),
            CoreError::BackupIo(error) => match error.kind() {
                std::io::ErrorKind::PermissionDenied | std::io::ErrorKind::ReadOnlyFilesystem => {
                    Some(PermissionDenied)
                }
                std::io::ErrorKind::StorageFull => Some(DiskFull),
                _ => None,
            },
            _ => None,
        };
        let too_small = free.is_some_and(|free| free < archive_bytes);
        let reason = match code {
            Some(DiskFull) => CopyFailureReason::DiskFull,
            _ if too_small => CopyFailureReason::DiskFull,
            Some(CannotOpen | PermissionDenied | ReadOnly) => CopyFailureReason::NotWritable,
            _ => CopyFailureReason::Other,
        };
        let needed = archive_bytes + SPARE_BYTES;
        CopyFailure {
            reason,
            folder: folder.display().to_string(),
            needed_bytes: Some(needed),
            free_bytes: free,
            missing_bytes: free
                .map(|free| needed.saturating_sub(free))
                .filter(|missing| reason == CopyFailureReason::DiskFull && *missing > 0),
            detail: error.to_string(),
        }
    }
}

/// Save a copy of an archive that this version is about to upgrade, because older versions refuse
/// to open an upgraded one. Runs at startup before anything opens the archive, which must stay
/// closed after a failure until the user has chosen (see [`crate::start`]).
pub fn back_up_before_upgrade(archive: &Path, now_ms: i64) -> Result<Option<PathBuf>, CopyFailure> {
    match backup::copy_before_upgrade(archive, now_ms) {
        Ok(copy) => {
            if let Some(path) = &copy {
                tracing::info!(backup = %path.display(), "archive backed up before its upgrade");
            }
            Ok(copy)
        }
        Err(error) => {
            tracing::error!(%error, "could not back up the archive before upgrading it");
            Err(CopyFailure::new(archive, &error))
        }
    }
}

/// Leave the archive complete in its one file when the app closes, so that a copy can be put in its
/// place by hand (see [`backup::empty_write_ahead_log`]).
pub fn finish_archive(archive: &Path) {
    match backup::empty_write_ahead_log(archive) {
        Ok(true) => {}
        Ok(false) => tracing::warn!("the archive is still in use; its write-ahead log stays"),
        Err(error) => tracing::warn!(%error, "could not empty the archive's write-ahead log"),
    }
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (std::fs::canonicalize(a), std::fs::canonicalize(b)) {
        (Ok(a), Ok(b)) => a == b,
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::archive::Archive;
    use serde_json::json;

    fn archive_with(path: &Path, marker: i64) {
        Archive::open(path)
            .unwrap()
            .set_setting("test.marker", &json!(marker))
            .unwrap();
    }

    fn marker(path: &Path) -> Option<serde_json::Value> {
        Archive::open(path)
            .unwrap()
            .get_setting("test.marker")
            .unwrap()
    }

    #[test]
    fn a_backup_restores_on_the_next_start_and_keeps_a_safety_copy() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        let saved = write_backup(&archive, &dir.path().join("backup.sqlite")).unwrap();
        assert!(saved.bytes > 0);
        assert!(!dir.path().join("backup.sqlite.partial").exists());

        archive_with(&archive, 2);
        let info = stage_restore(&archive, Path::new(&saved.path)).unwrap();
        assert_eq!(info.games, 0);
        assert!(status(&archive).restore_pending.is_some());
        // Nothing changes until the next start.
        assert_eq!(marker(&archive), Some(json!(2)));
        let cache = dir.path().join("openply.sqlite.insights-cache");
        std::fs::write(&cache, "facts of the replaced archive").unwrap();

        let result = apply_staged_restore(&archive, 1_797_780_605_000).unwrap();
        assert!(!cache.exists());
        assert!(result.ok, "{result:?}");
        assert_eq!(marker(&archive), Some(json!(1)));
        let safety = PathBuf::from(result.safety_copy.clone().unwrap());
        assert_eq!(
            safety.file_name().unwrap(),
            "openply-before-restore-20261220-153005.sqlite"
        );
        assert_eq!(marker(&safety), Some(json!(2)));
        assert!(!staged_path(&archive).exists());

        let after = status(&archive);
        assert_eq!(after.restore_pending, None);
        assert_eq!(after.last_restore, Some(result));
        dismiss_result(&archive).unwrap();
        assert_eq!(status(&archive).last_restore, None);
        assert_eq!(apply_staged_restore(&archive, 0), None);
    }

    #[test]
    fn an_older_archive_is_copied_before_its_upgrade() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        assert_eq!(back_up_before_upgrade(&archive, 0), Ok(None));
        archive_with(&archive, 1);
        assert_eq!(back_up_before_upgrade(&archive, 0), Ok(None));

        // An archive last opened by 0.2.0.
        let set_version = |version: i64| {
            rusqlite::Connection::open(&archive)
                .unwrap()
                .pragma_update(None, "user_version", version)
                .unwrap();
        };
        set_version(16);
        let copy = back_up_before_upgrade(&archive, 1_797_780_605_000)
            .unwrap()
            .unwrap();
        assert_eq!(
            copy.file_name().unwrap(),
            "openply-before-upgrade-v16-20261220-153005.sqlite"
        );
        let info = backup::inspect_backup(&copy).unwrap();
        assert_eq!(info.schema_version, 16);
        assert!(!with_suffix(&copy, ".partial").exists());
        // The user hears about it once, and again after the next upgrade.
        let notice = status(&archive).upgrade_notice.unwrap();
        assert_eq!(notice.path, copy.display().to_string());
        assert_eq!(notice.schema_version, 16);
        dismiss_upgrade_notice(&archive).unwrap();
        let after = status(&archive);
        assert_eq!(after.upgrade_notice, None);
        assert_eq!(after.upgrade_copies, [notice]);
        // A second upgrade in the same second does not overwrite the first copy.
        let again = back_up_before_upgrade(&archive, 1_797_780_605_000)
            .unwrap()
            .unwrap();
        assert_ne!(again, copy);
        let notice = status(&archive).upgrade_notice.unwrap();
        assert_eq!(notice.path, again.display().to_string());
        delete_upgrade_copy(&archive, &notice.name).unwrap();
        assert!(!again.exists() && copy.exists());
        assert!(delete_upgrade_copy(&archive, "openply.sqlite").is_err());

        // An archive from a newer version is not this version's to copy or open.
        set_version(openply_core::archive::SCHEMA_VERSION + 1);
        assert_eq!(back_up_before_upgrade(&archive, 0), Ok(None));
    }

    #[test]
    fn a_failed_copy_says_why_and_how_much_room_is_missing() {
        const MB: u64 = 1024 * 1024;
        let failed = |code: i32, free| {
            let error = CoreError::Db(rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(code),
                None,
            ));
            CopyFailure::with_space(Path::new("/data"), &error, 100 * MB, free)
        };
        let full = failed(rusqlite::ffi::SQLITE_FULL, Some(30 * MB));
        assert_eq!(full.reason, CopyFailureReason::DiskFull);
        assert_eq!(full.needed_bytes, Some(116 * MB));
        assert_eq!(full.missing_bytes, Some(86 * MB));
        assert_eq!(full.folder, "/data");

        // Some systems report a full disk as a plain write error.
        let write_error = failed(rusqlite::ffi::SQLITE_IOERR_WRITE, Some(0));
        assert_eq!(write_error.reason, CopyFailureReason::DiskFull);
        // A quota can be used up on a disk with room; then the number would be wrong.
        let quota = failed(rusqlite::ffi::SQLITE_FULL, Some(900 * MB));
        assert_eq!(quota.reason, CopyFailureReason::DiskFull);
        assert_eq!(quota.missing_bytes, None);

        let read_only = failed(rusqlite::ffi::SQLITE_CANTOPEN, Some(900 * MB));
        assert_eq!(read_only.reason, CopyFailureReason::NotWritable);
        assert_eq!(read_only.missing_bytes, None);
        for (kind, expected) in [
            (
                std::io::ErrorKind::PermissionDenied,
                CopyFailureReason::NotWritable,
            ),
            (
                std::io::ErrorKind::ReadOnlyFilesystem,
                CopyFailureReason::NotWritable,
            ),
            (std::io::ErrorKind::StorageFull, CopyFailureReason::DiskFull),
        ] {
            let error = CoreError::BackupIo(kind.into());
            assert_eq!(
                CopyFailure::with_space(Path::new("/data"), &error, MB, None).reason,
                expected
            );
        }
        let damaged = failed(rusqlite::ffi::SQLITE_CORRUPT, None);
        assert_eq!(damaged.reason, CopyFailureReason::Other);
    }

    #[test]
    fn only_archives_are_staged_and_a_staged_restore_can_be_cancelled() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        let text = dir.path().join("notes.txt");
        std::fs::write(&text, "not a backup").unwrap();
        let err = stage_restore(&archive, &text).unwrap_err();
        assert!(err.to_string().contains("not an OpenPly archive"), "{err}");
        assert!(!staged_path(&archive).exists());
        assert!(stage_restore(&archive, &archive).is_err());
        assert!(write_backup(&archive, &archive).is_err());

        let backup = dir.path().join("backup.sqlite");
        write_backup(&archive, &backup).unwrap();
        stage_restore(&archive, &backup).unwrap();
        cancel_restore(&archive).unwrap();
        cancel_restore(&archive).unwrap();
        assert_eq!(apply_staged_restore(&archive, 0), None);
    }

    #[test]
    fn failed_rename_does_not_leave_an_armed_restore() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        archive_with(&staged_path(&archive), 2);
        let applying = with_suffix(&archive, ".restore-applying");
        std::fs::create_dir(&applying).unwrap();
        let failed = apply_staged_restore(&archive, 1).unwrap();
        assert!(!failed.ok);
        assert!(status(&archive).restore_pending.is_none());
        dismiss_result(&archive).unwrap();
        std::fs::remove_dir(applying).unwrap();
        archive_with(&archive, 3);
        assert_eq!(apply_staged_restore(&archive, 2), None);
        assert_eq!(marker(&archive), Some(json!(3)));
        assert!(!staged_path(&archive).exists());
        let next = dir.path().join("next.sqlite");
        archive_with(&next, 4);
        stage_restore(&archive, &next).unwrap();
        assert!(apply_staged_restore(&archive, 3).unwrap().ok);
        assert_eq!(marker(&archive), Some(json!(4)));
    }

    #[test]
    fn interrupted_restore_is_reported_once_without_replaying() {
        for committed in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let archive = dir.path().join("openply.sqlite");
            let applying = with_suffix(&archive, ".restore-applying");
            archive_with(&archive, 1);
            archive_with(&applying, 2);
            if committed {
                backup::restore_backup(&archive, &applying).unwrap();
            }
            let before = marker(&archive);
            let result = apply_staged_restore(&archive, 1).unwrap();
            assert!(!result.ok && result.error.is_none());
            assert_eq!(status(&archive).last_restore, Some(result));
            assert_eq!(marker(&archive), before);
            assert!(!applying.exists());
            dismiss_result(&archive).unwrap();
            assert_eq!(apply_staged_restore(&archive, 2), None);
        }
    }

    #[test]
    fn cleanup_failure_cannot_replay_a_successful_restore() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        archive_with(&staged_path(&archive), 2);
        let result = restore_with_cleanup(&archive, 1, |_| {
            Err(std::io::ErrorKind::PermissionDenied.into())
        })
        .unwrap();
        assert!(result.ok);
        assert_eq!(marker(&archive), Some(json!(2)));
        assert!(with_suffix(&archive, ".restore-applying").exists());
        archive_with(&archive, 3);
        assert_eq!(apply_staged_restore(&archive, 2), None);
        assert_eq!(marker(&archive), Some(json!(3)));
        assert!(!with_suffix(&archive, ".restore-applying").exists());
        assert_eq!(status(&archive).last_restore, Some(result));
    }

    #[test]
    fn a_failed_restore_is_reported_once_and_leaves_the_archive_alone() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        // A staged file that went bad after it was checked.
        std::fs::write(staged_path(&archive), b"damaged").unwrap();
        let result = apply_staged_restore(&archive, 0).unwrap();
        assert!(!result.ok);
        assert!(result.error.is_some());
        assert_eq!(marker(&archive), Some(json!(1)));
        assert!(with_suffix(&archive, ".restore-failed").exists());
        assert_eq!(apply_staged_restore(&archive, 0), None);
        assert_eq!(status(&archive).last_restore, Some(result));
    }
}
