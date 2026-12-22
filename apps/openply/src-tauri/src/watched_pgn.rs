//! Poll a user-selected folder and import stable PGN files through the normal importer.

use std::collections::BTreeMap;
use std::fs::{self, File, Metadata};
use std::io::{self, BufReader, Read, Seek};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::commands::{Backend, ImportOutcome};
use crate::error::AppError;

const SETTING: &str = "import.watched_folder";
const POLL_INTERVAL: Duration = Duration::from_secs(5);
const FILES_PER_POLL: usize = 4;
const RETRY_DELAY: Duration = Duration::from_secs(60);
pub(crate) const EVENT: &str = "watched-pgn-update";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
struct Fingerprint {
    bytes: u64,
    modified: SystemTime,
}

impl Fingerprint {
    fn read(metadata: &Metadata) -> io::Result<Self> {
        Ok(Self {
            bytes: metadata.len(),
            modified: metadata.modified()?,
        })
    }

    fn matches(self, metadata: &Metadata) -> bool {
        metadata.is_file() && Self::read(metadata).is_ok_and(|fingerprint| fingerprint == self)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Configuration {
    watching: bool,
    folder: Option<PathBuf>,
    completed: BTreeMap<String, Fingerprint>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct WatchedPgnResult {
    file: String,
    inserted: usize,
    updated: usize,
    duplicates: usize,
    errors: usize,
    first_error: Option<String>,
}

impl WatchedPgnResult {
    fn new(file: String, result: ImportOutcome) -> Self {
        Self {
            file,
            inserted: result.inserted,
            updated: result.updated,
            duplicates: result.duplicates,
            errors: result.errors.len(),
            first_error: result.errors.into_iter().next(),
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct WatchedPgnStatus {
    generation: u64,
    watching: bool,
    folder: Option<PathBuf>,
    last_import: Option<WatchedPgnResult>,
    error: Option<String>,
}

#[derive(Clone, Serialize)]
pub(crate) struct WatchedPgnUpdate {
    status: WatchedPgnStatus,
    games_changed: bool,
}

#[derive(Default)]
struct State {
    config: Configuration,
    generation: u64,
    seen: BTreeMap<String, Fingerprint>,
    failed: BTreeMap<String, (Fingerprint, Instant)>,
    last_import: Option<WatchedPgnResult>,
    error: Option<String>,
}

impl State {
    fn status(&self) -> WatchedPgnStatus {
        WatchedPgnStatus {
            generation: self.generation,
            watching: self.config.watching,
            folder: self.config.folder.clone(),
            last_import: self.last_import.clone(),
            error: self.error.clone(),
        }
    }

    fn ready_files(
        &mut self,
        observed: BTreeMap<String, Fingerprint>,
    ) -> Vec<(String, Fingerprint)> {
        self.failed.retain(|name, (key, at)| {
            observed.get(name) == Some(key) && at.elapsed() < RETRY_DELAY
        });
        let ready = observed
            .iter()
            .filter(|(name, key)| {
                let name = name.as_str();
                self.seen.get(name) == Some(key)
                    && self.config.completed.get(name) != Some(key)
                    && !self.failed.contains_key(name)
            })
            .take(FILES_PER_POLL)
            .map(|(name, key)| (name.clone(), *key))
            .collect();
        self.seen = observed;
        ready
    }
}

pub struct WatchedPgn {
    backend: Arc<Backend>,
    state: Mutex<State>,
}

impl WatchedPgn {
    pub(crate) fn new(backend: Arc<Backend>) -> Self {
        let config = (|| {
            let archive = backend.archive();
            let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
            archive
                .get_setting(SETTING)?
                .map(serde_json::from_value)
                .transpose()
                .map_err(|error| AppError::Settings(error.to_string()))
        })();
        let state = match config {
            Ok(config) => State {
                config: config.unwrap_or_default(),
                ..State::default()
            },
            Err(error) => State {
                error: Some(error.to_string()),
                ..State::default()
            },
        };
        Self {
            backend,
            state: Mutex::new(state),
        }
    }

    pub(crate) fn status(&self) -> WatchedPgnStatus {
        self.state
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .status()
    }

    pub(crate) fn set_folder(&self, folder: Option<PathBuf>) -> Result<WatchedPgnStatus, AppError> {
        let folder = folder.map(validate_directory).transpose()?;
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        let mut config = state.config.clone();
        config.watching = folder.is_some();
        if let Some(folder) = folder
            && config.folder.as_deref() != Some(&folder)
        {
            config.folder = Some(folder);
            config.completed.clear();
        }
        self.save(&config)?;
        *state = State {
            config,
            generation: state.generation.wrapping_add(1),
            ..State::default()
        };
        Ok(state.status())
    }

    fn save(&self, config: &Configuration) -> Result<(), AppError> {
        let value =
            serde_json::to_value(config).map_err(|error| AppError::Settings(error.to_string()))?;
        let archive = self.backend.archive();
        let archive = archive.lock().unwrap_or_else(|error| error.into_inner());
        archive.set_setting(SETTING, &value)?;
        Ok(())
    }

    pub(crate) async fn run(self: Arc<Self>, emit: impl Fn(WatchedPgnUpdate)) {
        let mut timer = tokio::time::interval(POLL_INTERVAL);
        timer.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            timer.tick().await;
            let watcher = self.clone();
            match tokio::task::spawn_blocking(move || watcher.scan()).await {
                Ok(Some(update)) => emit(update),
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "watched PGN scan failed"),
            }
        }
    }

    fn scan(&self) -> Option<WatchedPgnUpdate> {
        let (folder, generation, before) = {
            let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if !state.config.watching {
                return None;
            }
            (
                state.config.folder.clone()?,
                state.generation,
                state.status(),
            )
        };
        let candidates =
            {
                let files = folder_files(&folder);
                let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                if state.generation != generation {
                    return None;
                }
                match files {
                    Ok(files) => {
                        let before_pruning = state.config.completed.len();
                        state
                            .config
                            .completed
                            .retain(|name, _| files.contains_key(name));
                        if state.config.completed.len() != before_pruning
                            && let Err(error) = self.save(&state.config)
                        {
                            state.error = Some(error.to_string());
                        } else if before.error.as_ref().is_some_and(|error| {
                            error.starts_with("Could not read the watched folder")
                        }) {
                            state.error = None;
                        }
                        state.ready_files(files)
                    }
                    Err(error) => {
                        state.seen.clear();
                        state.error = Some(format!("Could not read the watched folder: {error}"));
                        Vec::new()
                    }
                }
            };
        let mut games_changed = false;
        for (name, key) in candidates {
            let stable = self.snapshot(&folder.join(&name), key);
            let result = {
                let state = self.state.lock().unwrap_or_else(|error| error.into_inner());
                if state.generation != generation {
                    break;
                }
                drop(state);
                stable.and_then(|snapshot| {
                    snapshot
                        .map(|file| {
                            crate::pgn_stream::import_reader(
                                &self.backend,
                                BufReader::new(file),
                                None,
                                openply_core::archive::ImportMode::Automatic,
                            )
                        })
                        .transpose()
                })
            };
            if result.as_ref().is_ok_and(|result| {
                result
                    .as_ref()
                    .is_some_and(|result| result.inserted + result.updated > 0)
            }) {
                games_changed = true;
            }
            let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
            if state.generation != generation {
                break;
            }
            match result {
                Ok(Some(result)) => {
                    let incomplete = result.incomplete;
                    state.last_import = Some(WatchedPgnResult::new(name.clone(), result));
                    if incomplete {
                        state.failed.insert(name, (key, Instant::now()));
                        continue;
                    }
                    state.config.completed.insert(name.clone(), key);
                    match self.save(&state.config) {
                        Ok(()) => state.error = None,
                        Err(error) => {
                            state.config.completed.remove(&name);
                            state.failed.insert(name, (key, Instant::now()));
                            state.error = Some(error.to_string());
                        }
                    }
                }
                Ok(None) => {
                    state.seen.remove(&name);
                }
                Err(error) => {
                    state.error = Some(format!("{name}: {error}"));
                    state.failed.insert(name, (key, Instant::now()));
                }
            }
        }
        let status = self.status();
        (games_changed || status != before).then_some(WatchedPgnUpdate {
            status,
            games_changed,
        })
    }

    fn snapshot(
        &self,
        path: &Path,
        fingerprint: Fingerprint,
    ) -> Result<Option<NamedTempFile>, AppError> {
        if !fs::symlink_metadata(path).is_ok_and(|metadata| fingerprint.matches(&metadata)) {
            return Ok(None);
        }
        let mut source = File::open(path)?;
        if !fingerprint.matches(&source.metadata()?) {
            return Ok(None);
        }
        let parent = self
            .backend
            .database_path
            .parent()
            .unwrap_or_else(|| Path::new("."));
        let mut file = NamedTempFile::new_in(parent)?;
        let copied = io::copy(
            &mut source.by_ref().take(fingerprint.bytes.saturating_add(1)),
            &mut file,
        )?;
        if copied != fingerprint.bytes
            || !fingerprint.matches(&source.metadata()?)
            || !fs::symlink_metadata(path).is_ok_and(|metadata| fingerprint.matches(&metadata))
        {
            return Ok(None);
        }
        file.rewind()?;
        Ok(Some(file))
    }
}

fn validate_directory(folder: PathBuf) -> Result<PathBuf, AppError> {
    if !folder.is_absolute()
        || !fs::symlink_metadata(&folder).is_ok_and(|metadata| metadata.is_dir())
    {
        return Err(AppError::Invalid(
            "enter the absolute path to an existing folder".into(),
        ));
    }
    Ok(folder.canonicalize()?)
}

fn folder_files(folder: &Path) -> io::Result<BTreeMap<String, Fingerprint>> {
    if !fs::symlink_metadata(folder)?.is_dir() {
        return Err(io::Error::other(
            "the watched path must be a regular directory",
        ));
    }
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(folder)? {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !Path::new(&name)
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("pgn"))
            || !entry.file_type().is_ok_and(|kind| kind.is_file())
        {
            continue;
        }
        if let Ok(metadata) = entry.metadata()
            && let Ok(fingerprint) = Fingerprint::read(&metadata)
            && fingerprint.bytes > 0
        {
            files.insert(name, fingerprint);
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_second_unchanged_observation_can_be_ready() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("archive.PGN");
        fs::write(&file, "1. e4").unwrap();
        let mut state = State::default();
        assert!(
            state
                .ready_files(folder_files(dir.path()).unwrap())
                .is_empty()
        );
        fs::write(&file, "1. e4 c5 1-0").unwrap();
        assert!(
            state
                .ready_files(folder_files(dir.path()).unwrap())
                .is_empty()
        );
        let files = state.ready_files(folder_files(dir.path()).unwrap());
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].0, "archive.PGN");
        state.config.completed.extend(files);
        let saved = serde_json::to_string(&state.config).unwrap();
        let mut restarted = State {
            config: serde_json::from_str(&saved).unwrap(),
            ..State::default()
        };
        assert!(
            restarted
                .ready_files(folder_files(dir.path()).unwrap())
                .is_empty()
        );
        assert!(
            restarted
                .ready_files(folder_files(dir.path()).unwrap())
                .is_empty()
        );
    }

    fn watching() -> (tempfile::TempDir, PathBuf, WatchedPgn) {
        struct Silent;
        impl crate::queue::EventSink for Silent {
            fn analysis_progress(&self, _: &crate::queue::AnalysisProgress) {}
        }

        let dir = tempfile::tempdir().unwrap();
        let inbox = dir.path().join("inbox");
        fs::create_dir(&inbox).unwrap();
        let engine = Arc::new(crate::engine::EngineState::new());
        let backend = Arc::new(
            Backend::open(
                &dir.path().join("openply.sqlite"),
                engine.clone(),
                Box::new(crate::engine::EngineRunner::new(engine, 1, 16)),
                1,
                16,
                Arc::new(Silent),
            )
            .unwrap(),
        );
        let watcher = WatchedPgn::new(backend.clone());
        watcher.set_folder(Some(inbox.clone())).unwrap();
        (dir, inbox, watcher)
    }

    #[test]
    fn appending_to_a_watched_file_does_not_restore_deleted_games() {
        let (_dir, inbox, watcher) = watching();
        let file = inbox.join("games.pgn");
        let first = "[White \"A\"]\n[Black \"B\"]\n\n1. e4 e5 *";
        fs::write(&file, first).unwrap();
        assert!(watcher.scan().is_none());
        assert!(watcher.scan().unwrap().games_changed);
        let id = watcher.backend.list_games(None).unwrap().remove(0).id;
        watcher
            .backend
            .archive()
            .lock()
            .unwrap()
            .delete_games(&[openply_core::GameId(id.clone())])
            .unwrap();

        fs::write(
            &file,
            format!("{first}\n\n[White \"C\"]\n[Black \"D\"]\n\n1. d4 d5 *"),
        )
        .unwrap();
        assert!(watcher.scan().is_none());
        let result = watcher.scan().unwrap().status.last_import.unwrap();
        assert_eq!((result.inserted, result.duplicates), (1, 1));
        assert!(watcher.backend.get_game(&id).is_err());
        assert_eq!(watcher.backend.import_pgn(first, None).unwrap().inserted, 1);
        assert!(watcher.backend.get_game(&id).is_ok());
    }

    #[test]
    fn retries_partial_writes_but_finishes_files_with_only_parse_errors() {
        let (_dir, inbox, watcher) = watching();
        let db = rusqlite::Connection::open(&watcher.backend.database_path).unwrap();
        db.execute_batch(
            "CREATE TRIGGER out_of_space BEFORE INSERT ON games
            WHEN NEW.white_name = 'C' BEGIN SELECT RAISE(FAIL, 'disk full'); END;",
        )
        .unwrap();
        fs::write(
            inbox.join("mixed.pgn"),
            concat!(
                "[White \"A\"]\n[Black \"B\"]\n\n1. e4 e5 *\n\n",
                "[White \"C\"]\n[Black \"D\"]\n\n1. d4 d5 *\n\n",
                "[White \"E\"]\n[Black \"F\"]\n\n1. e5 *\n",
            ),
        )
        .unwrap();
        assert!(watcher.scan().is_none());
        let first = watcher.scan().unwrap();
        assert!(first.games_changed);
        let result = first.status.last_import.unwrap();
        assert_eq!((result.inserted, result.errors), (1, 2));
        assert!(watcher.scan().is_none(), "honour retry delay");
        db.execute_batch("DROP TRIGGER out_of_space").unwrap();
        {
            let mut state = watcher.state.lock().unwrap();
            assert!(state.config.completed.is_empty());
            state.failed.get_mut("mixed.pgn").unwrap().1 -= RETRY_DELAY;
        }
        let retry = watcher.scan().unwrap().status.last_import.unwrap();
        assert_eq!((retry.inserted, retry.duplicates, retry.errors), (1, 1, 1));
        let restarted = WatchedPgn::new(watcher.backend.clone());
        assert!(restarted.scan().is_none());
        assert!(restarted.scan().is_none());
        assert_eq!(
            restarted.backend.count_games(Default::default()).unwrap(),
            2
        );
    }

    #[test]
    fn imports_once_and_reloads_the_configuration_from_the_archive() {
        let (_dir, inbox, watcher) = watching();
        let backend = watcher.backend.clone();
        let file = inbox.join("new.pgn");
        fs::write(&file, "1. e4").unwrap();
        assert!(watcher.scan().is_none());
        fs::write(
            &file,
            "[Event \"Watched\"]\n[White \"A\"]\n[Black \"B\"]\n[Result \"1-0\"]\n\n1. e4 c5 1-0",
        )
        .unwrap();
        assert!(watcher.scan().is_none());
        let update = watcher.scan().unwrap();
        assert!(update.games_changed);
        assert_eq!(update.status.last_import.unwrap().inserted, 1);

        let restarted = WatchedPgn::new(backend.clone());
        assert_eq!(
            restarted.status().folder,
            Some(inbox.canonicalize().unwrap())
        );
        assert!(restarted.scan().is_none());
        assert!(restarted.scan().is_none());
        assert_eq!(backend.count_games(Default::default()).unwrap(), 1);
        assert!(file.is_file());
        restarted.set_folder(None).unwrap();
        let stopped = WatchedPgn::new(backend.clone());
        assert!(!stopped.status().watching);
        assert!(stopped.scan().is_none());
        stopped.set_folder(Some(inbox)).unwrap();
        assert!(stopped.scan().is_none());
        assert!(stopped.scan().is_none());
        assert_eq!(backend.count_games(Default::default()).unwrap(), 1);
    }

    #[test]
    fn scans_regular_nonempty_pgns_at_the_top_level() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("finished.pgn"), "1. e4 *").unwrap();
        fs::write(dir.path().join("download.pgn.part"), "1. e4 *").unwrap();
        fs::write(dir.path().join("empty.pgn"), "").unwrap();
        let nested = dir.path().join("nested.pgn");
        fs::create_dir(&nested).unwrap();
        fs::write(nested.join("game.pgn"), "1. e4 *").unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            dir.path().join("finished.pgn"),
            dir.path().join("alias.pgn"),
        )
        .unwrap();
        assert_eq!(
            folder_files(dir.path())
                .unwrap()
                .into_keys()
                .collect::<Vec<_>>(),
            ["finished.pgn"]
        );
    }
}
