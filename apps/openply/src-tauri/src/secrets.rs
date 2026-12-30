//! API keys and tokens in the operating system's credential store.
//!
//! The Coach AI API key, the updater's GitHub token and the Lichess explorer token used to be
//! stored in the archive's `settings` table, in plain text inside `openply.sqlite`, which people
//! back up, sync and attach to bug reports. They now live in the system keychain: Keychain on
//! macOS, Credential Manager on Windows and the Secret Service (GNOME Keyring, KWallet) on Linux,
//! under the service name [`SERVICE`] with the settings key as the account name.
//!
//! * At startup [`SecretVault::hydrate`] reads them from the keychain. A value still in the
//!   archive is newer (the archive copy is cleared whenever the keychain holds it), so it moves
//!   into the keychain and is then cleared from the archive.
//! * On save [`SecretVault::persist`] writes only the secrets that changed and hands back the
//!   settings to store in the archive, retaining only secrets that failed to migrate.
//! * Where no keychain answers (a Linux session without a Secret Service, or
//!   `OPENPLY_NO_KEYCHAIN=1`), secrets stay in the archive as before, and the settings tell the UI
//!   so ([`in_keychain`]).
//!
//! Secrets belong to the OS user, not to one archive: two archives on the same account share them.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;

use openply_core::archive::Archive;

use crate::error::AppError;
use crate::settings::{
    KEY_COACH_AI_API_KEY, KEY_LICHESS_EXPLORER_TOKEN, KEY_LICHESS_SYNC_TOKEN,
    KEY_UPDATE_GITHUB_TOKEN, Settings,
};

/// Keychain service name every secret is stored under.
pub const SERVICE: &str = "org.openply.app";
/// Account looked up (and never written) to check that the keychain answers.
const PROBE: &str = "openply.keychain-probe";
/// How long startup waits for the keychain to answer before using the archive instead.
const PROBE_TIMEOUT: Duration = Duration::from_secs(3);
/// Set (to anything but an empty string) to keep secrets in the archive.
pub const DISABLE_ENV: &str = "OPENPLY_NO_KEYCHAIN";

/// The settings that hold secrets.
pub const SECRET_KEYS: [&str; 4] = [
    KEY_COACH_AI_API_KEY,
    KEY_UPDATE_GITHUB_TOKEN,
    KEY_LICHESS_EXPLORER_TOKEN,
    KEY_LICHESS_SYNC_TOKEN,
];

/// Secrets that are never stored in `openply.sqlite`, even when no system keychain is available.
fn keychain_only(key: &str) -> bool {
    key == KEY_LICHESS_SYNC_TOKEN
}

/// Whether this process keeps secrets in the system keychain (false: in the archive). Set once,
/// by the app's vault ([`SecretVault::system`]).
static IN_KEYCHAIN: AtomicBool = AtomicBool::new(false);

/// Whether secrets are kept in the system keychain rather than in the archive.
pub fn in_keychain() -> bool {
    IN_KEYCHAIN.load(Ordering::Relaxed)
}

/// Where secrets are read from and written to.
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    /// Remove a secret; removing one that is not there succeeds.
    fn delete(&self, key: &str) -> Result<(), String>;
}

/// The operating system's credential store.
struct SystemStore(Arc<keyring_core::CredentialStore>);

impl SystemStore {
    fn entry(&self, key: &str) -> Result<keyring_core::Entry, String> {
        keyring_core::Entry::new_in_store(&self.0, SERVICE, key).map_err(|e| e.to_string())
    }
}

