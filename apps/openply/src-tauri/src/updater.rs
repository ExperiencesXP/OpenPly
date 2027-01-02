//! In-app updater with two sources:
//! * **Releases**: checks GitHub Releases for `ExperiencesXP/OpenPly`, downloads the matching
//!   platform installer, requires a matching published SHA-256 checksum (signed with minisign once
//!   `tools/release/update-signing-keys.txt` lists a key), and stages it ready to launch.
//! * **Branch**: lists and checks any branch on GitHub (`main` by default) via `git ls-remote`
//!   (working for both public and private repositories using local git credentials, with a GitHub
//!   REST API fallback), builds the UI and Tauri installer locally in a managed checkout, and
//!   stages the installer ready to launch. Only `main` and branches GitHub marks protected are
//!   built unless the user turns on `updater.allow_unprotected_branches`
//!   ([`AppUpdater::ensure_branch_buildable`]).
//!
//! Nothing runs on startup unless the user opts into `updater.check_on_startup`, and nothing is
//! downloaded, built or installed until the user triggers it.

mod branch;
mod install;
mod release;

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::AppError;
use crate::settings::{Settings, UpdateChannel, UpdateMode};

pub use branch::{
    BranchPrerequisites, RemoteBranch, ToolStatus, parse_ls_remote_heads, validate_branch_name,
    validate_build_dir,
};
pub use install::{
    InstallKind, detect_install_kind, spawn_installer_and_detach, strip_windows_verbatim_prefix,
};
pub use release::{
    compare_semver, parse_sha256_manifest, parse_sha256_manifest_strict, validate_download_url,
};

use install::kill_process_tree;
use release::{is_allowed_redirect_url, parse_signing_keys};

pub const GITHUB_OWNER: &str = "ExperiencesXP";
pub const GITHUB_REPO: &str = "OpenPly";
pub const GITHUB_REPO_SLUG: &str = "ExperiencesXP/OpenPly";
/// Owners whose `OpenPly` repository may supply updates: the current one and the project's
/// organization. After a transfer GitHub redirects the old address, so either order works.
pub(super) const TRUSTED_OWNERS: [&str; 2] = [GITHUB_OWNER, "OpenPly-app"];
/// The repository's permanent GitHub id, which a transfer keeps. The API redirects a moved
/// repository to `/repositories/<id>/…` instead of its new name.
pub(super) const GITHUB_REPO_ID: u64 = 1_457_426_633;
pub const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
pub const DEFAULT_GIT_REMOTE_URL: &str = "https://github.com/ExperiencesXP/OpenPly.git";

const MAX_LOG_LINES: usize = 80;
pub(super) const LOG_EMIT_INTERVAL: Duration = Duration::from_millis(150);
/// A download that delivers nothing for this long is abandoned (so Cancel and retries work).
const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// Minisign public keys trusted for release checksums, one per line (`#` starts a note). While
/// none is listed, releases are verified by checksum alone.
pub(super) const RELEASE_SIGNING_KEYS: &str =
    include_str!("../../../../tools/release/update-signing-keys.txt");

/// Compile-time identity of the running binary plus detected installation format.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BuildInfo {
    pub version: String,
    pub git_sha: Option<String>,
    pub git_short_sha: Option<String>,
    pub git_branch: Option<String>,
    pub git_commit_date: Option<String>,
    pub git_dirty: bool,
    pub target_os: String,
    pub target_arch: String,
    pub install_kind: InstallKind,
}

