//! [`SettingsCache`], settings validation and persistence (including webview safety checks)
//! and the sealed-live policy warning on [`Backend`].

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use openply_core::archive::Archive;

use super::{Backend, lock};
use crate::engine::{max_threads, resolve_threads};
use crate::error::AppError;
use crate::ipc::blocking;
use crate::queue::SettingsSource;
use crate::sealed_live::{SEALED_LIVE_WARNING, SealedLiveWarning, gate};
use crate::settings::Settings;

/// Settings cache: the effective values plus the archive they are stored in. API keys and tokens
/// go through the [`SecretVault`](crate::secrets::SecretVault) (the system keychain when there is
/// one) instead of the archive.
pub struct SettingsCache {
    archive: Arc<Mutex<Archive>>,
    vault: crate::secrets::SecretVault,
    inner: RwLock<Settings>,
    saving: Mutex<()>,
}

/// Held from reading the current settings to saving the changed ones, so that two saves at once
/// cannot overwrite each other. See [`SettingsCache::begin_save`].
pub struct SettingsSave<'a>(#[allow(dead_code)] MutexGuard<'a, ()>);

impl SettingsCache {
    pub fn load(archive: Arc<Mutex<Archive>>) -> SettingsCache {
        SettingsCache::load_with(archive, crate::secrets::SecretVault::for_app())
    }

    pub fn load_with(
        archive: Arc<Mutex<Archive>>,
        vault: crate::secrets::SecretVault,
    ) -> SettingsCache {
        let settings = {
            let archive = lock(&archive);
            let mut settings = Settings::load(&archive);
            vault.hydrate(&archive, &mut settings);
            settings
        };
        crate::diagnostics::protect_secrets(&settings);
        SettingsCache {
            archive,
            vault,
            inner: RwLock::new(settings),
            saving: Mutex::new(()),
        }
    }

    /// Start a save: read the settings to change only after this.
    pub fn begin_save(&self) -> SettingsSave<'_> {
        SettingsSave(lock(&self.saving))
    }

    pub fn get(&self) -> Settings {
        self.inner
            .read()
            .unwrap_or_else(|error| error.into_inner())
            .clone()
    }

    /// Persist and cache. Returns the effective settings read back from the archive, with the
    /// secrets the keychain holds.
    pub fn apply(
        &self,
        _save: &SettingsSave<'_>,
        settings: Settings,
    ) -> Result<Settings, AppError> {
        crate::diagnostics::protect_secrets(&settings);
        let previous = self.get();
        let for_archive = self.vault.persist(&previous, &settings)?;
        let stored = {
            let archive = lock(&self.archive);
            for_archive.save(&archive)?;
            Settings::load(&archive)
        };
        let mut stored = self.vault.restore(stored, &settings);
        stored.coach_ai_key_mismatch =
            previous.coach_ai_key_mismatch && stored.coach_ai_api_key.is_none();
        *self
            .inner
            .write()
            .unwrap_or_else(|error| error.into_inner()) = stored.clone();
        Ok(stored)
    }
}

impl SettingsSource for SettingsCache {
    fn settings(&self) -> Settings {
        self.get()
    }
}

impl Backend {
    // ---- settings ----------------------------------------------------------------------------

    pub fn get_settings(&self) -> Settings {
        self.settings.get()
    }

