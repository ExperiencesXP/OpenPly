//! Native-messaging host registration for Firefox and the Chromium family (Chrome, Edge, Brave,
//! Chromium). Installed only on explicit user action from OpenPly settings, never silently.
//!
//! Two host names are supported:
//!
//! * [`NativeHost::OpenPly`] — `openply_link`, the name OpenPly's own extension and other v2
//!   clients connect to.
//! * [`NativeHost::LegacyCompat`] — `openskak_desktop`, the name OpenSkak 1.0.0 asks for. Taking
//!   that name over replaces the user's existing Node host, so it is a separate, explicit choice
//!   (see `spec/link/README.md`).
//!
//! Each [`BrowserTarget`] gets its own manifest file, so removing one browser's registration never
//! touches another's:
//!
//! * Firefox reads `allowed_extensions` (Gecko ids); Chromium browsers read `allowed_origins`
//!   (`chrome-extension://<id>/`). Both list OpenPly's own extension plus at most one optional
//!   client (OpenSkak), never a wildcard.
//! * Windows registers each manifest under the browser's own `HKCU\…\NativeMessagingHosts\<name>`
//!   key; macOS and Linux register by file location in the browser's user-level directory.
//!
//! [`Installer`] carries the platform, the user's directories and the registry, so path resolution
//! and install/uninstall are testable for every OS from any OS. The free functions at the bottom
//! ([`install`], [`uninstall`], [`manifest_path`]) are the original Firefox-only entry points.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Gecko id of OpenPly's own extension (`extension/manifest.json`).
pub const OPENPLY_EXTENSION_ID: &str = "openply-link@experiencesxp.github.io";

/// Gecko id of OpenSkak, an optional client that keeps working beside OpenPly's own extension.
pub const EXTENSION_ID: &str = "openskak@experiencesxp.github.io";

/// The Chromium id of OpenPly's own extension.
///
/// It follows from the public `key` in `extension/manifest.json`, so an unpacked copy has this id
/// on every machine. A store assigns its own key: when the extension is published, put the store's
/// public key in the manifest and its id here (`docs/ply-link-publishing.md`).
pub const PINNED_CHROMIUM_EXTENSION_ID: Option<&str> = Some("bgoidknfdhghjoalddjpgemgnloibjde");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeHost {
    /// `openply_link` — what Ply Link v2 extensions connect to.
    OpenPly,
    /// `openskak_desktop` — OpenSkak 1.0.0's name, for compatibility.
    LegacyCompat,
}

impl NativeHost {
    pub fn name(self) -> &'static str {
        match self {
            NativeHost::OpenPly => crate::protocol::HOST_NAME,
            NativeHost::LegacyCompat => crate::protocol::LEGACY_HOST_NAME,
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            NativeHost::OpenPly => "OpenPly Ply Link native-messaging host",
            NativeHost::LegacyCompat => {
                "OpenPly Ply Link host registered for OpenSkak 1.0.0 compatibility"
            }
        }
    }

    pub fn from_name(name: &str) -> Option<NativeHost> {
        match name {
            n if n == crate::protocol::HOST_NAME => Some(NativeHost::OpenPly),
            n if n == crate::protocol::LEGACY_HOST_NAME => Some(NativeHost::LegacyCompat),
            _ => None,
        }
    }
}

/// Which manifest dialect a browser reads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ManifestFormat {
    /// Firefox: `allowed_extensions` with Gecko ids.
    Firefox,
    /// Chrome, Edge, Brave, Chromium: `allowed_origins` with `chrome-extension://<id>/`.
    Chromium,
}

impl ManifestFormat {
    pub fn id(self) -> &'static str {
        match self {
            ManifestFormat::Firefox => "firefox",
            ManifestFormat::Chromium => "chromium",
        }
    }
}

/// A browser OpenPly can register the host for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum BrowserTarget {
    Firefox,
    Chrome,
    Edge,
    Brave,
    Chromium,
}

impl BrowserTarget {
    /// Every target, in the order settings lists them.
    pub const ALL: [BrowserTarget; 5] = [
        BrowserTarget::Firefox,
        BrowserTarget::Chrome,
        BrowserTarget::Edge,
        BrowserTarget::Brave,
        BrowserTarget::Chromium,
    ];

    /// Stable lowercase id used on the command line and in the app's IPC.
    pub fn id(self) -> &'static str {
        match self {
            BrowserTarget::Firefox => "firefox",
            BrowserTarget::Chrome => "chrome",
            BrowserTarget::Edge => "edge",
            BrowserTarget::Brave => "brave",
            BrowserTarget::Chromium => "chromium",
        }
    }

    pub fn from_id(id: &str) -> Option<BrowserTarget> {
        BrowserTarget::ALL
            .into_iter()
            .find(|browser| browser.id() == id)
    }

    /// The browser's product name, for messages and settings.
    pub fn label(self) -> &'static str {
        match self {
            BrowserTarget::Firefox => "Firefox",
            BrowserTarget::Chrome => "Google Chrome",
            BrowserTarget::Edge => "Microsoft Edge",
            BrowserTarget::Brave => "Brave",
            BrowserTarget::Chromium => "Chromium",
        }
    }

    pub fn format(self) -> ManifestFormat {
        match self {
            BrowserTarget::Firefox => ManifestFormat::Firefox,
            _ => ManifestFormat::Chromium,
        }
    }

    /// The per-user registry key that points the browser at the manifest (Windows only).
    pub fn registry_key(self, host_name: &str) -> String {
        let vendor = match self {
            BrowserTarget::Firefox => r"Mozilla",
            BrowserTarget::Chrome => r"Google\Chrome",
            BrowserTarget::Edge => r"Microsoft\Edge",
            BrowserTarget::Brave => r"BraveSoftware\Brave-Browser",
            BrowserTarget::Chromium => r"Chromium",
        };
        format!(r"HKCU\Software\{vendor}\NativeMessagingHosts\{host_name}")
    }

    /// The browser's folder under `~/Library/Application Support` on macOS.
    fn macos_dir(self) -> &'static [&'static str] {
        match self {
            BrowserTarget::Firefox => &["Mozilla"],
            BrowserTarget::Chrome => &["Google", "Chrome"],
            BrowserTarget::Edge => &["Microsoft Edge"],
            BrowserTarget::Brave => &["BraveSoftware", "Brave-Browser"],
            BrowserTarget::Chromium => &["Chromium"],
        }
    }

    /// A Chromium browser's user-data folder under `$XDG_CONFIG_HOME` on Linux.
    fn linux_dir(self) -> &'static [&'static str] {
        match self {
            BrowserTarget::Firefox => &["mozilla"],
            BrowserTarget::Chrome => &["google-chrome"],
            BrowserTarget::Edge => &["microsoft-edge"],
            BrowserTarget::Brave => &["BraveSoftware", "Brave-Browser"],
            BrowserTarget::Chromium => &["chromium"],
        }
    }

    /// A Chromium browser's folder under `%LOCALAPPDATA%` on Windows (its `User Data` lives inside).
    fn windows_dir(self) -> &'static [&'static str] {
        match self {
            BrowserTarget::Firefox => &["Mozilla", "Firefox"],
            BrowserTarget::Chrome => &["Google", "Chrome"],
            BrowserTarget::Edge => &["Microsoft", "Edge"],
            BrowserTarget::Brave => &["BraveSoftware", "Brave-Browser"],
            BrowserTarget::Chromium => &["Chromium"],
        }
    }
}