impl BuildInfo {
    pub fn current() -> BuildInfo {
        let exe = std::env::current_exe().ok();
        let target_os = non_empty(option_env!("OPENPLY_TARGET_OS"))
            .unwrap_or_else(|| std::env::consts::OS.to_string());
        let target_arch = non_empty(option_env!("OPENPLY_TARGET_ARCH"))
            .unwrap_or_else(|| std::env::consts::ARCH.to_string());
        let appimage_env = std::env::var("APPIMAGE").ok();
        let install_kind = detect_install_kind(exe.as_deref(), &target_os, appimage_env.as_deref());
        let git_sha = non_empty(option_env!("OPENPLY_GIT_SHA"));
        let git_short_sha = non_empty(option_env!("OPENPLY_GIT_SHORT_SHA"))
            .or_else(|| git_sha.as_ref().map(|s| s.chars().take(7).collect()));
        BuildInfo {
            version: env!("CARGO_PKG_VERSION").to_string(),
            git_sha,
            git_short_sha,
            git_branch: non_empty(option_env!("OPENPLY_GIT_BRANCH")),
            git_commit_date: non_empty(option_env!("OPENPLY_GIT_COMMIT_DATE")),
            git_dirty: option_env!("OPENPLY_GIT_DIRTY") == Some("true"),
            target_os,
            target_arch,
            install_kind,
        }
    }
}