    /// Save settings. Turning `link.sealed_live` on from off needs `acknowledged_warning: true`
    /// (docs/review-spec.md section 8.2); every other save is unaffected by the toggle.
    pub fn set_settings(
        &self,
        incoming: Settings,
        acknowledged_warning: Option<bool>,
    ) -> Result<Settings, AppError> {
        let save = self.settings.begin_save();
        let current = self.settings.get();
        let stored_live = current.sealed_live_enabled();
        let requested_live = incoming.sealed_live.unwrap_or(stored_live);
        gate(
            stored_live,
            requested_live,
            acknowledged_warning == Some(true),
        )
        .map_err(|error| AppError::Settings(error.message().to_string()))?;
        let mut next = incoming;
        next.sealed_live = Some(requested_live);
        // Older UI payloads do not know the cloud switches: absent means unchanged, not off.
        next.cloud_evals = next.cloud_evals.or(current.cloud_evals);
        next.cloud_cdb_evals = next.cloud_cdb_evals.or(current.cloud_cdb_evals);
        next.cloud_import_evals = next.cloud_import_evals.or(current.cloud_import_evals);
        next.opening_wikibooks = next.opening_wikibooks.or(current.opening_wikibooks);
        next.missed_puzzle_delay = next.missed_puzzle_delay.or(current.missed_puzzle_delay);
        next.analysis_limit_mode = next.analysis_limit_mode.or(current.analysis_limit_mode);
        if let Some(limits) = next.engine_time_limits {
            limits.validate().map_err(AppError::Settings)?;
        }
        next.infinite_review = next.infinite_review.or(current.infinite_review);
        // Same for the boundary margin; a value is kept inside the range the grader accepts.
        next.boundary_margin_pct = next
            .boundary_margin_pct
            .or(current.boundary_margin_pct)
            .filter(|pct| pct.is_finite())
            .map(|pct| pct.clamp(0.0, crate::settings::MAX_BOUNDARY_MARGIN_PCT));
        next.lichess_explorer_token = match next.lichess_explorer_token {
            Some(token) => {
                let token = token.trim().to_string();
                (!token.is_empty()).then_some(token)
            }
            None => current.lichess_explorer_token.clone(),
        };
        next.lichess_sync_token = match next.lichess_sync_token {
            Some(token) => {
                let token = token.trim().to_string();
                if !token.bytes().all(|b| b.is_ascii_graphic()) {
                    return Err(AppError::Settings(
                        "the Lichess token cannot contain spaces or line breaks".to_string(),
                    ));
                }
                (!token.is_empty()).then_some(token)
            }
            None => current.lichess_sync_token.clone(),
        };
        next.update_mode = next.update_mode.or(current.update_mode);
        next.update_channel = next.update_channel.or(current.update_channel);
        next.update_branch = match next.update_branch {
            Some(raw) => Some(
                crate::updater::validate_branch_name(&raw)
                    .map_err(|error| AppError::Settings(error.to_string()))?,
            ),
            None => current.update_branch.clone(),
        };
        next.update_check_on_startup = next
            .update_check_on_startup
            .or(current.update_check_on_startup);
        next.update_allow_unprotected = next
            .update_allow_unprotected
            .or(current.update_allow_unprotected);
        next.update_build_dir = next
            .update_build_dir
            .map(|dir| dir.trim().to_string())
            .filter(|dir| !dir.is_empty());
        next.update_github_token = match next.update_github_token {
            Some(token) => {
                let token = token.trim().to_string();
                (!token.is_empty()).then_some(token)
            }
            None => current.update_github_token.clone(),
        };
        crate::coach_ai::merge_settings(&mut next, &current)?;
        // The engine never gets more threads than the machine can spare.
        next.engine_threads = next
            .engine_threads
            .map(|threads| resolve_threads(Some(threads), max_threads()));
        next.engine_syzygy_path = match next.engine_syzygy_path {
            Some(raw) => openply_engine::options::validate_syzygy_path_input(&raw)
                .map_err(AppError::Settings)?,
            None => None,
        };
        let target_engine_path = next
            .engine_path
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(Path::new);
        let caps = self.engine.capabilities_for(target_engine_path);
        let mut cleaned_uci = BTreeMap::new();
        for (raw_name, raw_val) in next.engine_uci_options {
            let canonical = openply_engine::options::canonical_extra_option_name(&raw_name)
                .ok_or_else(|| {
                    AppError::Settings(format!("UCI option {raw_name} is not in the allowed list"))
                })?;
            let value = raw_val.trim();
            if value.is_empty() {
                continue;
            }
            if let Some(ref caps) = caps {
                if let Some(spec) = caps.option(canonical) {
                    let normalized = openply_engine::options::validate_option_value(spec, value)
                        .map_err(AppError::Settings)?;
                    if normalized != spec.default_string() {
                        cleaned_uci.insert(canonical.to_string(), normalized);
                    }
                } else if current
                    .engine_uci_options
                    .get(canonical)
                    .map(String::as_str)
                    != Some(value)
                {
                    return Err(AppError::Settings(format!(
                        "the selected engine does not offer UCI option {canonical}"
                    )));
                } else {
                    cleaned_uci.insert(canonical.to_string(), value.to_string());
                }
            } else {
                if value.chars().any(char::is_control) {
                    return Err(AppError::Settings(format!(
                        "UCI option {canonical} cannot contain control characters"
                    )));
                }
                cleaned_uci.insert(canonical.to_string(), value.to_string());
            }
        }
        next.engine_uci_options = cleaned_uci;
        let stored = self.settings.apply(&save, next)?;
        // Picked up by the engine at the start of the next game (see `EngineRunner`).
        self.engine.set_threads(resolve_threads(
            stored.engine_threads.or(Some(self.threads)),
            max_threads(),
        ));
        let options_changed = stored.engine_syzygy_path != current.engine_syzygy_path
            || stored.engine_uci_options != current.engine_uci_options;
        self.engine.set_extra_options(
            stored.engine_syzygy_path.clone(),
            stored.engine_uci_options.clone(),
        );
        if options_changed {
            self.queue.local_cache().clear_profile_keys();
        }
        self.continuous
            .set_enabled(stored.infinite_review_enabled());
        if stored.analysis_limit_mode != current.analysis_limit_mode
            || stored.engine_time_limits != current.engine_time_limits
            || stored.engine_depths != current.engine_depths
            || stored.engine_path != current.engine_path
            || stored.engine_threads != current.engine_threads
            || options_changed
        {
            self.continuous.notify_settings_changed();
        }
        Ok(stored)
    }

