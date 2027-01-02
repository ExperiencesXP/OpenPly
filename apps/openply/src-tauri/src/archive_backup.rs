//! Backup and restore of the whole archive (Settings → Backup).
//!
//! A backup is a consistent single-file copy of `openply.sqlite`, made while OpenPly runs. A
//! restore never swaps files under an open archive: the chosen backup is checked and copied next
//! to the archive as `openply.sqlite.restore`, and the next start applies it before anything opens
//! the archive, after saving the current archive as a safety copy in the same folder. The outcome
//! is kept in `restore-result.json` until the user dismisses it in Settings.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use openply_core::CoreError;
use openply_core::archive::Archive;
use openply_core::backup::{self, BACKUP_PREFERENCES_KEY, BackupInfo, UpgradeCopy};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::commands::KEY_AUTO_SYNC;
use crate::error::AppError;
use crate::settings::{self, Settings};

const RESULT_FILE: &str = "restore-result.json";
/// The names of the upgrade copies the user has been told about.
const NOTICED_FILE: &str = "upgrade-copies-noticed.json";
/// Preferences a restore from the backup will apply, written after the user has chosen.
const RESTORE_PREFERENCES_FILE: &str = "restore-preferences.json";
/// Webview preferences a restore brought back, read once by the interface at the next start.
const RESTORED_WEB_PREFERENCES_FILE: &str = "restored-web-preferences.json";

const PREFERENCES_VERSION: u32 = 1;

/// A setting field as serialized on the wire, the archive key it is stored under, and how a
/// backup treats it. Anything not listed here fails the tests in this module until classified.
#[derive(Debug, Clone, Copy)]
struct SettingField {
    field: &'static str,
    key: &'static str,
}

/// Portable preferences: safe to carry to another computer and allowed in a backup's preference
/// block. Keep this an allow-list; secret, machine-specific and server-address fields never enter.
const PORTABLE_SETTINGS: &[SettingField] = &[
    SettingField {
        field: "analysis_depth",
        key: settings::KEY_ANALYSIS_DEPTH,
    },
    SettingField {
        field: "arrows",
        key: settings::KEY_ARROWS,
    },
    SettingField {
        field: "arrow_style",
        key: settings::KEY_ARROW_STYLE,
    },
    SettingField {
        field: "board_theme",
        key: settings::KEY_BOARD_THEME,
    },
    SettingField {
        field: "piece_set",
        key: settings::KEY_PIECE_SET,
    },
    SettingField {
        field: "move_sounds",
        key: settings::KEY_MOVE_SOUNDS,
    },
    SettingField {
        field: "sound_volume",
        key: settings::KEY_SOUND_VOLUME,
    },
    SettingField {
        field: "show_class_on_board",
        key: settings::KEY_SHOW_CLASS_ON_BOARD,
    },
    SettingField {
        field: "highlight_key_moves_for",
        key: settings::KEY_HIGHLIGHT_KEY_MOVES_FOR,
    },
    SettingField {
        field: "pause_on_move_types",
        key: settings::KEY_PAUSE_ON_MOVE_TYPES,
    },
    SettingField {
        field: "show_time_per_move",
        key: settings::KEY_SHOW_TIME_PER_MOVE,
    },
    SettingField {
        field: "review_layout",
        key: settings::KEY_REVIEW_LAYOUT,
    },
    SettingField {
        field: "analysis_layout",
        key: settings::KEY_ANALYSIS_LAYOUT,
    },
    SettingField {
        field: "eval_bar_location",
        key: settings::KEY_EVAL_BAR_LOCATION,
    },
    SettingField {
        field: "coach_avatar",
        key: settings::KEY_COACH_AVATAR,
    },
    SettingField {
        field: "coach_addressing",
        key: settings::KEY_COACH_ADDRESSING,
    },
    SettingField {
        field: "coach_persona",
        key: settings::KEY_COACH_PERSONA,
    },
    SettingField {
        field: "coach_detail",
        key: settings::KEY_COACH_DETAIL,
    },
    SettingField {
        field: "game_owner_scope",
        key: settings::KEY_GAME_OWNER_SCOPE,
    },
    SettingField {
        field: "voice",
        key: settings::KEY_VOICE,
    },
    SettingField {
        field: "voice_skip_better",
        key: settings::KEY_VOICE_SKIP_BETTER,
    },
    SettingField {
        field: "voice_options",
        key: settings::KEY_VOICE_OPTIONS,
    },
    SettingField {
        field: "theme",
        key: settings::KEY_THEME,
    },
    SettingField {
        field: "accuracy_method",
        key: settings::KEY_ACCURACY_METHOD,
    },
    SettingField {
        field: "turning_point_layer",
        key: settings::KEY_TURNING_POINT_LAYER,
    },
    SettingField {
        field: "risky_layer",
        key: settings::KEY_RISKY_LAYER,
    },
    SettingField {
        field: "class_labels",
        key: settings::KEY_CLASS_LABELS,
    },
    SettingField {
        field: "queue_on_pause",
        key: settings::KEY_QUEUE_ON_PAUSE,
    },
    SettingField {
        field: "queue_prioritise_paused",
        key: settings::KEY_QUEUE_PRIORITISE_PAUSED,
    },
    SettingField {
        field: "queue_on_open",
        key: settings::KEY_QUEUE_ON_OPEN,
    },
    SettingField {
        field: "queue_on_start",
        key: settings::KEY_QUEUE_ON_START,
    },
    SettingField {
        field: "missed_puzzle_delay",
        key: settings::KEY_MISSED_PUZZLE_DELAY,
    },
    SettingField {
        field: "engine_depths",
        key: settings::KEY_ENGINE_DEPTHS,
    },
    SettingField {
        field: "analysis_limit_mode",
        key: settings::KEY_ANALYSIS_LIMIT_MODE,
    },
    SettingField {
        field: "engine_time_limits",
        key: settings::KEY_ENGINE_TIME_LIMITS,
    },
    SettingField {
        field: "infinite_review",
        key: settings::KEY_INFINITE_REVIEW,
    },
    SettingField {
        field: "engine_threads",
        key: settings::KEY_ENGINE_THREADS,
    },
    SettingField {
        field: "engine_uci_options",
        key: settings::KEY_ENGINE_UCI_OPTIONS,
    },
    SettingField {
        field: "sealed_live",
        key: settings::KEY_SEALED_LIVE,
    },
    SettingField {
        field: "cloud_evals",
        key: settings::KEY_CLOUD_EVALS,
    },
    SettingField {
        field: "cloud_cdb_evals",
        key: settings::KEY_CDB_EVALS,
    },
    SettingField {
        field: "cloud_import_evals",
        key: settings::KEY_CLOUD_IMPORT_EVALS,
    },
    SettingField {
        field: "opening_wikibooks",
        key: settings::KEY_OPENING_WIKIBOOKS,
    },
    SettingField {
        field: "boundary_margin_pct",
        key: settings::KEY_BOUNDARY_MARGIN,
    },
    SettingField {
        field: "update_mode",
        key: settings::KEY_UPDATE_MODE,
    },
    SettingField {
        field: "update_channel",
        key: settings::KEY_UPDATE_CHANNEL,
    },
    SettingField {
        field: "update_branch",
        key: settings::KEY_UPDATE_BRANCH,
    },
    SettingField {
        field: "update_check_on_startup",
        key: settings::KEY_UPDATE_CHECK_ON_STARTUP,
    },
    SettingField {
        field: "coach_ai_provider",
        key: settings::KEY_COACH_AI_PROVIDER,
    },
    SettingField {
        field: "coach_ai_ollama_model",
        key: settings::KEY_COACH_AI_OLLAMA_MODEL,
    },
    SettingField {
        field: "coach_ai_model",
        key: settings::KEY_COACH_AI_MODEL,
    },
    SettingField {
        field: "coach_ai_ollama_pinned",
        key: settings::KEY_COACH_AI_OLLAMA_PINNED,
    },
    SettingField {
        field: "coach_ai_pinned",
        key: settings::KEY_COACH_AI_PINNED,
    },
    SettingField {
        field: "coach_ai_rewrite_notes",
        key: settings::KEY_COACH_AI_REWRITE_NOTES,
    },
    SettingField {
        field: "coach_ai_separate",
        key: settings::KEY_COACH_AI_SEPARATE,
    },
    SettingField {
        field: "coach_ai_reasoning",
        key: settings::KEY_COACH_AI_REASONING,
    },
    SettingField {
        field: "coach_ai_translate_openings",
        key: settings::KEY_COACH_AI_TRANSLATE_OPENINGS,
    },
    SettingField {
        field: "coach_ai_translate_model",
        key: settings::KEY_COACH_AI_TRANSLATE_MODEL,
    },
    SettingField {
        field: "coach_ai_translate_language",
        key: settings::KEY_COACH_AI_TRANSLATE_LANGUAGE,
    },
];

