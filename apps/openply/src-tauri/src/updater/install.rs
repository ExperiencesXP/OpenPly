//! Platform install-kind detection, staged installer verification before launch,
//! detached installer spawning and background process management for [`AppUpdater`].

use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::process::Command;

use super::{AppUpdater, UpdatePhase, hex};
use crate::error::AppError;

/// How OpenPly is installed on this computer, used to pick the matching installer format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallKind {
    Nsis,
    Msi,
    AppImage,
    Deb,
    Dmg,
    Portable,
}

impl InstallKind {
    pub fn bundle_target(self, target_os: &str) -> &'static str {
        match (target_os, self) {
            ("windows", InstallKind::Msi) => "msi",
            ("windows", _) => "nsis",
            ("linux", InstallKind::Deb) => "deb",
            ("linux", _) => "appimage",
            ("macos", _) => "dmg",
            _ => "nsis",
        }
    }
}

pub fn detect_install_kind(
    exe_path: Option<&Path>,
    target_os: &str,
    appimage_env: Option<&str>,
) -> InstallKind {
    match target_os {
        "windows" => exe_path.map_or(InstallKind::Portable, |exe| {
            let has_uninstaller = exe
                .parent()
                .is_some_and(|dir| dir.join("uninstall.exe").is_file());
            detect_windows_install_kind(exe, has_uninstaller)
        }),
        "linux" => {
            if appimage_env
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .is_some()
            {
                return InstallKind::AppImage;
            }
            if let Some(exe) = exe_path {
                let text = exe.to_string_lossy();
                if text.starts_with("/usr/bin/") || text.starts_with("/usr/local/bin/") {
                    return InstallKind::Deb;
                }
            }
            InstallKind::Portable
        }
        "macos" => {
            if let Some(exe) = exe_path
                && exe.to_string_lossy().contains(".app/Contents/MacOS")
            {
                return InstallKind::Dmg;
            }
            InstallKind::Portable
        }
        _ => InstallKind::Portable,
    }
}

fn detect_windows_install_kind(exe: &Path, has_uninstaller: bool) -> InstallKind {
    if has_uninstaller {
        return InstallKind::Nsis;
    }
    let lower = exe.to_string_lossy().to_ascii_lowercase();
    if lower.contains("\\program files\\")
        || lower.contains("/program files/")
        || lower.contains("\\program files (x86)\\")
    {
        return InstallKind::Msi;
    }
    if lower.contains("\\appdata\\local\\") || lower.contains("/appdata/local/") {
        return InstallKind::Nsis;
    }
    InstallKind::Portable
}

pub(super) fn install_kind_from_asset_name(name: &str, fallback: InstallKind) -> InstallKind {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".msi") {
        InstallKind::Msi
    } else if lower.ends_with(".exe") {
        InstallKind::Nsis
    } else if lower.ends_with(".appimage") {
        InstallKind::AppImage
    } else if lower.ends_with(".deb") {
        InstallKind::Deb
    } else if lower.ends_with(".dmg") {
        InstallKind::Dmg
    } else {
        fallback
    }
}

impl AppUpdater {
    /// Validate that a staged installer is ready and mark the job as launching.
    pub fn prepare_install_launch(&self) -> Result<(PathBuf, InstallKind), AppError> {
        let (path_str, kind, expected_sha) = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.job.phase != UpdatePhase::ReadyToInstall {
                return Err(AppError::Update(
                    "no downloaded or built installer is ready yet".to_string(),
                ));
            }
            let path =
                inner.job.installer_path.clone().ok_or_else(|| {
                    AppError::Update("staged installer path is missing".to_string())
                })?;
            let kind = inner.job.installer_kind.unwrap_or(self.build.install_kind);
            let expected = inner.staged_sha256.clone().ok_or_else(|| {
                AppError::Update("the staged installer has no recorded checksum".to_string())
            })?;
            (path, kind, expected)
        };

        let staged_root = std::fs::canonicalize(self.staged_dir())
            .map_err(|e| AppError::Update(format!("staged installer directory missing: {e}")))?;
        let candidate = std::fs::canonicalize(&path_str)
            .map_err(|e| AppError::Update(format!("staged installer file not found: {e}")))?;
        if !candidate.starts_with(&staged_root) || !candidate.is_file() {
            return Err(AppError::Update(
                "refused to launch a file outside OpenPly’s staged update folder".to_string(),
            ));
        }

        // The file may have changed since it was verified and staged: check it again now.
        let actual = std::fs::read(&candidate)
            .map(|bytes| hex(&Sha256::digest(&bytes)))
            .map_err(|e| AppError::Update(format!("could not read the staged installer: {e}")))?;
        if actual != expected_sha {
            let error = AppError::Update(
                "the staged installer changed after it was verified; download or build it again"
                    .to_string(),
            );
            let _ = std::fs::remove_file(&candidate);
            self.launch_failed(&error);
            return Err(error);
        }

