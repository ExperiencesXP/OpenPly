//! The start gate: nothing opens an archive that needs an upgrade until a copy of it exists or the
//! user has agreed to go on without one.
//!
//! [`StartGate::prepare`] runs in the setup hook, before anything opens the archive. Usually it
//! copies what it has to and the app opens at once. When the copy fails the window shows the reason
//! instead of the app (`ui/src/ui/startGate.ts`), and [`StartGate::choose`] carries out the answer.
//! Until then no other command has its state, and leaving writes nothing.

use std::fmt::Display;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use serde::Deserialize;
use tauri::{AppHandle, State};

use crate::archive_backup::{self, CopyFailure};

/// What the user chose after the copy failed. Quitting is [`quit_app`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StartChoice {
    TryAgain,
    WithoutCopy,
}

pub struct StartGate {
    archive: PathBuf,
    /// Why the archive could not be copied, until it is open.
    failure: Mutex<Option<CopyFailure>>,
    copied: AtomicBool,
    opened: AtomicBool,
}

impl StartGate {
    /// Apply a staged restore, then copy an archive that this version is about to upgrade.
    pub fn prepare(archive: &Path, now_ms: i64) -> StartGate {
        // Reclaim stale copies before allocating space for another backup.
        openply_core::backup::remove_partial_copies(archive);
        // A restore chosen in Settings is applied before anything opens the archive.
        archive_backup::apply_staged_restore(archive, now_ms);
        // Including a restored one, which may be older than this version.
        let failure = archive_backup::back_up_before_upgrade(archive, now_ms).err();
        StartGate {
            archive: archive.to_path_buf(),
            failure: Mutex::new(failure),
            copied: AtomicBool::new(false),
            opened: AtomicBool::new(false),
        }
    }

