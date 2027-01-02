//! Local branch-build mode: branch listing, protection checks, build directory validation,
//! git checkout management, tool probing and local Tauri installer builds for [`AppUpdater`].

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, BufReader};
use tokio::process::Command;

use super::install::{configure_background_command, install_kind_from_asset_name};
use super::{
    AppUpdater, BranchUpdateInfo, CheckStatus, GITHUB_OWNER, GITHUB_REPO, GITHUB_REPO_SLUG,
    StagedInstaller, TRUSTED_OWNERS, UpdateCheckResult, UpdatePhase, clear_older_staged_files,
    file_sha256, github_http_error,
};
use crate::error::AppError;
use crate::settings::{Settings, UpdateMode};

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
    let mut entries = std::fs::read_dir(dir)
        .map_err(|error| AppError::Invalid(format!("the build folder cannot be read: {error}")))?;
    if entries.next().is_some() {
        return Err(AppError::Invalid(
            "build folder is not empty and is not an OpenPly git checkout; choose an empty folder or use the default".to_string(),
        ));
    }
    Ok(())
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

impl AppUpdater {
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

    pub(super) async fn check_branch(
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
        let lower = lower.strip_suffix(".git").unwrap_or(&lower);
        TRUSTED_OWNERS.iter().any(|owner| {
            let slug = format!("{owner}/{GITHUB_REPO}").to_ascii_lowercase();
            lower == format!("https://github.com/{slug}")
                || lower == format!("git@github.com:{slug}")
                || lower == format!("ssh://git@github.com/{slug}")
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

    pub(super) async fn run_branch_update(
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
    use std::sync::Arc;
    use std::time::Duration;

    use super::super::tests::{release_updater, serve_routes, test_build};
    use super::super::{DEFAULT_GIT_REMOTE_URL, NullUpdaterSink};
    use super::*;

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

    #[test]
    fn build_folders_may_point_at_either_home_of_the_repository() {
        let dir = tempfile::tempdir().unwrap();
        let updater = updater_with_api(dir.path(), "http://127.0.0.1:1".into());
        for url in [
            "https://github.com/ExperiencesXP/OpenPly.git",
            "https://github.com/OpenPly-app/OpenPly",
            "https://github.com/openply-app/openply.git/",
            "git@github.com:OpenPly-app/OpenPly.git",
            "ssh://git@github.com/OpenPly-app/OpenPly.git",
        ] {
            assert!(updater.is_allowed_remote_url(url), "{url}");
        }
        for url in [
            "https://github.com/OpenPly-app/Other.git",
            "https://github.com/OpenPly-app-fake/OpenPly.git",
            "https://github.com/OpenPly/OpenPly.git",
            "https://example.com/OpenPly-app/OpenPly.git",
            "https://github.com.evil.example/OpenPly-app/OpenPly.git",
            "https://user@github.com/OpenPly-app/OpenPly.git",
            "http://github.com/OpenPly-app/OpenPly.git",
            "https://github.com/OpenPly-app/OpenPly/../../other/repo.git",
        ] {
            assert!(!updater.is_allowed_remote_url(url), "{url}");
        }
    }

    #[tokio::test]
    async fn branch_api_calls_follow_transferred_repository_redirects() {
        use std::io::{Read, Write};
        use std::net::TcpListener;

        let dir = tempfile::tempdir().unwrap();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let repo_id = super::super::GITHUB_REPO_ID;
        let branches_json = serde_json::json!([
            { "name": "main", "commit": { "sha": "1111111111111111111111111111111111111111" } },
            { "name": "feature/updater", "commit": { "sha": "0123456789abcdef0123456789abcdef01234567" } }
        ])
        .to_string();
        let branch_json = String::from_utf8(branch_detail(Some(true))).unwrap();
        let commit_json = serde_json::json!({
            "sha": "0123456789abcdef0123456789abcdef01234567",
            "html_url": "https://github.com/OpenPly-app/OpenPly/commit/0123456",
            "commit": {
                "message": "Moved home",
                "author": { "name": "Test", "date": "2026-01-01T00:00:00Z" },
                "committer": { "name": "Test", "date": "2026-01-01T00:00:00Z" }
            }
        })
        .to_string();
        let base_srv = base.clone();
        std::thread::spawn(move || {
            for _ in 0..6 {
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
                if let Some(rest) =
                    path.strip_prefix(&format!("/repos/{GITHUB_OWNER}/{GITHUB_REPO}"))
                {
                    let loc = format!("{base_srv}/repositories/{repo_id}{rest}");
                    let _ = write!(
                        stream,
                        "HTTP/1.1 301 Moved Permanently\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    continue;
                }
                let body = if path == format!("/repositories/{repo_id}/branches?per_page=100") {
                    branches_json.as_str()
                } else if path == format!("/repositories/{repo_id}/branches/feature/updater") {
                    branch_json.as_str()
                } else if path
                    == format!(
                        "/repositories/{repo_id}/commits/0123456789abcdef0123456789abcdef01234567"
                    )
                {
                    commit_json.as_str()
                } else {
                    ""
                };
                let code = if body.is_empty() {
                    "404 Not Found"
                } else {
                    "200 OK"
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 {code}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });

        // Point git_remote_url at an unreachable local path so list_branches falls back to the API.
        let updater = AppUpdater::with_overrides(
            dir.path().join("updater"),
            test_build(None, None),
            base,
            dir.path().join("missing-remote.git").display().to_string(),
            Arc::new(NullUpdaterSink),
        );
        let branches = updater.list_branches(&Settings::default()).await.unwrap();
        assert_eq!(branches[0].name, "main");
        assert_eq!(branches[1].name, "feature/updater");

        updater
            .ensure_branch_buildable(&Settings::default(), "feature/updater")
            .await
            .unwrap();

        let commit = updater
            .fetch_github_commit(None, "0123456789abcdef0123456789abcdef01234567")
            .await
            .unwrap();
        assert_eq!(commit.commit.message, "Moved home");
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
}
