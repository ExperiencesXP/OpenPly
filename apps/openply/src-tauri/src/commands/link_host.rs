//! Ply Link native-messaging host registration, status inspection, connection checking
//! and binary lookup on [`Backend`].

use std::path::{Path, PathBuf};

use openply_link::manifest::{
    BrowserStatus, BrowserTarget, ChromiumExtensionId, Installer, ManifestFormat, NativeHost,
};
use serde::Serialize;

use super::Backend;
use crate::error::AppError;

/// Environment override for the `openply-link` binary the settings can register.
pub const LINK_EXE_ENV: &str = "OPENPLY_LINK_PATH";

/// The Ply Link registrations on disk, after an install, an uninstall or a status read.
///
/// The four top-level fields describe the Firefox registration, as they always have; `browsers`
/// lists every supported browser (Firefox first).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkHostReport {
    pub installed: bool,
    pub host: String,
    pub manifest_path: String,
    pub registry_key: Option<String>,
    pub browsers: Vec<LinkBrowserStatus>,
    /// The Chromium id of OpenPly's own extension.
    pub pinned_chromium_extension_id: Option<String>,
}

/// One browser's Ply Link registration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkBrowserStatus {
    /// `firefox`, `chrome`, `edge`, `brave` or `chromium`.
    pub browser: String,
    pub label: String,
    /// The manifest dialect: `firefox` or `chromium`.
    pub format: String,
    /// The browser has a profile for this user.
    pub detected: bool,
    pub installed: bool,
    pub manifest_path: String,
    pub registry_key: Option<String>,
    /// The optional second client a Chromium manifest allows, else OpenPly's own extension.
    pub extension_id: Option<String>,
    /// Why a manifest that exists is not usable, as a stable code (`openply_link::manifest::Problem`).
    pub problem: Option<String>,
}

/// What the Ply Link connection check found for one browser.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LinkCheckReport {
    pub browser: String,
    pub ok: bool,
    /// See `openply_link::check::CheckResult::code`.
    pub code: String,
    /// The operating system's own message, when there is one.
    pub detail: Option<String>,
}

impl From<BrowserStatus> for LinkBrowserStatus {
    fn from(status: BrowserStatus) -> LinkBrowserStatus {
        LinkBrowserStatus {
            browser: status.browser.id().to_string(),
            label: status.browser.label().to_string(),
            format: status.browser.format().id().to_string(),
            detected: status.detected,
            installed: status.installed,
            manifest_path: status.manifest_path.to_string_lossy().to_string(),
            registry_key: status.registry_key,
            extension_id: status.extension_id,
            problem: status.problem.map(|problem| problem.code().to_string()),
        }
    }
}

impl Backend {
    /// Register the Ply Link native-messaging host for one browser (Firefox when `browser` is
    /// `None`). Only ever called from an explicit user action in settings. `extension_id` is a second
    /// Chromium extension to allow (an OpenSkak build); Firefox ignores it.
    pub fn install_link_host(
        &self,
        browser: Option<&str>,
        extension_id: Option<&str>,
    ) -> Result<LinkHostReport, AppError> {
        let exe = link_host_exe()?;
        install_link_host_with(&Installer::current(), &exe, browser, extension_id)
    }

    /// Remove one browser's registration (Firefox when `browser` is `None`).
    pub fn uninstall_link_host(&self, browser: Option<&str>) -> Result<LinkHostReport, AppError> {
        uninstall_link_host_with(&Installer::current(), browser)
    }

    /// Whether the Ply Link host is registered for this user *right now*, per browser, read back
    /// from disk. Settings could otherwise only show what this session installed.
    pub fn link_host_status(&self) -> LinkHostReport {
        link_host_report(&Installer::current())
    }

    /// Test one browser's registration by starting the host the way the browser does.
    pub fn check_link_host(&self, browser: &str) -> Result<LinkCheckReport, AppError> {
        let result =
            openply_link::check::check(&Installer::current(), link_browser(Some(browser))?);
        Ok(LinkCheckReport {
            browser: browser.to_string(),
            ok: result.ok,
            code: result.code.to_string(),
            detail: result.detail,
        })
    }
}