        let launch_path = strip_windows_verbatim_prefix(&candidate);

        self.mutate_and_emit(|inner| {
            inner.job.phase = UpdatePhase::Launching;
            inner.job.step = Some("Launching installer and closing OpenPly…".to_string());
        });

        Ok((launch_path, kind))
    }

    /// The installer could not be launched: leave `Launching` so the user can retry or start over.
    pub fn launch_failed(&self, error: &AppError) {
        self.mutate_and_emit(|inner| {
            inner.job.phase = UpdatePhase::Failed;
            inner.job.step = Some("Could not launch the installer.".to_string());
            inner.job.error = Some(error.to_string());
            inner.staged_sha256 = None;
        });
    }
}

/// Strip the `\\?\` (or `\\?\UNC\`) verbatim prefix that `std::fs::canonicalize` adds on Windows,
/// because `ShellExecuteEx` (`Start-Process`) and `msiexec.exe` reject verbatim paths.
pub fn strip_windows_verbatim_prefix(path: &Path) -> PathBuf {
    let Some(raw) = path.to_str() else {
        return path.to_path_buf();
    };
    if let Some(unc) = raw.strip_prefix(r"\\?\UNC\") {
        return PathBuf::from(format!(r"\\{unc}"));
    }
    if let Some(stripped) = raw.strip_prefix(r"\\?\") {
        return PathBuf::from(stripped);
    }
    path.to_path_buf()
}

/// Spawn a detached platform helper that waits for `parent_pid` to exit, then launches the
/// installer so OpenPly releases its executable lock and SQLite handles first.
pub fn spawn_installer_and_detach(
    installer_path: &Path,
    kind: InstallKind,
    parent_pid: u32,
) -> Result<(), AppError> {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        const CREATE_NEW_PROCESS_GROUP: u32 = 0x0000_0200;

        let launch_path = strip_windows_verbatim_prefix(installer_path);
        let log_path = launch_path
            .parent()
            .and_then(|p| p.parent())
            .unwrap_or_else(|| launch_path.parent().unwrap_or(Path::new(".")))
            .join("install-launch.log");

        let script = concat!(
            "$pidToWait = [int]$env:OPENPLY_PARENT_PID; ",
            "try { Wait-Process -Id $pidToWait -Timeout 20 -ErrorAction SilentlyContinue } catch {}; ",
            "Start-Sleep -Milliseconds 350; ",
            "$installer = $env:OPENPLY_INSTALLER_PATH; ",
            "try { ",
            "if ($env:OPENPLY_INSTALLER_KIND -eq 'msi') { ",
            "Start-Process -FilePath 'msiexec.exe' -ArgumentList ('/i \"' + $installer + '\"') -ErrorAction Stop ",
            "} else { ",
            "Start-Process -FilePath $installer -ErrorAction Stop ",
            "} ",
            "} catch { ",
            "if ($env:OPENPLY_INSTALL_LOG) { ",
            "$msg = \"$(Get-Date -Format o) Failed to launch ${installer}: $_\"; ",
            "try { Set-Content -Path $env:OPENPLY_INSTALL_LOG -Value $msg -Encoding UTF8 } catch {} ",
            "} ",
            "}"
        );
        let kind_str = if kind == InstallKind::Msi {
            "msi"
        } else {
            "nsis"
        };
        std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-WindowStyle",
                "Hidden",
                "-Command",
                script,
            ])
            .env("OPENPLY_PARENT_PID", parent_pid.to_string())
            .env("OPENPLY_INSTALLER_PATH", &launch_path)
            .env("OPENPLY_INSTALLER_KIND", kind_str)
            .env("OPENPLY_INSTALL_LOG", &log_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW | CREATE_NEW_PROCESS_GROUP)
            .spawn()
            .map_err(|e| AppError::Update(format!("could not launch Windows installer: {e}")))?;
        Ok(())
    }

    #[cfg(target_os = "linux")]
    {
        if kind == InstallKind::AppImage
            && let Some(target_appimage) = std::env::var_os("APPIMAGE")
            && !target_appimage.is_empty()
        {
            let script = concat!(
                "while kill -0 \"$OPENPLY_PARENT_PID\" 2>/dev/null; do sleep 0.2; done; ",
                "chmod +x \"$OPENPLY_INSTALLER_PATH\" && ",
                "mv -f \"$OPENPLY_INSTALLER_PATH\" \"$OPENPLY_TARGET_APPIMAGE\" && ",
                "exec \"$OPENPLY_TARGET_APPIMAGE\""
            );
            std::process::Command::new("sh")
                .args(["-c", script])
                .env("OPENPLY_PARENT_PID", parent_pid.to_string())
                .env("OPENPLY_INSTALLER_PATH", installer_path)
                .env("OPENPLY_TARGET_APPIMAGE", target_appimage)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|e| AppError::Update(format!("could not launch AppImage updater: {e}")))?;
            return Ok(());
        }
        let target = installer_path.parent().unwrap_or(installer_path);
        std::process::Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| {
                AppError::Update(format!(
                    "could not open installer folder {}: {e}",
                    target.display()
                ))
            })?;
        Ok(())
    }

    #[cfg(target_os = "macos")]
    {
        let _ = (kind, parent_pid);
        std::process::Command::new("open")
            .arg(installer_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| AppError::Update(format!("could not open macOS installer: {e}")))?;
        Ok(())
    }
}