fn non_empty(value: Option<&str>) -> Option<String> {
    value
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckStatus {
    UpToDate,
    UpdateAvailable,
    NoReleases,
    AssetUnavailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: String,
    pub name: String,
    pub published_at: Option<String>,
    pub html_url: String,
    pub body: Option<String>,
    pub prerelease: bool,
    pub asset_name: Option<String>,
    pub asset_url: Option<String>,
    pub asset_size: Option<u64>,
    pub checksum_url: Option<String>,
    /// True only when the selected checksum asset is a dedicated `<asset>.sha256` file; multi-file
    /// manifests like `SHA256SUMS.txt` must always name the installer explicitly.
    #[serde(skip)]
    pub(crate) checksum_is_single_file: bool,
    /// `<checksum asset>.minisig`, when the release publishes one.
    #[serde(skip)]
    pub(crate) signature_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchUpdateInfo {
    pub branch: String,
    pub remote_sha: String,
    pub remote_short_sha: String,
    pub commit_message: Option<String>,
    pub commit_date: Option<String>,
    pub commit_author: Option<String>,
    pub commit_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckResult {
    #[serde(default)]
    pub channel: UpdateChannel,
    /// Newer than both the installed build and any stable release on offer.
    pub hidden_prerelease: Option<String>,
    pub mode: UpdateMode,
    pub checked_at_ms: i64,
    pub status: CheckStatus,
    pub summary: String,
    pub release: Option<ReleaseInfo>,
    pub branch_info: Option<BranchUpdateInfo>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    Downloading,
    Verifying,
    Fetching,
    InstallingDeps,
    BuildingUi,
    BuildingApp,
    ReadyToInstall,
    Launching,
    Cancelled,
    Failed,
}

impl UpdatePhase {
    pub fn is_active(self) -> bool {
        matches!(
            self,
            UpdatePhase::Checking
                | UpdatePhase::Downloading
                | UpdatePhase::Verifying
                | UpdatePhase::Fetching
                | UpdatePhase::InstallingDeps
                | UpdatePhase::BuildingUi
                | UpdatePhase::BuildingApp
                | UpdatePhase::Launching
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct UpdateJobState {
    #[serde(default)]
    pub channel: UpdateChannel,
    pub phase: UpdatePhase,
    pub mode: Option<UpdateMode>,
    pub target_label: Option<String>,
    pub step: Option<String>,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub installer_path: Option<String>,
    pub installer_kind: Option<InstallKind>,
    pub logs: Vec<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdaterStatus {
    pub build: BuildInfo,
    pub repo: String,
    pub default_build_dir: String,
    pub effective_build_dir: String,
    pub last_check: Option<UpdateCheckResult>,
    pub job: UpdateJobState,
    pub prerequisites: Option<BranchPrerequisites>,
}

/// Sink for streaming updater state changes to the webview (or a test collector).
pub trait UpdaterSink: Send + Sync {
    fn status_changed(&self, status: &UpdaterStatus);
}

pub struct NullUpdaterSink;

impl UpdaterSink for NullUpdaterSink {
    fn status_changed(&self, _status: &UpdaterStatus) {}
}

fn format_wait_duration(seconds: u64) -> String {
    if seconds < 60 {
        format!("in {} seconds", seconds.max(1))
    } else {
        let minutes = seconds.div_ceil(60);
        if minutes == 1 {
            "in about 1 minute".to_string()
        } else {
            format!("in about {minutes} minutes")
        }
    }
}

fn rate_limit_wait_hint(
    headers: &reqwest::header::HeaderMap,
    now_unix_secs: u64,
) -> Option<String> {
    if let Some(secs) = headers
        .get(reqwest::header::RETRY_AFTER)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
        .filter(|&s| s > 0)
    {
        return Some(format_wait_duration(secs));
    }
    if let Some(reset) = headers
        .get("x-ratelimit-reset")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.trim().parse::<u64>().ok())
    {
        let wait = reset.saturating_sub(now_unix_secs);
        if wait > 0 {
            return Some(format_wait_duration(wait));
        }
        return Some("shortly".to_string());
    }
    None
}

pub(super) fn github_http_error(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
    has_token: bool,
    action: &str,
) -> AppError {
    let remaining_zero = headers
        .get("x-ratelimit-remaining")
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        == Some("0");
    let has_retry_after = headers.contains_key(reqwest::header::RETRY_AFTER);
    let is_rate_limited = status == reqwest::StatusCode::TOO_MANY_REQUESTS
        || (status == reqwest::StatusCode::FORBIDDEN && (remaining_zero || has_retry_after));

    if is_rate_limited {
        let now_secs = u64::try_from(crate::now_ms() / 1000).unwrap_or(0);
        let when = rate_limit_wait_hint(headers, now_secs)
            .map(|w| format!(" Try again {w}."))
            .unwrap_or_else(|| " Try again later.".to_string());
        let token_hint = if has_token {
            ""
        } else {
            " Adding an optional GitHub token under Advanced raises the API limit."
        };
        return AppError::Update(format!(
            "GitHub API rate limit reached while {action}.{when}{token_hint}"
        ));
    }

    if status == reqwest::StatusCode::UNAUTHORIZED && has_token {
        return AppError::Update(format!(
            "GitHub rejected your saved token while {action} (HTTP 401). Clear or replace it under Advanced."
        ));
    }

    AppError::Update(format!(
        "GitHub returned HTTP {} while {action}",
        status.as_u16()
    ))
}

pub(super) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(super) struct UpdaterInner {
    pub(super) last_check: Option<UpdateCheckResult>,
    pub(super) job: UpdateJobState,
    logs: VecDeque<String>,
    pub(super) prerequisites: Option<BranchPrerequisites>,
    pub(super) active_pid: Option<u32>,
    /// SHA-256 of the staged installer, checked again right before it is launched.
    pub(super) staged_sha256: Option<String>,
    last_emit: Instant,
    /// Snapshot of the build directory override so `status_changed` events carry the right path.
    effective_build_dir: PathBuf,
}

pub struct AppUpdater {
    pub(super) updater_root: PathBuf,
    pub(super) default_repo_dir: PathBuf,
    pub(super) build: BuildInfo,
    pub(super) api_base: String,
    pub(super) git_remote_url: String,
    pub(super) allow_loopback: bool,
    /// Minisign public keys release checksums must be signed with ([`RELEASE_SIGNING_KEYS`]).
    signing_keys: &'static str,
    sink: Arc<dyn UpdaterSink>,
    pub(super) inner: Mutex<UpdaterInner>,
    cancel: tokio::sync::watch::Sender<bool>,
}

/// A verified installer in the staged folder, ready to launch.
#[derive(Debug)]
pub(super) struct StagedInstaller {
    pub(super) path: PathBuf,
    pub(super) kind: InstallKind,
    pub(super) label: String,
    pub(super) sha256: String,
}

impl AppUpdater {
    pub fn new(updater_root: PathBuf, sink: Arc<dyn UpdaterSink>) -> AppUpdater {
        let default_repo_dir = updater_root.join("repo");
        Self::effective_build_dir_init(
            updater_root,
            default_repo_dir,
            BuildInfo::current(),
            DEFAULT_GITHUB_API_BASE.to_string(),
            DEFAULT_GIT_REMOTE_URL.to_string(),
            false,
            sink,
        )
    }

    fn effective_build_dir_init(
        updater_root: PathBuf,
        default_repo_dir: PathBuf,
        build: BuildInfo,
        api_base: String,
        git_remote_url: String,
        allow_loopback: bool,
        sink: Arc<dyn UpdaterSink>,
    ) -> AppUpdater {
        let effective = default_repo_dir.clone();
        AppUpdater {
            updater_root,
            default_repo_dir,
            build,
            api_base,
            git_remote_url,
            allow_loopback,
            signing_keys: RELEASE_SIGNING_KEYS,
            sink,
            inner: Mutex::new(UpdaterInner {
                last_check: None,
                job: UpdateJobState::default(),
                logs: VecDeque::new(),
                prerequisites: None,
                active_pid: None,
                staged_sha256: None,
                last_emit: Instant::now() - LOG_EMIT_INTERVAL,
                effective_build_dir: effective,
            }),
            cancel: tokio::sync::watch::Sender::new(false),
        }
    }

    /// `<data dir>/updater`, next to the archive and `voices/`.
    pub fn default_root(archive: &Path) -> PathBuf {
        archive
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("updater")
    }

    #[cfg(test)]
    pub fn with_overrides(
        updater_root: PathBuf,
        build: BuildInfo,
        api_base: String,
        git_remote_url: String,
        sink: Arc<dyn UpdaterSink>,
    ) -> AppUpdater {
        let default_repo_dir = updater_root.join("repo");
        // Tests trust no release key unless they ask for one, whatever the shipped list holds.
        Self::effective_build_dir_init(
            updater_root,
            default_repo_dir,
            build,
            api_base,
            git_remote_url,
            true,
            sink,
        )
        .with_signing_keys("")
    }

    /// The same updater, trusting `keys` (one minisign public key per line) for release checksums.
    #[cfg(test)]
    pub(super) fn with_signing_keys(mut self, keys: &'static str) -> AppUpdater {
        self.signing_keys = keys;
        self
    }

    pub(super) fn release_signing_keys(&self) -> Result<Vec<minisign_verify::PublicKey>, AppError> {
        parse_signing_keys(self.signing_keys)
    }

    pub(super) fn resolve_build_dir(&self, settings: &Settings) -> PathBuf {
        settings
            .update_build_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.default_repo_dir.clone())
    }

    pub(super) fn staged_dir(&self) -> PathBuf {
        self.updater_root.join("staged")
    }

    pub fn status(&self, settings: &Settings) -> UpdaterStatus {
        let effective = self.resolve_build_dir(settings);
        let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        inner.effective_build_dir = effective;
        self.snapshot_locked(&inner)
    }

    fn snapshot_locked(&self, inner: &UpdaterInner) -> UpdaterStatus {
        let mut job = inner.job.clone();
        job.logs = inner.logs.iter().cloned().collect();
        UpdaterStatus {
            build: self.build.clone(),
            repo: GITHUB_REPO_SLUG.to_string(),
            default_build_dir: self.default_repo_dir.display().to_string(),
            effective_build_dir: inner.effective_build_dir.display().to_string(),
            last_check: inner.last_check.clone(),
            job,
            prerequisites: inner.prerequisites.clone(),
        }
    }

    pub(super) fn mutate_and_emit(&self, f: impl FnOnce(&mut UpdaterInner)) -> UpdaterStatus {
        let status = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut inner);
            inner.last_emit = Instant::now();
            self.snapshot_locked(&inner)
        };
        self.sink.status_changed(&status);
        status
    }

    pub(super) fn push_log_line(&self, line: String) {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            return;
        }
        let maybe_status = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.logs.len() >= MAX_LOG_LINES {
                inner.logs.pop_front();
            }
            inner.logs.push_back(trimmed.to_string());
            if inner.last_emit.elapsed() >= LOG_EMIT_INTERVAL {
                inner.last_emit = Instant::now();
                Some(self.snapshot_locked(&inner))
            } else {
                None
            }
        };
        if let Some(status) = maybe_status {
            self.sink.status_changed(&status);
        }
    }

    pub(super) fn http_client(&self, token: Option<&str>) -> Result<reqwest::Client, AppError> {
        let allow_loopback = self.allow_loopback;
        let policy = reqwest::redirect::Policy::custom(move |attempt| {
            if attempt.previous().len() >= 5 {
                return attempt.error("too many redirects");
            }
            if is_allowed_redirect_url(attempt.url(), allow_loopback) {
                attempt.follow()
            } else {
                let blocked = attempt.url().to_string();
                attempt.error(format!("blocked redirect to untrusted host {blocked}"))
            }
        });
        let mut headers = reqwest::header::HeaderMap::new();
        headers.insert(
            reqwest::header::USER_AGENT,
            reqwest::header::HeaderValue::from_str(&format!("OpenPly/{}", self.build.version))
                .unwrap_or_else(|_| reqwest::header::HeaderValue::from_static("OpenPly")),
        );
        headers.insert(
            "X-GitHub-Api-Version",
            reqwest::header::HeaderValue::from_static("2022-11-28"),
        );
        if let Some(tok) = token.map(str::trim).filter(|s| !s.is_empty())
            && let Ok(mut val) = reqwest::header::HeaderValue::from_str(&format!("Bearer {tok}"))
        {
            val.set_sensitive(true);
            headers.insert(reqwest::header::AUTHORIZATION, val);
        }
        reqwest::Client::builder()
            .https_only(!allow_loopback)
            .default_headers(headers)
            .redirect(policy)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(READ_TIMEOUT)
            .build()
            .map_err(|e| AppError::Update(format!("could not create HTTP client: {e}")))
    }

    /// True only when `url` shares the exact scheme, host and port of `self.api_base` (with no
    /// userinfo), so a saved GitHub token is never sent to another host.
    pub(super) fn is_api_origin(&self, url: &str) -> bool {
        let Ok(target) = reqwest::Url::parse(url) else {
            return false;
        };
        let Ok(api) = reqwest::Url::parse(&self.api_base) else {
            return false;
        };
        target.username().is_empty()
            && target.password().is_none()
            && target.scheme() == api.scheme()
            && target.host_str() == api.host_str()
            && target.port_or_known_default() == api.port_or_known_default()
    }

    /// Check for updates in either `Releases` or `Branch` mode.
    pub async fn check(
        &self,
        settings: &Settings,
        mode: Option<UpdateMode>,
        branch: Option<String>,
    ) -> Result<UpdateCheckResult, AppError> {
        let mode = mode.unwrap_or_else(|| settings.effective_update_mode());
        let branch = match branch {
            Some(b) => validate_branch_name(&b)?,
            None => validate_branch_name(settings.effective_update_branch())?,
        };
        let build_dir = self.resolve_build_dir(settings);
        let result = match mode {
            UpdateMode::Releases => self.check_releases(settings).await?,
            UpdateMode::Branch => self.check_branch(settings, &build_dir, &branch).await?,
        };
        self.mutate_and_emit(|inner| {
            inner.effective_build_dir = build_dir;
            inner.last_check = Some(result.clone());
        });
        Ok(result)
    }

    /// Start downloading (Releases) or building (Branch) an update in the background.
    /// Returns immediately with the active job status; progress streams via `UpdaterSink`.
    pub fn start(
        self: &Arc<Self>,
        settings: Settings,
        mode: Option<UpdateMode>,
        branch: Option<String>,
    ) -> Result<UpdaterStatus, AppError> {
        let mode = mode.unwrap_or_else(|| settings.effective_update_mode());
        let branch = match branch {
            Some(b) => validate_branch_name(&b)?,
            None => validate_branch_name(settings.effective_update_branch())?,
        };
        let build_dir = self.resolve_build_dir(&settings);
        if mode == UpdateMode::Branch {
            validate_build_dir(&build_dir, &self.default_repo_dir)?;
        }

        let initial_phase = match mode {
            UpdateMode::Releases => UpdatePhase::Checking,
            UpdateMode::Branch => UpdatePhase::Fetching,
        };
        let status = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if inner.job.phase.is_active() {
                return Err(AppError::Update("an update is already running".to_string()));
            }
            inner.effective_build_dir = build_dir.clone();
            inner.logs.clear();
            inner.staged_sha256 = None;
            inner.job = UpdateJobState {
                phase: initial_phase,
                channel: settings.update_channel.unwrap_or_default(),
                mode: Some(mode),
                target_label: match mode {
                    UpdateMode::Branch => Some(branch.clone()),
                    UpdateMode::Releases => None,
                },
                step: Some(match mode {
                    UpdateMode::Releases => "Checking latest GitHub Release…".to_string(),
                    UpdateMode::Branch => format!("Preparing to fetch branch {branch}…"),
                }),
                ..UpdateJobState::default()
            };
            inner.last_emit = Instant::now();
            // Under the lock, like `cancel`: from here on a cancel means this job.
            self.cancel.send_replace(false);
            self.snapshot_locked(&inner)
        };
        self.sink.status_changed(&status);

        let updater = Arc::clone(self);
        tokio::spawn(async move {
            let outcome = match mode {
                // A stalled request must not hold up the cancel. Dropping the download removes
                // its temporary file.
                UpdateMode::Releases => tokio::select! {
                    biased;
                    () = updater.cancelled() => Err(AppError::Update("cancelled".to_string())),
                    outcome = updater.run_release_update(&settings) => outcome,
                },
                UpdateMode::Branch => {
                    updater
                        .run_branch_update(&settings, &build_dir, &branch)
                        .await
                }
            };
            updater.finish_job(outcome);
        });

        Ok(status)
    }

    fn finish_job(&self, outcome: Result<StagedInstaller, AppError>) {
        self.mutate_and_emit(|inner| {
            inner.active_pid = None;
            match outcome {
                Ok(StagedInstaller {
                    path: installer_path,
                    kind: installer_kind,
                    label: target_label,
                    sha256,
                }) => {
                    inner.staged_sha256 = Some(sha256);
                    inner.job.phase = UpdatePhase::ReadyToInstall;
                    inner.job.target_label = Some(target_label);
                    inner.job.step = Some("Installer ready.".to_string());
                    inner.job.installer_path = Some(installer_path.display().to_string());
                    inner.job.installer_kind = Some(installer_kind);
                    inner.job.error = None;
                }
                Err(error) => {
                    if self.is_cancelled() {
                        inner.job.phase = UpdatePhase::Cancelled;
                        inner.job.step = Some("Cancelled.".to_string());
                        inner.job.error = None;
                    } else {
                        inner.job.phase = UpdatePhase::Failed;
                        inner.job.step = Some("Update failed.".to_string());
                        inner.job.error = Some(error.to_string());
                    }
                }
            }
        });
    }

    pub fn cancel(&self) -> bool {
        // `track_process` stores a new pid under the same lock, so either this sees the pid or
        // that sees the cancel.
        let pid = {
            let inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            if !inner.job.phase.is_active() {
                return false;
            }
            self.cancel.send_replace(true);
            inner.active_pid
        };
        if let Some(pid) = pid {
            kill_process_tree(pid);
        }
        true
    }

    fn is_cancelled(&self) -> bool {
        *self.cancel.borrow()
    }

    /// Resolves once the running job is cancelled.
    pub(super) async fn cancelled(&self) {
        // The sender lives in `self`, so the wait can only end because of a cancel.
        let _ = self.cancel.subscribe().wait_for(|cancel| *cancel).await;
    }

    /// Remember a command that was just started, so that `cancel` can stop it, or stop it now
    /// when the cancel came first.
    pub(super) fn track_process(&self, pid: Option<u32>) {
        let cancelled = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.active_pid = pid;
            self.is_cancelled()
        };
        if cancelled && let Some(pid) = pid {
            kill_process_tree(pid);
        }
    }

    pub(super) fn check_cancelled(&self) -> Result<(), AppError> {
        if self.is_cancelled() {
            Err(AppError::Update("cancelled".to_string()))
        } else {
            Ok(())
        }
    }
}