/// Paths, folders, server addresses and the consent to build unprotected branches belong to one
/// computer. Never carried over; a restore keeps what this computer has.
const MACHINE_SETTINGS: &[SettingField] = &[
    SettingField {
        field: "update_allow_unprotected",
        key: settings::KEY_UPDATE_ALLOW_UNPROTECTED,
    },
    SettingField {
        field: "engine_path",
        key: settings::KEY_ENGINE_PATH,
    },
    SettingField {
        field: "engine_compare_path",
        key: settings::KEY_ENGINE_COMPARE_PATH,
    },
    SettingField {
        field: "engine_syzygy_path",
        key: settings::KEY_ENGINE_SYZYGY_PATH,
    },
    SettingField {
        field: "update_build_dir",
        key: settings::KEY_UPDATE_BUILD_DIR,
    },
    SettingField {
        field: "coach_ai_ollama_url",
        key: settings::KEY_COACH_AI_OLLAMA_URL,
    },
    SettingField {
        field: "coach_ai_base_url",
        key: settings::KEY_COACH_AI_BASE_URL,
    },
];

/// Preferences that make OpenPly contact another computer, or analyse during a game, while they are
/// on. Restoring them never turns one on that is off on this computer.
const CONSENT_SWITCHES: &[&str] = &[
    settings::KEY_SEALED_LIVE,
    settings::KEY_CLOUD_EVALS,
    settings::KEY_CDB_EVALS,
    settings::KEY_CLOUD_IMPORT_EVALS,
    settings::KEY_OPENING_WIKIBOOKS,
    settings::KEY_UPDATE_CHECK_ON_STARTUP,
    settings::KEY_COACH_AI_REWRITE_NOTES,
    settings::KEY_COACH_AI_TRANSLATE_OPENINGS,
];

/// Secrets live in the system keychain and never enter a backup or its preference block.
const SECRET_SETTINGS: &[SettingField] = &[
    SettingField {
        field: "coach_ai_api_key",
        key: settings::KEY_COACH_AI_API_KEY,
    },
    SettingField {
        field: "update_github_token",
        key: settings::KEY_UPDATE_GITHUB_TOKEN,
    },
    SettingField {
        field: "lichess_explorer_token",
        key: settings::KEY_LICHESS_EXPLORER_TOKEN,
    },
    SettingField {
        field: "lichess_sync_token",
        key: settings::KEY_LICHESS_SYNC_TOKEN,
    },
];

/// Runtime-only fields of `Settings`, never stored in the archive.
#[cfg(test)]
const RUNTIME_FIELDS: &[&str] = &["coach_ai_key_mismatch"];

/// Non-`Settings` rows that are machine paths or backup metadata, never carried in an archive copy.
const EXTRA_SCRUB_KEYS: &[&str] = &["import.watched_folder", BACKUP_PREFERENCES_KEY];

const WEB_BOOL_KEYS: &[&str] = &[
    "library_spoiler_free",
    "analysis_opening_collapsed",
    "coach_deeper_pinned",
    "coach_model_hint_seen",
    "today_coach",
    "interface_tips",
    "puzzle_sounds",
];
const WEB_MODEL_KEYS: &[&str] = &[
    "coach_model_review",
    "coach_model_analysis",
    "coach_model_insights",
];
const WEB_LANGUAGES: &[&str] = &["auto", "en", "es", "de"];
const WEB_MISTAKE_TARGETS: &[&str] = &["improve", "good", "excellent"];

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
    /// `Some(true)` applied the backup's preferences, `Some(false)` kept the current ones,
    /// `None` for an older backup without a separate preference block.
    #[serde(default)]
    pub preferences: Option<bool>,
    /// The backup named an engine program this computer does not use; it was left out.
    #[serde(default)]
    pub engine_choice_needed: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BackupStatus {
    /// The backup that the next start will restore.
    pub restore_pending: Option<BackupInfo>,
    /// Whether a pending restore with preferences will use them (`false`: keep the current ones).
    pub restore_preferences: Option<bool>,
    pub last_restore: Option<RestoreResult>,
    /// Copies kept before an upgrade, newest first. The app or the link host may have made them.
    pub upgrade_copies: Vec<UpgradeCopy>,
    /// The newest of them, until the user has been told about it.
    pub upgrade_notice: Option<UpgradeCopy>,
}

/// What a backup carries for preferences, stored as JSON under [`BACKUP_PREFERENCES_KEY`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct PreferencesSnapshot {
    #[serde(default)]
    version: u32,
    #[serde(default)]
    included: bool,
    #[serde(default)]
    settings: Map<String, Value>,
    #[serde(default)]
    web: Map<String, Value>,
}

impl PreferencesSnapshot {
    fn new(settings: &Settings, include: bool, web: Option<&Value>) -> PreferencesSnapshot {
        if !include {
            return PreferencesSnapshot {
                version: PREFERENCES_VERSION,
                included: false,
                ..PreferencesSnapshot::default()
            };
        }
        let all = serde_json::to_value(settings).unwrap_or(Value::Null);
        let all = all.as_object();
        let mut portable = Map::new();
        for entry in PORTABLE_SETTINGS {
            if let Some(value) = all.and_then(|object| object.get(entry.field)) {
                portable.insert(entry.key.to_string(), value.clone());
            }
        }
        PreferencesSnapshot {
            version: PREFERENCES_VERSION,
            included: true,
            settings: portable,
            web: clean_web_preferences(web),
        }
    }
}