pub(super) fn configure_background_command(cmd: &mut Command) {
    // A command abandoned by a timeout, a cancelled job or the app exiting is not left running.
    cmd.kill_on_drop(true);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    #[cfg(unix)]
    {
        // Its own process group, so Cancel can stop the whole build (npm -> node -> cargo -> rustc).
        cmd.process_group(0);
    }
    #[cfg(not(any(windows, unix)))]
    {
        let _ = cmd;
    }
}

pub(super) fn kill_process_tree(pid: u32) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/T", "/PID", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(not(windows))]
    {
        // The command runs in a process group of its own (`configure_background_command`): a
        // negative pid signals the whole group.
        let _ = std::process::Command::new("kill")
            .args(["-TERM", "--", &format!("-{pid}")])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::tests::{release_updater, test_build};
    use super::super::{DEFAULT_GIT_REMOTE_URL, NullUpdaterSink, hex};
    use super::*;
    use crate::settings::Settings;

    #[test]
    fn install_kind_detects_nsis_vs_msi_on_windows() {
        let portable = Path::new(r"C:\Tools\OpenPly\openply-app.exe");
        let program_files = Path::new(r"C:\Program Files\OpenPly\openply-app.exe");
        let local_app_data = Path::new(r"C:\Users\Alice\AppData\Local\OpenPly\openply-app.exe");
        assert_eq!(
            detect_windows_install_kind(portable, false),
            InstallKind::Portable
        );
        assert_eq!(
            detect_windows_install_kind(program_files, false),
            InstallKind::Msi
        );
        assert_eq!(
            detect_windows_install_kind(program_files, true),
            InstallKind::Nsis
        );
        assert_eq!(
            detect_windows_install_kind(local_app_data, false),
            InstallKind::Nsis
        );
    }

    #[test]
    fn windows_install_kind_checks_for_a_sibling_uninstaller() {
        let dir = tempfile::tempdir().unwrap();
        let install_dir = dir.path().join("Program Files").join("OpenPly");
        std::fs::create_dir_all(&install_dir).unwrap();
        let exe = install_dir.join("openply-app.exe");
        std::fs::write(&exe, b"exe").unwrap();
        assert_eq!(
            detect_install_kind(Some(&exe), "windows", None),
            InstallKind::Msi
        );
        std::fs::write(install_dir.join("uninstall.exe"), b"uninst").unwrap();
        assert_eq!(
            detect_install_kind(Some(&exe), "windows", None),
            InstallKind::Nsis
        );
    }

    #[test]
    fn prepare_install_launch_refuses_files_outside_staged_dir() {
        let dir = tempfile::tempdir().unwrap();
        let updater_root = dir.path().join("updater");
        std::fs::create_dir_all(updater_root.join("staged")).unwrap();
        let outside = dir.path().join("outside.exe");
        std::fs::write(&outside, b"not staged").unwrap();

        let updater = AppUpdater::with_overrides(
            updater_root,
            test_build(None, None),
            "http://127.0.0.1:1".into(),
            DEFAULT_GIT_REMOTE_URL.into(),
            Arc::new(NullUpdaterSink),
        );
        {
            let mut inner = updater.inner.lock().unwrap();
            inner.job.phase = UpdatePhase::ReadyToInstall;
            inner.job.installer_path = Some(outside.display().to_string());
            inner.job.installer_kind = Some(InstallKind::Nsis);
            inner.staged_sha256 = Some(hex(&Sha256::digest(b"not staged")));
        }
        let err = updater.prepare_install_launch().unwrap_err();
        assert!(err.to_string().contains("outside"), "{err}");
    }

    #[test]
    fn strip_windows_verbatim_prefix_handles_drive_unc_and_regular_paths() {
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(
                r"\\?\C:\Users\Alice\AppData\Local\org.openply.app\updater\staged\OpenPly_0.1.0_x64-setup.exe"
            )),
            PathBuf::from(
                r"C:\Users\Alice\AppData\Local\org.openply.app\updater\staged\OpenPly_0.1.0_x64-setup.exe"
            )
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(
                r"\\?\UNC\server\share\OpenPly_0.1.0_x64-setup.exe"
            )),
            PathBuf::from(r"\\server\share\OpenPly_0.1.0_x64-setup.exe")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new(r"C:\Users\Alice\OpenPly.exe")),
            PathBuf::from(r"C:\Users\Alice\OpenPly.exe")
        );
        assert_eq!(
            strip_windows_verbatim_prefix(Path::new("/tmp/openply.AppImage")),
            PathBuf::from("/tmp/openply.AppImage")
        );
    }

    #[test]
    fn prepare_install_launch_returns_non_verbatim_path() {
        let dir = tempfile::tempdir().unwrap();
        let updater_root = dir.path().join("updater");
        let staged_dir = updater_root.join("staged");
        std::fs::create_dir_all(&staged_dir).unwrap();
        let installer = staged_dir.join("OpenPly_0.1.0_x64-setup.exe");
        std::fs::write(&installer, b"installer").unwrap();

        let updater = AppUpdater::with_overrides(
            updater_root,
            test_build(None, None),
            "http://127.0.0.1:1".into(),
            DEFAULT_GIT_REMOTE_URL.into(),
            Arc::new(NullUpdaterSink),
        );
        {
            let mut inner = updater.inner.lock().unwrap();
            inner.job.phase = UpdatePhase::ReadyToInstall;
            inner.job.installer_path = Some(installer.display().to_string());
            inner.job.installer_kind = Some(InstallKind::Nsis);
            inner.staged_sha256 = Some(hex(&Sha256::digest(b"installer")));
        }
        let (launch_path, kind) = updater.prepare_install_launch().unwrap();
        assert_eq!(kind, InstallKind::Nsis);
        assert!(
            !launch_path.to_string_lossy().starts_with(r"\\?\"),
            "launch path must not carry Windows verbatim prefix: {}",
            launch_path.display()
        );
        assert_eq!(std::fs::read(&launch_path).unwrap(), b"installer");
    }

    #[test]
    fn a_staged_installer_that_changed_after_verification_is_not_launched() {
        let dir = tempfile::tempdir().unwrap();
        let updater_root = dir.path().join("updater");
        let staged_dir = updater_root.join("staged");
        std::fs::create_dir_all(&staged_dir).unwrap();
        let installer = staged_dir.join("OpenPly_0.2.0_x64-setup.exe");
        std::fs::write(&installer, b"swapped after verification").unwrap();
        let updater = release_updater(&updater_root, "http://127.0.0.1:1".into());
        {
            let mut inner = updater.inner.lock().unwrap();
            inner.job.phase = UpdatePhase::ReadyToInstall;
            inner.job.installer_path = Some(installer.display().to_string());
            inner.job.installer_kind = Some(InstallKind::Nsis);
            inner.staged_sha256 = Some(hex(&Sha256::digest(b"the verified installer")));
        }
        let err = updater.prepare_install_launch().unwrap_err();
        assert!(err.to_string().contains("changed"), "{err}");
        let status = updater.status(&Settings::default());
        assert_eq!(status.job.phase, UpdatePhase::Failed);
        assert!(!installer.exists());
    }

    #[test]
    fn a_failed_launch_does_not_leave_the_job_running() {
        let dir = tempfile::tempdir().unwrap();
        let updater_root = dir.path().join("updater");
        let staged_dir = updater_root.join("staged");
        std::fs::create_dir_all(&staged_dir).unwrap();
        let installer = staged_dir.join("OpenPly_0.2.0_x64-setup.exe");
        std::fs::write(&installer, b"installer").unwrap();
        let updater = release_updater(&updater_root, "http://127.0.0.1:1".into());
        {
            let mut inner = updater.inner.lock().unwrap();
            inner.job.phase = UpdatePhase::ReadyToInstall;
            inner.job.installer_path = Some(installer.display().to_string());
            inner.job.installer_kind = Some(InstallKind::Nsis);
            inner.staged_sha256 = Some(hex(&Sha256::digest(b"installer")));
        }
        updater.prepare_install_launch().unwrap();
        assert!(updater.status(&Settings::default()).job.phase.is_active());
        updater.launch_failed(&AppError::Update("no shell".into()));
        let status = updater.status(&Settings::default());
        assert_eq!(status.job.phase, UpdatePhase::Failed);
        assert!(!status.job.phase.is_active());
        assert!(status.job.error.unwrap().contains("no shell"));
    }
}