pub(super) async fn clear_older_staged_files(staged_dir: &Path, keep: &Path) {
    let Ok(mut entries) = tokio::fs::read_dir(staged_dir).await else {
        return;
    };
    while let Ok(Some(entry)) = entries.next_entry().await {
        let path = entry.path();
        if path != keep && path.is_file() {
            let _ = tokio::fs::remove_file(&path).await;
        }
    }
}

/// Hashes the file in pieces: an installer never has to fit in memory.
pub(super) fn file_sha256_sync(path: &Path) -> std::io::Result<String> {
    use std::io::Read;

    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buffer = vec![0_u8; 256 * 1024];
    loop {
        let read = match file.read(&mut buffer) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        if read == 0 {
            break;
        }
        hasher.update(&buffer[..read]);
    }
    Ok(hex(&hasher.finalize()))
}

pub(super) async fn file_sha256(path: &Path) -> std::io::Result<String> {
    let path = path.to_path_buf();
    tokio::task::spawn_blocking(move || file_sha256_sync(&path))
        .await
        .map_err(std::io::Error::other)?
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;

    use super::*;

    #[tokio::test]
    async fn hashing_in_pieces_covers_every_byte_of_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("installer.bin");
        for size in [0, 1, 256 * 1024 - 1, 256 * 1024, 700_001] {
            let bytes: Vec<u8> = (0..size).map(|i: usize| (i % 251) as u8).collect();
            std::fs::write(&path, &bytes).unwrap();
            assert_eq!(
                file_sha256(&path).await.unwrap(),
                hex(&Sha256::digest(&bytes)),
                "{size} bytes"
            );
        }
        assert!(file_sha256(&dir.path().join("missing")).await.is_err());
    }

    pub(super) struct TestUpdaterSink(pub(super) tokio::sync::mpsc::UnboundedSender<UpdaterStatus>);

    impl UpdaterSink for TestUpdaterSink {
        fn status_changed(&self, status: &UpdaterStatus) {
            let _ = self.0.send(status.clone());
        }
    }

    pub(super) fn release_updater(dir: &Path, base: String) -> AppUpdater {
        AppUpdater::with_overrides(
            dir.to_path_buf(),
            test_build(None, None),
            base,
            DEFAULT_GIT_REMOTE_URL.into(),
            Arc::new(NullUpdaterSink),
        )
    }

    pub(super) fn test_build(sha: Option<&str>, branch: Option<&str>) -> BuildInfo {
        BuildInfo {
            version: "0.1.0".to_string(),
            git_sha: sha.map(str::to_string),
            git_short_sha: sha.map(|s| s.chars().take(7).collect()),
            git_branch: branch.map(str::to_string),
            git_commit_date: Some("2026-12-01T12:00:00Z".to_string()),
            git_dirty: false,
            target_os: "windows".to_string(),
            target_arch: "x86_64".to_string(),
            install_kind: InstallKind::Nsis,
        }
    }

    /// Minimal HTTP server routing exact paths to `(status, body)`.
    pub(super) fn serve_routes(routes: Vec<(String, u16, Vec<u8>)>, requests: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for _ in 0..requests {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let (code, body) = routes
                    .iter()
                    .find(|(p, _, _)| p == path)
                    .map(|(_, c, b)| (*c, b.as_slice()))
                    .unwrap_or((404, b"not found"));
                let reason = match code {
                    200 => "OK",
                    404 => "Not Found",
                    _ => "Error",
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(body);
            }
        });
        base
    }

    pub(super) fn serve_status_with_headers(
        status: u16,
        reason: &'static str,
        extra_headers: Vec<(String, String)>,
        body: Vec<u8>,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0_u8; 4096];
            let _ = stream.read(&mut buf);
            let mut header_block = format!(
                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                body.len()
            );
            for (k, v) in extra_headers {
                header_block.push_str(&format!("{k}: {v}\r\n"));
            }
            header_block.push_str("\r\n");
            let _ = stream.write_all(header_block.as_bytes());
            let _ = stream.write_all(&body);
        });
        base
    }
}