    /// Why the user has to be asked, or `None` when the app may open.
    pub fn failure(&self) -> Option<CopyFailure> {
        self.failure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Whether the app has opened the archive.
    pub fn opened(&self) -> bool {
        self.opened.load(Ordering::Relaxed)
    }

    /// Open the archive with `open`. The caller has checked [`StartGate::failure`].
    pub fn open<E>(&self, open: impl FnOnce(&Path) -> Result<(), E>) -> Result<(), E> {
        if !self.opened() {
            open(&self.archive)?;
            self.opened.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    /// Carry out the user's choice. `Ok(Some(_))` when another try failed as well, and an error
    /// when the archive could not be opened; the user can choose again after both.
    pub fn choose<E: Display>(
        &self,
        choice: StartChoice,
        now_ms: i64,
        open: impl FnOnce(&Path) -> Result<(), E>,
    ) -> Result<Option<CopyFailure>, String> {
        // Held to the end, so a second click waits for the first.
        let mut failure = self.failure.lock().unwrap_or_else(PoisonError::into_inner);
        if !self.opened() && !self.copied.load(Ordering::Relaxed) {
            match choice {
                StartChoice::TryAgain => {
                    if let Err(again) =
                        archive_backup::back_up_before_upgrade(&self.archive, now_ms)
                    {
                        *failure = Some(again);
                        return Ok(failure.clone());
                    }
                    self.copied.store(true, Ordering::Relaxed);
                }
                StartChoice::WithoutCopy => {
                    tracing::warn!("upgrading the archive without a copy at the user's request");
                }
            }
        }
        self.open(open).map_err(|error| error.to_string())?;
        *failure = None;
        Ok(None)
    }
}

/// Why the archive could not be copied before its upgrade, or `None` when the app is open.
#[tauri::command(rename_all = "snake_case")]
pub fn start_status(gate: State<'_, Arc<StartGate>>) -> Option<CopyFailure> {
    gate.failure()
}

/// Copy again, or go on without a copy. `None` once the app is open.
#[tauri::command(rename_all = "snake_case")]
pub async fn start_choose(
    app: AppHandle,
    gate: State<'_, Arc<StartGate>>,
    choice: StartChoice,
) -> Result<Option<CopyFailure>, String> {
    let gate = gate.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        gate.choose(choice, crate::now_ms(), |archive| {
            crate::open_app(&app, archive)
        })
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Close OpenPly, e.g. to make room for the copy first.
#[tauri::command(rename_all = "snake_case")]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::uncopyable_archive;
    use openply_core::archive::{Archive, SCHEMA_VERSION};
    use openply_core::backup;

    const NOW: i64 = 1_797_780_605_000;

    fn open(path: &Path) -> Result<(), String> {
        Archive::open(path)
            .map(drop)
            .map_err(|error| error.to_string())
    }

    #[test]
    fn an_archive_that_cannot_be_copied_waits_for_the_user() {
        let dir = tempfile::tempdir().unwrap();
        let path = uncopyable_archive(dir.path());
        let before = std::fs::read(&path).unwrap();
        let gate = StartGate::prepare(&path, NOW);
        let failure = gate.failure().expect("the user has to be asked");
        assert_eq!(failure.folder, dir.path().display().to_string());
        assert!(!failure.detail.is_empty());

        // Trying again asks again, and nothing opens the archive meanwhile.
        let again = gate
            .choose(StartChoice::TryAgain, NOW, |_| -> Result<(), String> {
                panic!("the archive must stay closed")
            })
            .unwrap();
        assert_eq!(again.map(|f| f.reason), Some(failure.reason));
        assert!(!gate.opened());
        assert!(std::fs::read(&path).unwrap() == before);
        let left: Vec<_> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name())
            .filter(|name| name.to_string_lossy().starts_with("openply-"))
            .collect();
        assert!(left.is_empty(), "{left:?}");

        assert_eq!(gate.choose(StartChoice::WithoutCopy, NOW, open), Ok(None));
        assert!(gate.opened());
        assert_eq!(gate.failure(), None);
        assert_eq!(backup::pending_upgrade(&path).unwrap(), None);
    }

    #[test]
    fn startup_leaves_another_writers_partial_alone() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        drop(Archive::open(&path).unwrap());
        let half = dir
            .path()
            .join("openply-before-upgrade-v16-20261220-153005.sqlite.partial");
        std::fs::write(&half, "half a copy").unwrap();
        StartGate::prepare(&path, NOW);
        assert_eq!(std::fs::read_to_string(half).unwrap(), "half a copy");
        let old = dir.path().join(".openply-copy-aB90xy.partial");
        let unrelated = dir.path().join(".openply-copy-not-ours.partial");
        for file in [&old, &unrelated] {
            std::fs::File::create(file)
                .unwrap()
                .set_modified(
                    std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(86400),
                )
                .unwrap();
        }
        StartGate::prepare(&path, NOW);
        assert!(!old.exists());
        assert!(unrelated.exists());
        assert!(path.exists());
    }

    #[test]
    fn a_failed_open_can_be_tried_again() {
        let dir = tempfile::tempdir().unwrap();
        let path = uncopyable_archive(dir.path());
        let gate = StartGate::prepare(&path, NOW);
        let error = gate
            .choose(StartChoice::WithoutCopy, NOW, |_| Err("disk full"))
            .unwrap_err();
        assert_eq!(error, "disk full");
        assert!(!gate.opened());
        assert!(gate.failure().is_some());
        assert_eq!(gate.choose(StartChoice::WithoutCopy, NOW, open), Ok(None));
        assert!(gate.opened());
    }

    #[test]
    fn trying_again_makes_the_copy_and_opens_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let path = uncopyable_archive(dir.path());
        let gate = StartGate::prepare(&path, NOW);
        // The reason went away.
        std::fs::remove_file(&path).unwrap();
        drop(Archive::open(&path).unwrap());
        rusqlite::Connection::open(&path)
            .unwrap()
            .pragma_update(None, "user_version", 16)
            .unwrap();
        let failed = gate.choose(StartChoice::TryAgain, NOW, |_| Err("locked"));
        assert_eq!(failed, Err("locked".to_string()));
        // The copy exists now, so the next try only opens the archive.
        assert_eq!(gate.choose(StartChoice::TryAgain, NOW, open), Ok(None));
        assert!(gate.opened());
        assert!(
            !dir.path()
                .join("openply-before-upgrade-v16-20261220-153005-2.sqlite")
                .exists()
        );
        let copy = dir
            .path()
            .join("openply-before-upgrade-v16-20261220-153005.sqlite");
        assert_eq!(backup::inspect_backup(&copy).unwrap().schema_version, 16);
    }

    #[test]
    fn a_current_archive_opens_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        let gate = StartGate::prepare(&path, NOW);
        assert_eq!(gate.failure(), None);
        gate.open(open).unwrap();
        gate.open(|_| Err("opened twice")).unwrap();
        assert_eq!(
            Archive::open(&path).unwrap().schema_version().unwrap(),
            SCHEMA_VERSION
        );
    }
}