impl SecretStore for SystemStore {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        match self.entry(key)?.get_password() {
            Ok(value) => Ok(Some(value)),
            Err(keyring_core::Error::NoEntry) => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.entry(key)?
            .set_password(value)
            .map_err(|e| e.to_string())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[cfg(target_os = "macos")]
fn platform_store() -> Result<Arc<keyring_core::CredentialStore>, String> {
    apple_native_keyring_store::keychain::Store::new()
        .map(|store| store as Arc<keyring_core::CredentialStore>)
        .map_err(|e| e.to_string())
}

#[cfg(windows)]
fn platform_store() -> Result<Arc<keyring_core::CredentialStore>, String> {
    windows_native_keyring_store::Store::new()
        .map(|store| store as Arc<keyring_core::CredentialStore>)
        .map_err(|e| e.to_string())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn platform_store() -> Result<Arc<keyring_core::CredentialStore>, String> {
    zbus_secret_service_keyring_store::Store::new()
        .map(|store| store as Arc<keyring_core::CredentialStore>)
        .map_err(|e| e.to_string())
}

#[cfg(not(any(windows, unix)))]
fn platform_store() -> Result<Arc<keyring_core::CredentialStore>, String> {
    Err("no credential store on this platform".into())
}

/// In-memory secrets for tests.
#[derive(Default)]
pub struct MemoryStore {
    values: Mutex<BTreeMap<String, String>>,
    /// When set, every call fails with this message.
    failure: Mutex<Option<String>>,
}

impl MemoryStore {
    pub fn value(&self, key: &str) -> Option<String> {
        self.values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
    }

    pub fn fail_with(&self, message: Option<&str>) {
        *self.failure.lock().unwrap_or_else(|e| e.into_inner()) = message.map(str::to_string);
    }

    fn check(&self) -> Result<(), String> {
        match self
            .failure
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            Some(message) => Err(message),
            None => Ok(()),
        }
    }
}

impl SecretStore for Arc<MemoryStore> {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        self.check()?;
        Ok(self.value(key))
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.check()?;
        self.values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key.into(), value.into());
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        self.check()?;
        self.values
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .remove(key);
        Ok(())
    }
}

fn field<'a>(settings: &'a Settings, key: &str) -> &'a Option<String> {
    match key {
        KEY_COACH_AI_API_KEY => &settings.coach_ai_api_key,
        KEY_UPDATE_GITHUB_TOKEN => &settings.update_github_token,
        KEY_LICHESS_EXPLORER_TOKEN => &settings.lichess_explorer_token,
        KEY_LICHESS_SYNC_TOKEN => &settings.lichess_sync_token,
        _ => unreachable!("{key} is not a secret setting"),
    }
}

fn field_mut<'a>(settings: &'a mut Settings, key: &str) -> &'a mut Option<String> {
    match key {
        KEY_COACH_AI_API_KEY => &mut settings.coach_ai_api_key,
        KEY_UPDATE_GITHUB_TOKEN => &mut settings.update_github_token,
        KEY_LICHESS_EXPLORER_TOKEN => &mut settings.lichess_explorer_token,
        KEY_LICHESS_SYNC_TOKEN => &mut settings.lichess_sync_token,
        _ => unreachable!("{key} is not a secret setting"),
    }
}

/// A secret as settings hold it: trimmed, and absent rather than empty.
fn clean(value: &Option<String>) -> Option<String> {
    value
        .as_deref()
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string)
}

fn label(key: &str) -> &'static str {
    match key {
        KEY_COACH_AI_API_KEY => "the Coach AI API key",
        KEY_UPDATE_GITHUB_TOKEN => "the GitHub token",
        KEY_LICHESS_SYNC_TOKEN => "the Lichess sync token",
        _ => "the Lichess explorer token",
    }
}

// Keep origin and key in one credential so a failed archive write cannot
// separate them. A raw credential from an earlier release has no prefix.
const COACH_PREFIX: &str = "openply-coach-v1:";

fn coach_origin(settings: &Settings) -> Option<String> {
    settings
        .coach_ai_base_url
        .as_deref()
        .and_then(|base| reqwest::Url::parse(base.trim()).ok())
        .map(|url| url.origin().ascii_serialization())
}

fn save_secret(
    store: &dyn SecretStore,
    key: &str,
    value: &str,
    settings: &Settings,
) -> Result<(), String> {
    if key != KEY_COACH_AI_API_KEY {
        return store.set(key, value);
    }
    let origin = coach_origin(settings).unwrap_or_default();
    store.set(key, &format!("{COACH_PREFIX}{origin}\n{value}"))
}

