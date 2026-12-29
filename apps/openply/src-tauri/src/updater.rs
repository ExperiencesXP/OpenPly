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

use std::cmp::Ordering;
use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Command;

use crate::error::AppError;
use crate::settings::{Settings, UpdateChannel, UpdateMode};

pub const GITHUB_OWNER: &str = "ExperiencesXP";
pub const GITHUB_REPO: &str = "OpenPly";
pub const GITHUB_REPO_SLUG: &str = "ExperiencesXP/OpenPly";
pub const DEFAULT_GITHUB_API_BASE: &str = "https://api.github.com";
pub const DEFAULT_GIT_REMOTE_URL: &str = "https://github.com/ExperiencesXP/OpenPly.git";

const MAX_LOG_LINES: usize = 80;
const LOG_EMIT_INTERVAL: Duration = Duration::from_millis(150);
/// A download that delivers nothing for this long is abandoned (so Cancel and retries work).
const READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Upper bound for reading a release checksum manifest (`SHA256SUMS.txt` or `*.sha256`).
const MAX_CHECKSUM_MANIFEST_BYTES: usize = 1024 * 1024;
/// Upper bound for reading a minisign signature (`SHA256SUMS.txt.minisig`).
const MAX_SIGNATURE_BYTES: usize = 16 * 1024;
/// Minisign public keys trusted for release checksums, one per line (`#` starts a note). While
/// none is listed, releases are verified by checksum alone.
const RELEASE_SIGNING_KEYS: &str =
    include_str!("../../../../tools/release/update-signing-keys.txt");
/// Marker `ensure_clean_repo` leaves in a checkout it created, so a custom build folder is only
/// ever one OpenPly made (never, say, the user's own clone of the repository).
const MANAGED_MARKER: &str = "openply-managed";
/// `core.hooksPath` for every git call: a path that cannot hold hooks, so no hook from a build
/// folder ever runs.
const NO_HOOKS: &str = if cfg!(windows) { "NUL" } else { "/dev/null" };

/// Arguments that make git ignore repository-configured programs (hooks, fsmonitor) before `args`.
fn safe_git_args(args: &[&str]) -> Vec<String> {
    let mut out = vec![
        "-c".to_string(),
        "core.fsmonitor=false".to_string(),
        "-c".to_string(),
        format!("core.hooksPath={NO_HOOKS}"),
    ];
    out.extend(args.iter().map(|arg| (*arg).to_string()));
    out
}