/// Only known webview preferences with a valid value; anything else is dropped.
fn clean_web_preferences(raw: Option<&Value>) -> Map<String, Value> {
    let mut out = Map::new();
    let Some(object) = raw.and_then(Value::as_object) else {
        return out;
    };
    for key in WEB_BOOL_KEYS {
        if let Some(value) = object.get(*key).and_then(Value::as_bool) {
            out.insert((*key).to_string(), Value::Bool(value));
        }
    }
    if let Some(language) = object
        .get("language")
        .and_then(Value::as_str)
        .filter(|language| WEB_LANGUAGES.contains(language))
    {
        out.insert("language".to_string(), Value::String(language.to_string()));
    }
    if let Some(target) = object
        .get("mistake_drill_target")
        .and_then(Value::as_str)
        .filter(|target| WEB_MISTAKE_TARGETS.contains(target))
    {
        out.insert(
            "mistake_drill_target".to_string(),
            Value::String(target.to_string()),
        );
    }
    for key in WEB_MODEL_KEYS {
        if let Some(model) = object
            .get(*key)
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|model| {
                !model.is_empty() && model.len() <= 200 && !model.chars().any(char::is_control)
            })
        {
            out.insert((*key).to_string(), Value::String(model.to_string()));
        }
    }
    out
}

fn setting_keys() -> impl Iterator<Item = &'static str> {
    PORTABLE_SETTINGS
        .iter()
        .chain(MACHINE_SETTINGS)
        .chain(SECRET_SETTINGS)
        .map(|entry| entry.key)
        .chain(EXTRA_SCRUB_KEYS.iter().copied())
}

fn backed_setting_keys() -> Vec<&'static str> {
    setting_keys()
        .filter(|key| *key != BACKUP_PREFERENCES_KEY)
        .collect()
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

fn choice_path(archive: &Path) -> PathBuf {
    archive.with_file_name(RESTORE_PREFERENCES_FILE)
}

fn restored_web_path(archive: &Path) -> PathBuf {
    archive.with_file_name(RESTORED_WEB_PREFERENCES_FILE)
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
    remove_if_present(&attempted_path(archive))?;
    remove_if_present(&choice_path(archive))
}

fn result_path(archive: &Path) -> PathBuf {
    archive.with_file_name(RESULT_FILE)
}

#[derive(Debug, Serialize, Deserialize)]
struct PreferenceChoice {
    use_preferences: bool,
}

fn read_restore_choice(archive: &Path) -> Option<bool> {
    std::fs::read(choice_path(archive))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<PreferenceChoice>(&bytes).ok())
        .map(|choice| choice.use_preferences)
}

/// Record whether a pending restore should use the preferences in the backup.
pub fn set_restore_preferences(archive: &Path, use_preferences: bool) -> Result<(), AppError> {
    if !staged_path(archive).is_file() {
        return Err(AppError::Invalid(
            "there is no staged restore to choose preferences for".to_string(),
        ));
    }
    let choice = PreferenceChoice { use_preferences };
    let bytes =
        serde_json::to_vec(&choice).map_err(|error| AppError::Settings(error.to_string()))?;
    std::fs::write(choice_path(archive), bytes)?;
    Ok(())
}

/// The webview preferences brought back by a restore, once; the interface applies them at startup.
pub fn take_restored_web_preferences(archive: &Path) -> Option<Value> {
    let path = restored_web_path(archive);
    let bytes = std::fs::read(&path).ok();
    let _ = remove_if_present(&path);
    bytes.and_then(|bytes| serde_json::from_slice(&bytes).ok())
}

fn backup_error(error: CoreError) -> AppError {
    match error {
        CoreError::NotFound(path) => AppError::Invalid(format!("{path} does not exist")),
        CoreError::Invalid(reason) => AppError::Invalid(reason),
        other => AppError::Archive(other.to_string()),
    }
}

/// Copy the archive to `dest`, replacing a file the user chose to overwrite only once the copy
/// is complete. Preferences are included and no secret or computer-specific setting is kept.
pub fn write_backup(archive: &Path, dest: &Path) -> Result<BackupSaved, AppError> {
    write_backup_with(archive, dest, true, None)
}

/// Copy the archive to `dest`, optionally storing an allow-listed preferences snapshot and the
/// webview preferences `web_preferences` (validated here). Secret settings, machine paths and
/// server addresses are scrubbed from the copy even when preferences are not included.
pub fn write_backup_with(
    archive: &Path,
    dest: &Path,
    include_preferences: bool,
    web_preferences: Option<&Value>,
) -> Result<BackupSaved, AppError> {
    if same_file(archive, dest) {
        return Err(AppError::Invalid(
            "choose a different file: that is the archive OpenPly is using".to_string(),
        ));
    }
    // Nothing reaches `dest` before the copy is clean, so a failure cannot leave secrets there or
    // cost the user the backup they had.
    let folder = dest
        .parent()
        .filter(|folder| !folder.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let partial = tempfile::Builder::new()
        .prefix(".openply-backup-")
        .suffix(".partial")
        .tempfile_in(folder)?
        .into_temp_path();
    backup::copy_database(archive, &partial).map_err(backup_error)?;
    let settings = {
        let copy = Archive::open_read_only(&partial, 0)
            .map_err(|error| AppError::Archive(error.to_string()))?;
        Settings::load(&copy)
    };
    let snapshot = PreferencesSnapshot::new(&settings, include_preferences, web_preferences);
    let json =
        serde_json::to_string(&snapshot).map_err(|error| AppError::Settings(error.to_string()))?;
    sanitize_backup(&partial, &json)?;
    partial.persist(dest).map_err(|error| error.error)?;
    Ok(BackupSaved {
        path: dest.display().to_string(),
        bytes: std::fs::metadata(dest)?.len(),
    })
}

fn sql_error(error: rusqlite::Error) -> AppError {
    AppError::Archive(error.to_string())
}

fn placeholders(count: usize) -> String {
    std::iter::repeat_n("?", count)
        .collect::<Vec<_>>()
        .join(", ")
}

/// Remove every preference, secret and machine-specific row from the backup copy, put the
/// preference snapshot back, and rebuild the file so scrubbed values do not linger in free pages.
fn sanitize_backup(path: &Path, snapshot: &str) -> Result<(), AppError> {
    let mut conn = Connection::open(path).map_err(sql_error)?;
    conn.execute_batch("PRAGMA secure_delete = ON")
        .map_err(sql_error)?;
    {
        let tx = conn.transaction().map_err(sql_error)?;
        let keys: Vec<&str> = setting_keys().collect();
        let sql = format!(
            "DELETE FROM settings WHERE key IN ({})",
            placeholders(keys.len())
        );
        tx.execute(&sql, rusqlite::params_from_iter(keys.iter()))
            .map_err(sql_error)?;
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![BACKUP_PREFERENCES_KEY, snapshot],
        )
        .map_err(sql_error)?;
        tx.commit().map_err(sql_error)?;
    }
    conn.execute_batch("VACUUM; PRAGMA journal_mode = DELETE;")
        .map_err(sql_error)?;
    conn.execute_batch("PRAGMA secure_delete = OFF")
        .map_err(sql_error)?;
    Ok(())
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
    remove_if_present(&choice_path(archive))?;
    backup::copy_replacing(source, &staged).map_err(backup_error)?;
    Ok(info)
}