fn load_coach_key(store: &dyn SecretStore, settings: &mut Settings, value: String) {
    if let Some(record) = value.strip_prefix(COACH_PREFIX) {
        if let Some((origin, key)) = record.split_once('\n')
            && origin == coach_origin(settings).unwrap_or_default()
        {
            settings.coach_ai_api_key = Some(key.into());
        } else {
            settings.coach_ai_key_mismatch = true;
        }
    } else if coach_origin(settings).is_some() {
        // Never send a legacy key if binding failed.
        match save_secret(store, KEY_COACH_AI_API_KEY, &value, settings) {
            Ok(()) => settings.coach_ai_api_key = Some(value),
            Err(error) => tracing::warn!(%error, "could not bind the legacy Coach AI key"),
        }
    }
}

/// Reads and writes the secret settings: in the keychain when there is one, else in the archive.
pub struct SecretVault {
    store: Option<Box<dyn SecretStore>>,
}

impl SecretVault {
    /// The vault for the running app: the system keychain when it answers, else the archive.
    /// Unit tests never touch the developer's real keychain.
    pub fn for_app() -> SecretVault {
        if cfg!(test) {
            SecretVault::archive_only()
        } else {
            SecretVault::system()
        }
    }

    /// The system keychain, checked with one lookup. A keychain that fails or takes longer than
    /// [`PROBE_TIMEOUT`] (a wedged Secret Service) leaves secrets in the archive for this run.
    pub fn system() -> SecretVault {
        if std::env::var_os(DISABLE_ENV).is_some_and(|value| !value.is_empty()) {
            tracing::info!("{DISABLE_ENV} is set: API keys and tokens stay in the archive");
            return SecretVault::archive_only();
        }
        let (sender, receiver) = mpsc::channel();
        std::thread::spawn(move || {
            let store = platform_store().and_then(|store| {
                let store = SystemStore(store);
                store.get(PROBE).map(|_| store)
            });
            let _ = sender.send(store);
        });
        match receiver.recv_timeout(PROBE_TIMEOUT) {
            Ok(Ok(store)) => {
                tracing::info!("API keys and tokens are kept in the system keychain");
                IN_KEYCHAIN.store(true, Ordering::Relaxed);
                SecretVault::with_store(Box::new(store))
            }
            Ok(Err(error)) => {
                tracing::warn!(%error, "no system keychain: API keys and tokens stay in the archive");
                SecretVault::archive_only()
            }
            Err(_) => {
                tracing::warn!(
                    "the system keychain did not answer in time: API keys and tokens stay in the archive"
                );
                SecretVault::archive_only()
            }
        }
    }

    /// Secrets stay in the archive (the behaviour before the keychain).
    pub fn archive_only() -> SecretVault {
        SecretVault { store: None }
    }

    /// A vault over any store. Only [`SecretVault::system`] reports itself through [`in_keychain`].
    pub fn with_store(store: Box<dyn SecretStore>) -> SecretVault {
        SecretVault { store: Some(store) }
    }

    pub fn uses_keychain(&self) -> bool {
        self.store.is_some()
    }