/// Check a custom updater build folder before it is saved or used. The default folder (inside the
/// data folder) is always allowed. Any other folder must be an absolute path to an existing
/// directory that is either empty or a checkout OpenPly created there itself; OpenPly never
/// creates a custom folder, and never builds in an arbitrary existing git repository.
pub fn validate_build_dir(dir: &Path, default_dir: &Path) -> Result<(), AppError> {
    if dir == default_dir {
        return Ok(());
    }
    if !dir.is_absolute() {
        return Err(AppError::Invalid(
            "the build folder must be a full path to an existing empty folder".to_string(),
        ));
    }
    let metadata = std::fs::symlink_metadata(dir).map_err(|_| {
        AppError::Invalid(format!(
            "the build folder {} does not exist; create an empty folder first",
            dir.display()
        ))
    })?;
    if !metadata.is_dir() {
        return Err(AppError::Invalid(format!(
            "the build folder {} is not a folder",
            dir.display()
        )));
    }
    let git = dir.join(".git");
    if git.exists() {
        if git.join(MANAGED_MARKER).is_file() {
            return Ok(());
        }
        return Err(AppError::Invalid(
            "the build folder is a git repository OpenPly did not create; choose an empty folder or use the default".to_string(),
        ));
    }
    let mut entries = std::fs::read_dir(dir)?;
    if entries.next().is_some() {
        return Err(AppError::Invalid(
            "build folder is not empty and is not an OpenPly git checkout; choose an empty folder or use the default".to_string(),
        ));
    }
    Ok(())
}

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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteBranch {
    pub name: String,
    pub sha: String,
    pub short_sha: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolStatus {
    pub name: String,
    pub available: bool,
    pub version: Option<String>,
    pub path: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BranchPrerequisites {
    pub ready: bool,
    pub tools: Vec<ToolStatus>,
    pub missing: Vec<String>,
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

/// Strict validation of a git branch name before passing it to `git` or a URL.
pub fn validate_branch_name(raw: &str) -> Result<String, AppError> {
    let branch = raw.trim();
    if branch.is_empty() {
        return Err(AppError::Invalid(
            "branch name must not be empty".to_string(),
        ));
    }
    if branch.len() > 200 {
        return Err(AppError::Invalid("branch name is too long".to_string()));
    }
    let bad = branch.starts_with('-')
        || branch.starts_with('.')
        || branch.starts_with('/')
        || branch.ends_with('.')
        || branch.ends_with('/')
        || branch.ends_with(".lock")
        || branch.contains("..")
        || branch.contains("@{")
        || branch.contains("//")
        || branch.contains('\\')
        || branch.chars().any(|c| {
            c.is_control() || c.is_whitespace() || matches!(c, '~' | '^' | ':' | '?' | '*' | '[')
        });
    if bad {
        return Err(AppError::Invalid(format!(
            "invalid git branch name: {branch}"
        )));
    }
    Ok(branch.to_string())
}

/// SemVer 2.0.0 comparison (with optional leading `v`/`V` and ignored `+build` metadata).
pub fn compare_semver(a: &str, b: &str) -> Option<Ordering> {
    let pa = parse_semver(a)?;
    let pb = parse_semver(b)?;
    let core = (pa.major, pa.minor, pa.patch).cmp(&(pb.major, pb.minor, pb.patch));
    if core != Ordering::Equal {
        return Some(core);
    }
    match (&pa.pre, &pb.pre) {
        (None, None) => Some(Ordering::Equal),
        (None, Some(_)) => Some(Ordering::Greater),
        (Some(_), None) => Some(Ordering::Less),
        (Some(xa), Some(xb)) => {
            for (ia, ib) in xa.iter().zip(xb.iter()) {
                // Numeric prerelease identifiers have no machine-word size limit.
                let numeric = |id: &str| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit());
                let ord = match (numeric(ia), numeric(ib)) {
                    (true, true) => ia.len().cmp(&ib.len()).then_with(|| ia.cmp(ib)),
                    (true, false) => Ordering::Less,
                    (false, true) => Ordering::Greater,
                    (false, false) => ia.cmp(ib),
                };
                if ord != Ordering::Equal {
                    return Some(ord);
                }
            }
            Some(xa.len().cmp(&xb.len()))
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Option<Vec<String>>,
}

fn parse_semver(raw: &str) -> Option<SemVer> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let without_build = trimmed.split('+').next()?;
    let (core, pre_raw) = match without_build.split_once('-') {
        Some((c, p)) if !p.is_empty() => (c, Some(p)),
        Some(_) => return None,
        None => (without_build, None),
    };
    let parts: Vec<&str> = core.split('.').collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let major = parts[0].parse().ok()?;
    let minor = parts[1].parse().ok()?;
    let patch = if parts.len() == 3 {
        parts[2].parse().ok()?
    } else {
        0
    };
    if pre_raw.is_some_and(|pre| {
        pre.split('.').any(|id| {
            id.is_empty()
                || !id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                || (id.len() > 1 && id.starts_with('0') && id.bytes().all(|b| b.is_ascii_digit()))
        })
    }) {
        return None;
    }
    let pre = pre_raw.map(|p| p.split('.').map(str::to_string).collect());
    Some(SemVer {
        major,
        minor,
        patch,
        pre,
    })
}

/// Parse `git ls-remote --heads` output into branches sorted with `main` first.
pub fn parse_ls_remote_heads(stdout: &str) -> Vec<RemoteBranch> {
    let mut branches = Vec::new();
    for line in stdout.lines() {
        let mut parts = line.split_whitespace();
        let Some(sha) = parts.next() else { continue };
        let Some(reference) = parts.next() else {
            continue;
        };
        let Some(name) = reference.strip_prefix("refs/heads/") else {
            continue;
        };
        if sha.len() < 7 || !sha.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        branches.push(RemoteBranch {
            name: name.to_string(),
            sha: sha.to_string(),
            short_sha: sha.chars().take(7).collect(),
        });
    }
    sort_branches(&mut branches);
    branches
}

fn sort_branches(branches: &mut [RemoteBranch]) {
    branches.sort_by(|a, b| {
        let a_main = a.name == "main";
        let b_main = b.name == "main";
        b_main.cmp(&a_main).then_with(|| a.name.cmp(&b.name))
    });
}

/// Parse a `SHA256SUMS.txt` manifest or single-hash `.sha256` file for `asset_name`.
pub fn parse_sha256_manifest(manifest: &str, asset_name: &str) -> Option<String> {
    parse_sha256_manifest_strict(manifest, asset_name, true)
}

/// Strictly parse a checksum manifest for `asset_name`.
///
/// * A bare 64-hex-character hash without a filename is only accepted when `allow_bare_hash` is
///   true (dedicated `<asset>.sha256` files, never multi-asset `SHA256SUMS.txt` manifests).
/// * If the manifest lists `asset_name` more than once with conflicting hashes, it is refused.
pub fn parse_sha256_manifest_strict(
    manifest: &str,
    asset_name: &str,
    allow_bare_hash: bool,
) -> Option<String> {
    let target = asset_name.trim();
    if target.is_empty() {
        return None;
    }
    let lines: Vec<&str> = manifest
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .collect();
    if allow_bare_hash
        && lines.len() == 1
        && lines[0].len() == 64
        && lines[0].chars().all(|c| c.is_ascii_hexdigit())
    {
        return Some(lines[0].to_ascii_lowercase());
    }
    let mut matched: Option<String> = None;
    for line in lines {
        let mut parts = line.splitn(2, char::is_whitespace);
        let Some(hash) = parts.next() else { continue };
        let Some(rest) = parts.next() else { continue };
        if hash.len() != 64 || !hash.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let name = rest.trim().trim_start_matches('*').trim_start_matches("./");
        let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
        if name == target || base == target {
            let lower = hash.to_ascii_lowercase();
            match &matched {
                Some(prev) if prev != &lower => return None,
                Some(_) => {}
                None => matched = Some(lower),
            }
        }
    }
    matched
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

fn github_http_error(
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

#[derive(Debug, Clone, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    name: Option<String>,
    draft: bool,
    prerelease: bool,
    published_at: Option<String>,
    html_url: String,
    body: Option<String>,
    #[serde(default)]
    assets: Vec<GitHubAsset>,
}

/// GitHub sorts by creation time. A backport can be newer in the feed than the next release.
fn select_release<'a>(
    releases: &'a [GitHubRelease],
    installed: &str,
    channel: UpdateChannel,
) -> (Option<&'a GitHubRelease>, Option<String>) {
    let mut chosen: Option<&GitHubRelease> = None;
    let mut hidden: Option<&GitHubRelease> = None;
    for release in releases.iter().filter(|r| !r.draft) {
        let Some(version) = parse_semver(&release.tag_name) else {
            continue;
        };
        let prerelease = release.prerelease || version.pre.is_some();
        let best = if prerelease && channel == UpdateChannel::Stable {
            &mut hidden
        } else {
            &mut chosen
        };
        if best.is_none_or(|old| {
            compare_semver(&release.tag_name, &old.tag_name) == Some(Ordering::Greater)
        }) {
            *best = Some(release);
        }
    }
    let hidden_tag = hidden
        .filter(|candidate| {
            let newer =
                |tag: &str| compare_semver(&candidate.tag_name, tag) == Some(Ordering::Greater);
            newer(installed) && chosen.is_none_or(|release| newer(&release.tag_name))
        })
        .map(|release| release.tag_name.clone());
    (chosen, hidden_tag)
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubAsset {
    name: String,
    url: String,
    browser_download_url: String,
    size: u64,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubBranchListItem {
    name: String,
    commit: GitHubCommitRef,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubCommitRef {
    sha: String,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubCommitDetail {
    sha: String,
    html_url: Option<String>,
    commit: GitHubCommitBody,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubCommitBody {
    message: String,
    author: Option<GitHubCommitActor>,
    committer: Option<GitHubCommitActor>,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubCommitActor {
    name: Option<String>,
    date: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct GitHubBranchDetail {
    commit: GitHubCommitDetail,
    /// Whether GitHub marks the branch protected. Missing counts as not protected.
    #[serde(default)]
    protected: Option<bool>,
}

/// The one branch Branch mode builds without asking GitHub whether it is protected.
const ALWAYS_BUILDABLE_BRANCH: &str = "main";

/// Parse a list of minisign public keys: one base64 key per line, `#` notes and blank lines ignored.
fn parse_signing_keys(text: &str) -> Result<Vec<minisign_verify::PublicKey>, AppError> {
    text.lines()
        .map(|line| line.split('#').next().unwrap_or("").trim())
        .filter(|line| !line.is_empty())
        .map(|line| {
            minisign_verify::PublicKey::from_base64(line).map_err(|error| {
                AppError::Update(format!("a release signing key is malformed ({error})"))
            })
        })
        .collect()
}

/// The trusted comment the release workflow signs `SHA256SUMS.txt` with. Naming the tag means a
/// signed manifest from one release can't be republished under a newer tag.
fn signed_release_comment(tag: &str) -> String {
    format!("openply-release {tag}")
}

/// Check that `signature` signs `manifest` with one of `keys`, for the release tagged `tag`.
fn verify_signed_manifest(
    keys: &[minisign_verify::PublicKey],
    manifest: &[u8],
    signature: &str,
    tag: &str,
) -> Result<(), AppError> {
    let signature = minisign_verify::Signature::decode(signature).map_err(|error| {
        AppError::Update(format!(
            "release {tag} has a malformed signature ({error}); OpenPly will not install it"
        ))
    })?;
    if !keys
        .iter()
        .any(|key| key.verify(manifest, &signature, false).is_ok())
    {
        return Err(AppError::Update(format!(
            "release {tag} is not signed by an OpenPly release key; OpenPly will not install it"
        )));
    }
    if signature.trusted_comment().trim() != signed_release_comment(tag) {
        return Err(AppError::Update(format!(
            "release {tag} carries a signature made for a different release; OpenPly will not install it"
        )));
    }
    Ok(())
}

fn select_release_asset<'a>(
    assets: &'a [GitHubAsset],
    target_os: &str,
    target_arch: &str,
    install_kind: InstallKind,
) -> (Option<&'a GitHubAsset>, Option<&'a GitHubAsset>) {
    let arch_tokens: &[&str] = match target_arch {
        "x86_64" => &["x64", "x86_64", "amd64"],
        "aarch64" => &["arm64", "aarch64"],
        other => &[other],
    };
    let opposite_arch_tokens: &[&str] = match target_arch {
        "x86_64" => &["arm64", "aarch64"],
        "aarch64" => &["x64", "x86_64", "amd64"],
        _ => &[],
    };

    let scored = assets
        .iter()
        .filter_map(|asset| {
            let lower = asset.name.to_ascii_lowercase();
            if lower.ends_with(".sig")
                || lower.ends_with(".sha256")
                || lower.ends_with(".txt")
                || lower.ends_with(".json")
            {
                return None;
            }
            if opposite_arch_tokens.iter().any(|tok| lower.contains(tok))
                && !arch_tokens.iter().any(|tok| lower.contains(tok))
            {
                return None;
            }
            let base_score: i32 = match target_os {
                "windows" => {
                    let is_nsis = lower.ends_with("-setup.exe") || lower.ends_with(".exe");
                    let is_msi = lower.ends_with(".msi");
                    if !is_nsis && !is_msi {
                        return None;
                    }
                    match install_kind {
                        InstallKind::Msi => {
                            if is_msi {
                                100
                            } else {
                                60
                            }
                        }
                        _ => {
                            if lower.ends_with("-setup.exe") {
                                100
                            } else if is_nsis {
                                90
                            } else {
                                70
                            }
                        }
                    }
                }
                "linux" => {
                    let is_appimage = lower.ends_with(".appimage");
                    let is_deb = lower.ends_with(".deb");
                    let is_rpm = lower.ends_with(".rpm");
                    if !is_appimage && !is_deb && !is_rpm {
                        return None;
                    }
                    match install_kind {
                        InstallKind::Deb => {
                            if is_deb {
                                100
                            } else if is_appimage {
                                80
                            } else {
                                40
                            }
                        }
                        _ => {
                            if is_appimage {
                                100
                            } else if is_deb {
                                80
                            } else {
                                40
                            }
                        }
                    }
                }
                "macos" => {
                    if lower.ends_with(".dmg") {
                        100
                    } else if lower.ends_with(".app.tar.gz") {
                        70
                    } else {
                        return None;
                    }
                }
                _ => return None,
            };
            let arch_bonus = if arch_tokens.iter().any(|tok| lower.contains(tok)) {
                10
            } else {
                0
            };
            Some((base_score + arch_bonus, asset))
        })
        .max_by_key(|(score, _)| *score)
        .map(|(_, asset)| asset);

    let checksum = scored.and_then(|chosen| {
        let exact = format!("{}.sha256", chosen.name.to_ascii_lowercase());
        assets
            .iter()
            .find(|a| a.name.to_ascii_lowercase() == exact)
            .or_else(|| {
                assets.iter().find(|a| {
                    let l = a.name.to_ascii_lowercase();
                    l == "sha256sums.txt" || l == "sha256sums" || l == "checksums.txt"
                })
            })
    });

    (scored, checksum)
}

fn install_kind_from_asset_name(name: &str, fallback: InstallKind) -> InstallKind {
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

pub fn validate_download_url(url: &str, allow_loopback: bool) -> Result<(), AppError> {
    if allow_loopback
        && (url.starts_with("http://127.0.0.1:") || url.starts_with("http://localhost:"))
    {
        return Ok(());
    }
    let allowed = url.starts_with(&format!(
        "https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/releases/"
    )) || url.starts_with(&format!(
        "https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases/assets/"
    )) || url.starts_with("https://objects.githubusercontent.com/")
        || url.starts_with("https://release-assets.githubusercontent.com/");
    if allowed {
        Ok(())
    } else {
        Err(AppError::Update(format!(
            "refused update download from untrusted URL: {url}"
        )))
    }
}

fn is_allowed_redirect_url(url: &reqwest::Url, allow_loopback: bool) -> bool {
    let raw = url.as_str();
    if allow_loopback
        && url.scheme() == "http"
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
    {
        return true;
    }
    if url.scheme() != "https" {
        return false;
    }
    match url.host_str() {
        Some(host) if host.ends_with(".githubusercontent.com") => true,
        Some("github.com") => {
            raw.starts_with(&format!("https://github.com/{GITHUB_OWNER}/{GITHUB_REPO}/"))
        }
        Some("api.github.com") => raw.starts_with(&format!(
            "https://api.github.com/repos/{GITHUB_OWNER}/{GITHUB_REPO}/"
        )),
        _ => false,
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn percent_encode_branch_path(branch: &str) -> String {
    branch
        .split('/')
        .map(|segment| {
            let mut out = String::with_capacity(segment.len());
            for byte in segment.as_bytes() {
                if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.') {
                    out.push(*byte as char);
                } else {
                    out.push_str(&format!("%{byte:02X}"));
                }
            }
            out
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn sanitize_filename(name: &str) -> Result<String, AppError> {
    let base = Path::new(name)
        .file_name()
        .and_then(|s| s.to_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && *s != "." && *s != "..")
        .ok_or_else(|| AppError::Update(format!("invalid release asset filename: {name}")))?;
    if base.contains(['/', '\\', '\0']) {
        return Err(AppError::Update(format!(
            "invalid release asset filename: {name}"
        )));
    }
    Ok(base.to_string())
}

struct UpdaterInner {
    last_check: Option<UpdateCheckResult>,
    job: UpdateJobState,
    logs: VecDeque<String>,
    prerequisites: Option<BranchPrerequisites>,
    active_pid: Option<u32>,
    /// SHA-256 of the staged installer, checked again right before it is launched.
    staged_sha256: Option<String>,
    last_emit: Instant,
    /// Snapshot of the build directory override so `status_changed` events carry the right path.
    effective_build_dir: PathBuf,
}

pub struct AppUpdater {
    updater_root: PathBuf,
    default_repo_dir: PathBuf,
    build: BuildInfo,
    api_base: String,
    git_remote_url: String,
    allow_loopback: bool,
    /// Minisign public keys release checksums must be signed with ([`RELEASE_SIGNING_KEYS`]).
    signing_keys: &'static str,
    sink: Arc<dyn UpdaterSink>,
    inner: Mutex<UpdaterInner>,
    cancel: tokio::sync::watch::Sender<bool>,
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
    fn with_signing_keys(mut self, keys: &'static str) -> AppUpdater {
        self.signing_keys = keys;
        self
    }

    fn release_signing_keys(&self) -> Result<Vec<minisign_verify::PublicKey>, AppError> {
        parse_signing_keys(self.signing_keys)
    }

    fn resolve_build_dir(&self, settings: &Settings) -> PathBuf {
        settings
            .update_build_dir
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| self.default_repo_dir.clone())
    }

    fn staged_dir(&self) -> PathBuf {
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

    fn mutate_and_emit(&self, f: impl FnOnce(&mut UpdaterInner)) -> UpdaterStatus {
        let status = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            f(&mut inner);
            inner.last_emit = Instant::now();
            self.snapshot_locked(&inner)
        };
        self.sink.status_changed(&status);
        status
    }

    fn push_log_line(&self, line: String) {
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

    fn http_client(&self, token: Option<&str>) -> Result<reqwest::Client, AppError> {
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
            && let Ok(val) = reqwest::header::HeaderValue::from_str(&format!("Bearer {tok}"))
        {
            headers.insert(reqwest::header::AUTHORIZATION, val);
        }
        reqwest::Client::builder()
            .default_headers(headers)
            .redirect(policy)
            .connect_timeout(Duration::from_secs(15))
            .read_timeout(READ_TIMEOUT)
            .build()
            .map_err(|e| AppError::Update(format!("could not create HTTP client: {e}")))
    }

    pub async fn check_prerequisites(&self) -> BranchPrerequisites {
        let prereqs = probe_prerequisites().await;
        self.mutate_and_emit(|inner| {
            inner.prerequisites = Some(prereqs.clone());
        });
        prereqs
    }

    /// List remote branches (`main` first). Uses `git ls-remote --heads` first so both public and
    /// private repositories work using the user's git credentials, then falls back to GitHub API.
    pub async fn list_branches(&self, settings: &Settings) -> Result<Vec<RemoteBranch>, AppError> {
        let build_dir = self.resolve_build_dir(settings);
        let remote = self.remote_url_for(&build_dir).await;
        if let Ok(branches) = git_ls_remote_heads(&remote).await
            && !branches.is_empty()
        {
            return Ok(branches);
        }
        let token = settings
            .update_github_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let client = self.http_client(token)?;
        let url = format!(
            "{}/repos/{GITHUB_OWNER}/{GITHUB_REPO}/branches?per_page=100",
            self.api_base.trim_end_matches('/')
        );
        let response = client
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| AppError::Update(format!("could not list branches: {e}")))?;
        if !response.status().is_success() {
            return Err(github_http_error(
                response.status(),
                response.headers(),
                token.is_some(),
                "listing branches",
            ));
        }
        let items: Vec<GitHubBranchListItem> = response
            .json()
            .await
            .map_err(|e| AppError::Update(format!("invalid branch response from GitHub: {e}")))?;
        let mut branches: Vec<RemoteBranch> = items
            .into_iter()
            .map(|item| RemoteBranch {
                short_sha: item.commit.sha.chars().take(7).collect(),
                name: item.name,
                sha: item.commit.sha,
            })
            .collect();
        sort_branches(&mut branches);
        Ok(branches)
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

    async fn check_releases(&self, settings: &Settings) -> Result<UpdateCheckResult, AppError> {
        let token = settings
            .update_github_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let client = self.http_client(token)?;
        let channel = settings.update_channel.unwrap_or_default();
        let mut releases = Vec::new();
        // Follow GitHub pagination without forwarding credentials to a response-supplied URL.
        for page in 1_u32.. {
            let url = format!(
                "{}/repos/{GITHUB_OWNER}/{GITHUB_REPO}/releases?per_page=100",
                self.api_base.trim_end_matches('/')
            );
            let url = if page == 1 {
                url
            } else {
                format!("{url}&page={page}")
            };
            let response = client
                .get(&url)
                .header(reqwest::header::ACCEPT, "application/vnd.github+json")
                .send()
                .await
                .map_err(|e| AppError::Update(format!("could not reach GitHub Releases: {e}")))?;

            if response.status() == reqwest::StatusCode::NOT_FOUND {
                let summary = if token.is_none() {
                    "No public releases found yet. Switch to Branch mode to follow main or another branch (or add a GitHub token under Advanced for private releases).".to_string()
                } else {
                    "No releases have been published yet. Switch to Branch mode to follow main or another branch.".to_string()
                };
                return Ok(UpdateCheckResult {
                    channel,
                    hidden_prerelease: None,
                    mode: UpdateMode::Releases,
                    checked_at_ms: crate::now_ms(),
                    status: CheckStatus::NoReleases,
                    summary,
                    release: None,
                    branch_info: None,
                });
            }

            if !response.status().is_success() {
                return Err(github_http_error(
                    response.status(),
                    response.headers(),
                    token.is_some(),
                    "checking GitHub Releases",
                ));
            }

            let has_next = response
                .headers()
                .get(reqwest::header::LINK)
                .and_then(|value| value.to_str().ok())
                .is_some_and(|links| links.contains("rel=\"next\""));
            let batch: Vec<GitHubRelease> = response
                .json()
                .await
                .map_err(|e| AppError::Update(format!("invalid GitHub Releases JSON: {e}")))?;
            releases.extend(batch);
            if !has_next {
                break;
            }
        }
        let (chosen, hidden_prerelease) = select_release(&releases, &self.build.version, channel);
        let Some(release) = chosen else {
            return Ok(UpdateCheckResult {
                channel,
                hidden_prerelease,
                mode: UpdateMode::Releases,
                checked_at_ms: crate::now_ms(),
                status: CheckStatus::NoReleases,
                summary: "No published versions are available on this channel.".to_string(),
                release: None,
                branch_info: None,
            });
        };

        let version = release
            .tag_name
            .trim()
            .trim_start_matches(['v', 'V'])
            .to_string();
        let (asset, checksum) = select_release_asset(
            &release.assets,
            &self.build.target_os,
            &self.build.target_arch,
            self.build.install_kind,
        );
        let use_api_asset_url = token.is_some();
        let checksum_is_single_file =
            checksum.is_some_and(|c| c.name.to_ascii_lowercase().ends_with(".sha256"));
        let signature = checksum.and_then(|c| {
            let name = format!("{}.minisig", c.name.to_ascii_lowercase());
            release
                .assets
                .iter()
                .find(|a| a.name.to_ascii_lowercase() == name)
        });
        let signing_required = !self.release_signing_keys()?.is_empty();
        let release_info = ReleaseInfo {
            tag: release.tag_name.clone(),
            version: version.clone(),
            name: release
                .name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| release.tag_name.clone()),
            published_at: release.published_at.clone(),
            html_url: release.html_url.clone(),
            body: release.body.clone(),
            prerelease: release.prerelease
                || parse_semver(&version).is_some_and(|v| v.pre.is_some()),
            asset_name: asset.map(|a| a.name.clone()),
            asset_url: asset.map(|a| {
                if use_api_asset_url {
                    a.url.clone()
                } else {
                    a.browser_download_url.clone()
                }
            }),
            asset_size: asset.map(|a| a.size),
            checksum_url: checksum.map(|c| {
                if use_api_asset_url {
                    c.url.clone()
                } else {
                    c.browser_download_url.clone()
                }
            }),
            checksum_is_single_file,
            signature_url: signature.map(|s| {
                if use_api_asset_url {
                    s.url.clone()
                } else {
                    s.browser_download_url.clone()
                }
            }),
        };

        let cmp = compare_semver(&version, &self.build.version);
        // A tag that is not a version cannot be ordered against this build: never offer it as an
        // update (it could be older).
        let is_newer = matches!(cmp, Some(Ordering::Greater));

        let (status, summary) = if cmp.is_none() {
            (
                CheckStatus::UpToDate,
                format!(
                    "The latest release tag ({}) is not a version OpenPly can compare with v{}.",
                    release.tag_name, self.build.version
                ),
            )
        } else if !is_newer {
            (
                CheckStatus::UpToDate,
                format!("Up to date with the latest release ({}).", release.tag_name),
            )
        } else if release_info.asset_url.is_none() {
            (
                CheckStatus::AssetUnavailable,
                format!(
                    "Release {} is available, but it does not include an installer for {} ({}).",
                    release.tag_name, self.build.target_os, self.build.target_arch
                ),
            )
        } else if release_info.checksum_url.is_none() {
            (
                CheckStatus::AssetUnavailable,
                format!(
                    "Release {} has no SHA-256 checksum for this installer. It cannot be verified. Check again after the publisher adds the checksum.",
                    release.tag_name
                ),
            )
        } else if signing_required && release_info.signature_url.is_none() {
            (
                CheckStatus::AssetUnavailable,
                format!(
                    "Release {} is not signed with an OpenPly release key, so it cannot be verified. Check again after the publisher signs it.",
                    release.tag_name
                ),
            )
        } else {
            (
                CheckStatus::UpdateAvailable,
                format!(
                    "OpenPly {} is available (installed: v{}).",
                    release.tag_name, self.build.version
                ),
            )
        };

        Ok(UpdateCheckResult {
            channel,
            hidden_prerelease,
            mode: UpdateMode::Releases,
            checked_at_ms: crate::now_ms(),
            status,
            summary,
            release: Some(release_info),
            branch_info: None,
        })
    }

    async fn check_branch(
        &self,
        settings: &Settings,
        build_dir: &Path,
        branch: &str,
    ) -> Result<UpdateCheckResult, AppError> {
        let remote = self.remote_url_for(build_dir).await;

        // Primary: `git ls-remote` works on both public and private repos without a GitHub token.
        let info = if let Ok(Some(remote_branch)) = git_ls_remote_branch(&remote, branch).await {
            let mut info = BranchUpdateInfo {
                branch: branch.to_string(),
                remote_sha: remote_branch.sha.clone(),
                remote_short_sha: remote_branch.short_sha,
                commit_message: None,
                commit_date: None,
                commit_author: None,
                commit_url: None,
            };
            // Enrich with local git metadata if commit already exists in managed checkout.
            let local = if self.build_dir_usable(build_dir) {
                git_local_commit_info(build_dir, &info.remote_sha).await
            } else {
                None
            };
            if let Some((msg, date, author)) = local {
                info.commit_message = Some(msg);
                info.commit_date = Some(date);
                info.commit_author = Some(author);
            } else if let Ok(detail) = self
                .fetch_github_commit(settings.update_github_token.as_deref(), &info.remote_sha)
                .await
            {
                info.commit_message = detail.commit.message.lines().next().map(str::to_string);
                info.commit_date = detail
                    .commit
                    .committer
                    .as_ref()
                    .and_then(|c| c.date.clone())
                    .or_else(|| detail.commit.author.as_ref().and_then(|a| a.date.clone()));
                info.commit_author = detail.commit.author.and_then(|a| a.name);
                info.commit_url = detail.html_url;
            }
            info
        } else {
            // Fallback to GitHub REST API (works even before git is installed for public repos or with token).
            match self
                .fetch_github_branch(settings.update_github_token.as_deref(), branch)
                .await
            {
                Ok(detail) => {
                    let sha = detail.commit.sha;
                    let short_sha: String = sha.chars().take(7).collect();
                    BranchUpdateInfo {
                        branch: branch.to_string(),
                        remote_sha: sha,
                        remote_short_sha: short_sha,
                        commit_message: detail
                            .commit
                            .commit
                            .message
                            .lines()
                            .next()
                            .map(str::to_string),
                        commit_date: detail
                            .commit
                            .commit
                            .committer
                            .as_ref()
                            .and_then(|c| c.date.clone())
                            .or_else(|| {
                                detail
                                    .commit
                                    .commit
                                    .author
                                    .as_ref()
                                    .and_then(|a| a.date.clone())
                            }),
                        commit_author: detail.commit.commit.author.and_then(|a| a.name),
                        commit_url: detail.commit.html_url,
                    }
                }
                Err(api_err) => {
                    // Check if git itself worked and simply didn't find that branch name.
                    if let Ok(all) = git_ls_remote_heads(&remote).await
                        && !all.is_empty()
                    {
                        return Err(AppError::Update(format!(
                            "branch “{branch}” was not found on {GITHUB_REPO_SLUG}"
                        )));
                    }
                    return Err(api_err);
                }
            }
        };

        let (status, summary) = match self.build.git_sha.as_deref() {
            Some(current_sha) if current_sha == info.remote_sha && !self.build.git_dirty => (
                CheckStatus::UpToDate,
                format!("Up to date with {branch} ({}).", info.remote_short_sha),
            ),
            Some(current_sha) if current_sha == info.remote_sha => (
                CheckStatus::UpdateAvailable,
                format!(
                    "Installed build has local modifications on {}; rebuild to match clean {branch}.",
                    info.remote_short_sha
                ),
            ),
            Some(_) => {
                let current_short = self.build.git_short_sha.as_deref().unwrap_or("unknown");
                if self.build.git_branch.as_deref() == Some(branch) {
                    (
                        CheckStatus::UpdateAvailable,
                        format!(
                            "Update available on {branch}: {} (installed: {current_short}).",
                            info.remote_short_sha
                        ),
                    )
                } else {
                    (
                        CheckStatus::UpdateAvailable,
                        format!(
                            "Ready to switch to {branch} ({}, installed: {current_short}).",
                            info.remote_short_sha
                        ),
                    )
                }
            }
            None => (
                CheckStatus::UpdateAvailable,
                format!(
                    "Latest commit on {branch} is {} (installed build does not record its commit hash).",
                    info.remote_short_sha
                ),
            ),
        };

        Ok(UpdateCheckResult {
            channel: settings.update_channel.unwrap_or_default(),
            hidden_prerelease: None,
            mode: UpdateMode::Branch,
            checked_at_ms: crate::now_ms(),
            status,
            summary,
            release: None,
            branch_info: Some(info),
        })
    }

    async fn fetch_github_branch(
        &self,
        token: Option<&str>,
        branch: &str,
    ) -> Result<GitHubBranchDetail, AppError> {
        let client = self.http_client(token)?;
        let encoded = percent_encode_branch_path(branch);
        let url = format!(
            "{}/repos/{GITHUB_OWNER}/{GITHUB_REPO}/branches/{encoded}",
            self.api_base.trim_end_matches('/')
        );
        let response = client
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| AppError::Update(format!("could not check branch “{branch}”: {e}")))?;
        if response.status() == reqwest::StatusCode::NOT_FOUND {
            return Err(AppError::Update(format!(
                "branch “{branch}” could not be read from GitHub (check the branch name, or make sure git is installed and signed in)."
            )));
        }
        if !response.status().is_success() {
            return Err(github_http_error(
                response.status(),
                response.headers(),
                token.map(str::trim).is_some_and(|s| !s.is_empty()),
                &format!("checking branch “{branch}”"),
            ));
        }
        response
            .json()
            .await
            .map_err(|e| AppError::Update(format!("invalid GitHub branch response: {e}")))
    }

    async fn fetch_github_commit(
        &self,
        token: Option<&str>,
        sha: &str,
    ) -> Result<GitHubCommitDetail, AppError> {
        let client = self.http_client(token)?;
        let url = format!(
            "{}/repos/{GITHUB_OWNER}/{GITHUB_REPO}/commits/{sha}",
            self.api_base.trim_end_matches('/')
        );
        let response = client
            .get(&url)
            .header(reqwest::header::ACCEPT, "application/vnd.github+json")
            .send()
            .await
            .map_err(|e| AppError::Update(e.to_string()))?;
        if !response.status().is_success() {
            return Err(github_http_error(
                response.status(),
                response.headers(),
                token.map(str::trim).is_some_and(|s| !s.is_empty()),
                "reading commit details",
            ));
        }
        response
            .json()
            .await
            .map_err(|e| AppError::Update(e.to_string()))
    }

    /// Whether git may run inside `build_dir` (see [`validate_build_dir`]).
    fn build_dir_usable(&self, build_dir: &Path) -> bool {
        validate_build_dir(build_dir, &self.default_repo_dir).is_ok()
    }

    async fn remote_url_for(&self, build_dir: &Path) -> String {
        if self.build_dir_usable(build_dir)
            && build_dir.join(".git").exists()
            && let Ok(url) = git_origin_url(build_dir).await
            && self.is_allowed_remote_url(&url)
        {
            return url;
        }
        self.git_remote_url.clone()
    }

    fn is_allowed_remote_url(&self, url: &str) -> bool {
        let trimmed = url.trim().trim_end_matches('/');
        if trimmed == self.git_remote_url.trim().trim_end_matches('/') {
            return true;
        }
        let lower = trimmed.to_ascii_lowercase();
        let slug = GITHUB_REPO_SLUG.to_ascii_lowercase();
        lower == format!("https://github.com/{slug}")
            || lower == format!("https://github.com/{slug}.git")
            || lower == format!("git@github.com:{slug}")
            || lower == format!("git@github.com:{slug}.git")
            || lower == format!("ssh://git@github.com/{slug}")
            || lower == format!("ssh://git@github.com/{slug}.git")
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
    async fn cancelled(&self) {
        // The sender lives in `self`, so the wait can only end because of a cancel.
        let _ = self.cancel.subscribe().wait_for(|cancel| *cancel).await;
    }

    /// Remember a command that was just started, so that `cancel` can stop it, or stop it now
    /// when the cancel came first.
    fn track_process(&self, pid: Option<u32>) {
        let cancelled = {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.active_pid = pid;
            self.is_cancelled()
        };
        if cancelled && let Some(pid) = pid {
            kill_process_tree(pid);
        }
    }

    /// Download a small release asset (the checksums or their signature) of at most `limit` bytes.
    async fn fetch_release_text(
        &self,
        client: &reqwest::Client,
        url: &str,
        token: Option<&str>,
        what: &str,
        limit: usize,
        too_large: &str,
    ) -> Result<Vec<u8>, AppError> {
        let mut req = client.get(url);
        if token.is_some() && url.contains("/releases/assets/") {
            req = req.header(reqwest::header::ACCEPT, "application/octet-stream");
        }
        let mut resp = req
            .send()
            .await
            .map_err(|e| AppError::Update(format!("could not download {what}: {e}")))?;
        if !resp.status().is_success() {
            return Err(github_http_error(
                resp.status(),
                resp.headers(),
                token.is_some(),
                &format!("downloading release {what}"),
            ));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = resp
            .chunk()
            .await
            .map_err(|e| AppError::Update(format!("could not read {what}: {e}")))?
        {
            if bytes.len().saturating_add(chunk.len()) > limit {
                return Err(AppError::Update(too_large.to_string()));
            }
            bytes.extend_from_slice(&chunk);
        }
        Ok(bytes)
    }

    async fn run_release_update(&self, settings: &Settings) -> Result<StagedInstaller, AppError> {
        let check = self.check_releases(settings).await?;
        self.mutate_and_emit(|inner| {
            inner.last_check = Some(check.clone());
        });
        self.check_cancelled()?;
        let release = match check.status {
            CheckStatus::NoReleases => return Err(AppError::Update(check.summary)),
            // Never stage the installed version again, or an older one.
            CheckStatus::AssetUnavailable | CheckStatus::UpToDate => {
                return Err(AppError::Update(check.summary));
            }
            CheckStatus::UpdateAvailable => check
                .release
                .ok_or_else(|| AppError::Update("release metadata missing".to_string()))?,
        };
        let asset_name = release
            .asset_name
            .as_deref()
            .ok_or_else(|| AppError::Update("no installer asset found in release".to_string()))?;
        let asset_url = release
            .asset_url
            .as_deref()
            .ok_or_else(|| AppError::Update("release installer URL missing".to_string()))?;
        validate_download_url(asset_url, self.allow_loopback)?;

        let safe_name = sanitize_filename(asset_name)?;
        let token = settings
            .update_github_token
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let client = self.http_client(token)?;

        let expected_sha = {
            let checksum_url = release.checksum_url.as_deref().ok_or_else(|| {
                AppError::Update(format!(
                    "release {} publishes no SHA256SUMS.txt (or {safe_name}.sha256), so its installer cannot be verified; OpenPly will not install it",
                    release.tag
                ))
            })?;
            validate_download_url(checksum_url, self.allow_loopback)?;
            self.mutate_and_emit(|inner| {
                inner.job.phase = UpdatePhase::Downloading;
                inner.job.target_label = Some(release.tag.clone());
                inner.job.step = Some("Fetching release checksums…".to_string());
            });
            let manifest_bytes = self
                .fetch_release_text(
                    &client,
                    checksum_url,
                    token,
                    "checksums",
                    MAX_CHECKSUM_MANIFEST_BYTES,
                    "release checksum manifest exceeded the 1 MB safety limit",
                )
                .await?;
            let keys = self.release_signing_keys()?;
            if !keys.is_empty() {
                let signature_url = release.signature_url.as_deref().ok_or_else(|| {
                    AppError::Update(format!(
                        "release {} is not signed (no SHA256SUMS.txt.minisig), so its installer cannot be verified; OpenPly will not install it",
                        release.tag
                    ))
                })?;
                validate_download_url(signature_url, self.allow_loopback)?;
                self.mutate_and_emit(|inner| {
                    inner.job.step = Some("Checking the release signature…".to_string());
                });
                let signature = self
                    .fetch_release_text(
                        &client,
                        signature_url,
                        token,
                        "signature",
                        MAX_SIGNATURE_BYTES,
                        "release signature exceeded the 16 KB safety limit",
                    )
                    .await?;
                let signature = String::from_utf8(signature).map_err(|_| {
                    AppError::Update("release signature is not valid UTF-8".to_string())
                })?;
                verify_signed_manifest(&keys, &manifest_bytes, &signature, &release.tag)?;
            }
            let manifest = String::from_utf8(manifest_bytes).map_err(|_| {
                AppError::Update("release checksum manifest is not valid UTF-8".to_string())
            })?;
            parse_sha256_manifest_strict(&manifest, &safe_name, release.checksum_is_single_file)
                .ok_or_else(|| {
                    AppError::Update(format!(
                        "checksum manifest did not contain an unambiguous SHA-256 entry for {safe_name}"
                    ))
                })?
        };

        let staged_dir = self.staged_dir();
        tokio::fs::create_dir_all(&staged_dir).await?;
        let target_path = staged_dir.join(&safe_name);

        self.mutate_and_emit(|inner| {
            inner.job.phase = UpdatePhase::Downloading;
            inner.job.target_label = Some(release.tag.clone());
            inner.job.step = Some(format!("Downloading {safe_name}…"));
            inner.job.downloaded_bytes = 0;
            inner.job.total_bytes = release.asset_size.unwrap_or(0);
        });

        let mut req = client.get(asset_url);
        if token.is_some() && asset_url.contains("/releases/assets/") {
            req = req.header(reqwest::header::ACCEPT, "application/octet-stream");
        }
        let mut response = req
            .send()
            .await
            .map_err(|e| AppError::Update(format!("installer download failed: {e}")))?;
        if !response.status().is_success() {
            return Err(github_http_error(
                response.status(),
                response.headers(),
                token.is_some(),
                "downloading installer",
            ));
        }
        let total_bytes = response
            .content_length()
            .or(release.asset_size)
            .unwrap_or(0);
        self.mutate_and_emit(|inner| {
            inner.job.total_bytes = total_bytes;
        });

        // The temporary path cleans up on every early return, including a broken
        // response stream or a disk write failure. Close the handle before cleanup.
        let (file, partial_path) = tempfile::NamedTempFile::new_in(&staged_dir)?.into_parts();
        let mut file = tokio::fs::File::from_std(file);
        let mut hasher = Sha256::new();
        let mut downloaded = 0_u64;
        let mut last_tick = Instant::now();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| AppError::Update(format!("installer download interrupted: {e}")))?
        {
            hasher.update(&chunk);
            file.write_all(&chunk).await?;
            downloaded += chunk.len() as u64;
            if last_tick.elapsed() >= LOG_EMIT_INTERVAL {
                last_tick = Instant::now();
                self.mutate_and_emit(|inner| {
                    inner.job.downloaded_bytes = downloaded;
                });
            }
        }
        file.flush().await?;
        drop(file);

        if downloaded == 0 {
            return Err(AppError::Update(format!(
                "{safe_name} download was empty and was discarded"
            )));
        }

        self.mutate_and_emit(|inner| {
            inner.job.phase = UpdatePhase::Verifying;
            inner.job.downloaded_bytes = downloaded;
            inner.job.step = Some("Verifying installer checksum…".to_string());
        });

        let actual = hex(&hasher.finalize());
        if actual != expected_sha {
            return Err(AppError::Update(format!(
                "{safe_name} failed SHA-256 verification and was discarded"
            )));
        }

        partial_path
            .persist(&target_path)
            .map_err(|error| error.error)?;
        clear_older_staged_files(&staged_dir, &target_path).await;

        let kind = install_kind_from_asset_name(&safe_name, self.build.install_kind);
        Ok(StagedInstaller {
            path: target_path,
            kind,
            label: release.tag,
            sha256: actual,
        })
    }

    /// Building a branch runs its own npm and cargo build scripts on this computer, so Branch mode
    /// builds `main`, a branch GitHub marks protected, or any branch once the user turns on
    /// "Allow unprotected branches". When protection can't be confirmed (offline, rate-limited,
    /// a private repository without a token) the build is refused.
    async fn ensure_branch_buildable(
        &self,
        settings: &Settings,
        branch: &str,
    ) -> Result<(), AppError> {
        if branch == ALWAYS_BUILDABLE_BRANCH || settings.update_allow_unprotected_enabled() {
            return Ok(());
        }
        let detail = self
            .fetch_github_branch(settings.update_github_token.as_deref(), branch)
            .await
            .map_err(|error| {
                AppError::Update(format!(
                    "could not confirm that branch “{branch}” is protected on GitHub, so it was not built ({error}). Turn on “Allow unprotected branches” to build it anyway."
                ))
            })?;
        if detail.protected == Some(true) {
            return Ok(());
        }
        Err(AppError::Update(format!(
            "branch “{branch}” is not protected on GitHub, so it was not built: building runs that branch’s own build scripts on this computer. Turn on “Allow unprotected branches” to build it anyway."
        )))
    }

    async fn run_branch_update(
        &self,
        settings: &Settings,
        build_dir: &Path,
        branch: &str,
    ) -> Result<StagedInstaller, AppError> {
        self.ensure_branch_buildable(settings, branch).await?;
        self.check_cancelled()?;
        let prereqs = self.check_prerequisites().await;
        if !prereqs.ready {
            return Err(AppError::Update(format!(
                "missing build tools required for Branch mode: {}",
                prereqs.missing.join(", ")
            )));
        }
        let git_bin = resolve_tool("git")
            .ok_or_else(|| AppError::Update("git executable not found".to_string()))?;
        let npm_bin = resolve_tool("npm")
            .ok_or_else(|| AppError::Update("npm executable not found".to_string()))?;

        self.ensure_clean_repo(&git_bin, build_dir).await?;
        self.check_cancelled()?;

        self.mutate_and_emit(|inner| {
            inner.job.phase = UpdatePhase::Fetching;
            inner.job.step = Some(format!("Fetching branch {branch}…"));
        });
        let refspec = format!("refs/heads/{branch}");
        self.run_git(
            &git_bin,
            &["fetch", "--depth", "1", "origin", &refspec],
            build_dir,
        )
        .await?;
        self.run_git(
            &git_bin,
            &["checkout", "--detach", "--force", "FETCH_HEAD"],
            build_dir,
        )
        .await?;

        let sha = git_stdout(&git_bin, build_dir, &["rev-parse", "HEAD"])
            .await
            .map_err(|e| AppError::Update(format!("could not read fetched commit hash: {e}")))?;
        let short_sha: String = sha.chars().take(7).collect();
        let commit_date = git_stdout(&git_bin, build_dir, &["show", "-s", "--format=%cI", "HEAD"])
            .await
            .unwrap_or_default();
        let target_label = format!("{branch} @ {short_sha}");
        self.mutate_and_emit(|inner| {
            inner.job.target_label = Some(target_label.clone());
        });
        self.check_cancelled()?;

        let ui_dir = build_dir.join("apps").join("openply").join("ui");
        let tauri_dir = build_dir.join("apps").join("openply").join("src-tauri");
        if !ui_dir.join("package.json").is_file() || !tauri_dir.join("Cargo.toml").is_file() {
            return Err(AppError::Update(format!(
                "branch “{branch}” does not contain apps/openply/ui and apps/openply/src-tauri"
            )));
        }

        let tauri_bin = ui_dir
            .join("node_modules")
            .join(".bin")
            .join(tauri_bin_name());
        let lock_path = ui_dir.join("package-lock.json");
        let lock_stamp = file_sha256(&lock_path)
            .await
            .ok()
            .map(|hash| format!("{}\n{hash}", build_dir.display()));
        let lock_stamp_path = self.updater_root.join("npm-lock.sha256");
        let prev_lock_stamp = tokio::fs::read_to_string(&lock_stamp_path).await.ok();
        let need_npm_ci = !tauri_bin.is_file()
            || lock_stamp.as_deref() != prev_lock_stamp.as_deref().map(str::trim);

        let tool_path = path_including_tools(&[
            Some(git_bin.as_path()),
            Some(npm_bin.as_path()),
            resolve_tool("node").as_deref(),
            resolve_tool("cargo").as_deref(),
        ]);
        let mut npm_envs: Vec<(&str, &str)> = Vec::new();
        if let Some(ref p) = tool_path {
            npm_envs.push(("PATH", p));
        }

        if need_npm_ci {
            self.mutate_and_emit(|inner| {
                inner.job.phase = UpdatePhase::InstallingDeps;
                inner.job.step = Some("Installing UI dependencies (npm ci)…".to_string());
            });
            self.run_logged_command(
                &npm_bin,
                &["--prefix", "apps/openply/ui", "ci"],
                build_dir,
                &npm_envs,
            )
            .await?;
            if let Some(stamp) = lock_stamp {
                tokio::fs::create_dir_all(&self.updater_root).await?;
                let _ = tokio::fs::write(&lock_stamp_path, stamp).await;
            }
        }
        self.check_cancelled()?;

        self.mutate_and_emit(|inner| {
            inner.job.phase = UpdatePhase::BuildingUi;
            inner.job.step = Some("Building UI bundle…".to_string());
        });
        self.run_logged_command(
            &npm_bin,
            &["--prefix", "apps/openply/ui", "run", "build"],
            build_dir,
            &npm_envs,
        )
        .await?;
        self.check_cancelled()?;

        let bundle = self.build.install_kind.bundle_target(&self.build.target_os);
        self.mutate_and_emit(|inner| {
            inner.job.phase = UpdatePhase::BuildingApp;
            inner.job.step = Some(format!("Building desktop installer ({bundle})…"));
        });

        tokio::fs::create_dir_all(&self.updater_root).await?;
        let override_path = self.updater_root.join("tauri-override.json");
        tokio::fs::write(&override_path, r#"{"build":{"beforeBuildCommand":""}}"#).await?;

        let override_str = override_path.to_string_lossy().into_owned();
        let mut tauri_envs: Vec<(&str, &str)> = vec![
            ("OPENPLY_GIT_SHA", &sha),
            ("OPENPLY_GIT_BRANCH", branch),
            ("OPENPLY_GIT_COMMIT_DATE", &commit_date),
            ("OPENPLY_GIT_DIRTY", "false"),
        ];
        if self.build.target_os == "linux" {
            tauri_envs.push(("NO_STRIP", "true"));
            tauri_envs.push(("APPIMAGE_EXTRACT_AND_RUN", "1"));
        }
        if let Some(ref p) = tool_path {
            tauri_envs.push(("PATH", p));
        }

        self.run_logged_command(
            &tauri_bin,
            &[
                "build",
                "--ci",
                "--bundles",
                bundle,
                "--config",
                &override_str,
                "--",
                "--locked",
            ],
            &tauri_dir,
            &tauri_envs,
        )
        .await?;
        self.check_cancelled()?;

        let built_installer = find_built_installer(build_dir, bundle)?;
        let staged_dir = self.staged_dir();
        tokio::fs::create_dir_all(&staged_dir).await?;
        let file_name = built_installer
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(|| AppError::Update("built installer has an invalid filename".to_string()))?
            .to_string();
        let staged_path = staged_dir.join(&file_name);
        clear_older_staged_files(&staged_dir, &staged_path).await;
        tokio::fs::copy(&built_installer, &staged_path).await?;
        let sha256 = file_sha256(&staged_path).await?;

        let kind = install_kind_from_asset_name(&file_name, self.build.install_kind);
        Ok(StagedInstaller {
            path: staged_path,
            kind,
            label: target_label,
            sha256,
        })
    }

    async fn ensure_clean_repo(&self, git_bin: &Path, build_dir: &Path) -> Result<(), AppError> {
        validate_build_dir(build_dir, &self.default_repo_dir)?;
        if build_dir.join(".git").exists() {
            let origin = git_origin_url(build_dir).await?;
            if !self.is_allowed_remote_url(&origin) {
                return Err(AppError::Update(format!(
                    "build folder points at a different repository ({origin}); choose an empty folder or reset to OpenPly’s default build folder"
                )));
            }
            let dirty = git_stdout(
                git_bin,
                build_dir,
                &["status", "--porcelain", "--untracked-files=no"],
            )
            .await
            .unwrap_or_default();
            if !dirty.is_empty() {
                return Err(AppError::Update(
                    "build folder has uncommitted local changes; commit or stash them, or reset to OpenPly’s default build folder".to_string(),
                ));
            }
            return Ok(());
        }

        if build_dir.exists() {
            let mut entries = tokio::fs::read_dir(build_dir).await?;
            if entries.next_entry().await?.is_some() {
                return Err(AppError::Update(
                    "build folder is not empty and is not an OpenPly git checkout; choose an empty folder or use the default".to_string(),
                ));
            }
        } else {
            // Only the default folder is ever created; a custom one must already exist
            // (`validate_build_dir` above refuses a missing one).
            tokio::fs::create_dir_all(build_dir).await?;
        }

        self.run_git(git_bin, &["init"], build_dir).await?;
        self.run_git(
            git_bin,
            &["remote", "add", "origin", &self.git_remote_url],
            build_dir,
        )
        .await?;
        tokio::fs::write(
            build_dir.join(".git").join(MANAGED_MARKER),
            "This checkout is managed by the OpenPly updater.\n",
        )
        .await?;
        Ok(())
    }

    /// `git` with repository-configured programs (hooks, fsmonitor) turned off.
    async fn run_git(&self, git_bin: &Path, args: &[&str], cwd: &Path) -> Result<(), AppError> {
        let args = safe_git_args(args);
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run_logged_command(git_bin, &args, cwd, &[("GIT_TERMINAL_PROMPT", "0")])
            .await
    }

    fn check_cancelled(&self) -> Result<(), AppError> {
        if self.is_cancelled() {
            Err(AppError::Update("cancelled".to_string()))
        } else {
            Ok(())
        }
    }

    async fn run_logged_command(
        &self,
        program: &Path,
        args: &[&str],
        cwd: &Path,
        envs: &[(&str, &str)],
    ) -> Result<(), AppError> {
        let display_cmd = format!(
            "$ {} {}",
            program
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("cmd"),
            args.join(" ")
        );
        self.push_log_line(display_cmd);

        let mut cmd = Command::new(program);
        cmd.args(args)
            .current_dir(cwd)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped());
        for (k, v) in envs {
            cmd.env(k, v);
        }
        configure_background_command(&mut cmd);

        let mut child = cmd
            .spawn()
            .map_err(|e| AppError::Update(format!("could not start {}: {e}", program.display())))?;
        self.track_process(child.id());

        let stdout = child.stdout.take();
        let stderr = child.stderr.take();

        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel::<String>();
        let read_out = tokio::spawn({
            let tx = tx.clone();
            async move {
                if let Some(stream) = stdout {
                    let mut lines = BufReader::new(stream).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let _ = tx.send(line);
                    }
                }
            }
        });
        let read_err = tokio::spawn({
            let tx = tx.clone();
            async move {
                if let Some(stream) = stderr {
                    let mut lines = BufReader::new(stream).lines();
                    while let Ok(Some(line)) = lines.next_line().await {
                        let _ = tx.send(line);
                    }
                }
            }
        });
        drop(tx);

        while let Some(line) = rx.recv().await {
            self.push_log_line(line);
        }

        let _ = read_out.await;
        let _ = read_err.await;
        let status = child
            .wait()
            .await
            .map_err(|e| AppError::Update(format!("failed waiting on command: {e}")))?;

        {
            let mut inner = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            inner.active_pid = None;
        }

        self.check_cancelled()?;
        if !status.success() {
            let code = status
                .code()
                .map(|c| c.to_string())
                .unwrap_or_else(|| "signal".to_string());
            return Err(AppError::Update(format!(
                "{} exited with status {code} (see build log below)",
                program
                    .file_name()
                    .and_then(|s| s.to_str())
                    .unwrap_or("command")
            )));
        }
        Ok(())
    }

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

/// A verified installer in the staged folder, ready to launch.
#[derive(Debug)]
struct StagedInstaller {
    path: PathBuf,
    kind: InstallKind,
    label: String,
    sha256: String,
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

fn find_built_installer(repo_dir: &Path, bundle: &str) -> Result<PathBuf, AppError> {
    let dir = repo_dir
        .join("target")
        .join("release")
        .join("bundle")
        .join(bundle);
    let wanted_ext = match bundle {
        "nsis" => ".exe",
        "msi" => ".msi",
        "appimage" => ".appimage",
        "deb" => ".deb",
        "rpm" => ".rpm",
        "dmg" => ".dmg",
        _ => ".exe",
    };
    let entries = std::fs::read_dir(&dir).map_err(|e| {
        AppError::Update(format!(
            "installer bundle directory {} was not produced: {e}",
            dir.display()
        ))
    })?;
    let mut best: Option<(std::time::SystemTime, PathBuf)> = None;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let lower = entry.file_name().to_string_lossy().to_ascii_lowercase();
        if !lower.ends_with(wanted_ext) {
            continue;
        }
        let modified = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if best.as_ref().map(|(t, _)| modified >= *t).unwrap_or(true) {
            best = Some((modified, path));
        }
    }
    best.map(|(_, path)| path).ok_or_else(|| {
        AppError::Update(format!(
            "tauri build succeeded, but no {wanted_ext} installer was found in {}",
            dir.display()
        ))
    })
}

async fn clear_older_staged_files(staged_dir: &Path, keep: &Path) {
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

async fn file_sha256(path: &Path) -> std::io::Result<String> {
    let bytes = tokio::fs::read(path).await?;
    Ok(hex(&Sha256::digest(&bytes)))
}

fn tauri_bin_name() -> &'static str {
    #[cfg(windows)]
    {
        "tauri.cmd"
    }
    #[cfg(not(windows))]
    {
        "tauri"
    }
}

fn configure_background_command(cmd: &mut Command) {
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

fn kill_process_tree(pid: u32) {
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

async fn probe_prerequisites() -> BranchPrerequisites {
    let mut tools = Vec::new();
    let mut missing = Vec::new();
    for name in ["git", "node", "npm", "cargo"] {
        let resolved = resolve_tool(name);
        let version = match &resolved {
            Some(path) => tool_version(path).await,
            None => None,
        };
        let available = resolved.is_some() && version.is_some();
        if !available {
            missing.push(name.to_string());
        }
        tools.push(ToolStatus {
            name: name.to_string(),
            available,
            version,
            path: resolved.map(|p| p.display().to_string()),
        });
    }
    BranchPrerequisites {
        ready: missing.is_empty(),
        tools,
        missing,
    }
}

async fn tool_version(program: &Path) -> Option<String> {
    let mut cmd = Command::new(program);
    cmd.arg("--version")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_background_command(&mut cmd);
    let output = tokio::time::timeout(Duration::from_secs(10), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// macOS ships a `/usr/bin/git` that only asks to install Apple's command line developer tools until
/// they are there. Merely running it opens that dialog, so it counts as missing until then.
fn is_git_placeholder(path: &Path) -> bool {
    is_git_placeholder_without(
        path,
        &[
            Path::new("/var/db/xcode_select_link"),
            Path::new("/Library/Developer/CommandLineTools"),
            Path::new("/Applications/Xcode.app/Contents/Developer"),
        ],
    )
}

fn is_git_placeholder_without(path: &Path, developer_dirs: &[&Path]) -> bool {
    path == Path::new("/usr/bin/git")
        && !developer_dirs
            .iter()
            .any(|dir| dir.join("usr/bin/git").is_file())
}

fn resolve_tool(name: &str) -> Option<PathBuf> {
    let candidates: Vec<&str> = match (cfg!(windows), name) {
        (true, "npm") => vec!["npm.cmd", "npm.exe"],
        (true, "git") => vec!["git.exe"],
        (true, "node") => vec!["node.exe"],
        (true, "cargo") => vec!["cargo.exe"],
        _ => vec![name],
    };

    if let Some(path_var) = std::env::var_os("PATH") {
        for dir in std::env::split_paths(&path_var) {
            for candidate in &candidates {
                let full = dir.join(candidate);
                if full.is_file() && !(cfg!(target_os = "macos") && is_git_placeholder(&full)) {
                    return Some(full);
                }
            }
        }
    }

    // Well-known fallback locations when launched from a GUI shortcut with a minimal PATH.
    let mut fallbacks: Vec<PathBuf> = Vec::new();
    if name == "cargo"
        && let Some(home) = std::env::var_os("USERPROFILE").or_else(|| std::env::var_os("HOME"))
    {
        let bin = if cfg!(windows) { "cargo.exe" } else { "cargo" };
        fallbacks.push(PathBuf::from(home).join(".cargo").join("bin").join(bin));
    }
    #[cfg(target_os = "macos")]
    for dir in ["/opt/homebrew/bin", "/usr/local/bin"] {
        fallbacks.push(Path::new(dir).join(name));
    }
    #[cfg(windows)]
    {
        if name == "git" {
            fallbacks.push(PathBuf::from(r"C:\Program Files\Git\cmd\git.exe"));
            fallbacks.push(PathBuf::from(r"C:\Program Files (x86)\Git\cmd\git.exe"));
        } else if name == "node" {
            fallbacks.push(PathBuf::from(r"C:\Program Files\nodejs\node.exe"));
        } else if name == "npm" {
            fallbacks.push(PathBuf::from(r"C:\Program Files\nodejs\npm.cmd"));
        }
    }

    fallbacks.into_iter().find(|p| p.is_file())
}

fn path_including_tools(tools: &[Option<&Path>]) -> Option<String> {
    let current = std::env::var_os("PATH").unwrap_or_default();
    let mut paths: Vec<PathBuf> = std::env::split_paths(&current).collect();
    let mut changed = false;
    for tool in tools.iter().flatten() {
        if let Some(dir) = tool.parent()
            && dir.is_dir()
            && !paths.iter().any(|p| p == dir)
        {
            paths.insert(0, dir.to_path_buf());
            changed = true;
        }
    }
    if !changed {
        return None;
    }
    std::env::join_paths(paths)
        .ok()
        .and_then(|s| s.into_string().ok())
}

async fn git_ls_remote_heads(remote: &str) -> Result<Vec<RemoteBranch>, AppError> {
    let git_bin =
        resolve_tool("git").ok_or_else(|| AppError::Update("git is not installed".to_string()))?;
    let mut cmd = Command::new(&git_bin);
    cmd.args(safe_git_args(&["ls-remote", "--heads", "--", remote]))
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_background_command(&mut cmd);
    let output = tokio::time::timeout(Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| AppError::Update("timed out contacting git remote".to_string()))?
        .map_err(|e| AppError::Update(format!("could not run git ls-remote: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::Update(format!("git ls-remote failed: {stderr}")));
    }
    Ok(parse_ls_remote_heads(&String::from_utf8_lossy(
        &output.stdout,
    )))
}

async fn git_ls_remote_branch(
    remote: &str,
    branch: &str,
) -> Result<Option<RemoteBranch>, AppError> {
    let git_bin =
        resolve_tool("git").ok_or_else(|| AppError::Update("git is not installed".to_string()))?;
    let ref_name = format!("refs/heads/{branch}");
    let mut cmd = Command::new(&git_bin);
    cmd.args(safe_git_args(&[
        "ls-remote",
        "--heads",
        "--",
        remote,
        &ref_name,
    ]))
    .env("GIT_TERMINAL_PROMPT", "0")
    .stdin(Stdio::null())
    .stdout(Stdio::piped())
    .stderr(Stdio::piped());
    configure_background_command(&mut cmd);
    let output = tokio::time::timeout(Duration::from_secs(20), cmd.output())
        .await
        .map_err(|_| AppError::Update("timed out contacting git remote".to_string()))?
        .map_err(|e| AppError::Update(format!("could not run git ls-remote: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::Update(format!("git ls-remote failed: {stderr}")));
    }
    let parsed = parse_ls_remote_heads(&String::from_utf8_lossy(&output.stdout));
    Ok(parsed.into_iter().find(|b| b.name == branch))
}

async fn git_origin_url(repo_dir: &Path) -> Result<String, AppError> {
    let git_bin =
        resolve_tool("git").ok_or_else(|| AppError::Update("git is not installed".to_string()))?;
    git_stdout(&git_bin, repo_dir, &["remote", "get-url", "origin"]).await
}

async fn git_local_commit_info(repo_dir: &Path, sha: &str) -> Option<(String, String, String)> {
    if !repo_dir.join(".git").exists() {
        return None;
    }
    let git_bin = resolve_tool("git")?;
    let raw = git_stdout(
        &git_bin,
        repo_dir,
        &["show", "-s", "--format=%s%n%cI%n%an", sha],
    )
    .await
    .ok()?;
    let mut lines = raw.lines();
    let msg = lines.next()?.to_string();
    let date = lines.next()?.to_string();
    let author = lines.next()?.to_string();
    Some((msg, date, author))
}

async fn git_stdout(git_bin: &Path, cwd: &Path, args: &[&str]) -> Result<String, AppError> {
    let mut cmd = Command::new(git_bin);
    cmd.args(safe_git_args(args))
        .current_dir(cwd)
        .env("GIT_TERMINAL_PROMPT", "0")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    configure_background_command(&mut cmd);
    let output = cmd
        .output()
        .await
        .map_err(|e| AppError::Update(format!("could not run git: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        return Err(AppError::Update(format!("git error: {stderr}")));
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    struct TestUpdaterSink(tokio::sync::mpsc::UnboundedSender<UpdaterStatus>);

    impl UpdaterSink for TestUpdaterSink {
        fn status_changed(&self, status: &UpdaterStatus) {
            let _ = self.0.send(status.clone());
        }
    }

    fn test_build(sha: Option<&str>, branch: Option<&str>) -> BuildInfo {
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
    fn serve_routes(routes: Vec<(String, u16, Vec<u8>)>, requests: usize) -> String {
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

    fn init_bare_git_remote(dir: &Path) -> (String, String, String) {
        let bare = dir.join("remote.git");
        let work = dir.join("seed");
        std::fs::create_dir_all(&bare).unwrap();
        std::fs::create_dir_all(&work).unwrap();
        let run = |cwd: &Path, args: &[&str]| {
            let out = std::process::Command::new("git")
                .args(args)
                .current_dir(cwd)
                .env("GIT_AUTHOR_NAME", "Test")
                .env("GIT_AUTHOR_EMAIL", "test@openply.local")
                .env("GIT_COMMITTER_NAME", "Test")
                .env("GIT_COMMITTER_EMAIL", "test@openply.local")
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "git {:?} failed: {}",
                args,
                String::from_utf8_lossy(&out.stderr)
            );
            String::from_utf8_lossy(&out.stdout).trim().to_string()
        };
        run(&bare, &["init", "--bare"]);
        run(&work, &["init", "-b", "main"]);
        std::fs::write(work.join("README.md"), "hello").unwrap();
        run(&work, &["add", "."]);
        run(&work, &["commit", "-m", "Initial commit on main"]);
        let main_sha = run(&work, &["rev-parse", "HEAD"]);
        run(&work, &["remote", "add", "origin", bare.to_str().unwrap()]);
        run(&work, &["push", "origin", "main"]);

        run(&work, &["checkout", "-b", "feature/updater"]);
        std::fs::write(work.join("CHANGELOG.md"), "updater").unwrap();
        run(&work, &["add", "."]);
        run(&work, &["commit", "-m", "Add updater branch"]);
        let feat_sha = run(&work, &["rev-parse", "HEAD"]);
        run(&work, &["push", "origin", "feature/updater"]);

        (bare.to_string_lossy().into_owned(), main_sha, feat_sha)
    }

    #[test]
    fn semver_ordering_handles_v_prefix_and_prereleases() {
        assert_eq!(
            compare_semver("0.3.0-99999999999999999999", "0.3.0-100000000000000000000"),
            Some(Ordering::Less)
        );
        assert_eq!(compare_semver("0.3.0-rc.01", "0.3.0-rc.1"), None);
        assert_eq!(compare_semver("0.3.0-rc..1", "0.3.0"), None);
        assert_eq!(compare_semver("v0.2.0", "0.1.0"), Some(Ordering::Greater));
        assert_eq!(compare_semver("0.1.0", "v0.1.0"), Some(Ordering::Equal));
        assert_eq!(
            compare_semver("v0.2.0-rc.1", "v0.2.0"),
            Some(Ordering::Less)
        );
        assert_eq!(
            compare_semver("v0.2.0-rc.2", "v0.2.0-rc.1"),
            Some(Ordering::Greater)
        );
        assert_eq!(
            compare_semver("v0.2.0-rc.10", "v0.2.0-rc.2"),
            Some(Ordering::Greater)
        );
        assert_eq!(compare_semver("0.1.0+abc", "0.1.0"), Some(Ordering::Equal));
        assert_eq!(compare_semver("not-a-version", "0.1.0"), None);
    }

    #[test]
    fn branch_name_validation_blocks_injection_and_bad_refs() {
        assert_eq!(validate_branch_name("main").unwrap(), "main");
        assert_eq!(
            validate_branch_name("  coach/explain-pins  ").unwrap(),
            "coach/explain-pins"
        );
        for bad in [
            "",
            "   ",
            "--upload-pack=evil",
            "a..b",
            "branch with spaces",
            "foo@{1}",
            "trailing/",
            "/leading",
            "name.lock",
            "bad\\slash",
            "a~1",
        ] {
            assert!(validate_branch_name(bad).is_err(), "should reject {bad:?}");
        }
    }

    #[test]
    fn ls_remote_parser_puts_main_first_then_alphabetical() {
        let output = concat!(
            "2222222222222222222222222222222222222222\trefs/heads/zeta\n",
            "1111111111111111111111111111111111111111\trefs/heads/main\n",
            "3333333333333333333333333333333333333333\trefs/heads/alpha/one\n",
            "4444444444444444444444444444444444444444\trefs/tags/v0.1.0\n",
        );
        let branches = parse_ls_remote_heads(output);
        let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, vec!["main", "alpha/one", "zeta"]);
        assert_eq!(branches[0].short_sha, "1111111");
    }

    #[test]
    fn sha256_manifest_parser_matches_standard_and_single_file_formats() {
        let hash = "a".repeat(64);
        let manifest = format!(
            "{hash}  OpenPly_0.2.0_x64-setup.exe\n{} *OpenPly_0.2.0_x64_en-US.msi\n",
            "b".repeat(64)
        );
        assert_eq!(
            parse_sha256_manifest(&manifest, "OpenPly_0.2.0_x64-setup.exe"),
            Some(hash.clone())
        );
        assert_eq!(
            parse_sha256_manifest(&manifest, "OpenPly_0.2.0_x64_en-US.msi"),
            Some("b".repeat(64))
        );
        assert_eq!(parse_sha256_manifest(&hash, "anything.exe"), Some(hash));
        assert_eq!(parse_sha256_manifest(&manifest, "other.exe"), None);
    }

    #[test]
    fn asset_selector_matches_windows_install_kind_and_checksum() {
        let assets = vec![
            GitHubAsset {
                name: "OpenPly_0.2.0_x64-setup.exe".into(),
                url: "https://api.github.com/repos/ExperiencesXP/OpenPly/releases/assets/1".into(),
                browser_download_url: "https://github.com/ExperiencesXP/OpenPly/releases/download/v0.2.0/OpenPly_0.2.0_x64-setup.exe".into(),
                size: 100,
            },
            GitHubAsset {
                name: "OpenPly_0.2.0_x64_en-US.msi".into(),
                url: "https://api.github.com/repos/ExperiencesXP/OpenPly/releases/assets/2".into(),
                browser_download_url: "https://github.com/ExperiencesXP/OpenPly/releases/download/v0.2.0/OpenPly_0.2.0_x64_en-US.msi".into(),
                size: 120,
            },
            GitHubAsset {
                name: "SHA256SUMS.txt".into(),
                url: "https://api.github.com/repos/ExperiencesXP/OpenPly/releases/assets/3".into(),
                browser_download_url: "https://github.com/ExperiencesXP/OpenPly/releases/download/v0.2.0/SHA256SUMS.txt".into(),
                size: 50,
            },
        ];

        let (nsis_asset, nsis_sum) =
            select_release_asset(&assets, "windows", "x86_64", InstallKind::Nsis);
        assert_eq!(nsis_asset.unwrap().name, "OpenPly_0.2.0_x64-setup.exe");
        assert_eq!(nsis_sum.unwrap().name, "SHA256SUMS.txt");

        let (msi_asset, _) = select_release_asset(&assets, "windows", "x86_64", InstallKind::Msi);
        assert_eq!(msi_asset.unwrap().name, "OpenPly_0.2.0_x64_en-US.msi");
    }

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
    fn download_url_validation_allows_only_openply_github_hosts() {
        assert!(
            validate_download_url(
                "https://github.com/ExperiencesXP/OpenPly/releases/download/v0.2.0/OpenPly_0.2.0_x64-setup.exe",
                false
            )
            .is_ok()
        );
        assert!(
            validate_download_url("https://evil.example.com/OpenPly-setup.exe", false).is_err()
        );
        assert!(
            validate_download_url(
                "https://github.com/OtherOwner/OpenPly/releases/download/v0.2.0/a.exe",
                false
            )
            .is_err()
        );
    }

    #[tokio::test]
    async fn release_channels_rank_versions_and_report_hidden_candidates() {
        let dir = tempfile::tempdir().unwrap();
        let published = serde_json::json!([
            {"tag_name":"v3.0.0","draft":true,"prerelease":false,"html_url":""},
            {"tag_name":"nightly","draft":false,"prerelease":false,"html_url":""},
            {"tag_name":"v0.0.9","draft":false,"prerelease":false,"html_url":""},
            {"tag_name":"v0.2.0-1","draft":false,"prerelease":true,"html_url":""},
            {"tag_name":"v0.1.0","draft":false,"prerelease":false,"html_url":""},
        ]);
        let api = serve_routes(
            vec![(
                "/repos/ExperiencesXP/OpenPly/releases?per_page=100".into(),
                200,
                serde_json::to_vec(&published).unwrap(),
            )],
            2,
        );
        let updater = release_updater(dir.path(), api);
        let mut settings = Settings::default();
        let stable = updater.check_releases(&settings).await.unwrap();
        assert_eq!(stable.status, CheckStatus::UpToDate);
        assert_eq!(stable.release.unwrap().tag, "v0.1.0");
        assert_eq!(stable.hidden_prerelease.as_deref(), Some("v0.2.0-1"));

        settings.update_channel = Some(UpdateChannel::Prerelease);
        let opted_in = updater.check_releases(&settings).await.unwrap();
        assert_eq!(opted_in.channel, UpdateChannel::Prerelease);
        assert!(opted_in.hidden_prerelease.is_none());
        assert_eq!(opted_in.release.unwrap().tag, "v0.2.0-1");
        assert_eq!(
            opted_in.status,
            CheckStatus::AssetUnavailable,
            "still check installer eligibility"
        );

        let mut releases: Vec<GitHubRelease> = serde_json::from_value(published).unwrap();
        let only_candidate = &releases[3..4];
        assert!(
            select_release(only_candidate, "0.1.0", UpdateChannel::Stable)
                .0
                .is_none()
        );
        assert!(
            select_release(only_candidate, "0.2.0-1", UpdateChannel::Stable)
                .1
                .is_none()
        );
        releases[4].tag_name = "v0.2.0".into();
        for channel in [UpdateChannel::Stable, UpdateChannel::Prerelease] {
            let (selected, hidden) = select_release(&releases, "0.2.0-1", channel);
            assert_eq!(selected.unwrap().tag_name, "v0.2.0");
            assert!(hidden.is_none());
        }
    }

    #[tokio::test]
    async fn releases_mode_reports_no_releases_when_empty() {
        let dir = tempfile::tempdir().unwrap();
        let api = serve_routes(
            vec![(
                "/repos/ExperiencesXP/OpenPly/releases?per_page=100".into(),
                200,
                b"[]".to_vec(),
            )],
            1,
        );
        let updater = AppUpdater::with_overrides(
            dir.path().to_path_buf(),
            test_build(None, None),
            api,
            DEFAULT_GIT_REMOTE_URL.into(),
            Arc::new(NullUpdaterSink),
        );
        let check = updater
            .check(&Settings::default(), Some(UpdateMode::Releases), None)
            .await
            .unwrap();
        assert_eq!(check.status, CheckStatus::NoReleases);
        assert!(check.release.is_none());
    }

    #[tokio::test]
    async fn releases_mode_smoke_check_to_verified_installer() {
        let dir = tempfile::tempdir().unwrap();
        let installer_bytes = b"fake-nsis-installer-payload".to_vec();
        let good_sha = hex(&Sha256::digest(&installer_bytes));
        let manifest = format!("{good_sha}  OpenPly_0.2.0_x64-setup.exe\n");

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let releases_json = serde_json::json!([{
            "tag_name": "v0.2.0",
            "name": "OpenPly v0.2.0",
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-01T18:00:00Z",
            "html_url": "https://github.com/ExperiencesXP/OpenPly/releases/tag/v0.2.0",
            "body": "Release notes",
            "assets": [
                {
                    "name": "OpenPly_0.2.0_x64-setup.exe",
                    "url": format!("{base}/asset/1"),
                    "browser_download_url": format!("{base}/download/OpenPly_0.2.0_x64-setup.exe"),
                    "size": installer_bytes.len()
                },
                {
                    "name": "SHA256SUMS.txt",
                    "url": format!("{base}/asset/2"),
                    "browser_download_url": format!("{base}/download/SHA256SUMS.txt"),
                    "size": manifest.len()
                }
            ]
        }])
        .to_string();

        let routes: Vec<(String, u16, Vec<u8>)> = vec![
            (
                "/repos/ExperiencesXP/OpenPly/releases?per_page=100".into(),
                200,
                releases_json.into_bytes(),
            ),
            (
                "/download/SHA256SUMS.txt".into(),
                200,
                manifest.into_bytes(),
            ),
            (
                "/download/OpenPly_0.2.0_x64-setup.exe".into(),
                200,
                installer_bytes.clone(),
            ),
        ];

        std::thread::spawn(move || {
            for _ in 0..4 {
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
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(body);
            }
        });

        let (sender, mut events) = tokio::sync::mpsc::unbounded_channel();
        let updater = Arc::new(AppUpdater::with_overrides(
            dir.path().to_path_buf(),
            test_build(None, None),
            base,
            DEFAULT_GIT_REMOTE_URL.into(),
            Arc::new(TestUpdaterSink(sender)),
        ));

        let settings = Settings::default();
        let check = updater
            .check(&settings, Some(UpdateMode::Releases), None)
            .await
            .unwrap();
        assert_eq!(check.status, CheckStatus::UpdateAvailable);
        assert_eq!(check.release.as_ref().unwrap().tag, "v0.2.0");

        let started = updater
            .start(settings.clone(), Some(UpdateMode::Releases), None)
            .unwrap();
        assert_eq!(started.job.phase, UpdatePhase::Checking);

        let mut phases = Vec::new();
        let finished = tokio::time::timeout(Duration::from_secs(10), async {
            loop {
                let status = events.recv().await.expect("updater status event");
                let phase = status.job.phase;
                phases.push(phase);
                if matches!(phase, UpdatePhase::ReadyToInstall | UpdatePhase::Failed) {
                    break status;
                }
            }
        })
        .await
        .expect("release update completed within the smoke test timeout");
        assert_eq!(
            finished.job.phase,
            UpdatePhase::ReadyToInstall,
            "{finished:?}"
        );
        assert!(phases.contains(&UpdatePhase::Downloading));
        assert!(phases.contains(&UpdatePhase::Verifying));
        assert_eq!(finished.job.target_label.as_deref(), Some("v0.2.0"));
        assert_eq!(finished.job.downloaded_bytes, installer_bytes.len() as u64);

        let (staged, kind) = updater.prepare_install_launch().unwrap();
        assert_eq!(kind, InstallKind::Nsis);
        assert_eq!(std::fs::read(&staged).unwrap(), installer_bytes);
        assert_eq!(std::fs::read_dir(updater.staged_dir()).unwrap().count(), 1);
        assert_eq!(updater.status(&settings).job.phase, UpdatePhase::Launching);
        assert!(updater.prepare_install_launch().is_err());
    }

    #[tokio::test]
    async fn branch_mode_lists_branches_and_compares_against_build_sha() {
        let dir = tempfile::tempdir().unwrap();
        let (remote_url, main_sha, feat_sha) = init_bare_git_remote(dir.path());
        let updater_root = dir.path().join("updater");
        let updater = AppUpdater::with_overrides(
            updater_root,
            test_build(Some(&main_sha), Some("main")),
            "http://127.0.0.1:1".into(),
            remote_url,
            Arc::new(NullUpdaterSink),
        );

        let branches = updater.list_branches(&Settings::default()).await.unwrap();
        let names: Vec<&str> = branches.iter().map(|b| b.name.as_str()).collect();
        assert_eq!(names, vec!["main", "feature/updater"]);

        let main_check = updater
            .check(
                &Settings::default(),
                Some(UpdateMode::Branch),
                Some("main".into()),
            )
            .await
            .unwrap();
        assert_eq!(main_check.status, CheckStatus::UpToDate);
        assert_eq!(main_check.branch_info.unwrap().remote_sha, main_sha);

        let feat_check = updater
            .check(
                &Settings::default(),
                Some(UpdateMode::Branch),
                Some("feature/updater".into()),
            )
            .await
            .unwrap();
        assert_eq!(feat_check.status, CheckStatus::UpdateAvailable);
        assert_eq!(feat_check.branch_info.unwrap().remote_sha, feat_sha);
    }

    #[tokio::test]
    async fn branch_mode_refuses_dirty_or_non_empty_build_directories() {
        let dir = tempfile::tempdir().unwrap();
        let (remote_url, main_sha, _) = init_bare_git_remote(dir.path());
        let updater = AppUpdater::with_overrides(
            dir.path().join("updater"),
            test_build(Some(&main_sha), Some("main")),
            "http://127.0.0.1:1".into(),
            remote_url,
            Arc::new(NullUpdaterSink),
        );
        let git_bin = resolve_tool("git").unwrap();

        let occupied = dir.path().join("not-a-repo");
        std::fs::create_dir_all(&occupied).unwrap();
        std::fs::write(occupied.join("file.txt"), "keep me").unwrap();
        let err = updater
            .ensure_clean_repo(&git_bin, &occupied)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("not empty"), "{err}");

        let clean_repo = dir.path().join("managed");
        std::fs::create_dir_all(&clean_repo).unwrap();
        updater
            .ensure_clean_repo(&git_bin, &clean_repo)
            .await
            .unwrap();
        updater
            .run_logged_command(
                &git_bin,
                &["fetch", "--depth", "1", "origin", "refs/heads/main"],
                &clean_repo,
                &[],
            )
            .await
            .unwrap();
        updater
            .run_logged_command(
                &git_bin,
                &["checkout", "--detach", "FETCH_HEAD"],
                &clean_repo,
                &[],
            )
            .await
            .unwrap();
        // Modify tracked file -> must refuse to clobber.
        std::fs::write(clean_repo.join("README.md"), "local edit").unwrap();
        let err = updater
            .ensure_clean_repo(&git_bin, &clean_repo)
            .await
            .unwrap_err();
        assert!(err.to_string().contains("uncommitted"), "{err}");
    }

    #[tokio::test]
    async fn releases_mode_discards_download_when_checksum_mismatches() {
        let dir = tempfile::tempdir().unwrap();
        let installer_bytes = b"tampered-installer-payload".to_vec();
        let wrong_sha = "0".repeat(64);
        let manifest = format!("{wrong_sha}  OpenPly_0.2.0_x64-setup.exe\n");

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let releases_json = serde_json::json!([{
            "tag_name": "v0.2.0",
            "name": "OpenPly v0.2.0",
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-01T18:00:00Z",
            "html_url": "https://github.com/ExperiencesXP/OpenPly/releases/tag/v0.2.0",
            "assets": [
                {
                    "name": "OpenPly_0.2.0_x64-setup.exe",
                    "url": format!("{base}/asset/1"),
                    "browser_download_url": format!("{base}/download/OpenPly_0.2.0_x64-setup.exe"),
                    "size": installer_bytes.len()
                },
                {
                    "name": "SHA256SUMS.txt",
                    "url": format!("{base}/asset/2"),
                    "browser_download_url": format!("{base}/download/SHA256SUMS.txt"),
                    "size": manifest.len()
                }
            ]
        }])
        .to_string();

        let routes: Vec<(String, u16, Vec<u8>)> = vec![
            (
                "/repos/ExperiencesXP/OpenPly/releases?per_page=100".into(),
                200,
                releases_json.into_bytes(),
            ),
            (
                "/download/SHA256SUMS.txt".into(),
                200,
                manifest.into_bytes(),
            ),
            (
                "/download/OpenPly_0.2.0_x64-setup.exe".into(),
                200,
                installer_bytes,
            ),
        ];

        std::thread::spawn(move || {
            for _ in 0..3 {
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
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(body);
            }
        });

        let updater = AppUpdater::with_overrides(
            dir.path().to_path_buf(),
            test_build(None, None),
            base,
            DEFAULT_GIT_REMOTE_URL.into(),
            Arc::new(NullUpdaterSink),
        );

        let err = updater
            .run_release_update(&Settings::default())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("SHA-256"), "{err}");
        assert!(
            !dir.path()
                .join("staged")
                .join("OpenPly_0.2.0_x64-setup.exe")
                .exists()
        );
    }

    fn branch_detail(protected: Option<bool>) -> Vec<u8> {
        let mut body = serde_json::json!({
            "name": "feature/updater",
            "commit": {
                "sha": "0123456789abcdef0123456789abcdef01234567",
                "commit": {
                    "message": "Test",
                    "author": { "name": "Test", "date": "2026-01-01T00:00:00Z" },
                    "committer": { "name": "Test", "date": "2026-01-01T00:00:00Z" }
                },
                "html_url": "https://github.com/ExperiencesXP/OpenPly/commit/0123456"
            }
        });
        if let Some(protected) = protected {
            body["protected"] = serde_json::json!(protected);
        }
        serde_json::to_vec(&body).unwrap()
    }

    fn branch_route() -> String {
        format!("/repos/{GITHUB_OWNER}/{GITHUB_REPO}/branches/feature/updater")
    }

    fn updater_with_api(dir: &Path, api_base: String) -> AppUpdater {
        AppUpdater::with_overrides(
            dir.join("updater"),
            test_build(None, None),
            api_base,
            DEFAULT_GIT_REMOTE_URL.into(),
            Arc::new(NullUpdaterSink),
        )
    }

    #[tokio::test]
    async fn branch_builds_allow_main_and_protected_branches() {
        let dir = tempfile::tempdir().unwrap();
        // `main` needs no lookup: nothing listens on port 1.
        let offline = updater_with_api(dir.path(), "http://127.0.0.1:1".into());
        offline
            .ensure_branch_buildable(&Settings::default(), "main")
            .await
            .unwrap();

        let base = serve_routes(vec![(branch_route(), 200, branch_detail(Some(true)))], 1);
        updater_with_api(dir.path(), base)
            .ensure_branch_buildable(&Settings::default(), "feature/updater")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn branch_builds_refuse_unprotected_or_unconfirmed_branches() {
        let dir = tempfile::tempdir().unwrap();
        let routes = vec![(branch_route(), 200, branch_detail(Some(false)))];
        let err = updater_with_api(dir.path(), serve_routes(routes, 1))
            .ensure_branch_buildable(&Settings::default(), "feature/updater")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("is not protected"), "{err}");

        let routes = vec![(branch_route(), 200, branch_detail(None))];
        let err = updater_with_api(dir.path(), serve_routes(routes, 1))
            .ensure_branch_buildable(&Settings::default(), "feature/updater")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("is not protected"), "{err}");

        let routes = vec![(
            branch_route(),
            403,
            br#"{"message":"rate limited"}"#.to_vec(),
        )];
        let err = updater_with_api(dir.path(), serve_routes(routes, 1))
            .ensure_branch_buildable(&Settings::default(), "feature/updater")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("could not confirm"), "{err}");

        let err = updater_with_api(dir.path(), "http://127.0.0.1:1".into())
            .ensure_branch_buildable(&Settings::default(), "feature/updater")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("could not confirm"), "{err}");
    }

    #[tokio::test]
    async fn branch_builds_of_unprotected_branches_can_be_allowed() {
        let dir = tempfile::tempdir().unwrap();
        let allowed = Settings {
            update_allow_unprotected: Some(true),
            ..Settings::default()
        };
        updater_with_api(dir.path(), "http://127.0.0.1:1".into())
            .ensure_branch_buildable(&allowed, "feature/updater")
            .await
            .unwrap();
    }

    #[tokio::test]
    async fn branch_update_checks_protection_before_touching_the_build_folder() {
        let dir = tempfile::tempdir().unwrap();
        let updater = updater_with_api(dir.path(), "http://127.0.0.1:1".into());
        let build_dir = dir.path().join("updater").join("repo");
        let err = updater
            .run_branch_update(&Settings::default(), &build_dir, "feature/updater")
            .await
            .unwrap_err();
        assert!(err.to_string().contains("could not confirm"), "{err}");
        assert!(!build_dir.exists());
    }

    #[tokio::test]
    async fn branch_mode_reports_missing_remote_branch() {
        let dir = tempfile::tempdir().unwrap();
        let (remote_url, main_sha, _) = init_bare_git_remote(dir.path());
        let updater = AppUpdater::with_overrides(
            dir.path().join("updater"),
            test_build(Some(&main_sha), Some("main")),
            "http://127.0.0.1:1".into(),
            remote_url,
            Arc::new(NullUpdaterSink),
        );
        let err = updater
            .check(
                &Settings::default(),
                Some(UpdateMode::Branch),
                Some("does-not-exist".into()),
            )
            .await
            .unwrap_err();
        assert!(err.to_string().contains("was not found"), "{err}");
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

    /// One release with `assets` (name, served bytes), served from a loopback fixture.
    fn release_fixture(tag: &str, assets: &[(&str, Vec<u8>)], requests: usize) -> String {
        release_fixture_with_interruption(tag, assets, requests, false)
    }

    fn release_fixture_with_interruption(
        tag: &str,
        assets: &[(&str, Vec<u8>)],
        requests: usize,
        interrupt: bool,
    ) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let json_assets: Vec<serde_json::Value> = assets
            .iter()
            .enumerate()
            .map(|(index, (name, bytes))| {
                serde_json::json!({
                    "name": name,
                    "url": format!("{base}/asset/{index}"),
                    "browser_download_url": format!("{base}/download/{name}"),
                    "size": bytes.len(),
                })
            })
            .collect();
        let releases = serde_json::json!([{
            "tag_name": tag,
            "name": format!("OpenPly {tag}"),
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-01T18:00:00Z",
            "html_url": format!("https://github.com/ExperiencesXP/OpenPly/releases/tag/{tag}"),
            "assets": json_assets,
        }])
        .to_string();
        let mut routes: Vec<(String, u16, Vec<u8>)> = vec![(
            "/repos/ExperiencesXP/OpenPly/releases?per_page=100".into(),
            200,
            releases.into_bytes(),
        )];
        for (name, bytes) in assets {
            routes.push((format!("/download/{name}"), 200, bytes.clone()));
        }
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
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code} OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len() + usize::from(interrupt && path.ends_with(".exe"))
                );
                let _ = stream.write_all(body);
            }
        });
        base
    }

    fn release_updater(dir: &Path, base: String) -> AppUpdater {
        AppUpdater::with_overrides(
            dir.to_path_buf(),
            test_build(None, None),
            base,
            DEFAULT_GIT_REMOTE_URL.into(),
            Arc::new(NullUpdaterSink),
        )
    }

    #[tokio::test]
    async fn cancelling_stops_a_stalled_download_at_once() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let installer = "OpenPly_0.2.0_x64-setup.exe";
        let releases = serde_json::json!([{
            "tag_name": "v0.2.0",
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-01T18:00:00Z",
            "html_url": "https://github.com/ExperiencesXP/OpenPly/releases/tag/v0.2.0",
            "assets": [
                {"name": installer, "url": format!("{base}/{installer}"), "size": 9, "browser_download_url": format!("{base}/{installer}")},
                {"name": "SHA256SUMS.txt", "url": format!("{base}/SHA256SUMS.txt"), "size": 90, "browser_download_url": format!("{base}/SHA256SUMS.txt")},
            ],
        }])
        .to_string();
        let (stalled, in_download) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let mut open = Vec::new();
            while let Ok((mut stream, _)) = listener.accept() {
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..n]).to_string();
                let body = if request.contains("SHA256SUMS") {
                    format!("{}  {installer}\n", "0".repeat(64))
                } else if request.contains(installer) {
                    // Announces nine bytes, sends three and then nothing more.
                    let _ = stream.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 9\r\n\r\nabc");
                    open.push(stream);
                    let _ = stalled.send(());
                    continue;
                } else {
                    releases.clone()
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        let updater = Arc::new(release_updater(dir.path(), base).with_signing_keys(""));
        updater
            .start(Settings::default(), Some(UpdateMode::Releases), None)
            .unwrap();
        tokio::task::spawn_blocking(move || {
            in_download
                .recv_timeout(Duration::from_secs(20))
                .map_err(|_| ())
        })
        .await
        .unwrap()
        .unwrap_or_else(|()| panic!("no download: {:?}", updater.inner.lock().unwrap().job));
        let phase = || updater.inner.lock().unwrap().job.phase;
        assert!(phase().is_active());
        assert!(updater.cancel());
        for _ in 0..200 {
            if !phase().is_active() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert_eq!(phase(), UpdatePhase::Cancelled);
        let left = std::fs::read_dir(updater.staged_dir())
            .map(|entries| entries.count())
            .unwrap_or(0);
        assert_eq!(left, 0, "the unfinished file is gone");
    }

    #[tokio::test]
    async fn a_cancel_before_the_pid_is_known_still_stops_the_command() {
        let dir = tempfile::tempdir().unwrap();
        let updater = release_updater(dir.path(), "http://127.0.0.1:9".into());
        updater.inner.lock().unwrap().job.phase = UpdatePhase::BuildingApp;
        // What happens when the user cancels between the spawn and the stored pid.
        assert!(updater.cancel());
        #[cfg(windows)]
        let (program, args) = ("ping", ["-n", "60", "127.0.0.1"].as_slice());
        #[cfg(not(windows))]
        let (program, args) = ("sleep", ["60"].as_slice());
        let error = tokio::time::timeout(
            Duration::from_secs(20),
            updater.run_logged_command(Path::new(program), args, dir.path(), &[]),
        )
        .await
        .expect("the command is stopped")
        .unwrap_err();
        assert!(error.to_string().contains("cancelled"), "{error}");
    }

    #[tokio::test]
    async fn releases_mode_refuses_a_release_without_checksums() {
        let dir = tempfile::tempdir().unwrap();
        let base = release_fixture(
            "v0.2.0",
            &[("OpenPly_0.2.0_x64-setup.exe", b"installer".to_vec())],
            3,
        );
        let updater = release_updater(dir.path(), base);
        let settings = Settings::default();
        let check = updater.check_releases(&settings).await.unwrap();
        assert_eq!(check.status, CheckStatus::AssetUnavailable);
        assert!(check.summary.contains("cannot be verified"));
        let err = updater.run_release_update(&settings).await.unwrap_err();
        assert!(err.to_string().contains("cannot be verified"), "{err}");
        assert!(!dir.path().join("staged").exists());
    }

    /// A throwaway minisign key made for these tests (`minisign -G -W`); its secret half is gone.
    const TEST_SIGNING_KEY: &str = "RWShJybZiE5NRii94SfvOENPTnoEKkwuaIxuJG74VcVydE2aiAN8w4xA";
    /// Another throwaway key that signed nothing here.
    const OTHER_SIGNING_KEY: &str = "RWQusa4d+mMHsAOWuH5OAekJ1OIIy0NKXBf1a3WtLbZ+kXYK5+2Y8aSw";
    /// `SHA256SUMS.txt` for an installer whose bytes are `installer`.
    const SIGNED_MANIFEST: &str = "9c0d294c05fc1d88d698034609bb81c0c69196327594e4c69d2915c80fd9850c  OpenPly_0.2.0_x64-setup.exe\n";
    /// `SIGNED_MANIFEST` signed by `TEST_SIGNING_KEY` with `-t "openply-release v0.2.0"`.
    const SIGNED_FOR_V020: &str = "untrusted comment: signature from minisign secret key
RUShJybZiE5NRrOzT3tFaGTxaR2kgr06slEMRn4XXPcqbZqWyFgRc4AxwSY6ZzsQYXYgqiKt2oT6WDw6BT9rMUryDLkwbZu8NQw=
trusted comment: openply-release v0.2.0
KTcQt59+wzyzS66HGPfzh1G5t8Qh+TMVxuSU9ZPavIyM11aRBVrtUdMJIeNwqyXph8nac0OIoGByWLTz/urFBQ==
";
    /// The same manifest signed by the same key for an older tag.
    const SIGNED_FOR_V019: &str = "untrusted comment: signature from minisign secret key
RUShJybZiE5NRrOzT3tFaGTxaR2kgr06slEMRn4XXPcqbZqWyFgRc4AxwSY6ZzsQYXYgqiKt2oT6WDw6BT9rMUryDLkwbZu8NQw=
trusted comment: openply-release v0.1.9
i+14fKKZfAHkVJYYtUR4F0teMlCx1jsuOsP843vYlOMgUjksjMWAX39jDdzmr82eyNRQCUwjx8r5kFz6BHhlAw==
";

    #[test]
    fn the_shipped_signing_key_list_parses() {
        parse_signing_keys(RELEASE_SIGNING_KEYS).unwrap();
    }

    #[test]
    fn signing_key_lists_skip_notes_and_refuse_malformed_keys() {
        let text = format!("# release key\n\n{TEST_SIGNING_KEY}  # 2026\n{OTHER_SIGNING_KEY}\n");
        assert_eq!(parse_signing_keys(&text).unwrap().len(), 2);
        assert!(parse_signing_keys("# none yet\n").unwrap().is_empty());
        assert!(parse_signing_keys("RWnot-a-key\n").is_err());
    }

    #[test]
    fn signed_manifests_need_a_trusted_key_and_the_release_tag() {
        let trusted = parse_signing_keys(TEST_SIGNING_KEY).unwrap();
        let manifest = SIGNED_MANIFEST.as_bytes();
        verify_signed_manifest(&trusted, manifest, SIGNED_FOR_V020, "v0.2.0").unwrap();

        let rotated =
            parse_signing_keys(&format!("{OTHER_SIGNING_KEY}\n{TEST_SIGNING_KEY}")).unwrap();
        verify_signed_manifest(&rotated, manifest, SIGNED_FOR_V020, "v0.2.0").unwrap();

        let other = parse_signing_keys(OTHER_SIGNING_KEY).unwrap();
        let err = verify_signed_manifest(&other, manifest, SIGNED_FOR_V020, "v0.2.0").unwrap_err();
        assert!(
            err.to_string()
                .contains("not signed by an OpenPly release key"),
            "{err}"
        );

        let tampered = SIGNED_MANIFEST.replace("9c0d", "0c0d");
        let err = verify_signed_manifest(&trusted, tampered.as_bytes(), SIGNED_FOR_V020, "v0.2.0")
            .unwrap_err();
        assert!(
            err.to_string()
                .contains("not signed by an OpenPly release key"),
            "{err}"
        );

        let err =
            verify_signed_manifest(&trusted, manifest, SIGNED_FOR_V019, "v0.2.0").unwrap_err();
        assert!(err.to_string().contains("different release"), "{err}");

        let forged = SIGNED_FOR_V020.replace("openply-release v0.2.0", "openply-release v0.3.0");
        let err = verify_signed_manifest(&trusted, manifest, &forged, "v0.3.0").unwrap_err();
        assert!(
            err.to_string()
                .contains("not signed by an OpenPly release key"),
            "{err}"
        );

        let err =
            verify_signed_manifest(&trusted, manifest, "not a signature", "v0.2.0").unwrap_err();
        assert!(err.to_string().contains("malformed signature"), "{err}");
    }

    #[tokio::test]
    async fn releases_mode_stages_a_signed_release() {
        let dir = tempfile::tempdir().unwrap();
        let base = release_fixture(
            "v0.2.0",
            &[
                ("OpenPly_0.2.0_x64-setup.exe", b"installer".to_vec()),
                ("SHA256SUMS.txt", SIGNED_MANIFEST.as_bytes().to_vec()),
                (
                    "SHA256SUMS.txt.minisig",
                    SIGNED_FOR_V020.as_bytes().to_vec(),
                ),
            ],
            5,
        );
        let updater = release_updater(dir.path(), base).with_signing_keys(TEST_SIGNING_KEY);
        let settings = Settings::default();
        let check = updater.check_releases(&settings).await.unwrap();
        assert_eq!(
            check.status,
            CheckStatus::UpdateAvailable,
            "{}",
            check.summary
        );
        let staged = updater.run_release_update(&settings).await.unwrap();
        assert_eq!(std::fs::read(&staged.path).unwrap(), b"installer");
    }

    #[tokio::test]
    async fn releases_mode_refuses_unsigned_or_replayed_releases_once_keys_are_listed() {
        let dir = tempfile::tempdir().unwrap();
        let base = release_fixture(
            "v0.2.0",
            &[
                ("OpenPly_0.2.0_x64-setup.exe", b"installer".to_vec()),
                ("SHA256SUMS.txt", SIGNED_MANIFEST.as_bytes().to_vec()),
            ],
            2,
        );
        let updater = release_updater(dir.path(), base).with_signing_keys(TEST_SIGNING_KEY);
        let settings = Settings::default();
        let check = updater.check_releases(&settings).await.unwrap();
        assert_eq!(check.status, CheckStatus::AssetUnavailable);
        assert!(check.summary.contains("not signed"), "{}", check.summary);
        let err = updater.run_release_update(&settings).await.unwrap_err();
        assert!(err.to_string().contains("not signed"), "{err}");
        assert!(!dir.path().join("staged").exists());

        let dir = tempfile::tempdir().unwrap();
        let base = release_fixture(
            "v0.2.0",
            &[
                ("OpenPly_0.2.0_x64-setup.exe", b"installer".to_vec()),
                ("SHA256SUMS.txt", SIGNED_MANIFEST.as_bytes().to_vec()),
                (
                    "SHA256SUMS.txt.minisig",
                    SIGNED_FOR_V019.as_bytes().to_vec(),
                ),
            ],
            3,
        );
        let updater = release_updater(dir.path(), base).with_signing_keys(TEST_SIGNING_KEY);
        let err = updater.run_release_update(&settings).await.unwrap_err();
        assert!(err.to_string().contains("different release"), "{err}");
        assert!(
            !dir.path()
                .join("staged")
                .join("OpenPly_0.2.0_x64-setup.exe")
                .exists()
        );
    }

    #[tokio::test]
    async fn releases_mode_ignores_signatures_while_no_key_is_listed() {
        let dir = tempfile::tempdir().unwrap();
        let base = release_fixture(
            "v0.2.0",
            &[
                ("OpenPly_0.2.0_x64-setup.exe", b"installer".to_vec()),
                ("SHA256SUMS.txt", SIGNED_MANIFEST.as_bytes().to_vec()),
                (
                    "SHA256SUMS.txt.minisig",
                    SIGNED_FOR_V019.as_bytes().to_vec(),
                ),
            ],
            3,
        );
        let updater = release_updater(dir.path(), base).with_signing_keys("# no keys yet\n");
        let staged = updater
            .run_release_update(&Settings::default())
            .await
            .unwrap();
        assert_eq!(std::fs::read(&staged.path).unwrap(), b"installer");
    }

    #[tokio::test]
    async fn interrupted_installer_leaves_no_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let base = release_fixture_with_interruption(
            "v0.2.0",
            &[
                ("OpenPly_0.2.0_x64-setup.exe", b"partial".to_vec()),
                ("SHA256SUMS.txt", SIGNED_MANIFEST.as_bytes().to_vec()),
            ],
            3,
            true,
        );
        let updater = release_updater(dir.path(), base).with_signing_keys("# no keys yet\n");
        let err = updater
            .run_release_update(&Settings::default())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("download interrupted"), "{err}");
        assert_eq!(std::fs::read_dir(updater.staged_dir()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn releases_mode_never_stages_the_installed_or_an_older_version() {
        for tag in ["v0.1.0", "v0.0.9", "nightly"] {
            let dir = tempfile::tempdir().unwrap();
            let bytes = b"installer".to_vec();
            let manifest = format!("{}  OpenPly_x64-setup.exe\n", hex(&Sha256::digest(&bytes)));
            let base = release_fixture(
                tag,
                &[
                    ("OpenPly_x64-setup.exe", bytes),
                    ("SHA256SUMS.txt", manifest.into_bytes()),
                ],
                3,
            );
            let updater = release_updater(dir.path(), base);
            let err = updater
                .run_release_update(&Settings::default())
                .await
                .unwrap_err();
            assert!(!dir.path().join("staged").exists(), "{tag}: {err}");
        }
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

    #[test]
    fn custom_build_folders_must_exist_and_be_empty_or_managed() {
        let dir = tempfile::tempdir().unwrap();
        let default_dir = dir.path().join("updater").join("repo");
        // The default folder is always fine, even before it exists.
        validate_build_dir(&default_dir, &default_dir).unwrap();

        let missing = dir.path().join("missing");
        assert!(validate_build_dir(&missing, &default_dir).is_err());
        assert!(!missing.exists(), "validation must not create folders");
        assert!(validate_build_dir(Path::new("relative/dir"), &default_dir).is_err());

        let empty = dir.path().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        validate_build_dir(&empty, &default_dir).unwrap();

        // Someone else's git repository (no OpenPly marker) is refused.
        let foreign = dir.path().join("foreign");
        std::fs::create_dir_all(foreign.join(".git")).unwrap();
        let err = validate_build_dir(&foreign, &default_dir).unwrap_err();
        assert!(err.to_string().contains("did not create"), "{err}");

        std::fs::write(foreign.join(".git").join(MANAGED_MARKER), "").unwrap();
        validate_build_dir(&foreign, &default_dir).unwrap();

        let occupied = dir.path().join("occupied");
        std::fs::create_dir_all(&occupied).unwrap();
        std::fs::write(occupied.join("file.txt"), "keep").unwrap();
        assert!(validate_build_dir(&occupied, &default_dir).is_err());
    }

    #[test]
    fn the_macos_git_placeholder_is_not_run_without_the_developer_tools() {
        let tools = tempfile::tempdir().unwrap();
        let placeholder = Path::new("/usr/bin/git");
        assert!(is_git_placeholder_without(placeholder, &[tools.path()]));
        assert!(!is_git_placeholder_without(
            Path::new("/opt/homebrew/bin/git"),
            &[tools.path()]
        ));

        let bin = tools.path().join("usr/bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("git"), "").unwrap();
        assert!(!is_git_placeholder_without(placeholder, &[tools.path()]));
    }

    #[test]
    fn git_runs_with_hooks_and_fsmonitor_disabled() {
        let args = safe_git_args(&["status", "--porcelain"]);
        assert_eq!(
            args,
            vec![
                "-c".to_string(),
                "core.fsmonitor=false".to_string(),
                "-c".to_string(),
                format!("core.hooksPath={NO_HOOKS}"),
                "status".to_string(),
                "--porcelain".to_string(),
            ]
        );
    }

    #[test]
    fn sha256_manifest_strict_rejects_bare_hash_for_sums_file_and_conflicting_duplicates() {
        let hash_a = "a".repeat(64);
        let hash_b = "b".repeat(64);

        // A bare hash is allowed only for a dedicated `<asset>.sha256` file, not `SHA256SUMS.txt`.
        assert_eq!(
            parse_sha256_manifest_strict(&hash_a, "OpenPly_0.2.0_x64-setup.exe", true),
            Some(hash_a.clone())
        );
        assert_eq!(
            parse_sha256_manifest_strict(&hash_a, "OpenPly_0.2.0_x64-setup.exe", false),
            None
        );

        // Conflicting duplicate entries for the same asset must be rejected.
        let conflicting = format!(
            "{hash_a}  OpenPly_0.2.0_x64-setup.exe\n{hash_b}  OpenPly_0.2.0_x64-setup.exe\n"
        );
        assert_eq!(
            parse_sha256_manifest_strict(&conflicting, "OpenPly_0.2.0_x64-setup.exe", false),
            None
        );

        // Identical duplicate entries are harmless.
        let identical = format!(
            "{hash_a}  OpenPly_0.2.0_x64-setup.exe\n{hash_a} *./OpenPly_0.2.0_x64-setup.exe\n"
        );
        assert_eq!(
            parse_sha256_manifest_strict(&identical, "OpenPly_0.2.0_x64-setup.exe", false),
            Some(hash_a)
        );
    }

    fn serve_status_with_headers(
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

    #[tokio::test]
    async fn default_settings_check_public_releases_without_github_token() {
        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let seen_auth = Arc::new(Mutex::new(false));
        let seen_auth_srv = Arc::clone(&seen_auth);
        std::thread::spawn(move || {
            let Ok((mut stream, _)) = listener.accept() else {
                return;
            };
            let mut buf = [0_u8; 4096];
            let n = stream.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]);
            if req.to_ascii_lowercase().contains("authorization:") {
                *seen_auth_srv.lock().unwrap() = true;
            }
            let body = b"[]";
            let _ = write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = stream.write_all(body);
        });

        let updater = release_updater(dir.path(), base);
        let check = updater
            .check(&Settings::default(), None, None)
            .await
            .unwrap();
        assert_eq!(check.mode, UpdateMode::Releases);
        assert_eq!(check.status, CheckStatus::NoReleases);
        assert!(
            !*seen_auth.lock().unwrap(),
            "public check must not send Authorization"
        );
    }

    #[tokio::test]
    async fn releases_mode_reports_github_rate_limits_and_bad_tokens_gracefully() {
        let dir = tempfile::tempdir().unwrap();

        // Primary rate limit (403 with X-RateLimit-Remaining: 0).
        let reset_at = u64::try_from(crate::now_ms() / 1000).unwrap_or(0) + 600;
        let base_403 = serve_status_with_headers(
            403,
            "Forbidden",
            vec![
                ("X-RateLimit-Remaining".into(), "0".into()),
                ("X-RateLimit-Reset".into(), reset_at.to_string()),
            ],
            br#"{"message":"API rate limit exceeded"}"#.to_vec(),
        );
        let updater_403 = release_updater(dir.path(), base_403);
        let err = updater_403
            .check(&Settings::default(), Some(UpdateMode::Releases), None)
            .await
            .unwrap_err();
        let text = err.to_string();
        assert!(text.contains("rate limit"), "{text}");
        assert!(text.contains("minute"), "{text}");
        assert!(text.contains("GitHub token"), "{text}");

        // Secondary rate limit (429 with Retry-After).
        let base_429 = serve_status_with_headers(
            429,
            "Too Many Requests",
            vec![("Retry-After".into(), "45".into())],
            br#"{"message":"secondary rate limit"}"#.to_vec(),
        );
        let updater_429 = release_updater(dir.path(), base_429);
        let err = updater_429
            .check(&Settings::default(), Some(UpdateMode::Releases), None)
            .await
            .unwrap_err();
        let text = err.to_string();
        assert!(text.contains("rate limit"), "{text}");
        assert!(text.contains("45 seconds"), "{text}");

        // Invalid saved token (401).
        let base_401 = serve_status_with_headers(
            401,
            "Unauthorized",
            vec![],
            br#"{"message":"Bad credentials"}"#.to_vec(),
        );
        let updater_401 = release_updater(dir.path(), base_401);
        let settings_with_token = Settings {
            update_github_token: Some("ghp_expired".into()),
            ..Settings::default()
        };
        let err = updater_401
            .check(&settings_with_token, Some(UpdateMode::Releases), None)
            .await
            .unwrap_err();
        let text = err.to_string();
        assert!(text.contains("rejected your saved token"), "{text}");
        assert!(text.contains("401"), "{text}");
    }

    #[tokio::test]
    async fn releases_mode_refuses_bare_hash_in_sha256sums_manifest() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"installer-bytes".to_vec();
        let bare_hash = hex(&Sha256::digest(&bytes));
        let base = release_fixture(
            "v0.2.0",
            &[
                ("OpenPly_0.2.0_x64-setup.exe", bytes),
                ("SHA256SUMS.txt", bare_hash.into_bytes()),
            ],
            3,
        );
        let updater = release_updater(dir.path(), base);
        let err = updater
            .run_release_update(&Settings::default())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("unambiguous SHA-256"), "{err}");
        assert!(!dir.path().join("staged").exists());
    }
}