/// Forget a staged restore.
pub fn cancel_restore(archive: &Path) -> Result<(), AppError> {
    remove_if_present(&choice_path(archive))?;
    match std::fs::remove_file(staged_path(archive)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

pub fn status(archive: &Path) -> BackupStatus {
    let staged = staged_path(archive);
    let upgrade_copies = backup::upgrade_copies(archive);
    let noticed = noticed_copies(archive);
    let pending = staged.is_file() && !attempted_path(archive).try_exists().unwrap_or(true);
    BackupStatus {
        upgrade_notice: upgrade_copies
            .first()
            .filter(|copy| !noticed.contains(&copy.name))
            .cloned(),
        upgrade_copies,
        restore_pending: pending
            .then(|| backup::inspect_backup(&staged).ok())
            .flatten(),
        restore_preferences: pending.then(|| read_restore_choice(archive)).flatten(),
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
            preferences: None,
            engine_choice_needed: false,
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
        Ok(applied) => {
            if let Err(error) = cleanup(&applying) {
                tracing::warn!(%error, "could not remove the consumed backup");
            }
            tracing::info!(
                games = applied.info.games,
                "restored the archive from a backup"
            );
            RestoreResult {
                ok: true,
                at_ms: now_ms,
                games: Some(applied.info.games),
                safety_copy: safety_copy.map(|p| p.display().to_string()),
                error: None,
                preferences: applied.preferences,
                engine_choice_needed: applied.engine_choice_needed,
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
                preferences: None,
                engine_choice_needed: false,
            }
        }
    };
    record_result(archive, &result);
    if !staged.try_exists().unwrap_or(true) && !applying.try_exists().unwrap_or(true) {
        let _ = std::fs::remove_file(&attempted);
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

struct AppliedRestore {
    info: BackupInfo,
    preferences: Option<bool>,
    engine_choice_needed: bool,
}

/// A backup with the preference marker row: either older archives (no row) or a new backup whose
/// preference block may be damaged.
enum BackupPreferences {
    Legacy,
    New(PreferencesSnapshot),
}

fn read_backup_preferences(conn: &Connection) -> BackupPreferences {
    let present: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM settings WHERE key = ?1",
            params![BACKUP_PREFERENCES_KEY],
            |row| row.get(0),
        )
        .unwrap_or(0);
    if present == 0 {
        return BackupPreferences::Legacy;
    }
    let raw: Option<String> = conn
        .query_row(
            "SELECT value FROM settings WHERE key = ?1",
            params![BACKUP_PREFERENCES_KEY],
            |row| row.get(0),
        )
        .optional()
        .ok()
        .flatten();
    BackupPreferences::New(
        raw.and_then(|raw| serde_json::from_str::<PreferencesSnapshot>(&raw).ok())
            .unwrap_or_default(),
    )
}

/// Preference rows of the archive being replaced, kept unchanged when the restore keeps them.
fn capture_settings(archive: &Path) -> BTreeMap<String, String> {
    let mut rows = BTreeMap::new();
    if !archive.is_file() {
        return rows;
    }
    let Ok(conn) = Connection::open(archive) else {
        return rows;
    };
    let keys = backed_setting_keys();
    let sql = format!(
        "SELECT key, value FROM settings WHERE key IN ({})",
        placeholders(keys.len())
    );
    let Ok(mut statement) = conn.prepare(&sql) else {
        return rows;
    };
    let Ok(found) = statement.query_map(rusqlite::params_from_iter(keys.iter()), |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    }) else {
        return rows;
    };
    for row in found.flatten() {
        rows.insert(row.0, row.1);
    }
    rows
}

fn delete_keys(conn: &Connection, keys: &[&str]) -> Result<(), AppError> {
    let sql = format!(
        "DELETE FROM settings WHERE key IN ({})",
        placeholders(keys.len())
    );
    conn.execute(&sql, rusqlite::params_from_iter(keys.iter()))
        .map_err(sql_error)?;
    Ok(())
}

fn insert_settings(conn: &Connection, rows: &BTreeMap<String, String>) -> Result<(), AppError> {
    for (key, value) in rows {
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )
        .map_err(sql_error)?;
    }
    Ok(())
}

/// Write the allow-listed values of `snapshot`, each checked against today's `Settings`. Unknown
/// keys are ignored and a damaged value is left out, so it falls back to its default.
fn apply_snapshot_settings(
    conn: &Connection,
    snapshot: &PreferencesSnapshot,
) -> Result<(), AppError> {
    let defaults = serde_json::to_value(Settings::default())
        .map_err(|error| AppError::Settings(error.to_string()))?;
    let default_object = defaults.as_object().cloned().unwrap_or_default();
    for entry in PORTABLE_SETTINGS {
        let Some(value) = snapshot.settings.get(entry.key) else {
            continue;
        };
        let mut candidate = default_object.clone();
        candidate.insert(entry.field.to_string(), value.clone());
        let Ok(parsed) = serde_json::from_value::<Settings>(Value::Object(candidate)) else {
            continue;
        };
        let Ok(serialized) = serde_json::to_value(&parsed) else {
            continue;
        };
        let Some(canonical) = serialized.get(entry.field) else {
            continue;
        };
        conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![
                entry.key,
                serde_json::to_string(canonical)
                    .map_err(|error| AppError::Settings(error.to_string()))?
            ],
        )
        .map_err(sql_error)?;
    }
    Ok(())
}

/// Leave out the engine programs an older backup names, unless this computer already uses the same
/// one: a file from elsewhere must not decide which program runs. True when one was left out.
fn drop_foreign_engine_paths(
    conn: &Connection,
    current: &BTreeMap<String, String>,
) -> Result<bool, AppError> {
    let mut dropped = false;
    for key in [settings::KEY_ENGINE_PATH, settings::KEY_ENGINE_COMPARE_PATH] {
        let stored: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![key],
                |row| row.get(0),
            )
            .optional()
            .map_err(sql_error)?;
        let Some(stored) = stored.filter(|stored| current.get(key) != Some(stored)) else {
            continue;
        };
        delete_keys(conn, &[key])?;
        dropped |= serde_json::from_str::<Value>(&stored)
            .ok()
            .and_then(|value| value.as_str().map(|path| !path.trim().is_empty()))
            .unwrap_or(false);
    }
    Ok(dropped)
}

fn write_restored_web_preferences(archive: &Path, web: &Map<String, Value>) {
    let path = restored_web_path(archive);
    if let Err(error) = std::fs::write(
        &path,
        serde_json::to_vec(&Value::Object(web.clone())).unwrap_or_default(),
    ) {
        tracing::warn!(%error, "could not keep restored webview preferences");
    }
}