fn join_all(base: &Path, parts: &[&str]) -> PathBuf {
    parts
        .iter()
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

/// A Chromium extension id: exactly 32 characters from `a` to `p` (the alphabet Chromium derives
/// ids in). Anything else — a wildcard, an origin URL, a Gecko id — is refused, so a manifest can
/// only ever allow one concrete extension.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChromiumExtensionId(String);

impl ChromiumExtensionId {
    pub const LEN: usize = 32;

    /// Accepts the bare id, ignoring surrounding whitespace (a paste from `chrome://extensions`).
    pub fn parse(text: &str) -> Result<ChromiumExtensionId, InstallError> {
        let id = text.trim();
        let valid = id.len() == Self::LEN && id.bytes().all(|byte| (b'a'..=b'p').contains(&byte));
        if valid {
            Ok(ChromiumExtensionId(id.to_string()))
        } else {
            Err(InstallError::InvalidExtensionId)
        }
    }

    /// The id of OpenPly's own extension.
    pub fn pinned() -> Option<ChromiumExtensionId> {
        PINNED_CHROMIUM_EXTENSION_ID.and_then(|id| ChromiumExtensionId::parse(id).ok())
    }

    /// Reads an id back from an `allowed_origins` entry; only the exact
    /// `chrome-extension://<id>/` form is accepted.
    pub fn from_origin(origin: &str) -> Option<ChromiumExtensionId> {
        let id = origin
            .strip_prefix("chrome-extension://")?
            .strip_suffix('/')?;
        // `parse` trims; an origin with spaces in it is not one Chromium would match.
        if id.trim() != id {
            return None;
        }
        ChromiumExtensionId::parse(id).ok()
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn origin(&self) -> String {
        format!("chrome-extension://{}/", self.0)
    }
}

/// Who may connect, in the dialect the browser reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AllowedCallers {
    /// Firefox `allowed_extensions`.
    Extensions(Vec<String>),
    /// Chromium `allowed_origins`.
    Origins(Vec<ChromiumExtensionId>),
}

/// The Gecko ids a Firefox manifest for `host` allows; the first one is required.
fn firefox_callers(host: NativeHost) -> &'static [&'static str] {
    match host {
        NativeHost::OpenPly => &[OPENPLY_EXTENSION_ID, EXTENSION_ID],
        NativeHost::LegacyCompat => &[EXTENSION_ID],
    }
}

/// The Chromium id every manifest for `host` must allow.
fn required_origin(host: NativeHost) -> Option<ChromiumExtensionId> {
    match host {
        NativeHost::OpenPly => ChromiumExtensionId::pinned(),
        NativeHost::LegacyCompat => None,
    }
}

/// The manifest a browser reads. `type` is always `stdio`: the host is a local binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostManifest {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub allowed: AllowedCallers,
}

impl HostManifest {
    /// The Firefox manifest. The OpenSkak 1.0.0 name only ever serves OpenSkak.
    pub fn new(host: NativeHost, executable: &Path) -> HostManifest {
        HostManifest {
            name: host.name().to_string(),
            description: host.description().to_string(),
            path: executable.to_path_buf(),
            allowed: AllowedCallers::Extensions(
                firefox_callers(host)
                    .iter()
                    .map(|id| id.to_string())
                    .collect(),
            ),
        }
    }

    /// The Chromium-family manifest, allowing exactly `extension`.
    pub fn chromium(
        host: NativeHost,
        executable: &Path,
        extension: &ChromiumExtensionId,
    ) -> HostManifest {
        HostManifest {
            name: host.name().to_string(),
            description: host.description().to_string(),
            path: executable.to_path_buf(),
            allowed: AllowedCallers::Origins(vec![extension.clone()]),
        }
    }

    /// The manifest `browser` reads. For a Chromium browser `extension` names an optional second
    /// client (an OpenSkak build); the OpenSkak 1.0.0 host name needs it.
    pub fn for_browser(
        browser: BrowserTarget,
        host: NativeHost,
        executable: &Path,
        extension: Option<&ChromiumExtensionId>,
    ) -> Result<HostManifest, InstallError> {
        match browser.format() {
            ManifestFormat::Firefox => Ok(HostManifest::new(host, executable)),
            ManifestFormat::Chromium => {
                let mut callers: Vec<ChromiumExtensionId> =
                    required_origin(host).into_iter().collect();
                if let Some(id) = extension
                    && !callers.contains(id)
                {
                    callers.push(id.clone());
                }
                let first = callers
                    .first()
                    .ok_or(InstallError::MissingExtensionId(browser.label()))?;
                let mut manifest = HostManifest::chromium(host, executable, first);
                manifest.allowed = AllowedCallers::Origins(callers);
                Ok(manifest)
            }
        }
    }

    /// The exact JSON the browser expects. On Windows the path uses backslashes.
    pub fn to_json(&self) -> serde_json::Value {
        let mut value = serde_json::json!({
            "name": self.name,
            "description": self.description,
            "path": self.path.to_string_lossy(),
            "type": "stdio",
        });
        let (key, list) = match &self.allowed {
            AllowedCallers::Extensions(ids) => ("allowed_extensions", serde_json::json!(ids)),
            AllowedCallers::Origins(ids) => (
                "allowed_origins",
                serde_json::json!(
                    ids.iter()
                        .map(ChromiumExtensionId::origin)
                        .collect::<Vec<_>>()
                ),
            ),
        };
        if let Some(map) = value.as_object_mut() {
            map.insert(key.to_string(), list);
        }
        value
    }

    pub fn to_json_pretty(&self) -> String {
        format!(
            "{}\n",
            serde_json::to_string_pretty(&self.to_json()).unwrap_or_default()
        )
    }
}

/// Windows registry key for the Firefox registration of a host name.
pub fn registry_key(name: &str) -> String {
    BrowserTarget::Firefox.registry_key(name)
}

/// The OS whose layout paths are resolved for. [`Platform::current`] outside tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Platform {
    Windows,
    MacOs,
    Linux,
}

impl Platform {
    pub fn current() -> Platform {
        if cfg!(target_os = "windows") {
            Platform::Windows
        } else if cfg!(target_os = "macos") {
            Platform::MacOs
        } else {
            Platform::Linux
        }
    }
}

/// The user directories registration paths are derived from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDirs {
    /// The home directory (`~`).
    pub home: PathBuf,
    /// Linux: `$XDG_CONFIG_HOME`, else `~/.config`. Windows: `%APPDATA%` (roaming). Unused on macOS,
    /// where everything is under `~/Library/Application Support`.
    pub config: PathBuf,
    /// Windows: `%LOCALAPPDATA%`. Unused elsewhere.
    pub local_data: PathBuf,
    /// OpenPly's data directory; Windows manifests are written here.
    pub openply_data: PathBuf,
}

impl UserDirs {
    pub fn current() -> UserDirs {
        let base = directories::BaseDirs::new();
        let home = base
            .as_ref()
            .map(|dirs| dirs.home_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("."));
        let config = base
            .as_ref()
            .map(|dirs| dirs.config_dir().to_path_buf())
            .unwrap_or_else(|| home.join(".config"));
        let local_data = base
            .as_ref()
            .map(|dirs| dirs.data_local_dir().to_path_buf())
            .unwrap_or_else(|| home.clone());
        UserDirs {
            home,
            config,
            local_data,
            openply_data: data_dir(),
        }
    }

    /// Every directory inside `root`, for tests: `home`, `config`, `local`, `openply`.
    pub fn under(root: &Path) -> UserDirs {
        UserDirs {
            home: root.join("home"),
            config: root.join("config"),
            local_data: root.join("local"),
            openply_data: root.join("openply"),
        }
    }
}

/// Where the per-user registry lives. Windows only; the other platforms register by file.
pub trait Registry: Send + Sync {
    /// Sets the key's default value (creating the key).
    fn set_default(&self, key: &str, value: &str) -> Result<(), InstallError>;
    /// The key's default value, `None` when the key does not exist.
    fn default_value(&self, key: &str) -> Result<Option<String>, InstallError>;
    /// Deletes the key; a missing key is the desired end state, not an error.
    fn delete(&self, key: &str) -> Result<(), InstallError>;
}

/// The real Windows registry (HKCU only, no admin rights, via `winreg` so no console window
/// flashes and errors do not depend on localized `reg.exe` text).
#[derive(Debug, Default, Clone, Copy)]
pub struct RegExe;