/// Every browser's registration as `installer` sees it.
fn link_host_report(installer: &Installer<'_>) -> LinkHostReport {
    let browsers: Vec<LinkBrowserStatus> = installer
        .statuses(NativeHost::OpenPly)
        .into_iter()
        .map(LinkBrowserStatus::from)
        .collect();
    let firefox = browsers
        .iter()
        .find(|status| status.browser == BrowserTarget::Firefox.id())
        .cloned();
    let (installed, manifest_path, registry_key) = match firefox {
        Some(firefox) => (
            firefox.installed,
            firefox.manifest_path,
            firefox.registry_key,
        ),
        None => (false, String::new(), None),
    };
    LinkHostReport {
        installed,
        host: NativeHost::OpenPly.name().to_string(),
        manifest_path,
        registry_key,
        browsers,
        pinned_chromium_extension_id: ChromiumExtensionId::pinned()
            .map(|id| id.as_str().to_string()),
    }
}

/// The browser an IPC call names; `None` keeps the original Firefox-only meaning.
fn link_browser(browser: Option<&str>) -> Result<BrowserTarget, AppError> {
    match browser {
        None => Ok(BrowserTarget::Firefox),
        Some(id) => BrowserTarget::from_id(id)
            .ok_or_else(|| AppError::Link(format!("unknown browser {id:?} for Ply Link"))),
    }
}

fn install_link_host_with(
    installer: &Installer<'_>,
    exe: &Path,
    browser: Option<&str>,
    extension_id: Option<&str>,
) -> Result<LinkHostReport, AppError> {
    let browser = link_browser(browser)?;
    // Firefox has one fixed Gecko id; a Chromium id is validated only where it is used.
    let extension = match (browser.format(), extension_id) {
        (ManifestFormat::Chromium, Some(text)) if !text.trim().is_empty() => {
            Some(ChromiumExtensionId::parse(text)?)
        }
        _ => None,
    };
    installer.install(browser, NativeHost::OpenPly, exe, extension.as_ref())?;
    Ok(link_host_report(installer))
}

fn uninstall_link_host_with(
    installer: &Installer<'_>,
    browser: Option<&str>,
) -> Result<LinkHostReport, AppError> {
    installer.uninstall(link_browser(browser)?, NativeHost::OpenPly)?;
    Ok(link_host_report(installer))
}

/// Where the `openply-link` binary is: the explicit `OPENPLY_LINK_PATH`, else next to this
/// executable.
pub fn link_host_path(exe_dir: Option<&Path>) -> Option<PathBuf> {
    if let Some(path) = std::env::var_os(LINK_EXE_ENV) {
        return Some(PathBuf::from(path));
    }
    exe_dir.map(locate_link_binary)
}

/// Find the host next to the app: `openply-link.exe` on Windows, `openply-link` elsewhere. A missing
/// binary is still named, so the error can point at where it should be.
pub fn locate_link_binary(dir: &Path) -> PathBuf {
    let candidates: [&str; 2] = if cfg!(windows) {
        ["openply-link.exe", "openply-link"]
    } else {
        ["openply-link", "openply-link.exe"]
    };
    for name in candidates {
        let candidate = dir.join(name);
        if candidate.is_file() {
            return candidate;
        }
    }
    dir.join(candidates[0])
}

/// The program a browser starts as the host: a separate `openply-link` when there is one (a
/// development build, or `OPENPLY_LINK_PATH`), else this app, whose `main` runs the host when a
/// browser starts it. An installed app therefore needs no second program.
fn link_host_exe() -> Result<PathBuf, AppError> {
    let exe = std::env::current_exe().ok();
    let dir = exe.as_deref().and_then(Path::parent);
    if let Some(path) = link_host_path(dir) {
        if path.is_file() {
            return Ok(path);
        }
        if std::env::var_os(LINK_EXE_ENV).is_some() {
            return Err(AppError::Link(format!(
                "the Ply Link host binary is missing at {}",
                path.display()
            )));
        }
    }
    // An AppImage runs from a mount that is gone once the app closes; the image itself stays.
    std::env::var_os("APPIMAGE")
        .map(PathBuf::from)
        .filter(|image| image.is_file())
        .or(exe)
        .ok_or_else(|| AppError::Link("could not locate the running app".to_string()))
}