/// Online features that are on in an archive but are no row of [`Settings`]: they travel with every
/// backup, with or without preferences.
#[derive(Debug, Default)]
struct OnlineFeatures {
    /// Linked accounts that sync by themselves, as stored under [`KEY_AUTO_SYNC`].
    auto_sync: BTreeMap<String, u32>,
    tablebase: bool,
}

const TABLEBASE_ON: &str = "SELECT EXISTS (SELECT 1 FROM practice_settings WHERE key = 'tablebase.enabled' AND value = 'true')";

impl OnlineFeatures {
    /// What cannot be read counts as off.
    fn read(conn: &Connection) -> OnlineFeatures {
        let auto_sync: Option<String> = conn
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![KEY_AUTO_SYNC],
                |row| row.get(0),
            )
            .ok();
        OnlineFeatures {
            auto_sync: auto_sync
                .and_then(|raw| serde_json::from_str(&raw).ok())
                .unwrap_or_default(),
            // An archive without the practice tables never had it on.
            tablebase: conn
                .query_row(TABLEBASE_ON, [], |row| row.get(0))
                .unwrap_or(false),
        }
    }

    fn of_archive(archive: &Path) -> OnlineFeatures {
        if !archive.is_file() {
            return OnlineFeatures::default();
        }
        Connection::open(archive)
            .map(|conn| OnlineFeatures::read(&conn))
            .unwrap_or_default()
    }
}

/// Going online, and analysis during games with its Fair Play acknowledgement, is agreed to on each
/// computer. A backup cannot bring that along: what is off here stays off.
fn keep_consent(
    conn: &Connection,
    current: &BTreeMap<String, String>,
    online: &OnlineFeatures,
) -> Result<(), AppError> {
    for key in CONSENT_SWITCHES {
        if current.get(*key).is_none_or(|value| value.trim() != "true") {
            conn.execute(
                "DELETE FROM settings WHERE key = ?1 AND value <> 'false'",
                params![key],
            )
            .map_err(sql_error)?;
        }
    }

    // The Coach AI may stay off, or stay the one chosen here.
    let provider = settings::KEY_COACH_AI_PROVIDER;
    let off = serde_json::to_string(&settings::CoachAiProvider::Off)
        .map_err(|error| AppError::Settings(error.to_string()))?;
    let here = current.get(provider).unwrap_or(&off);
    conn.execute(
        "UPDATE settings SET value = ?2 WHERE key = ?1 AND value NOT IN (?2, ?3)",
        params![provider, here, off],
    )
    .map_err(sql_error)?;

    let restored = OnlineFeatures::read(conn);
    let auto_sync: BTreeMap<String, u32> = restored
        .auto_sync
        .into_iter()
        .filter(|(account, _)| online.auto_sync.contains_key(account))
        .collect();
    conn.execute(
        "UPDATE settings SET value = ?2 WHERE key = ?1",
        params![
            KEY_AUTO_SYNC,
            serde_json::to_string(&auto_sync)
                .map_err(|error| AppError::Settings(error.to_string()))?
        ],
    )
    .map_err(sql_error)?;
    if restored.tablebase && !online.tablebase {
        conn.execute(
            "DELETE FROM practice_settings WHERE key = 'tablebase.enabled'",
            [],
        )
        .map_err(sql_error)?;
    }
    Ok(())
}

/// What [`prepare_preferences`] decided, for the result shown in Settings.
struct PreparedPreferences {
    used: Option<bool>,
    engine_choice_needed: bool,
    /// Webview preferences to hand to the interface once the archive is in place.
    web: Option<Map<String, Value>>,
}

/// Put the preferences the restored archive should have into the staged copy, before it replaces
/// anything, so a failure here leaves the archive as it was. New backups carry a marker row even
/// when preferences were left out; older backups have none and are restored as they were.
fn prepare_preferences(
    staged: &Path,
    current: &BTreeMap<String, String>,
    online: &OnlineFeatures,
    use_backup_preferences: bool,
) -> Result<PreparedPreferences, AppError> {
    let mut conn = Connection::open(staged).map_err(sql_error)?;
    let tx = conn.transaction().map_err(sql_error)?;
    let prepared = match read_backup_preferences(&tx) {
        BackupPreferences::Legacy => PreparedPreferences {
            used: None,
            engine_choice_needed: drop_foreign_engine_paths(&tx, current)?,
            web: None,
        },
        BackupPreferences::New(snapshot) => {
            delete_keys(&tx, &backed_setting_keys())?;
            delete_keys(&tx, &[BACKUP_PREFERENCES_KEY])?;
            let used = snapshot.included && use_backup_preferences;
            let kept: BTreeMap<String, String> = current
                .iter()
                .filter(|(key, _)| {
                    // Secrets, paths and addresses always stay those of this computer.
                    !used || !PORTABLE_SETTINGS.iter().any(|entry| entry.key == **key)
                })
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect();
            insert_settings(&tx, &kept)?;
            if used {
                apply_snapshot_settings(&tx, &snapshot)?;
            }
            PreparedPreferences {
                used: Some(used),
                engine_choice_needed: false,
                web: used.then(|| clean_web_preferences(Some(&Value::Object(snapshot.web)))),
            }
        }
    };
    keep_consent(&tx, current, online)?;
    tx.commit().map_err(sql_error)?;
    Ok(prepared)
}