fn hkcu_subkey(key: &str) -> Result<&str, InstallError> {
    key.strip_prefix("HKCU\\")
        .filter(|path| !path.is_empty())
        .ok_or_else(|| InstallError::Registry("expected a per-user registry key".into()))
}

impl Registry for RegExe {
    fn set_default(&self, key: &str, value: &str) -> Result<(), InstallError> {
        let path = hkcu_subkey(key)?;
        #[cfg(windows)]
        {
            use winreg::{RegKey, enums::HKEY_CURRENT_USER};
            let (subkey, _) = RegKey::predef(HKEY_CURRENT_USER)
                .create_subkey(path)
                .map_err(|error| InstallError::Registry(error.to_string()))?;
            subkey
                .set_value("", &value)
                .map_err(|error| InstallError::Registry(error.to_string()))?;
            Ok(())
        }
        #[cfg(not(windows))]
        {
            let _ = (path, value);
            Err(InstallError::Registry(
                "the Windows registry is only available on Windows".into(),
            ))
        }
    }

    fn default_value(&self, key: &str) -> Result<Option<String>, InstallError> {
        #[cfg(windows)]
        {
            use winreg::{RegKey, enums::HKEY_CURRENT_USER};
            let path = hkcu_subkey(key)?;
            match RegKey::predef(HKEY_CURRENT_USER)
                .open_subkey(path)
                .and_then(|key| key.get_value(""))
            {
                Ok(value) => Ok(Some(value)),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(error) => Err(error.into()),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = key;
            Ok(None)
        }
    }

    fn delete(&self, key: &str) -> Result<(), InstallError> {
        let path = hkcu_subkey(key)?;
        #[cfg(windows)]
        {
            use winreg::{RegKey, enums::HKEY_CURRENT_USER};
            match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(path) {
                Ok(()) => Ok(()),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
                Err(error) => Err(InstallError::Registry(error.to_string())),
            }
        }
        #[cfg(not(windows))]
        {
            let _ = path;
            Ok(())
        }
    }
}

/// An in-memory registry, for tests on any OS.
#[derive(Debug, Default)]
pub struct MemoryRegistry {
    keys: Mutex<BTreeMap<String, String>>,
}

impl MemoryRegistry {
    pub fn new() -> MemoryRegistry {
        MemoryRegistry::default()
    }

    /// Every key and its default value.
    pub fn snapshot(&self) -> BTreeMap<String, String> {
        match self.keys.lock() {
            Ok(keys) => keys.clone(),
            Err(poisoned) => poisoned.into_inner().clone(),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut BTreeMap<String, String>) -> T) -> T {
        match self.keys.lock() {
            Ok(mut keys) => f(&mut keys),
            Err(poisoned) => f(&mut poisoned.into_inner()),
        }
    }
}

impl Registry for MemoryRegistry {
    fn set_default(&self, key: &str, value: &str) -> Result<(), InstallError> {
        self.with(|keys| keys.insert(key.to_string(), value.to_string()));
        Ok(())
    }

    fn default_value(&self, key: &str) -> Result<Option<String>, InstallError> {
        Ok(self.with(|keys| keys.get(key).cloned()))
    }

    fn delete(&self, key: &str) -> Result<(), InstallError> {
        self.with(|keys| keys.remove(key));
        Ok(())
    }
}

static REG_EXE: RegExe = RegExe;

/// OpenPly's per-user data directory (archive, logs, host manifest). Shared with the desktop app
/// through `openply_core::paths`, so both open the same archive.
pub fn data_dir() -> PathBuf {
    openply_core::paths::default_data_dir()
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not change the native-messaging registration: {0}")]
    Registry(String),
    #[error(
        "a Chromium extension id is exactly 32 letters from a to p, as chrome://extensions shows it"
    )]
    InvalidExtensionId,
    #[error("{0} needs an extension id for this host name")]
    MissingExtensionId(&'static str),
    #[error("the host path must be absolute: {0}")]
    RelativeExecutable(PathBuf),
}

/// What [`Installer::install`] did, so the settings UI can tell the user exactly what changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    pub browser: BrowserTarget,
    pub host: NativeHost,
    pub manifest_path: PathBuf,
    /// Registry key on Windows, `None` on macOS/Linux (the file location is the registration).
    pub registry_key: Option<String>,
}

/// Why a manifest that exists does not connect the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    /// The manifest file is not JSON.
    Unreadable,
    /// The manifest names another host.
    OtherHost,
    /// The manifest does not allow OpenPly's extension (older registrations allow OpenSkak only).
    ExtensionMissing,
    /// The manifest allows something OpenPly would never write, such as a wildcard.
    ExtensionUnknown,
    /// The program the manifest points at is gone.
    ProgramMissing,
    /// Windows: the registry key could not be read, is missing or points elsewhere.
    Registry,
}

impl Problem {
    /// Stable code for the app, which words it in the user's language.
    pub fn code(self) -> &'static str {
        match self {
            Problem::Unreadable => "unreadable",
            Problem::OtherHost => "other_host",
            Problem::ExtensionMissing => "extension_missing",
            Problem::ExtensionUnknown => "extension_unknown",
            Problem::ProgramMissing => "program_missing",
            Problem::Registry => "registry",
        }
    }
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Problem::Unreadable => "the manifest is not valid JSON",
            Problem::OtherHost => "the manifest registers a different host",
            Problem::ExtensionMissing => "the manifest does not allow the OpenPly extension",
            Problem::ExtensionUnknown => "the manifest allows an extension OpenPly does not know",
            Problem::ProgramMissing => "the host binary the manifest points at is missing",
            Problem::Registry => "the registry key is missing or points at another manifest",
        })
    }
}

/// One browser's registration as it is on disk right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BrowserStatus {
    pub browser: BrowserTarget,
    /// The browser has a profile for this user (it has been run at least once).
    pub detected: bool,
    /// The manifest exists, names this host, allows OpenPly's extension and nothing unknown, points
    /// at a binary that is still there and, on Windows, is the one the registry key points at.
    pub installed: bool,
    /// Where the manifest is (or would be written).
    pub manifest_path: PathBuf,
    /// The registry key, when installed on Windows.
    pub registry_key: Option<String>,
    /// The Chromium extension id the manifest allows: the optional second client when there is one,
    /// else OpenPly's own. Also set for a manifest with a problem, so a repair can keep the client.
    pub extension_id: Option<String>,
    /// The program the manifest starts.
    pub program: Option<PathBuf>,
    /// Why a manifest that exists does not count as installed.
    pub problem: Option<Problem>,
}

/// Registers, removes and reads back the host for one platform layout.
pub struct Installer<'a> {
    platform: Platform,
    dirs: UserDirs,
    registry: &'a dyn Registry,
}

impl Installer<'static> {
    /// This machine: the running OS, the user's real directories and, on Windows, `reg.exe`.
    pub fn current() -> Installer<'static> {
        Installer::new(Platform::current(), UserDirs::current(), &REG_EXE)
    }
}

