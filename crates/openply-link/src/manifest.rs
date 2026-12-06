//! Native-messaging host manifest install/uninstall for Firefox (Windows registry
//! `HKCU\Software\Mozilla\NativeMessagingHosts\<name>`, macOS/Linux manifest directories).
//! Installed only on explicit user action from OpenPly settings, never silently.
//!
//! Two names are supported:
//!
//! * [`NativeHost::OpenPly`] — `openply_link`, the name v2 extensions connect to.
//! * [`NativeHost::LegacyCompat`] — `openskak_desktop`, the name OpenSkak 1.0.0 asks for. Taking
//!   that name over replaces the user's existing Node host, so it is a separate, explicit choice
//!   (see `spec/link/README.md`).

use std::path::{Path, PathBuf};
use std::process::Command;

/// Gecko id of the only extension allowed to talk to the host (OpenSkak's `public/manifest.json`).
pub const EXTENSION_ID: &str = "openskak@experiencesxp.github.io";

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

/// The manifest Firefox reads. `type` is always `stdio`: the host is a local binary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostManifest {
    pub name: String,
    pub description: String,
    pub path: PathBuf,
    pub allowed_extensions: Vec<String>,
}

impl HostManifest {
    pub fn new(host: NativeHost, executable: &Path) -> HostManifest {
        HostManifest {
            name: host.name().to_string(),
            description: host.description().to_string(),
            path: executable.to_path_buf(),
            allowed_extensions: vec![EXTENSION_ID.to_string()],
        }
    }

    /// The exact JSON Firefox expects. On Windows the path uses backslashes.
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::json!({
            "name": self.name,
            "description": self.description,
            "path": self.path.to_string_lossy(),
            "type": "stdio",
            "allowed_extensions": self.allowed_extensions,
        })
    }

    pub fn to_json_pretty(&self) -> String {
        format!(
            "{}\n",
            serde_json::to_string_pretty(&self.to_json()).unwrap_or_default()
        )
    }
}

/// Windows registry key holding the manifest path for a host name.
pub fn registry_key(name: &str) -> String {
    format!(r"HKCU\Software\Mozilla\NativeMessagingHosts\{name}")
}

/// Where the manifest file is written for this user.
pub fn manifest_path(host: NativeHost) -> PathBuf {
    let file = format!("{}.json", host.name());
    if cfg!(target_os = "windows") {
        data_dir().join("native-messaging").join(file)
    } else if cfg!(target_os = "macos") {
        home_dir()
            .join("Library")
            .join("Application Support")
            .join("Mozilla")
            .join("NativeMessagingHosts")
            .join(file)
    } else {
        home_dir()
            .join(".mozilla")
            .join("native-messaging-hosts")
            .join(file)
    }
}

/// OpenPly's per-user data directory (archive, logs, host manifest). Shared with the desktop app
/// through `openply_core::paths`, so both open the same archive.
pub fn data_dir() -> PathBuf {
    openply_core::paths::default_data_dir()
}

fn home_dir() -> PathBuf {
    directories::BaseDirs::new()
        .map(|dirs| dirs.home_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("."))
}

#[derive(Debug, thiserror::Error)]
pub enum InstallError {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("could not change the native-messaging registration: {0}")]
    Registry(String),
}

/// What [`install`] did, so the settings UI can tell the user exactly what changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallReport {
    pub host: NativeHost,
    pub manifest_path: PathBuf,
    /// Registry key on Windows, `None` on macOS/Linux (the file location is the registration).
    pub registry_key: Option<String>,
}

/// Writes the manifest and registers it for the current user. No admin rights, no system paths.
pub fn install(host: NativeHost, executable: &Path) -> Result<InstallReport, InstallError> {
    let manifest = HostManifest::new(host, executable);
    let path = manifest_path(host);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, manifest.to_json_pretty())?;
    if cfg!(target_os = "windows") {
        let key = registry_key(host.name());
        // `reg.exe` writes HKCU only; the default value holds the manifest path.
        let output = Command::new("reg.exe")
            .args([
                "add",
                &key,
                "/ve",
                "/t",
                "REG_SZ",
                "/d",
                &path.to_string_lossy(),
                "/f",
            ])
            .output()?;
        if !output.status.success() {
            return Err(InstallError::Registry(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        return Ok(InstallReport {
            host,
            manifest_path: path,
            registry_key: Some(key),
        });
    }
    Ok(InstallReport {
        host,
        manifest_path: path,
        registry_key: None,
    })
}

/// Removes the registration and the manifest file. Missing entries are not an error.
pub fn uninstall(host: NativeHost) -> Result<(), InstallError> {
    if cfg!(target_os = "windows") {
        let key = registry_key(host.name());
        // A missing key is the desired end state. Ask whether it exists first (exit code, not the
        // localised error text), so a non-English Windows does not report a failure.
        let exists = Command::new("reg.exe")
            .args(["query", &key])
            .output()?
            .status
            .success();
        if !exists {
            return remove_manifest(host);
        }
        let output = Command::new("reg.exe")
            .args(["delete", &key, "/f"])
            .output()?;
        // The English messages remain a fallback for a key removed between the two calls.
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).to_lowercase();
            if !stderr.contains("unable to find") && !stderr.contains("cannot find") {
                return Err(InstallError::Registry(stderr.trim().to_string()));
            }
        }
    }
    remove_manifest(host)
}

fn remove_manifest(host: NativeHost) -> Result<(), InstallError> {
    let path = manifest_path(host);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(InstallError::Io(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
            serde_json::json!([EXTENSION_ID])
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
    fn legacy_manifest_keeps_the_openskak_name_and_id() {
        let manifest = HostManifest::new(NativeHost::LegacyCompat, Path::new("/opt/openply-link"));
        let value = manifest.to_json();
        assert_eq!(value["name"], "openskak_desktop");
        assert_eq!(value["allowed_extensions"][0], EXTENSION_ID);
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

    #[test]
    fn pretty_json_is_valid_and_ends_with_a_newline() {
        let manifest = HostManifest::new(NativeHost::OpenPly, Path::new("/usr/bin/openply-link"));
        let text = manifest.to_json_pretty();
        assert!(text.ends_with('\n'));
        let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(parsed, manifest.to_json());
    }
}