    pub fn get_sealed_live_warning(&self) -> SealedLiveWarning {
        SealedLiveWarning::new(self.settings.get().sealed_live_enabled())
    }

    pub fn sealed_live_warning_text(&self) -> &'static str {
        SEALED_LIVE_WARNING
    }

    /// Save settings that came from the webview. Like [`Backend::set_settings`], plus the checks
    /// a value from an untrusted page needs before the shell acts on it: a new engine path must be
    /// a discovered engine or an executable outside OpenPly's own folders that answers the UCI
    /// handshake, and a new updater build folder must be one the updater may use.
    pub async fn set_settings_from_webview(
        self: &Arc<Self>,
        incoming: Settings,
        acknowledged_warning: Option<bool>,
    ) -> Result<Settings, AppError> {
        let current = self.get_settings();
        let data_dir = self.data_dir();
        for (wanted, stored) in [
            (
                incoming.engine_path.as_deref(),
                current.engine_path.as_deref(),
            ),
            (
                incoming.engine_compare_path.as_deref(),
                current.engine_compare_path.as_deref(),
            ),
        ] {
            let Some(wanted) = wanted.map(str::trim).filter(|path| !path.is_empty()) else {
                continue;
            };
            if stored.map(str::trim) == Some(wanted) {
                continue;
            }
            // Reads all of a Stockfish that OpenPly installed.
            let (wanted, data_dir) = (wanted.to_string(), data_dir.clone());
            let path = blocking(self, move |_| {
                crate::engine_path::check_engine_file(&wanted, &data_dir)
            })
            .await?;
            if !self.engine.is_candidate(&path) {
                let (_, caps) = crate::engine_path::probe_with_capabilities(&path).await?;
                self.engine.set_capabilities(path, caps);
            }
        }
        let stored_build_dir = current.update_build_dir.clone();
        // The system keychain can take a while to answer.
        let stored = blocking(self, move |backend| {
            if let Some(dir) = incoming
                .update_build_dir
                .as_deref()
                .map(str::trim)
                .filter(|dir| !dir.is_empty())
                && stored_build_dir.as_deref().map(str::trim) != Some(dir)
            {
                let default_dir =
                    crate::updater::AppUpdater::default_root(&backend.database_path).join("repo");
                crate::updater::validate_build_dir(Path::new(dir), &default_dir)?;
            }
            backend.set_settings(incoming, acknowledged_warning)
        })
        .await?;
        if stored.engine_path != current.engine_path {
            self.engine.choose(
                stored
                    .engine_path
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(PathBuf::from),
            );
        }
        Ok(stored)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{
        IdleRunner, Silent, archive_in, backend, backend_at, stays_responsive,
    };
    use super::*;
    use crate::engine::EngineState;
    use crate::settings::ThemeName;
    use openply_core::{AccuracyMethod, MoveClass};
    use openply_engine::discover::Candidate;

    #[tokio::test]
    async fn saving_settings_leaves_the_async_thread_free() {
        let (_dir, backend) = backend();
        let backend = Arc::new(backend);
        let settings = Settings {
            cloud_evals: Some(true),
            ..backend.get_settings()
        };
        let saved = stays_responsive(&backend, backend.set_settings_from_webview(settings, None))
            .await
            .unwrap();
        assert_eq!(saved.cloud_evals, Some(true));
    }

    #[test]
    fn two_saves_at_once_keep_both_changes() {
        let (_dir, backend) = backend();
        for round in 0..40 {
            let on = Some(round % 2 == 0);
            let start = std::sync::Barrier::new(2);
            let save = |change: fn(&mut Settings, Option<bool>)| {
                // Fields left out mean "unchanged".
                let mut settings = Settings {
                    cloud_evals: None,
                    opening_wikibooks: None,
                    ..Settings::default()
                };
                change(&mut settings, on);
                start.wait();
                backend.set_settings(settings, None).unwrap();
            };
            std::thread::scope(|scope| {
                scope.spawn(|| save(|settings, on| settings.cloud_evals = on));
                scope.spawn(|| save(|settings, on| settings.opening_wikibooks = on));
            });
            let stored = backend.get_settings();
            assert_eq!(stored.cloud_evals, on, "round {round}");
            assert_eq!(stored.opening_wikibooks, on, "round {round}");
        }
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn webview_settings_refuse_files_in_the_data_folder_and_non_engines() {
        use std::os::unix::fs::PermissionsExt;
        let (dir, backend) = backend();
        let backend = Arc::new(backend);
        let downloaded = dir.path().join("data").join("lichess_db_puzzle.csv.zst");
        std::fs::write(&downloaded, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&downloaded, std::fs::Permissions::from_mode(0o755)).unwrap();
        for field in ["engine_path", "engine_compare_path"] {
            let mut settings = backend.get_settings();
            let value = Some(downloaded.to_string_lossy().into_owned());
            if field == "engine_path" {
                settings.engine_path = value;
            } else {
                settings.engine_compare_path = value;
            }
            let error = backend
                .set_settings_from_webview(settings, None)
                .await
                .unwrap_err();
            assert!(
                error.to_string().contains("data folder"),
                "{field}: {error}"
            );
        }

        // Outside the data and temp folders, but not a UCI engine: refused after the probe.
        let elsewhere = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let script = elsewhere.path().join("not-an-engine");
        std::fs::write(&script, "#!/bin/sh\nexit 0\n").unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let mut settings = backend.get_settings();
        settings.engine_compare_path = Some(script.to_string_lossy().into_owned());
        let error = backend
            .set_settings_from_webview(settings, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("UCI"), "{error}");
        assert_eq!(backend.get_settings().engine_compare_path, None);

        // A real (fake) UCI engine is accepted and stored as typed.
        let engine = crate::engine_path::tests::fake_engine(elsewhere.path());
        let mut settings = backend.get_settings();
        settings.engine_compare_path = Some(engine.to_string_lossy().into_owned());
        let stored = backend
            .set_settings_from_webview(settings, None)
            .await
            .unwrap();
        assert_eq!(
            stored.engine_compare_path.as_deref(),
            Some(engine.to_string_lossy().as_ref())
        );
    }

    #[tokio::test]
    async fn webview_settings_keep_unchanged_paths_and_refuse_missing_build_folders() {
        let (dir, backend) = backend();
        let backend = Arc::new(backend);
        // Stored before checks existed (or by discovery): echoing it back is not a change.
        let mut settings = backend.get_settings();
        settings.engine_path = Some("C:/other/stockfish.exe".to_string());
        backend.set_settings(settings, None).unwrap();
        let echoed = backend.get_settings();
        backend
            .set_settings_from_webview(echoed, None)
            .await
            .unwrap();

        let mut settings = backend.get_settings();
        let missing = dir.path().join("no-such-folder");
        settings.update_build_dir = Some(missing.to_string_lossy().into_owned());
        assert!(
            backend
                .set_settings_from_webview(settings, None)
                .await
                .is_err()
        );
        assert!(!missing.exists());
    }

    #[test]
    fn settings_are_read_from_the_archive_and_written_back() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        let mut settings = {
            let backend = backend_at(&path);
            let settings = backend.get_settings();
            assert_eq!(settings.accuracy_method, AccuracyMethod::Lichess);
            settings
        };
        settings.accuracy_method = AccuracyMethod::ChessComStyle;
        settings
            .class_labels
            .insert(MoveClass::Blunder, "Clown".into());
        settings.theme = ThemeName::Light;
        {
            let backend = backend_at(&path);
            backend.set_settings(settings, None).unwrap();
        }

        // A fresh backend on the same file sees every stored value.
        let reopened = backend_at(&path).get_settings();
        assert_eq!(reopened.accuracy_method, AccuracyMethod::ChessComStyle);
        assert_eq!(reopened.theme, ThemeName::Light);
        assert_eq!(
            reopened
                .class_labels
                .get(&MoveClass::Blunder)
                .map(String::as_str),
            Some("Clown")
        );
    }

    #[test]
    fn saving_an_older_settings_payload_preserves_the_cloud_switches() {
        let (_dir, backend) = backend();
        let mut enabled = backend.get_settings();
        enabled.cloud_evals = Some(true);
        enabled.cloud_import_evals = Some(true);
        backend.set_settings(enabled, None).unwrap();

        let mut older_payload = backend.get_settings();
        older_payload.cloud_evals = None;
        older_payload.cloud_import_evals = None;
        older_payload.voice = true;
        let saved = backend.set_settings(older_payload, None).unwrap();
        assert!(saved.cloud_evals_enabled());
        assert!(saved.cloud_import_evals_enabled());
        assert!(saved.voice);
        assert!(backend.get_settings().cloud_evals_enabled());
        assert!(backend.get_settings().cloud_import_evals_enabled());
    }

    #[test]
    fn turning_sealed_live_on_without_acknowledging_is_refused() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.sealed_live = Some(true);
        match backend.set_settings(settings.clone(), None) {
            Err(AppError::Settings(message)) => {
                assert!(message.contains("acknowledged_warning"), "{message}");
            }
            other => panic!("expected a refusal, got {other:?}"),
        }
        assert!(
            !backend.get_settings().sealed_live_enabled(),
            "the stored value did not change"
        );

        let saved = backend.set_settings(settings, Some(true)).unwrap();
        assert!(saved.sealed_live_enabled());
        assert!(backend.get_sealed_live_warning().enabled);
    }

    #[test]
    fn saving_other_settings_is_not_blocked_while_sealed_live_is_on() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.sealed_live = Some(true);
        backend.set_settings(settings, Some(true)).unwrap();

        // A later save that round-trips the toggle must not need the acknowledgement again.
        let mut later = backend.get_settings();
        later.theme = ThemeName::Light;
        let saved = backend.set_settings(later, None).unwrap();
        assert_eq!(saved.theme, ThemeName::Light);
        assert!(saved.sealed_live_enabled(), "the toggle stays on");
    }

    #[test]
    fn turning_sealed_live_off_never_needs_the_acknowledgement() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.sealed_live = Some(true);
        backend.set_settings(settings, Some(true)).unwrap();
        let mut off = backend.get_settings();
        off.sealed_live = Some(false);
        assert!(
            !backend
                .set_settings(off, None)
                .unwrap()
                .sealed_live_enabled()
        );
    }

    #[test]
    fn the_warning_command_carries_the_policy_text_and_the_key() {
        let (_dir, backend) = backend();
        let payload = backend.get_sealed_live_warning();
        assert!(!payload.enabled);
        assert_eq!(payload.key, "link.sealed_live");
        assert!(payload.warning.contains("Do not use chess engines"));
        assert_eq!(payload.warning, backend.sealed_live_warning_text());
    }

    #[test]
    fn a_settings_payload_without_the_toggle_leaves_it_alone() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.sealed_live = Some(true);
        backend.set_settings(settings, Some(true)).unwrap();

        let mut without = backend.get_settings();
        without.sealed_live = None;
        without.voice = true;
        let saved = backend.set_settings(without, None).unwrap();
        assert!(saved.sealed_live_enabled(), "absent means unchanged");
        assert!(saved.voice);
    }

    #[test]
    fn the_threads_setting_is_clamped_applied_and_reported() {
        let (_dir, backend) = backend();
        assert_eq!(
            backend.engine_status().engine.threads,
            resolve_threads(None, max_threads()),
            "two threads until the user says otherwise (fewer on a very small machine)"
        );
        let mut settings = backend.get_settings();
        settings.engine_threads = Some(1);
        let stored = backend.set_settings(settings.clone(), None).unwrap();
        assert_eq!(stored.engine_threads, Some(1));
        assert_eq!(backend.engine_status().engine.threads, 1);

        settings.engine_threads = Some(500);
        let stored = backend.set_settings(settings, None).unwrap();
        assert_eq!(
            stored.engine_threads,
            Some(max_threads()),
            "never more than the machine can spare"
        );
        assert_eq!(backend.engine_status().engine.threads, max_threads());
        assert!(backend.engine_status().engine.max_threads >= 1);
    }

    #[test]
    fn a_stored_threads_setting_is_used_when_the_app_starts() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        {
            let backend = backend_at(&path);
            let mut settings = backend.get_settings();
            settings.engine_threads = Some(1);
            backend.set_settings(settings, None).unwrap();
        }
        let reopened = backend_at(&path);
        assert_eq!(reopened.engine_status().engine.threads, 1);
    }

    #[test]
    fn updater_settings_are_validated_and_preserved_across_partial_saves() {
        let (_dir, backend) = backend();
        let initial = backend.get_settings();
        assert_eq!(
            initial.effective_update_mode(),
            crate::settings::UpdateMode::Releases
        );
        let saved = backend
            .set_settings(
                Settings {
                    update_mode: Some(crate::settings::UpdateMode::Branch),
                    update_channel: Some(crate::settings::UpdateChannel::Prerelease),
                    update_branch: Some("feature/test".into()),
                    update_check_on_startup: Some(true),
                    update_allow_unprotected: Some(true),
                    update_github_token: Some("ghp_token".into()),
                    ..initial
                },
                None,
            )
            .unwrap();
        assert_eq!(
            saved.effective_update_mode(),
            crate::settings::UpdateMode::Branch
        );
        assert_eq!(saved.effective_update_branch(), "feature/test");
        assert!(saved.update_check_on_startup_enabled());
        assert_eq!(saved.update_github_token.as_deref(), Some("ghp_token"));

        // Saving a payload that omits optional updater fields preserves them.
        let preserved = backend
            .set_settings(
                Settings {
                    update_mode: None,
                    update_channel: None,
                    update_branch: None,
                    update_check_on_startup: None,
                    update_allow_unprotected: None,
                    update_github_token: None,
                    ..Settings::default()
                },
                None,
            )
            .unwrap();
        assert_eq!(
            preserved.effective_update_mode(),
            crate::settings::UpdateMode::Branch
        );
        assert_eq!(
            preserved.update_channel,
            Some(crate::settings::UpdateChannel::Prerelease)
        );
        assert_eq!(preserved.effective_update_branch(), "feature/test");
        assert!(preserved.update_check_on_startup_enabled());
        assert!(preserved.update_allow_unprotected_enabled());
        assert_eq!(preserved.update_github_token.as_deref(), Some("ghp_token"));

        // An empty token explicitly clears it; an invalid branch is refused.
        let cleared = backend
            .set_settings(
                Settings {
                    update_github_token: Some(String::new()),
                    ..preserved.clone()
                },
                None,
            )
            .unwrap();
        assert_eq!(cleared.update_github_token, None);

        let err = backend
            .set_settings(
                Settings {
                    update_branch: Some("--upload-pack=bad".into()),
                    ..cleared
                },
                None,
            )
            .unwrap_err();
        assert!(err.to_string().contains("invalid git branch"), "{err}");
    }

    #[test]
    fn syzygy_folder_and_extra_uci_options_are_validated_reported_and_invalidate_cache_key() {
        use openply_engine::options::{EngineCapabilities, SyzygyFolderStatus};

        let dir = tempfile::tempdir().unwrap();
        let engine_state = Arc::new(EngineState::new());
        let engine_path = dir.path().join("fake-stockfish.exe");
        let mut caps = EngineCapabilities::default();
        caps.record_uci_option("SyzygyPath", "string", Some("<empty>"), None, None, &[]);
        caps.record_uci_option(
            "SyzygyProbeDepth",
            "spin",
            Some("1"),
            Some(1),
            Some(100),
            &[],
        );
        caps.record_uci_option("Syzygy50MoveRule", "check", Some("true"), None, None, &[]);
        caps.record_uci_option(
            "Analysis Contempt",
            "combo",
            Some("Both"),
            None,
            None,
            &["Off".into(), "White".into(), "Black".into(), "Both".into()],
        );
        engine_state.set_discovered(vec![openply_engine::discover::DiscoveredCandidate {
            candidate: Candidate {
                path: engine_path.clone(),
                name: "Fake Stockfish".into(),
            },
            capabilities: caps,
        }]);

        let backend = Backend::open(
            &dir.path().join("openply.sqlite"),
            engine_state.clone(),
            Box::new(IdleRunner),
            2,
            32,
            Arc::new(Silent),
        )
        .unwrap();

        let status = backend.engine_status();
        assert!(status.engine.syzygy_supported);
        assert_eq!(status.engine.syzygy_status, SyzygyFolderStatus::Unset);
        assert_eq!(status.engine.uci_options.len(), 3);

        // Relative path and file path are rejected for Syzygy.
        let mut bad = backend.get_settings();
        bad.engine_syzygy_path = Some("relative/syzygy".into());
        assert!(backend.set_settings(bad, None).is_err());

        // Missing folder is accepted and clearly reported as Missing.
        let tb_dir = dir.path().join("syzygy");
        let mut s = backend.get_settings();
        s.engine_syzygy_path = Some(tb_dir.to_string_lossy().into_owned());
        backend.set_settings(s, None).unwrap();
        assert_eq!(
            backend.engine_status().engine.syzygy_status,
            SyzygyFolderStatus::Missing
        );

        // Empty folder is reported as Empty; adding tablebase files makes it Ready.
        std::fs::create_dir(&tb_dir).unwrap();
        assert_eq!(
            backend.engine_status().engine.syzygy_status,
            SyzygyFolderStatus::Empty
        );
        std::fs::write(tb_dir.join("KQvK.rtbw"), b"wdl").unwrap();
        assert_eq!(
            backend.engine_status().engine.syzygy_status,
            SyzygyFolderStatus::Ready {
                wdl_files: 1,
                dtz_files: 0,
            }
        );

        // Dangerous or unoffered UCI options are rejected.
        for forbidden in ["Debug Log File", "EvalFile", "BookFile", "Move Overhead"] {
            let mut bad_opt = backend.get_settings();
            bad_opt
                .engine_uci_options
                .insert(forbidden.into(), "10".into());
            assert!(
                backend.set_settings(bad_opt, None).is_err(),
                "{forbidden} must be rejected"
            );
        }

        // Out-of-range spin and invalid combo are rejected.
        let mut bad_range = backend.get_settings();
        bad_range
            .engine_uci_options
            .insert("SyzygyProbeDepth".into(), "101".into());
        assert!(backend.set_settings(bad_range, None).is_err());

        // Seed a cached profile key, then change a valid option and verify cache key is cleared.
        backend
            .queue()
            .local_cache()
            .set_profile_key(Some(&engine_path), "stockfish:18:base".into());
        assert!(
            backend
                .queue()
                .local_cache()
                .cached_profile_key(Some(&engine_path))
                .is_some()
        );

        let mut valid = backend.get_settings();
        valid
            .engine_uci_options
            .insert("SyzygyProbeDepth".into(), "6".into());
        valid
            .engine_uci_options
            .insert("Syzygy50MoveRule".into(), "true".into()); // default -> normalized out
        valid
            .engine_uci_options
            .insert("Analysis Contempt".into(), "white".into());
        let saved = backend.set_settings(valid, None).unwrap();
        assert_eq!(
            saved
                .engine_uci_options
                .get("SyzygyProbeDepth")
                .map(String::as_str),
            Some("6")
        );
        assert_eq!(saved.engine_uci_options.get("Syzygy50MoveRule"), None);
        assert_eq!(
            saved
                .engine_uci_options
                .get("Analysis Contempt")
                .map(String::as_str),
            Some("White")
        );
        assert_eq!(
            backend
                .queue()
                .local_cache()
                .cached_profile_key(Some(&engine_path)),
            None,
            "changing engine options must clear cached profile keys"
        );
    }
}