    /// Fill in the secrets of settings just loaded from the archive. A secret still in the archive
    /// moves into the keychain (and out of the archive); one that cannot move stays where it is,
    /// except keychain-only secrets which are never loaded from or kept in the archive.
    pub fn hydrate(&self, archive: &Archive, settings: &mut Settings) {
        let mut cleared_keys = Vec::new();
        let Some(store) = &self.store else {
            for key in SECRET_KEYS {
                if keychain_only(key) {
                    if field(settings, key).is_some() {
                        cleared_keys.push(key);
                    }
                    *field_mut(settings, key) = None;
                }
            }
            if !cleared_keys.is_empty() {
                let cleared: Vec<(&str, serde_json::Value)> = cleared_keys
                    .iter()
                    .map(|key| (*key, serde_json::Value::Null))
                    .collect();
                let _ = archive.set_settings(&cleared);
            }
            return;
        };
        for key in SECRET_KEYS {
            if keychain_only(key) {
                // Never migrate or trust a stray archive row for a keychain-only secret.
                if field(settings, key).is_some() {
                    cleared_keys.push(key);
                    *field_mut(settings, key) = None;
                }
                match store.get(key) {
                    Ok(value) => *field_mut(settings, key) = clean(&value),
                    Err(error) => {
                        tracing::warn!(%error, "could not read {} from the system keychain", label(key));
                    }
                }
                continue;
            }
            match clean(field(settings, key)) {
                Some(value) => match save_secret(store.as_ref(), key, &value, settings) {
                    Ok(()) => cleared_keys.push(key),
                    Err(error) => {
                        settings.archived_secrets.push(key);
                        tracing::warn!(
                            %error,
                            "could not move {} into the system keychain; it stays in the archive",
                            label(key)
                        );
                    }
                },
                None => match store.get(key) {
                    Ok(Some(value)) if key == KEY_COACH_AI_API_KEY => {
                        load_coach_key(store.as_ref(), settings, value.trim().to_owned());
                    }
                    Ok(value) => *field_mut(settings, key) = clean(&value),
                    Err(error) => {
                        tracing::warn!(%error, "could not read {} from the system keychain", label(key));
                    }
                },
            }
        }
        if cleared_keys.is_empty() {
            return;
        }
        let cleared: Vec<(&str, serde_json::Value)> = cleared_keys
            .iter()
            .map(|key| (*key, serde_json::Value::Null))
            .collect();
        match archive.set_settings(&cleared) {
            Ok(()) => tracing::info!(
                count = cleared_keys.len(),
                "cleared archive copies of keychain secrets"
            ),
            Err(error) => {
                tracing::warn!(%error, "secrets are in the keychain but could not be cleared from the archive")
            }
        }
    }

    /// Write the secrets that changed between `previous` and `next` to the keychain, and return the
    /// settings to store in the archive: `next` itself without a keychain (except keychain-only
    /// secrets, which are refused when no keychain is available), else `next` with only secrets
    /// that could not be migrated.
    pub fn persist(&self, previous: &Settings, next: &Settings) -> Result<Settings, AppError> {
        let mut for_archive = next.clone();
        let Some(store) = &self.store else {
            for key in SECRET_KEYS {
                if keychain_only(key) {
                    if clean(field(next, key)).is_some() {
                        return Err(AppError::Settings(format!(
                            "could not save {}: no system keychain is available",
                            label(key)
                        )));
                    }
                    *field_mut(&mut for_archive, key) = None;
                }
            }
            return Ok(for_archive);
        };
        for key in SECRET_KEYS {
            let wanted = clean(field(next, key));
            if wanted != clean(field(previous, key))
                || (key == KEY_COACH_AI_API_KEY
                    && wanted.is_some()
                    && coach_origin(previous) != coach_origin(next))
            {
                match &wanted {
                    Some(value) => save_secret(store.as_ref(), key, value, next),
                    None => store.delete(key),
                }
                .map_err(|error| {
                    AppError::Settings(format!(
                        "could not save {} in the system keychain: {error}",
                        label(key)
                    ))
                })?;
            } else if previous.archived_secrets.contains(&key) {
                continue;
            }
            *field_mut(&mut for_archive, key) = None;
        }
        Ok(for_archive)
    }