impl<'a> Installer<'a> {
    pub fn new(platform: Platform, dirs: UserDirs, registry: &'a dyn Registry) -> Installer<'a> {
        Installer {
            platform,
            dirs,
            registry,
        }
    }

    pub fn platform(&self) -> Platform {
        self.platform
    }

    pub fn dirs(&self) -> &UserDirs {
        &self.dirs
    }

    /// Where `browser`'s manifest for `host` is written, for this user.
    ///
    /// * Windows: OpenPly's data directory (`native-messaging/<name>.json` for Firefox, as before;
    ///   `native-messaging/<browser>/<name>.json` for the others), found through the registry.
    /// * macOS: `~/Library/Application Support/<vendor>/NativeMessagingHosts/<name>.json`.
    /// * Linux: `~/.mozilla/native-messaging-hosts/<name>.json` for Firefox,
    ///   `$XDG_CONFIG_HOME/<browser>/NativeMessagingHosts/<name>.json` for the others.
    pub fn manifest_path(&self, browser: BrowserTarget, host: NativeHost) -> PathBuf {
        let file = format!("{}.json", host.name());
        let dirs = &self.dirs;
        match (self.platform, browser) {
            (Platform::Windows, BrowserTarget::Firefox) => {
                dirs.openply_data.join("native-messaging").join(file)
            }
            (Platform::Windows, _) => dirs
                .openply_data
                .join("native-messaging")
                .join(browser.id())
                .join(file),
            (Platform::MacOs, _) => join_all(
                &dirs.home.join("Library").join("Application Support"),
                browser.macos_dir(),
            )
            .join("NativeMessagingHosts")
            .join(file),
            (Platform::Linux, BrowserTarget::Firefox) => dirs
                .home
                .join(".mozilla")
                .join("native-messaging-hosts")
                .join(file),
            (Platform::Linux, _) => join_all(&dirs.config, browser.linux_dir())
                .join("NativeMessagingHosts")
                .join(file),
        }
    }

    /// The registry key for `browser`, on Windows only.
    pub fn registry_key(&self, browser: BrowserTarget, host: NativeHost) -> Option<String> {
        (self.platform == Platform::Windows).then(|| browser.registry_key(host.name()))
    }

    /// Files whose presence means the browser has a profile for this user: Firefox's
    /// `profiles.ini`, a Chromium browser's `Local State`. Writing a manifest never creates them.
    pub fn profile_markers(&self, browser: BrowserTarget) -> Vec<PathBuf> {
        let dirs = &self.dirs;
        let support = dirs.home.join("Library").join("Application Support");
        match (self.platform, browser) {
            (Platform::Windows, BrowserTarget::Firefox) => {
                vec![join_all(&dirs.config, browser.windows_dir()).join("profiles.ini")]
            }
            (Platform::Windows, _) => vec![
                join_all(&dirs.local_data, browser.windows_dir())
                    .join("User Data")
                    .join("Local State"),
            ],
            (Platform::MacOs, BrowserTarget::Firefox) => {
                vec![support.join("Firefox").join("profiles.ini")]
            }
            (Platform::MacOs, _) => {
                vec![join_all(&support, browser.macos_dir()).join("Local State")]
            }
            (Platform::Linux, BrowserTarget::Firefox) => vec![
                dirs.home
                    .join(".mozilla")
                    .join("firefox")
                    .join("profiles.ini"),
                dirs.config
                    .join("mozilla")
                    .join("firefox")
                    .join("profiles.ini"),
            ],
            (Platform::Linux, _) => {
                vec![join_all(&dirs.config, browser.linux_dir()).join("Local State")]
            }
        }
    }

    pub fn detected(&self, browser: BrowserTarget) -> bool {
        self.profile_markers(browser)
            .iter()
            .any(|marker| marker.is_file())
    }

    /// Writes `browser`'s manifest and registers it for the current user. No admin rights, no
    /// system paths. Running it again rewrites the same file and key.
    pub fn install(
        &self,
        browser: BrowserTarget,
        host: NativeHost,
        executable: &Path,
        extension: Option<&ChromiumExtensionId>,
    ) -> Result<InstallReport, InstallError> {
        if !self.is_absolute(executable) {
            return Err(InstallError::RelativeExecutable(executable.to_path_buf()));
        }
        let manifest = HostManifest::for_browser(browser, host, executable, extension)?;
        let path = self.manifest_path(browser, host);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let previous = match std::fs::read(&path) {
            Ok(bytes) => Some(bytes),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(InstallError::Io(error)),
        };
        std::fs::write(&path, manifest.to_json_pretty())?;
        let registry_key = self.registry_key(browser, host);
        if let Some(key) = &registry_key
            && let Err(error) = self.registry.set_default(key, &path.to_string_lossy())
        {
            // Roll back: restore the prior manifest on repair, or delete a brand-new file so
            // nothing is left half-registered.
            match previous {
                Some(bytes) => {
                    let _ = std::fs::write(&path, bytes);
                }
                None => {
                    let _ = std::fs::remove_file(&path);
                }
            }
            return Err(error);
        }
        Ok(InstallReport {
            browser,
            host,
            manifest_path: path,
            registry_key,
        })
    }

    /// Removes `browser`'s registration and manifest file. Missing entries are not an error, and
    /// other browsers' registrations are untouched.
    pub fn uninstall(&self, browser: BrowserTarget, host: NativeHost) -> Result<(), InstallError> {
        if let Some(key) = self.registry_key(browser, host) {
            self.registry.delete(&key)?;
        }
        match std::fs::remove_file(self.manifest_path(browser, host)) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(InstallError::Io(error)),
        }
    }

    /// Reads `browser`'s registration back from disk (and the registry on Windows).
    pub fn status(&self, browser: BrowserTarget, host: NativeHost) -> BrowserStatus {
        let manifest_path = self.manifest_path(browser, host);
        let detected = self.detected(browser);
        let mut status = BrowserStatus {
            browser,
            detected,
            installed: false,
            manifest_path: manifest_path.clone(),
            registry_key: None,
            extension_id: None,
            program: None,
            problem: None,
        };
        let text = match std::fs::read_to_string(&manifest_path) {
            Ok(text) => text,
            // No manifest: simply not installed.
            Err(_) => return status,
        };
        let value: serde_json::Value = serde_json::from_str(&text).unwrap_or_default();
        status.extension_id = chromium_client(browser, host, &value);
        status.program = value
            .get("path")
            .and_then(|path| path.as_str())
            .map(PathBuf::from);
        match self.check_manifest(browser, host, &manifest_path, &value) {
            Ok(()) => {
                status.installed = true;
                status.registry_key = self.registry_key(browser, host);
            }
            Err(problem) => {
                tracing::warn!(
                    browser = browser.id(),
                    manifest = %manifest_path.display(),
                    %problem,
                    "the Ply Link manifest is present but not usable"
                );
                status.problem = Some(problem);
            }
        }
        status
    }

    /// Every browser's registration, in [`BrowserTarget::ALL`] order.
    pub fn statuses(&self, host: NativeHost) -> Vec<BrowserStatus> {
        BrowserTarget::ALL
            .into_iter()
            .map(|browser| self.status(browser, host))
            .collect()
    }

    /// `Ok` when the manifest is ours and usable; otherwise why not.
    fn check_manifest(
        &self,
        browser: BrowserTarget,
        host: NativeHost,
        manifest_path: &Path,
        value: &serde_json::Value,
    ) -> Result<(), Problem> {
        if !value.is_object() {
            return Err(Problem::Unreadable);
        }
        if value.get("name").and_then(|name| name.as_str()) != Some(host.name()) {
            return Err(Problem::OtherHost);
        }
        match browser.format() {
            ManifestFormat::Firefox => {
                let known = firefox_callers(host);
                let allowed = callers(value, "allowed_extensions");
                if allowed.iter().any(|id| !known.contains(id)) {
                    return Err(Problem::ExtensionUnknown);
                }
                if !allowed.contains(&known[0]) {
                    return Err(Problem::ExtensionMissing);
                }
            }
            ManifestFormat::Chromium => {
                let allowed: Option<Vec<ChromiumExtensionId>> = callers(value, "allowed_origins")
                    .into_iter()
                    .map(ChromiumExtensionId::from_origin)
                    .collect();
                let allowed = allowed.ok_or(Problem::ExtensionUnknown)?;
                let required = required_origin(host);
                if allowed.is_empty() || required.as_ref().is_some_and(|id| !allowed.contains(id)) {
                    return Err(Problem::ExtensionMissing);
                }
                if allowed.len() > 1 + usize::from(required.is_some()) {
                    return Err(Problem::ExtensionUnknown);
                }
            }
        }
        let binary = value
            .get("path")
            .and_then(|path| path.as_str())
            .map(Path::new);
        if !binary.is_some_and(Path::is_file) {
            return Err(Problem::ProgramMissing);
        }
        if let Some(key) = self.registry_key(browser, host) {
            let registered = self
                .registry
                .default_value(&key)
                .map_err(|_| Problem::Registry)?;
            let ours = registered
                .is_some_and(|value| same_windows_path(&value, &manifest_path.to_string_lossy()));
            if !ours {
                return Err(Problem::Registry);
            }
        }
        Ok(())
    }