fn apply(
    archive: &Path,
    staged: &Path,
    now_ms: i64,
    safety_copy: &mut Option<PathBuf>,
) -> Result<AppliedRestore, AppError> {
    let current = capture_settings(archive);
    let use_backup_preferences = read_restore_choice(archive).unwrap_or(false);
    // Refuse a file that is no archive before writing to it.
    backup::inspect_backup(staged).map_err(backup_error)?;
    let online = OnlineFeatures::of_archive(archive);
    let prepared = prepare_preferences(staged, &current, &online, use_backup_preferences)?;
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
    for (file, error) in openply_core::position_index::remove_sidecar(archive) {
        tracing::warn!(path = %file.display(), %error, "could not remove the position index before a restore");
    }
    let info = backup::restore_backup(archive, staged).map_err(backup_error)?;
    if let Err(error) = remove_if_present(&restored_web_path(archive)) {
        tracing::warn!(%error, "could not remove an old restored preferences file");
    }
    if let Some(web) = &prepared.web {
        write_restored_web_preferences(archive, web);
    }
    if let Err(error) = remove_if_present(&choice_path(archive)) {
        tracing::warn!(%error, "could not remove the restore preference choice");
    }
    Ok(AppliedRestore {
        info,
        preferences: prepared.used,
        engine_choice_needed: prepared.engine_choice_needed,
    })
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
    use std::collections::BTreeSet;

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

    fn set_secret(settings: &mut Settings, key: &str, value: &str) {
        match key {
            settings::KEY_COACH_AI_API_KEY => settings.coach_ai_api_key = Some(value.to_string()),
            settings::KEY_UPDATE_GITHUB_TOKEN => {
                settings.update_github_token = Some(value.to_string())
            }
            settings::KEY_LICHESS_EXPLORER_TOKEN => {
                settings.lichess_explorer_token = Some(value.to_string())
            }
            settings::KEY_LICHESS_SYNC_TOKEN => {
                settings.lichess_sync_token = Some(value.to_string())
            }
            other => panic!("classify the new secret field {other} in this test"),
        }
    }

    fn secret_settings(settings: &mut Settings, marker: &str) {
        for key in crate::secrets::SECRET_KEYS {
            set_secret(settings, key, &format!("{marker}{key}"));
        }
    }

    fn custom_settings(marker: &str) -> Settings {
        let mut settings = Settings {
            theme: settings::ThemeName::Light,
            arrows: settings::ArrowMode::Off,
            show_class_on_board: false,
            update_check_on_startup: Some(true),
            update_allow_unprotected: Some(true),
            engine_path: Some(format!("C:/{marker}/stockfish.exe")),
            engine_compare_path: Some(format!("C:/{marker}/lc0.exe")),
            update_build_dir: Some(format!("C:/{marker}/build")),
            coach_ai_ollama_url: Some(format!("http://{marker}.local:11434")),
            coach_ai_base_url: Some(format!("https://{marker}.example/v1")),
            ..Settings::default()
        };
        secret_settings(&mut settings, marker);
        settings
    }

    fn snapshot_of(path: &Path) -> PreferencesSnapshot {
        let raw: String = Connection::open(path)
            .unwrap()
            .query_row(
                "SELECT value FROM settings WHERE key = ?1",
                params![BACKUP_PREFERENCES_KEY],
                |row| row.get(0),
            )
            .unwrap();
        serde_json::from_str(&raw).unwrap()
    }

    fn set_snapshot(path: &Path, value: &serde_json::Value) {
        Connection::open(path)
            .unwrap()
            .execute(
                "UPDATE settings SET value = ?1 WHERE key = ?2",
                params![value.to_string(), BACKUP_PREFERENCES_KEY],
            )
            .unwrap();
    }

    fn file_contains(path: &Path, text: &str) -> bool {
        String::from_utf8_lossy(&std::fs::read(path).unwrap()).contains(text)
    }

    #[test]
    fn every_setting_field_is_classified_and_secrets_or_machine_values_never_enter_a_backup() {
        // A new field in Settings fails here until it is put in the allow-list or excluded.
        let serialized = serde_json::to_value(Settings::default()).unwrap();
        let fields: BTreeSet<String> = serialized.as_object().unwrap().keys().cloned().collect();
        let classified: BTreeSet<String> = PORTABLE_SETTINGS
            .iter()
            .chain(MACHINE_SETTINGS)
            .chain(SECRET_SETTINGS)
            .map(|entry| entry.field.to_string())
            .chain(RUNTIME_FIELDS.iter().map(|field| (*field).to_string()))
            .collect();
        assert_eq!(fields, classified);

        // A secret added to secrets.rs fails here until this module treats it as a secret.
        for key in crate::secrets::SECRET_KEYS {
            assert!(
                SECRET_SETTINGS.iter().any(|entry| entry.key == key),
                "{key} must be classified as a secret"
            );
            assert!(!PORTABLE_SETTINGS.iter().any(|entry| entry.key == key));
            assert!(!MACHINE_SETTINGS.iter().any(|entry| entry.key == key));
        }

        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        let marker = "MACHINE_MARKER_42";
        let settings = custom_settings(marker);
        settings.save(&Archive::open(&archive).unwrap()).unwrap();
        Archive::open(&archive)
            .unwrap()
            .set_setting(
                "import.watched_folder",
                &json!({"watching": true, "folder": format!("C:/{marker}/games")}),
            )
            .unwrap();

        for include in [true, false] {
            let backup = dir.path().join(format!("backup-{include}.sqlite"));
            let web = json!({"language": "de", "library_spoiler_free": true});
            write_backup_with(&archive, &backup, include, Some(&web)).unwrap();
            let snapshot = snapshot_of(&backup);
            assert_eq!(snapshot.included, include);
            let copy = Archive::open(&backup).unwrap();
            let loaded = Settings::load(&copy);
            assert_eq!(
                loaded,
                Settings::default(),
                "no preference stays in the copy"
            );

            for key in crate::secrets::SECRET_KEYS {
                let secret = format!("{marker}{key}");
                assert!(!file_contains(&backup, &secret), "backup leaked {key}");
            }
            for forbidden in [
                format!("C:/{marker}/stockfish.exe"),
                format!("C:/{marker}/build"),
                format!("http://{marker}.local"),
                format!("https://{marker}.example"),
                format!("C:/{marker}/games"),
                "import.watched_folder".to_string(),
            ] {
                assert!(
                    !file_contains(&backup, &forbidden),
                    "backup leaked {forbidden}"
                );
            }
            for entry in SECRET_SETTINGS.iter().chain(MACHINE_SETTINGS) {
                assert!(
                    !snapshot.settings.contains_key(entry.key),
                    "{entry:?} in snapshot"
                );
                assert!(
                    copy.get_setting(entry.key)
                        .unwrap()
                        .is_none_or(|v| v.is_null()),
                    "{} kept in the archive copy",
                    entry.key
                );
            }
            if include {
                assert_eq!(snapshot.settings.get("theme"), Some(&json!("light")));
                assert_eq!(snapshot.web.get("language"), Some(&json!("de")));
                assert!(!snapshot.web.contains_key("unknown"));
            } else {
                assert!(snapshot.settings.is_empty());
                assert!(snapshot.web.is_empty());
            }
        }
    }

    #[test]
    fn a_backup_with_preferences_applies_them_only_when_the_user_chooses() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        let backup_source = custom_settings("BACKUP");
        backup_source
            .save(&Archive::open(&archive).unwrap())
            .unwrap();
        let web = json!({
            "language": "de",
            "library_spoiler_free": true,
            "today_coach": false,
            "interface_tips": false,
            "mistake_drill_target": "good",
            "coach_model_review": "model-x",
            "unknown": "ignored",
        });
        let backup = dir.path().join("backup.sqlite");
        write_backup_with(&archive, &backup, true, Some(&web)).unwrap();

        // The current archive has different preferences, secrets and an engine already chosen.
        Archive::open(&archive)
            .unwrap()
            .set_setting("test.marker", &json!(2))
            .unwrap();
        let mut current = Settings {
            theme: settings::ThemeName::Dark,
            arrows: settings::ArrowMode::Both,
            engine_path: Some("C:/current/stockfish.exe".into()),
            update_build_dir: Some("C:/current/build".into()),
            ..Settings::default()
        };
        secret_settings(&mut current, "CURRENT_");
        current.save(&Archive::open(&archive).unwrap()).unwrap();

        stage_restore(&archive, &backup).unwrap();
        assert_eq!(status(&archive).restore_preferences, None);
        set_restore_preferences(&archive, true).unwrap();
        assert_eq!(status(&archive).restore_preferences, Some(true));
        let result = apply_staged_restore(&archive, 1).unwrap();
        assert!(result.ok, "{result:?}");
        assert_eq!(result.preferences, Some(true));
        assert!(!result.engine_choice_needed);
        assert_eq!(marker(&archive), Some(json!(1)));

        let restored = Settings::load(&Archive::open(&archive).unwrap());
        assert_eq!(restored.theme, settings::ThemeName::Light);
        assert_eq!(restored.arrows, settings::ArrowMode::Off);
        assert!(!restored.show_class_on_board);
        // Machine paths, server addresses and secrets stay those of this computer.
        assert_eq!(
            restored.engine_path.as_deref(),
            Some("C:/current/stockfish.exe")
        );
        assert_eq!(restored.engine_compare_path, None);
        assert_eq!(
            restored.update_build_dir.as_deref(),
            Some("C:/current/build")
        );
        assert_ne!(restored.update_allow_unprotected, Some(true));
        assert_eq!(
            restored.coach_ai_ollama_url.as_deref(),
            Some(settings::DEFAULT_OLLAMA_URL)
        );
        assert_eq!(restored.coach_ai_base_url, None);
        // The backup's own secrets are gone; this computer's secrets are kept.
        assert!(!file_contains(&archive, "BACKUP_coach_ai.api_key"));
        assert_eq!(
            restored.coach_ai_api_key.as_deref(),
            Some("CURRENT_coach_ai.api_key")
        );
        assert_eq!(
            restored.update_github_token.as_deref(),
            Some("CURRENT_updater.github_token")
        );
        assert_eq!(
            restored.lichess_explorer_token.as_deref(),
            Some("CURRENT_lichess.explorer_token")
        );
        // The Lichess sync token lives only in the system keychain, never in the archive.
        assert_eq!(restored.lichess_sync_token, None);
        assert!(!file_contains(&archive, "BACKUP_lichess.sync_token"));
        assert!(!file_contains(&archive, "CURRENT_lichess.sync_token"));
        assert!(!restored.coach_ai_key_mismatch);

        let web_restored = take_restored_web_preferences(&archive).unwrap();
        assert_eq!(web_restored.get("language"), Some(&json!("de")));
        assert_eq!(web_restored.get("library_spoiler_free"), Some(&json!(true)));
        assert_eq!(web_restored.get("today_coach"), Some(&json!(false)));
        assert_eq!(web_restored.get("interface_tips"), Some(&json!(false)));
        assert_eq!(
            web_restored.get("coach_model_review"),
            Some(&json!("model-x"))
        );
        assert_eq!(web_restored.get("unknown"), None);
        assert_eq!(take_restored_web_preferences(&archive), None);
    }

    #[test]
    fn restoring_without_using_the_backup_preferences_keeps_the_current_ones() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        let backup_source = Settings {
            theme: settings::ThemeName::Light,
            arrows: settings::ArrowMode::Off,
            engine_path: Some("C:/backup/stockfish.exe".into()),
            ..Settings::default()
        };
        backup_source
            .save(&Archive::open(&archive).unwrap())
            .unwrap();
        let backup = dir.path().join("backup.sqlite");
        write_backup_with(&archive, &backup, true, Some(&json!({"language": "es"}))).unwrap();

        let current = Settings {
            theme: settings::ThemeName::Dark,
            arrows: settings::ArrowMode::Both,
            engine_path: Some("C:/current/stockfish.exe".into()),
            ..Settings::default()
        };
        current.save(&Archive::open(&archive).unwrap()).unwrap();
        Archive::open(&archive)
            .unwrap()
            .set_setting("test.marker", &json!(2))
            .unwrap();
        // Also check a backup made without preferences keeps the current ones.
        let bare_backup = dir.path().join("bare.sqlite");
        write_backup_with(&archive, &bare_backup, false, None).unwrap();
        let bare_info = stage_restore(&archive, &bare_backup).unwrap();
        assert!(!bare_info.has_preferences);
        let result = apply_staged_restore(&archive, 1).unwrap();
        assert!(result.ok);
        assert_eq!(result.preferences, Some(false));
        assert_eq!(marker(&archive), Some(json!(2)));
        let after_bare = Settings::load(&Archive::open(&archive).unwrap());
        assert_eq!(after_bare.theme, settings::ThemeName::Dark);
        assert_eq!(
            after_bare.engine_path.as_deref(),
            Some("C:/current/stockfish.exe")
        );
        assert_eq!(take_restored_web_preferences(&archive), None);

        stage_restore(&archive, &backup).unwrap();
        set_restore_preferences(&archive, false).unwrap();
        let result = apply_staged_restore(&archive, 2).unwrap();
        assert!(result.ok);
        assert_eq!(result.preferences, Some(false));
        assert_eq!(marker(&archive), Some(json!(1)));
        let after = Settings::load(&Archive::open(&archive).unwrap());
        assert_eq!(after.theme, settings::ThemeName::Dark);
        assert_eq!(after.arrows, settings::ArrowMode::Both);
        assert_eq!(
            after.engine_path.as_deref(),
            Some("C:/current/stockfish.exe")
        );
        assert_eq!(take_restored_web_preferences(&archive), None);
    }

    #[test]
    fn damaged_or_unknown_preferences_fall_back_and_never_block_the_games() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        Settings::default()
            .save(&Archive::open(&archive).unwrap())
            .unwrap();
        let backup = dir.path().join("backup.sqlite");
        write_backup_with(&archive, &backup, true, Some(&json!({"language": "xx"}))).unwrap();
        set_snapshot(
            &backup,
            &json!({
                "version": 1,
                "included": true,
                "settings": {
                    "theme": "ultraviolet",
                    "arrows": "off",
                    "show_class_on_board": "yes",
                    "future_setting": 17,
                    "update_branch": ["not", "a", "string"]
                },
                "web": {"language": 42}
            }),
        );
        Archive::open(&archive)
            .unwrap()
            .set_setting("test.marker", &json!(2))
            .unwrap();
        let info = stage_restore(&archive, &backup).unwrap();
        assert!(info.has_preferences);
        set_restore_preferences(&archive, true).unwrap();
        let result = apply_staged_restore(&archive, 1).unwrap();
        assert!(result.ok, "{result:?}");
        assert_eq!(result.games, Some(0));
        assert_eq!(marker(&archive), Some(json!(1)));
        let after = Settings::load(&Archive::open(&archive).unwrap());
        assert_eq!(after.theme, settings::ThemeName::Dark);
        assert_eq!(after.arrows, settings::ArrowMode::Off);
        assert!(after.show_class_on_board);
        assert_eq!(after.update_branch.as_deref(), Some("main"));
        assert_eq!(take_restored_web_preferences(&archive), Some(json!({})));

        // A completely unreadable preference block still restores the archive and its games.
        Connection::open(&backup)
            .unwrap()
            .execute(
                "UPDATE settings SET value = ?1 WHERE key = ?2",
                params!["{not json", BACKUP_PREFERENCES_KEY],
            )
            .unwrap();
        Archive::open(&archive)
            .unwrap()
            .set_setting("test.marker", &json!(4))
            .unwrap();
        let info = stage_restore(&archive, &backup).unwrap();
        assert!(!info.has_preferences);
        let result = apply_staged_restore(&archive, 2).unwrap();
        assert!(result.ok, "{result:?}");
        assert_eq!(result.preferences, Some(false));
        assert_eq!(marker(&archive), Some(json!(1)));
    }

    #[test]
    fn an_old_backup_without_preferences_restores_as_before_and_keeps_its_engine_path_inactive() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        archive_with(&archive, 1);
        let old = dir.path().join("old.sqlite");
        let old_source = Archive::open(&old).unwrap();
        old_source.set_setting("test.marker", &json!(7)).unwrap();
        let mut old_settings = Settings {
            theme: settings::ThemeName::Light,
            engine_path: Some("C:/old/stockfish.exe".into()),
            ..Settings::default()
        };
        secret_settings(&mut old_settings, "OLD_");
        old_settings.save(&old_source).unwrap();
        drop(old_source);
        // An old backup has no preference marker row.
        let info = stage_restore(&archive, &old).unwrap();
        assert!(!info.has_preferences);
        let result = apply_staged_restore(&archive, 1).unwrap();
        assert!(result.ok, "{result:?}");
        assert_eq!(result.preferences, None);
        assert!(result.engine_choice_needed);
        assert_eq!(marker(&archive), Some(json!(7)));
        assert_eq!(
            Settings::load(&Archive::open(&archive).unwrap()).theme,
            settings::ThemeName::Light,
            "old backups keep restoring their archive settings"
        );
        // The program the backup names is left out of the archive.
        let restored = Settings::load(&Archive::open(&archive).unwrap());
        assert_eq!(restored.engine_path, None);

        // Restored where that engine is already in use, the choice stays.
        let current = Settings {
            engine_path: Some("C:/old/stockfish.exe".into()),
            ..Settings::default()
        };
        current.save(&Archive::open(&archive).unwrap()).unwrap();
        stage_restore(&archive, &old).unwrap();
        let result = apply_staged_restore(&archive, 2).unwrap();
        assert!(result.ok && !result.engine_choice_needed, "{result:?}");
        assert_eq!(
            Settings::load(&Archive::open(&archive).unwrap())
                .engine_path
                .as_deref(),
            Some("C:/old/stockfish.exe")
        );
    }

    #[test]
    fn a_restore_never_turns_on_live_analysis_without_the_acknowledgement() {
        for (legacy, on_here) in [(false, false), (false, true), (true, false), (true, true)] {
            let dir = tempfile::tempdir().unwrap();
            let archive = dir.path().join("openply.sqlite");
            archive_with(&archive, 1);
            let with_live = |on: bool| Settings {
                sealed_live: Some(on),
                ..Settings::default()
            };
            let backup = dir.path().join("backup.sqlite");
            if legacy {
                with_live(true)
                    .save(&Archive::open(&backup).unwrap())
                    .unwrap();
            } else {
                with_live(true)
                    .save(&Archive::open(&archive).unwrap())
                    .unwrap();
                write_backup_with(&archive, &backup, true, None).unwrap();
            }
            with_live(on_here)
                .save(&Archive::open(&archive).unwrap())
                .unwrap();
            stage_restore(&archive, &backup).unwrap();
            if !legacy {
                set_restore_preferences(&archive, true).unwrap();
            }
            assert!(apply_staged_restore(&archive, 1).unwrap().ok);
            assert_eq!(
                Settings::load(&Archive::open(&archive).unwrap()).sealed_live_enabled(),
                on_here,
                "legacy {legacy}, on here {on_here}"
            );
        }
    }

    #[test]
    fn a_restore_turns_on_nothing_online_that_is_off_here() {
        use settings::CoachAiProvider;
        let online = |on: bool| Settings {
            cloud_evals: Some(on),
            cloud_cdb_evals: Some(on),
            cloud_import_evals: Some(on),
            opening_wikibooks: Some(on),
            update_check_on_startup: Some(on),
            coach_ai_rewrite_notes: Some(on),
            coach_ai_translate_openings: Some(on),
            coach_ai_provider: Some(if on {
                CoachAiProvider::Openai
            } else {
                CoachAiProvider::Off
            }),
            theme: if on {
                settings::ThemeName::Light
            } else {
                settings::ThemeName::Dark
            },
            ..Settings::default()
        };
        let set_up = |path: &Path, on: bool| {
            let archive = Archive::open(path).unwrap();
            online(on).save(&archive).unwrap();
            let map = if on {
                json!({"chesscom:example": 60})
            } else {
                json!({})
            };
            archive.set_setting(KEY_AUTO_SYNC, &map).unwrap();
            drop(archive);
            let practice = openply_practice::store::PracticeStore::open(path).unwrap();
            practice.set_tablebase_enabled(on).unwrap();
        };
        // A backup with preferences that are used, one whose preferences are not, and an old one.
        for (legacy, use_preferences) in [(false, true), (false, false), (true, false)] {
            for on_here in [false, true] {
                let case = format!("legacy {legacy}, used {use_preferences}, on here {on_here}");
                let dir = tempfile::tempdir().unwrap();
                let archive = dir.path().join("openply.sqlite");
                let backup = dir.path().join("backup.sqlite");
                if legacy {
                    set_up(&backup, true);
                } else {
                    set_up(&archive, true);
                    write_backup_with(&archive, &backup, true, None).unwrap();
                }
                set_up(&archive, on_here);
                stage_restore(&archive, &backup).unwrap();
                if !legacy {
                    set_restore_preferences(&archive, use_preferences).unwrap();
                }
                assert!(apply_staged_restore(&archive, 1).unwrap().ok, "{case}");

                let restored = Settings::load(&Archive::open(&archive).unwrap());
                let mut expected = online(on_here);
                if legacy || use_preferences {
                    expected.theme = settings::ThemeName::Light;
                }
                assert_eq!(restored, expected, "{case}");
                let features = OnlineFeatures::of_archive(&archive);
                assert_eq!(!features.auto_sync.is_empty(), on_here, "{case}");
                assert_eq!(features.tablebase, on_here, "{case}");
            }
        }
    }

    #[test]
    fn a_failed_backup_leaves_the_chosen_file_and_no_partial_copy() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("openply.sqlite");
        std::fs::write(&archive, "not a database").unwrap();
        let folder = tempfile::tempdir().unwrap();
        let dest = folder.path().join("backup.sqlite");
        std::fs::write(&dest, "the backup from last week").unwrap();
        assert!(write_backup_with(&archive, &dest, true, None).is_err());
        assert_eq!(
            std::fs::read_to_string(&dest).unwrap(),
            "the backup from last week"
        );
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);

        // A good backup leaves nothing beside it either.
        std::fs::remove_file(&archive).unwrap();
        archive_with(&archive, 1);
        write_backup_with(&archive, &dest, true, None).unwrap();
        assert_eq!(std::fs::read_dir(folder.path()).unwrap().count(), 1);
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