    /// Settings read back from the archive after [`SecretVault::persist`], with the secrets that
    /// were written to the keychain put back.
    pub fn restore(&self, mut stored: Settings, written: &Settings) -> Settings {
        if self.store.is_some() {
            for key in SECRET_KEYS {
                if field(&stored, key).is_some() && !keychain_only(key) {
                    stored.archived_secrets.push(key);
                }
                *field_mut(&mut stored, key) = clean(field(written, key));
            }
        } else {
            for key in SECRET_KEYS {
                if keychain_only(key) {
                    *field_mut(&mut stored, key) = None;
                }
            }
        }
        stored
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn archive() -> (tempfile::TempDir, Archive) {
        let dir = tempfile::tempdir().unwrap();
        let archive = Archive::open(&dir.path().join("openply.sqlite")).unwrap();
        (dir, archive)
    }

    fn memory() -> (SecretVault, Arc<MemoryStore>) {
        let store = Arc::new(MemoryStore::default());
        (SecretVault::with_store(Box::new(store.clone())), store)
    }

    fn with_secrets() -> Settings {
        Settings {
            coach_ai_api_key: Some("sk-coach".into()),
            update_github_token: Some("ghp_token".into()),
            lichess_explorer_token: Some("lip_token".into()),
            ..Settings::default()
        }
    }

    fn archive_secrets(archive: &Archive) -> [Option<String>; 3] {
        let raw = Settings::load(archive);
        [
            raw.coach_ai_api_key,
            raw.update_github_token,
            raw.lichess_explorer_token,
        ]
    }

    #[test]
    fn legacy_key_is_bound_on_first_load_and_survives_another_archive() {
        let (_a, a) = archive();
        let (_b, b) = archive();
        let (vault, store) = memory();
        store.set(KEY_COACH_AI_API_KEY, "legacy").unwrap();
        let mut first = Settings {
            coach_ai_base_url: Some("https://a.example/v1".into()),
            ..Settings::default()
        };
        vault.hydrate(&a, &mut first);
        assert_eq!(first.coach_ai_api_key.as_deref(), Some("legacy"));
        let mut second = Settings {
            coach_ai_base_url: Some("https://b.example/v1".into()),
            ..Settings::default()
        };
        vault.hydrate(&b, &mut second);
        assert!(second.coach_ai_api_key.is_none());
        assert!(second.coach_ai_key_mismatch);
        vault.persist(&second, &second).unwrap();
        first.coach_ai_base_url = Some("https://A.example:443/other".into());
        first.coach_ai_api_key = None;
        vault.hydrate(&a, &mut first);
        assert_eq!(first.coach_ai_api_key.as_deref(), Some("legacy"));
    }

    #[test]
    fn new_credential_cannot_follow_an_uncommitted_server_change() {
        let (dir, archive) = archive();
        let (vault, store) = memory();
        let old = Settings {
            coach_ai_base_url: Some("https://old.example".into()),
            ..Settings::default()
        };
        old.save(&archive).unwrap();
        let next = Settings {
            coach_ai_base_url: Some("https://new.example".into()),
            ..with_secrets()
        };
        rusqlite::Connection::open(dir.path().join("openply.sqlite"))
            .unwrap()
            .execute_batch(
                "CREATE TRIGGER reject_save BEFORE INSERT ON settings
                BEGIN SELECT RAISE(ABORT, 'save failed'); END;",
            )
            .unwrap();
        let archive = Arc::new(Mutex::new(archive));
        let cache = crate::commands::SettingsCache::load_with(archive.clone(), vault);
        assert!(cache.apply(&cache.begin_save(), next).is_err());
        assert!(store.value(KEY_COACH_AI_API_KEY).is_some());
        let reopened = crate::commands::SettingsCache::load_with(
            archive,
            SecretVault::with_store(Box::new(store)),
        );
        assert!(reopened.get().coach_ai_api_key.is_none());
        assert!(reopened.get().coach_ai_key_mismatch);
    }

    #[test]
    fn unrelated_save_after_failed_migration_keeps_all_secrets() {
        let (_dir, archive) = archive();
        with_secrets().save(&archive).unwrap();
        let (vault, store) = memory();
        store.fail_with(Some("locked"));
        let mut settings = Settings::load(&archive);
        vault.hydrate(&archive, &mut settings);
        let mut next = settings.clone();
        next.engine_threads = Some(3);
        vault
            .persist(&settings, &next)
            .unwrap()
            .save(&archive)
            .unwrap();
        let again = vault.restore(Settings::load(&archive), &next);
        vault
            .persist(&again, &next)
            .unwrap()
            .save(&archive)
            .unwrap();
        assert!(archive_secrets(&archive).iter().all(Option::is_some));
    }

    #[test]
    fn secrets_in_the_archive_move_into_the_keychain_once() {
        let (_dir, archive) = archive();
        with_secrets().save(&archive).unwrap();
        let (vault, store) = memory();

        let mut settings = Settings::load(&archive);
        vault.hydrate(&archive, &mut settings);

        assert_eq!(settings.coach_ai_api_key.as_deref(), Some("sk-coach"));
        assert_eq!(settings.update_github_token.as_deref(), Some("ghp_token"));
        assert_eq!(
            settings.lichess_explorer_token.as_deref(),
            Some("lip_token")
        );
        assert_eq!(
            store.value(KEY_COACH_AI_API_KEY).as_deref(),
            Some("openply-coach-v1:\nsk-coach")
        );
        assert_eq!(
            store.value(KEY_UPDATE_GITHUB_TOKEN).as_deref(),
            Some("ghp_token")
        );
        assert_eq!(
            store.value(KEY_LICHESS_EXPLORER_TOKEN).as_deref(),
            Some("lip_token")
        );
        assert_eq!(archive_secrets(&archive), [None, None, None]);

        // The next start reads them from the keychain.
        let mut again = Settings::load(&archive);
        vault.hydrate(&archive, &mut again);
        assert_eq!(again, settings);
    }

    #[test]
    fn a_secret_that_cannot_move_stays_in_the_archive() {
        let (_dir, archive) = archive();
        with_secrets().save(&archive).unwrap();
        let (vault, store) = memory();
        store.fail_with(Some("keychain locked"));

        let mut settings = Settings::load(&archive);
        vault.hydrate(&archive, &mut settings);

        assert_eq!(settings.coach_ai_api_key.as_deref(), Some("sk-coach"));
        assert_eq!(
            archive_secrets(&archive),
            [
                Some("sk-coach".into()),
                Some("ghp_token".into()),
                Some("lip_token".into())
            ]
        );
    }

    #[test]
    fn saving_writes_changed_secrets_to_the_keychain_and_none_to_the_archive() {
        let (_dir, archive) = archive();
        let (vault, store) = memory();
        let previous = Settings::default();
        let next = with_secrets();

        let for_archive = vault.persist(&previous, &next).unwrap();
        for_archive.save(&archive).unwrap();
        let stored = vault.restore(Settings::load(&archive), &next);

        assert_eq!(archive_secrets(&archive), [None, None, None]);
        assert_eq!(stored.coach_ai_api_key.as_deref(), Some("sk-coach"));
        assert_eq!(
            store.value(KEY_UPDATE_GITHUB_TOKEN).as_deref(),
            Some("ghp_token")
        );

        // Clearing a secret deletes it from the keychain.
        let mut cleared = stored.clone();
        cleared.coach_ai_api_key = None;
        vault.persist(&stored, &cleared).unwrap();
        assert_eq!(store.value(KEY_COACH_AI_API_KEY), None);
        assert_eq!(
            store.value(KEY_LICHESS_EXPLORER_TOKEN).as_deref(),
            Some("lip_token")
        );
    }

    #[test]
    fn unchanged_secrets_do_not_touch_the_keychain() {
        let (vault, store) = memory();
        let settings = with_secrets();
        store.fail_with(Some("would prompt"));
        let mut other = settings.clone();
        other.engine_threads = Some(3);
        assert!(vault.persist(&settings, &other).is_ok());
    }

    #[test]
    fn a_failed_keychain_write_fails_the_save() {
        let (vault, store) = memory();
        store.fail_with(Some("user cancelled"));
        let error = vault
            .persist(&Settings::default(), &with_secrets())
            .unwrap_err();
        assert!(error.to_string().contains("system keychain"), "{error}");
    }

    #[test]
    fn the_settings_cache_keeps_secrets_out_of_the_archive() {
        let (_dir, archive) = archive();
        with_secrets().save(&archive).unwrap();
        let archive = Arc::new(Mutex::new(archive));
        let (vault, store) = memory();

        let cache = crate::commands::SettingsCache::load_with(archive.clone(), vault);
        assert_eq!(cache.get().coach_ai_api_key.as_deref(), Some("sk-coach"));
        assert_eq!(
            archive_secrets(&archive.lock().unwrap()),
            [None, None, None]
        );

        let mut next = cache.get();
        next.update_github_token = Some("ghp_new".into());
        next.lichess_explorer_token = None;
        let stored = cache.apply(&cache.begin_save(), next).unwrap();

        assert_eq!(stored.update_github_token.as_deref(), Some("ghp_new"));
        assert_eq!(stored.lichess_explorer_token, None);
        assert_eq!(stored.coach_ai_api_key.as_deref(), Some("sk-coach"));
        assert_eq!(cache.get(), stored);
        assert_eq!(
            store.value(KEY_UPDATE_GITHUB_TOKEN).as_deref(),
            Some("ghp_new")
        );
        assert_eq!(store.value(KEY_LICHESS_EXPLORER_TOKEN), None);
        assert_eq!(
            archive_secrets(&archive.lock().unwrap()),
            [None, None, None]
        );
    }

    #[test]
    fn without_a_keychain_the_archive_keeps_the_secrets() {
        let (_dir, archive) = archive();
        let vault = SecretVault::archive_only();
        let next = with_secrets();
        let for_archive = vault.persist(&Settings::default(), &next).unwrap();
        assert_eq!(for_archive, next);
        for_archive.save(&archive).unwrap();
        let mut loaded = Settings::load(&archive);
        vault.hydrate(&archive, &mut loaded);
        assert_eq!(loaded.update_github_token.as_deref(), Some("ghp_token"));
        assert!(!vault.uses_keychain());
    }

    #[test]
    fn lichess_sync_token_is_stored_only_in_the_keychain_and_never_in_the_archive() {
        let (_dir, archive) = archive();
        let (vault, store) = memory();

        let next = Settings {
            lichess_sync_token: Some("lip_fake_sync_token".into()),
            ..Settings::default()
        };
        let for_archive = vault.persist(&Settings::default(), &next).unwrap();
        assert_eq!(for_archive.lichess_sync_token, None);
        for_archive.save(&archive).unwrap();
        assert_eq!(Settings::load(&archive).lichess_sync_token, None);
        assert_eq!(
            store.value(KEY_LICHESS_SYNC_TOKEN).as_deref(),
            Some("lip_fake_sync_token")
        );

        let restored = vault.restore(Settings::load(&archive), &next);
        assert_eq!(
            restored.lichess_sync_token.as_deref(),
            Some("lip_fake_sync_token")
        );

        // Removing the token deletes it from the keychain.
        let cleared = Settings {
            lichess_sync_token: None,
            ..restored.clone()
        };
        vault.persist(&restored, &cleared).unwrap();
        assert_eq!(store.value(KEY_LICHESS_SYNC_TOKEN), None);
    }

    #[test]
    fn lichess_sync_token_is_refused_when_no_keychain_is_available() {
        let (_dir, archive) = archive();
        let vault = SecretVault::archive_only();
        let next = Settings {
            lichess_sync_token: Some("lip_no_keychain".into()),
            ..Settings::default()
        };
        let err = vault.persist(&Settings::default(), &next).unwrap_err();
        assert!(err.to_string().contains("no system keychain"), "{err}");
        assert!(!err.to_string().contains("lip_no_keychain"), "{err}");

        // Even a direct save or stray archive row is never kept or hydrated.
        next.save(&archive).unwrap();
        assert_eq!(Settings::load(&archive).lichess_sync_token, None);
        archive
            .set_setting(
                KEY_LICHESS_SYNC_TOKEN,
                &serde_json::json!("lip_stray_archive_row"),
            )
            .unwrap();
        let mut loaded = Settings::load(&archive);
        vault.hydrate(&archive, &mut loaded);
        assert_eq!(loaded.lichess_sync_token, None);
        assert_eq!(Settings::load(&archive).lichess_sync_token, None);

        // Even with a keychain available, a stray SQLite row is discarded rather than overwriting it.
        let (keychain_vault, store) = memory();
        store
            .set(KEY_LICHESS_SYNC_TOKEN, "lip_real_keychain")
            .unwrap();
        archive
            .set_setting(
                KEY_LICHESS_SYNC_TOKEN,
                &serde_json::json!("lip_crafted_sqlite_row"),
            )
            .unwrap();
        let mut hydrated = Settings::load(&archive);
        keychain_vault.hydrate(&archive, &mut hydrated);
        assert_eq!(
            hydrated.lichess_sync_token.as_deref(),
            Some("lip_real_keychain")
        );
        assert_eq!(
            store.value(KEY_LICHESS_SYNC_TOKEN).as_deref(),
            Some("lip_real_keychain")
        );
        assert_eq!(Settings::load(&archive).lichess_sync_token, None);
    }
}