    fn is_absolute(&self, path: &Path) -> bool {
        if path.is_absolute() {
            return true;
        }
        // Resolving a Windows layout from another OS (tests): `C:\…` and `\\server\…` are absolute.
        if self.platform == Platform::Windows {
            let text = path.to_string_lossy();
            let bytes = text.as_bytes();
            let drive = bytes.len() > 2
                && bytes[0].is_ascii_alphabetic()
                && bytes[1] == b':'
                && (bytes[2] == b'\\' || bytes[2] == b'/');
            return drive || text.starts_with(r"\\");
        }
        false
    }
}

/// The allowlist under `key`. An entry that is not a string reads as empty, which nothing allows.
fn callers<'v>(manifest: &'v serde_json::Value, key: &str) -> Vec<&'v str> {
    manifest
        .get(key)
        .and_then(|list| list.as_array())
        .map(|list| list.iter().map(|id| id.as_str().unwrap_or("")).collect())
        .unwrap_or_default()
}

/// See [`BrowserStatus::extension_id`].
fn chromium_client(
    browser: BrowserTarget,
    host: NativeHost,
    manifest: &serde_json::Value,
) -> Option<String> {
    if browser.format() != ManifestFormat::Chromium {
        return None;
    }
    let ids: Vec<ChromiumExtensionId> = callers(manifest, "allowed_origins")
        .into_iter()
        .filter_map(ChromiumExtensionId::from_origin)
        .collect();
    let own = required_origin(host);
    ids.iter()
        .find(|id| own.as_ref() != Some(id))
        .or(ids.first())
        .map(|id| id.as_str().to_string())
}

/// Windows paths compare case-insensitively and either slash separates.
fn same_windows_path(a: &str, b: &str) -> bool {
    let normalise = |text: &str| text.replace('/', "\\").to_lowercase();
    normalise(a) == normalise(b)
}

/// Where the Firefox manifest file is written for this user.
pub fn manifest_path(host: NativeHost) -> PathBuf {
    Installer::current().manifest_path(BrowserTarget::Firefox, host)
}

/// Writes the Firefox manifest and registers it for the current user.
pub fn install(host: NativeHost, executable: &Path) -> Result<InstallReport, InstallError> {
    Installer::current().install(BrowserTarget::Firefox, host, executable, None)
}