#[cfg(test)]
mod tests {
    use super::super::tests::backend;
    use super::*;
    use openply_link::manifest::{MemoryRegistry, Platform as OsLayout};

    #[test]
    fn the_link_host_is_looked_up_next_to_the_app() {
        let dir = tempfile::tempdir().unwrap();
        let expected = dir.path().join("openply-link.exe");
        std::fs::write(&expected, b"").unwrap();
        assert_eq!(locate_link_binary(dir.path()), expected);

        let empty = tempfile::tempdir().unwrap();
        let named = locate_link_binary(empty.path());
        assert_eq!(named.parent(), Some(empty.path()));
        assert!(link_host_path(None).is_none());
    }

    const DEV_EXTENSION_ID: &str = "abcdefghijklmnopabcdefghijklmnop";

    /// A temp user layout with a host binary, and an installer for `platform` over it.
    fn link_sandbox() -> (tempfile::TempDir, openply_link::manifest::UserDirs, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let dirs = openply_link::manifest::UserDirs::under(dir.path());
        let exe = dir.path().join("openply-link.exe");
        std::fs::write(&exe, b"").unwrap();
        (dir, dirs, exe)
    }

    fn browser<'a>(report: &'a LinkHostReport, id: &str) -> &'a LinkBrowserStatus {
        report
            .browsers
            .iter()
            .find(|status| status.browser == id)
            .unwrap()
    }

    #[test]
    fn the_link_report_lists_every_browser_firefox_first() {
        let (_dir, dirs, _exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        let report = link_host_report(&installer);
        let ids: Vec<&str> = report.browsers.iter().map(|b| b.browser.as_str()).collect();
        assert_eq!(ids, ["firefox", "chrome", "edge", "brave", "chromium"]);
        assert!(!report.installed);
        assert_eq!(report.host, "openply_link");
        assert_eq!(report.manifest_path, report.browsers[0].manifest_path);
        assert_eq!(browser(&report, "edge").label, "Microsoft Edge");
        assert_eq!(browser(&report, "edge").format, "chromium");
        assert_eq!(browser(&report, "firefox").format, "firefox");
        assert!(report.browsers.iter().all(|b| !b.installed && !b.detected));
    }

    #[test]
    fn installing_one_browser_reports_it_and_leaves_the_rest() {
        let (_dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Windows, dirs, &registry);

        let report =
            install_link_host_with(&installer, &exe, Some("chrome"), Some(DEV_EXTENSION_ID))
                .unwrap();
        let chrome = browser(&report, "chrome");
        assert!(chrome.installed, "{chrome:?}");
        assert_eq!(chrome.extension_id.as_deref(), Some(DEV_EXTENSION_ID));
        assert_eq!(
            chrome.registry_key.as_deref(),
            Some(r"HKCU\Software\Google\Chrome\NativeMessagingHosts\openply_link")
        );
        assert!(!report.installed, "the top-level fields stay Firefox's");
        assert!(!browser(&report, "edge").installed);

        // Same call again: same outcome.
        let again =
            install_link_host_with(&installer, &exe, Some("chrome"), Some(DEV_EXTENSION_ID))
                .unwrap();
        assert_eq!(again, report);

        let firefox = install_link_host_with(&installer, &exe, None, None).unwrap();
        assert!(firefox.installed);
        assert_eq!(
            firefox.registry_key.as_deref(),
            Some(r"HKCU\Software\Mozilla\NativeMessagingHosts\openply_link")
        );
        assert!(browser(&firefox, "chrome").installed);

        let removed = uninstall_link_host_with(&installer, Some("chrome")).unwrap();
        assert!(!browser(&removed, "chrome").installed);
        assert!(removed.installed, "Firefox is untouched");
        let removed_again = uninstall_link_host_with(&installer, Some("chrome")).unwrap();
        assert_eq!(removed_again, removed);

        let none = uninstall_link_host_with(&installer, None).unwrap();
        assert!(none.browsers.iter().all(|b| !b.installed));
        assert!(registry.snapshot().is_empty());
    }

    #[test]
    fn a_chromium_install_validates_the_extension_id() {
        let (_dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        for bad in [
            "*",
            "chrome-extension://*/",
            "abc",
            "ABCDEFGHIJKLMNOPABCDEFGHIJKLMNOP",
        ] {
            let error =
                install_link_host_with(&installer, &exe, Some("edge"), Some(bad)).unwrap_err();
            assert!(error.to_string().contains("32 letters"), "{bad}: {error}");
        }
        let report = link_host_report(&installer);
        assert!(
            report.browsers.iter().all(|b| !b.installed),
            "nothing was written"
        );
        assert!(
            install_link_host_with(&installer, &exe, None, Some("*")).is_ok(),
            "Firefox has a fixed Gecko id and ignores the Chromium field"
        );
        for blank in [None, Some("  ")] {
            let report = install_link_host_with(&installer, &exe, Some("brave"), blank).unwrap();
            assert_eq!(
                browser(&report, "brave").extension_id,
                report.pinned_chromium_extension_id,
                "OpenPly's own extension needs no id from the user"
            );
        }
    }

    #[test]
    fn an_unknown_browser_is_refused() {
        let (_dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        let error = install_link_host_with(&installer, &exe, Some("vivaldi"), None).unwrap_err();
        assert!(error.to_string().contains("unknown browser"), "{error}");
        assert!(uninstall_link_host_with(&installer, Some("")).is_err());
    }

    #[test]
    fn a_manifest_without_its_binary_is_not_installed() {
        let (dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        install_link_host_with(&installer, &exe, None, None).unwrap();
        std::fs::remove_file(dir.path().join("openply-link.exe")).unwrap();

        let report = link_host_report(&installer);
        assert!(
            !report.installed,
            "a registration whose executable moved cannot receive links"
        );
        assert_eq!(report.registry_key, None);
        assert_eq!(
            report.browsers[0].problem.as_deref(),
            Some("program_missing")
        );
    }

    #[test]
    fn another_hosts_manifest_is_not_ours() {
        let (_dir, dirs, exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::Linux, dirs, &registry);
        let path = installer.manifest_path(BrowserTarget::Firefox, NativeHost::OpenPly);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let legacy = openply_link::manifest::HostManifest::new(NativeHost::LegacyCompat, &exe);
        std::fs::write(&path, legacy.to_json_pretty()).unwrap();

        assert!(!link_host_report(&installer).installed);
    }

    #[test]
    fn the_status_command_reads_the_shared_manifest_path() {
        let (_dir, backend) = backend();
        let report = backend.link_host_status();
        assert_eq!(report.host, NativeHost::OpenPly.name());
        assert_eq!(
            report.manifest_path,
            openply_link::manifest::manifest_path(NativeHost::OpenPly).to_string_lossy()
        );
        assert_eq!(report.browsers.len(), BrowserTarget::ALL.len());
    }

    #[test]
    fn the_link_report_serializes_per_browser_status() {
        let (_dir, dirs, _exe) = link_sandbox();
        let registry = MemoryRegistry::new();
        let installer = Installer::new(OsLayout::MacOs, dirs, &registry);
        let value = serde_json::to_value(link_host_report(&installer)).unwrap();
        assert_eq!(value["installed"], false);
        assert!(value.get("pinned_chromium_extension_id").is_some());
        let first = &value["browsers"][0];
        for key in [
            "browser",
            "label",
            "format",
            "detected",
            "installed",
            "manifest_path",
            "registry_key",
            "extension_id",
            "problem",
        ] {
            assert!(first.get(key).is_some(), "missing {key}");
        }
    }
}