/// Removes the Firefox registration and the manifest file. Missing entries are not an error.
pub fn uninstall(host: NativeHost) -> Result<(), InstallError> {
    Installer::current().uninstall(BrowserTarget::Firefox, host)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV_ID: &str = "abcdefghijklmnopabcdefghijklmnop";

    fn dev_id() -> ChromiumExtensionId {
        ChromiumExtensionId::parse(DEV_ID).unwrap()
    }

    #[test]
    fn manifest_json_matches_firefox_fields() {
        let manifest = HostManifest::new(
            NativeHost::OpenPly,
            Path::new("C:\\Program Files\\OpenPly\\openply-link.exe"),
        );
        let value = manifest.to_json();
        assert_eq!(value["name"], "openply_link");
        assert_eq!(value["type"], "stdio");
        assert_eq!(
            value["allowed_extensions"],
            serde_json::json!([OPENPLY_EXTENSION_ID, EXTENSION_ID])
        );
        assert_eq!(
            value["path"],
            "C:\\Program Files\\OpenPly\\openply-link.exe"
        );
        assert_eq!(
            value.as_object().map(|map| map.len()),
            Some(5),
            "Firefox ignores nothing it does not know here; keep the set minimal"
        );
    }

    #[test]
    fn chromium_manifest_json_uses_allowed_origins() {
        let manifest = HostManifest::chromium(
            NativeHost::OpenPly,
            Path::new("/opt/openply/openply-link"),
            &dev_id(),
        );
        let value = manifest.to_json();
        assert_eq!(
            value,
            serde_json::json!({
                "name": "openply_link",
                "description": "OpenPly Ply Link native-messaging host",
                "path": "/opt/openply/openply-link",
                "type": "stdio",
                "allowed_origins": [format!("chrome-extension://{DEV_ID}/")],
            })
        );
        assert!(
            value.get("allowed_extensions").is_none(),
            "Chromium refuses a manifest that carries Firefox's key"
        );
    }

    #[test]
    fn for_browser_picks_the_dialect_and_always_allows_the_openply_extension() {
        let exe = Path::new("/opt/openply-link");
        let firefox =
            HostManifest::for_browser(BrowserTarget::Firefox, NativeHost::OpenPly, exe, None)
                .unwrap();
        assert!(matches!(firefox.allowed, AllowedCallers::Extensions(_)));
        let firefox_with_id = HostManifest::for_browser(
            BrowserTarget::Firefox,
            NativeHost::OpenPly,
            exe,
            Some(&dev_id()),
        )
        .unwrap();
        assert_eq!(
            firefox_with_id, firefox,
            "Firefox never takes a Chromium id"
        );

        for browser in [
            BrowserTarget::Chrome,
            BrowserTarget::Edge,
            BrowserTarget::Brave,
            BrowserTarget::Chromium,
        ] {
            let manifest =
                HostManifest::for_browser(browser, NativeHost::OpenPly, exe, Some(&dev_id()))
                    .unwrap();
            let own = ChromiumExtensionId::pinned().unwrap();
            assert_eq!(
                manifest.allowed,
                AllowedCallers::Origins(vec![own.clone(), dev_id()])
            );
            for extension in [None, Some(&own)] {
                let manifest =
                    HostManifest::for_browser(browser, NativeHost::OpenPly, exe, extension)
                        .unwrap();
                assert_eq!(manifest.allowed, AllowedCallers::Origins(vec![own.clone()]));
            }
        }
    }

    #[test]
    fn the_shipped_extension_has_the_ids_the_host_allows() {
        let manifest: serde_json::Value =
            serde_json::from_str(include_str!("../../../extension/manifest.json")).unwrap();
        assert_eq!(
            manifest["browser_specific_settings"]["gecko"]["id"],
            OPENPLY_EXTENSION_ID
        );
        // The Chromium id is derived from `key`; `extension/tests` checks that they match.
        let id = PINNED_CHROMIUM_EXTENSION_ID.unwrap();
        assert_eq!(ChromiumExtensionId::pinned().unwrap().as_str(), id);
        assert!(include_str!("../../../extension/tests/manifest.test.mjs").contains(id));
    }

    #[test]
    fn extension_ids_are_strictly_32_letters_a_to_p() {
        assert_eq!(dev_id().as_str(), DEV_ID);
        assert_eq!(
            ChromiumExtensionId::parse(&format!("  {DEV_ID}\n"))
                .unwrap()
                .as_str(),
            DEV_ID,
            "a paste with whitespace around it is fine"
        );
        let invalid = [
            "",
            "*",
            "chrome-extension://*/",
            &format!("chrome-extension://{DEV_ID}/"),
            "abcdefghijklmnopabcdefghijklmno",   // 31
            "abcdefghijklmnopabcdefghijklmnopa", // 33
            "abcdefghijklmnopabcdefghijklmnoq",  // q is outside a-p
            "ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP",  // upper case
            "abcdefghijklmnop*bcdefghijklmnop",
            "abcdefghijklmnop bcdefghijklmnop",
            "0123456789abcdef0123456789abcdef", // hex is not the alphabet
            EXTENSION_ID,
            "ábcdefghijklmnopabcdefghijklmno", // multi-byte
        ];
        for text in invalid {
            assert!(
                matches!(
                    ChromiumExtensionId::parse(text),
                    Err(InstallError::InvalidExtensionId)
                ),
                "{text:?} must be refused"
            );
        }
    }

    #[test]
    fn origins_round_trip_only_in_the_exact_form() {
        let id = dev_id();
        assert_eq!(id.origin(), format!("chrome-extension://{DEV_ID}/"));
        assert_eq!(ChromiumExtensionId::from_origin(&id.origin()), Some(id));
        for origin in [
            format!("chrome-extension://{DEV_ID}"),
            format!("chrome-extension://{DEV_ID}/*"),
            format!("chrome-extension:// {DEV_ID}/"),
            format!("moz-extension://{DEV_ID}/"),
            "chrome-extension://*/".to_string(),
        ] {
            assert_eq!(ChromiumExtensionId::from_origin(&origin), None, "{origin}");
        }
    }

    #[test]
    fn legacy_manifest_keeps_the_openskak_name_and_id() {
        let manifest = HostManifest::new(NativeHost::LegacyCompat, Path::new("/opt/openply-link"));
        let value = manifest.to_json();
        assert_eq!(value["name"], "openskak_desktop");
        assert_eq!(
            value["allowed_extensions"],
            serde_json::json!([EXTENSION_ID])
        );
    }

    #[test]
    fn registry_key_is_per_user() {
        assert_eq!(
            registry_key("openply_link"),
            r"HKCU\Software\Mozilla\NativeMessagingHosts\openply_link"
        );
        assert!(registry_key("openply_link").starts_with("HKCU"));
    }

    #[test]
    fn every_browser_has_its_own_per_user_registry_key() {
        let keys: Vec<String> = BrowserTarget::ALL
            .into_iter()
            .map(|browser| browser.registry_key("openply_link"))
            .collect();
        assert_eq!(
            keys,
            [
                r"HKCU\Software\Mozilla\NativeMessagingHosts\openply_link",
                r"HKCU\Software\Google\Chrome\NativeMessagingHosts\openply_link",
                r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\openply_link",
                r"HKCU\Software\BraveSoftware\Brave-Browser\NativeMessagingHosts\openply_link",
                r"HKCU\Software\Chromium\NativeMessagingHosts\openply_link",
            ]
        );
    }

    #[test]
    fn browser_ids_round_trip() {
        for browser in BrowserTarget::ALL {
            assert_eq!(BrowserTarget::from_id(browser.id()), Some(browser));
        }
        assert_eq!(BrowserTarget::from_id("vivaldi"), None);
        assert_eq!(BrowserTarget::from_id("Chrome"), None, "ids are lower case");
        assert_eq!(BrowserTarget::Firefox.format(), ManifestFormat::Firefox);
        assert_eq!(BrowserTarget::Brave.format(), ManifestFormat::Chromium);
    }

    #[test]
    fn host_names_round_trip() {
        assert_eq!(NativeHost::OpenPly.name(), "openply_link");
        assert_eq!(NativeHost::LegacyCompat.name(), "openskak_desktop");
        assert_eq!(
            NativeHost::from_name("openply_link"),
            Some(NativeHost::OpenPly)
        );
        assert_eq!(NativeHost::from_name("other"), None);
    }

    #[test]
    fn manifest_paths_are_per_user_and_named_after_the_host() {
        for host in [NativeHost::OpenPly, NativeHost::LegacyCompat] {
            let path = manifest_path(host);
            assert_eq!(
                path.file_name().unwrap().to_string_lossy(),
                format!("{}.json", host.name())
            );
            assert!(path.is_absolute() || path.starts_with("."), "{path:?}");
        }
    }

    fn fake_dirs() -> UserDirs {
        UserDirs {
            home: PathBuf::from("/home/me"),
            config: PathBuf::from("/home/me/.config"),
            local_data: PathBuf::from("/winlocal"),
            openply_data: PathBuf::from("/openply"),
        }
    }

    fn paths_for(platform: Platform) -> Vec<PathBuf> {
        let registry = MemoryRegistry::new();
        let installer = Installer::new(platform, fake_dirs(), &registry);
        BrowserTarget::ALL
            .into_iter()
            .map(|browser| installer.manifest_path(browser, NativeHost::OpenPly))
            .collect()
    }

    #[test]
    fn linux_paths_follow_each_browsers_user_directory() {
        let expected: Vec<PathBuf> = [
            "/home/me/.mozilla/native-messaging-hosts/openply_link.json",
            "/home/me/.config/google-chrome/NativeMessagingHosts/openply_link.json",
            "/home/me/.config/microsoft-edge/NativeMessagingHosts/openply_link.json",
            "/home/me/.config/BraveSoftware/Brave-Browser/NativeMessagingHosts/openply_link.json",
            "/home/me/.config/chromium/NativeMessagingHosts/openply_link.json",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        assert_eq!(paths_for(Platform::Linux), expected);
    }

    #[test]
    fn macos_paths_are_under_application_support() {
        let support = "/home/me/Library/Application Support";
        let expected: Vec<PathBuf> = [
            "Mozilla/NativeMessagingHosts/openply_link.json",
            "Google/Chrome/NativeMessagingHosts/openply_link.json",
            "Microsoft Edge/NativeMessagingHosts/openply_link.json",
            "BraveSoftware/Brave-Browser/NativeMessagingHosts/openply_link.json",
            "Chromium/NativeMessagingHosts/openply_link.json",
        ]
        .into_iter()
        .map(|tail| Path::new(support).join(tail))
        .collect();
        assert_eq!(paths_for(Platform::MacOs), expected);
    }

    #[test]
    fn windows_paths_keep_firefox_where_it_was_and_give_each_chromium_browser_a_folder() {
        let base = Path::new("/openply").join("native-messaging");
        let expected = vec![
            base.join("openply_link.json"),
            base.join("chrome").join("openply_link.json"),
            base.join("edge").join("openply_link.json"),
            base.join("brave").join("openply_link.json"),
            base.join("chromium").join("openply_link.json"),
        ];
        assert_eq!(paths_for(Platform::Windows), expected);
    }

    #[test]
    fn registry_keys_are_only_reported_on_windows() {
        let registry = MemoryRegistry::new();
        for platform in [Platform::Linux, Platform::MacOs] {
            let installer = Installer::new(platform, fake_dirs(), &registry);
            assert_eq!(
                installer.registry_key(BrowserTarget::Edge, NativeHost::OpenPly),
                None
            );
        }
        let windows = Installer::new(Platform::Windows, fake_dirs(), &registry);
        assert_eq!(
            windows.registry_key(BrowserTarget::Edge, NativeHost::OpenPly),
            Some(r"HKCU\Software\Microsoft\Edge\NativeMessagingHosts\openply_link".to_string())
        );
    }

    #[test]
    fn profile_markers_follow_each_platform() {
        let registry = MemoryRegistry::new();
        let windows = Installer::new(Platform::Windows, fake_dirs(), &registry);
        assert_eq!(
            windows.profile_markers(BrowserTarget::Chrome),
            vec![
                Path::new("/winlocal")
                    .join("Google")
                    .join("Chrome")
                    .join("User Data")
                    .join("Local State")
            ]
        );
        assert_eq!(
            windows.profile_markers(BrowserTarget::Firefox),
            vec![
                Path::new("/home/me/.config")
                    .join("Mozilla")
                    .join("Firefox")
                    .join("profiles.ini")
            ]
        );
        let mac = Installer::new(Platform::MacOs, fake_dirs(), &registry);
        assert_eq!(
            mac.profile_markers(BrowserTarget::Edge),
            vec![PathBuf::from(
                "/home/me/Library/Application Support/Microsoft Edge/Local State"
            )]
        );
        let linux = Installer::new(Platform::Linux, fake_dirs(), &registry);
        assert_eq!(
            linux.profile_markers(BrowserTarget::Brave),
            vec![PathBuf::from(
                "/home/me/.config/BraveSoftware/Brave-Browser/Local State"
            )]
        );
        assert_eq!(linux.profile_markers(BrowserTarget::Firefox).len(), 2);
    }

    #[test]
    fn pretty_json_is_valid_and_ends_with_a_newline() {
        let manifest = HostManifest::new(NativeHost::OpenPly, Path::new("/usr/bin/openply-link"));
        let text = manifest.to_json_pretty();
        assert!(text.ends_with('\n'));
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed, manifest.to_json());
    }

    #[cfg(windows)]
    #[test]
    fn registry_preserves_unicode_manifest_paths() {
        let dir = tempfile::tempdir().unwrap();
        let key = format!(
            r"HKCU\Software\OpenPlyTest-{}",
            dir.path().file_name().unwrap().to_string_lossy()
        );
        let path = r"C:\Users\Søren棋\AppData\openply_link.json";
        RegExe.set_default(&key, path).unwrap();
        let result = RegExe.default_value(&key);
        RegExe.delete(&key).unwrap();
        assert_eq!(result.unwrap().as_deref(), Some(path));
    }

    /// A temp layout with a host binary in it.
    struct Sandbox {
        _dir: tempfile::TempDir,
        dirs: UserDirs,
        exe: PathBuf,
    }

    fn sandbox() -> Sandbox {
        let dir = tempfile::tempdir().unwrap();
        let dirs = UserDirs::under(dir.path());
        let exe = dir.path().join("bin").join("openply-link");
        std::fs::create_dir_all(exe.parent().unwrap()).unwrap();
        std::fs::write(&exe, b"").unwrap();
        Sandbox {
            _dir: dir,
            dirs,
            exe,
        }
    }

    fn every_platform() -> [Platform; 3] {
        [Platform::Linux, Platform::MacOs, Platform::Windows]
    }

    #[test]
    fn install_is_idempotent_on_every_platform() {
        for platform in every_platform() {
            let sandbox = sandbox();
            let registry = MemoryRegistry::new();
            let installer = Installer::new(platform, sandbox.dirs.clone(), &registry);
            for browser in BrowserTarget::ALL {
                let first = installer
                    .install(browser, NativeHost::OpenPly, &sandbox.exe, Some(&dev_id()))
                    .unwrap();
                let text = std::fs::read_to_string(&first.manifest_path).unwrap();
                let registry_before = registry.snapshot();
                let second = installer
                    .install(browser, NativeHost::OpenPly, &sandbox.exe, Some(&dev_id()))
                    .unwrap();
                assert_eq!(first, second);
                assert_eq!(
                    std::fs::read_to_string(&second.manifest_path).unwrap(),
                    text
                );
                assert_eq!(registry.snapshot(), registry_before);
                assert!(
                    first.manifest_path.starts_with(sandbox._dir.path()),
                    "{platform:?} {browser:?}: nothing is written outside the user's dirs"
                );

                let status = installer.status(browser, NativeHost::OpenPly);
                assert!(status.installed, "{platform:?} {browser:?}: {status:?}");
                assert_eq!(status.problem, None);
                assert_eq!(status.manifest_path, first.manifest_path);
                assert_eq!(
                    status.extension_id.as_deref(),
                    (browser.format() == ManifestFormat::Chromium).then_some(DEV_ID)
                );
                assert_eq!(status.registry_key, first.registry_key);
                assert_eq!(
                    first.registry_key.is_some(),
                    platform == Platform::Windows,
                    "{platform:?}"
                );
            }
            if platform == Platform::Windows {
                let keys = registry.snapshot();
                assert_eq!(keys.len(), 5, "one key per browser");
                for browser in BrowserTarget::ALL {
                    let key = browser.registry_key("openply_link");
                    assert_eq!(
                        keys.get(&key).map(String::as_str),
                        Some(
                            &*installer
                                .manifest_path(browser, NativeHost::OpenPly)
                                .to_string_lossy()
                        )
                    );
                }
            } else {
                assert!(
                    registry.snapshot().is_empty(),
                    "{platform:?} has no registry"
                );
            }
        }
    }

    #[test]
    fn uninstall_removes_one_browser_and_is_idempotent() {
        for platform in every_platform() {
            let sandbox = sandbox();
            let registry = MemoryRegistry::new();
            let installer = Installer::new(platform, sandbox.dirs.clone(), &registry);
            for browser in BrowserTarget::ALL {
                installer
                    .install(browser, NativeHost::OpenPly, &sandbox.exe, Some(&dev_id()))
                    .unwrap();
            }

            installer
                .uninstall(BrowserTarget::Chrome, NativeHost::OpenPly)
                .unwrap();
            installer
                .uninstall(BrowserTarget::Chrome, NativeHost::OpenPly)
                .unwrap();
            let chrome = installer.status(BrowserTarget::Chrome, NativeHost::OpenPly);
            assert!(!chrome.installed);
            assert!(!chrome.manifest_path.exists());
            assert_eq!(chrome.problem, None);
            for browser in BrowserTarget::ALL
                .into_iter()
                .filter(|browser| *browser != BrowserTarget::Chrome)
            {
                assert!(
                    installer.status(browser, NativeHost::OpenPly).installed,
                    "{platform:?}: removing Chrome left {browser:?} alone"
                );
            }
            if platform == Platform::Windows {
                assert!(
                    !registry
                        .snapshot()
                        .contains_key(&BrowserTarget::Chrome.registry_key("openply_link"))
                );
                assert_eq!(registry.snapshot().len(), 4);
            }

            for browser in BrowserTarget::ALL {
                installer.uninstall(browser, NativeHost::OpenPly).unwrap();
                installer.uninstall(browser, NativeHost::OpenPly).unwrap();
            }
            assert!(
                installer
                    .statuses(NativeHost::OpenPly)
                    .iter()
                    .all(|status| !status.installed)
            );
            assert!(registry.snapshot().is_empty());
        }
    }

    #[test]
    fn uninstalling_what_was_never_installed_is_fine() {
        let sandbox = sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(Platform::Windows, sandbox.dirs.clone(), &registry);
        for browser in BrowserTarget::ALL {
            installer
                .uninstall(browser, NativeHost::LegacyCompat)
                .unwrap();
        }
    }

    #[test]
    fn the_openskak_name_needs_an_id_on_chromium_and_writes_nothing_without() {
        let sandbox = sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(Platform::Windows, sandbox.dirs.clone(), &registry);
        let error = installer
            .install(
                BrowserTarget::Edge,
                NativeHost::LegacyCompat,
                &sandbox.exe,
                None,
            )
            .unwrap_err();
        assert!(matches!(
            error,
            InstallError::MissingExtensionId("Microsoft Edge")
        ));
        assert!(
            !installer
                .manifest_path(BrowserTarget::Edge, NativeHost::LegacyCompat)
                .exists()
        );
        assert!(registry.snapshot().is_empty());
    }

    #[test]
    fn a_relative_host_path_is_refused() {
        let sandbox = sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(Platform::Linux, sandbox.dirs.clone(), &registry);
        assert!(matches!(
            installer.install(
                BrowserTarget::Firefox,
                NativeHost::OpenPly,
                Path::new("openply-link"),
                None
            ),
            Err(InstallError::RelativeExecutable(_))
        ));
    }

    #[test]
    fn status_explains_a_manifest_it_does_not_trust() {
        let sandbox = sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(Platform::Linux, sandbox.dirs.clone(), &registry);
        let path = installer.manifest_path(BrowserTarget::Chrome, NativeHost::OpenPly);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let exe = sandbox.exe.to_string_lossy().to_string();
        let own = ChromiumExtensionId::pinned().unwrap().origin();
        let dev = dev_id().origin();
        let manifest = |allowed: serde_json::Value| {
            serde_json::json!({"name": "openply_link", "path": exe, "type": "stdio",
                "allowed_origins": allowed})
        };
        let mut other_host = manifest(serde_json::json!([own]));
        other_host["name"] = "other".into();
        let mut moved = manifest(serde_json::json!([own]));
        moved["path"] = "/nowhere/openply-link".into();
        let mut firefox_dialect = manifest(serde_json::json!([]));
        firefox_dialect["allowed_extensions"] = serde_json::json!([OPENPLY_EXTENSION_ID]);
        let cases = [
            ("not json".to_string(), Problem::Unreadable),
            (other_host.to_string(), Problem::OtherHost),
            (moved.to_string(), Problem::ProgramMissing),
            (firefox_dialect.to_string(), Problem::ExtensionMissing),
            (
                manifest(serde_json::json!(["chrome-extension://*/"])).to_string(),
                Problem::ExtensionUnknown,
            ),
            (
                manifest(serde_json::json!([own, dev, dev])).to_string(),
                Problem::ExtensionUnknown,
            ),
            (
                manifest(serde_json::json!([own, 7])).to_string(),
                Problem::ExtensionUnknown,
            ),
            // What earlier versions wrote: OpenSkak only.
            (
                manifest(serde_json::json!([dev])).to_string(),
                Problem::ExtensionMissing,
            ),
        ];
        for (text, expected) in cases {
            std::fs::write(&path, &text).unwrap();
            let status = installer.status(BrowserTarget::Chrome, NativeHost::OpenPly);
            assert!(!status.installed, "{text}");
            assert_eq!(status.problem, Some(expected), "{text}");
        }
        assert_eq!(
            installer
                .status(BrowserTarget::Chrome, NativeHost::OpenPly)
                .extension_id
                .as_deref(),
            Some(DEV_ID),
            "a repair can keep the client that was allowed before"
        );

        let firefox = installer.manifest_path(BrowserTarget::Firefox, NativeHost::OpenPly);
        std::fs::create_dir_all(firefox.parent().unwrap()).unwrap();
        for (allowed, expected) in [
            (
                serde_json::json!([OPENPLY_EXTENSION_ID, "other@example.com"]),
                Some(Problem::ExtensionUnknown),
            ),
            (
                serde_json::json!([EXTENSION_ID]),
                Some(Problem::ExtensionMissing),
            ),
            (serde_json::json!([OPENPLY_EXTENSION_ID]), None),
        ] {
            let text = serde_json::json!({"name": "openply_link", "path": exe, "type": "stdio",
                "allowed_extensions": allowed});
            std::fs::write(&firefox, text.to_string()).unwrap();
            let status = installer.status(BrowserTarget::Firefox, NativeHost::OpenPly);
            assert_eq!(status.problem, expected, "{text}");
            assert_eq!(status.installed, expected.is_none());
        }
    }

    #[test]
    fn windows_status_needs_the_registry_to_point_at_the_manifest() {
        let sandbox = sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(Platform::Windows, sandbox.dirs.clone(), &registry);
        let report = installer
            .install(
                BrowserTarget::Brave,
                NativeHost::OpenPly,
                &sandbox.exe,
                Some(&dev_id()),
            )
            .unwrap();
        let key = report.registry_key.unwrap();

        registry
            .set_default(&key, &report.manifest_path.to_string_lossy().to_uppercase())
            .unwrap();
        assert!(
            installer
                .status(BrowserTarget::Brave, NativeHost::OpenPly)
                .installed,
            "Windows paths compare case-insensitively"
        );

        registry
            .set_default(&key, r"C:\Elsewhere\openply_link.json")
            .unwrap();
        let status = installer.status(BrowserTarget::Brave, NativeHost::OpenPly);
        assert!(!status.installed);
        assert_eq!(status.problem, Some(Problem::Registry));

        registry.delete(&key).unwrap();
        assert!(
            !installer
                .status(BrowserTarget::Brave, NativeHost::OpenPly)
                .installed
        );
    }

    #[test]
    fn detection_reads_profile_markers_not_manifest_folders() {
        let sandbox = sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(Platform::Linux, sandbox.dirs.clone(), &registry);
        assert!(
            BrowserTarget::ALL
                .into_iter()
                .all(|browser| !installer.detected(browser))
        );

        installer
            .install(
                BrowserTarget::Chrome,
                NativeHost::OpenPly,
                &sandbox.exe,
                Some(&dev_id()),
            )
            .unwrap();
        assert!(
            !installer.detected(BrowserTarget::Chrome),
            "writing a manifest does not make a browser appear"
        );

        let marker = installer.profile_markers(BrowserTarget::Chrome).remove(0);
        std::fs::write(&marker, b"{}").unwrap();
        assert!(installer.detected(BrowserTarget::Chrome));
        assert!(
            installer
                .status(BrowserTarget::Chrome, NativeHost::OpenPly)
                .detected
        );
        assert!(!installer.detected(BrowserTarget::Edge));
    }

    #[test]
    fn windows_drive_paths_count_as_absolute_for_a_windows_layout() {
        let registry = MemoryRegistry::new();
        let windows = Installer::new(Platform::Windows, fake_dirs(), &registry);
        assert!(windows.is_absolute(Path::new(r"C:\Program Files\OpenPly\openply-link.exe")));
        assert!(windows.is_absolute(Path::new(r"\\server\share\openply-link.exe")));
        assert!(!windows.is_absolute(Path::new(r"openply-link.exe")));
        let linux = Installer::new(Platform::Linux, fake_dirs(), &registry);
        assert!(!linux.is_absolute(Path::new("openply-link.exe")));
    }

    #[test]
    fn failed_registry_write_restores_previous_manifest_and_cleans_fresh_install() {
        struct FailingRegistry;
        impl Registry for FailingRegistry {
            fn set_default(&self, _key: &str, _value: &str) -> Result<(), InstallError> {
                Err(InstallError::Registry("access denied".into()))
            }
            fn default_value(&self, _key: &str) -> Result<Option<String>, InstallError> {
                Ok(None)
            }
            fn delete(&self, _key: &str) -> Result<(), InstallError> {
                Ok(())
            }
        }

        let sandbox = sandbox();
        let good_registry = MemoryRegistry::new();
        let installer = Installer::new(Platform::Windows, sandbox.dirs.clone(), &good_registry);
        let report = installer
            .install(
                BrowserTarget::Firefox,
                NativeHost::OpenPly,
                &sandbox.exe,
                None,
            )
            .unwrap();
        let original = std::fs::read(&report.manifest_path).unwrap();

        // A failed registry write during repair must restore the previous manifest instead of
        // deleting it.
        let failing = Installer::new(Platform::Windows, sandbox.dirs.clone(), &FailingRegistry);
        let new_exe = sandbox.exe.with_file_name("openply-link-v2.exe");
        let err = failing
            .install(BrowserTarget::Firefox, NativeHost::OpenPly, &new_exe, None)
            .unwrap_err();
        assert!(matches!(err, InstallError::Registry(_)));
        assert_eq!(std::fs::read(&report.manifest_path).unwrap(), original);

        // A failed registry write on a brand-new install still removes the newly created file.
        let chrome_path = failing.manifest_path(BrowserTarget::Chrome, NativeHost::OpenPly);
        assert!(!chrome_path.exists());
        let err = failing
            .install(
                BrowserTarget::Chrome,
                NativeHost::OpenPly,
                &sandbox.exe,
                None,
            )
            .unwrap_err();
        assert!(matches!(err, InstallError::Registry(_)));
        assert!(!chrome_path.exists());
    }

    #[test]
    fn reg_exe_rejects_non_hkcu_keys() {
        assert!(matches!(
            RegExe.set_default(r"HKLM\Software\Example", "x"),
            Err(InstallError::Registry(_))
        ));
        assert!(matches!(
            RegExe.delete(r"HKLM\Software\Example"),
            Err(InstallError::Registry(_))
        ));
    }
}
