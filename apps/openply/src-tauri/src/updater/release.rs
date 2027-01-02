//! GitHub Release discovery, semver comparison, platform asset selection, checksum and
//! minisign verification and release installer staging for [`AppUpdater`].

use std::cmp::Ordering;
use std::path::Path;
use std::time::Instant;

use serde::Deserialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use super::install::install_kind_from_asset_name;
use super::{
    AppUpdater, CheckStatus, GITHUB_OWNER, GITHUB_REPO, GITHUB_REPO_ID, InstallKind,
    LOG_EMIT_INTERVAL, ReleaseInfo, StagedInstaller, TRUSTED_OWNERS, UpdateCheckResult,
    UpdatePhase, clear_older_staged_files, github_http_error, hex,
};
use crate::error::AppError;
use crate::settings::{Settings, UpdateChannel, UpdateMode};

/// Upper bound for reading a release checksum manifest (`SHA256SUMS.txt` or `*.sha256`).
const MAX_CHECKSUM_MANIFEST_BYTES: usize = 1024 * 1024;
/// Upper bound for reading a minisign signature (`SHA256SUMS.txt.minisig`).
const MAX_SIGNATURE_BYTES: usize = 16 * 1024;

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

/// Parse a list of minisign public keys: one base64 key per line, `#` notes and blank lines ignored.
pub(super) fn parse_signing_keys(text: &str) -> Result<Vec<minisign_verify::PublicKey>, AppError> {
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

fn is_trusted_owner(segment: &str) -> bool {
    TRUSTED_OWNERS
        .iter()
        .any(|owner| segment.eq_ignore_ascii_case(owner))
}

fn is_trusted_repo(segment: &str) -> bool {
    segment.eq_ignore_ascii_case(GITHUB_REPO)
}

fn is_trusted_repo_id(segment: &str) -> bool {
    let expected = GITHUB_REPO_ID.to_string();
    segment == expected
}

fn is_loopback_http(url: &reqwest::Url, allow_loopback: bool) -> bool {
    allow_loopback
        && url.scheme() == "http"
        && matches!(url.host_str(), Some("127.0.0.1" | "localhost"))
        && url.username().is_empty()
        && url.password().is_none()
}

fn is_clean_https(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

fn has_encoded_separator(segments: &[&str]) -> bool {
    segments.iter().any(|segment| {
        let lower = segment.to_ascii_lowercase();
        lower.contains("%2f") || lower.contains("%5c")
    })
}

fn is_githubusercontent_subdomain(host: &str) -> bool {
    host.strip_suffix(".githubusercontent.com")
        .is_some_and(|prefix| {
            !prefix.is_empty()
                && !prefix.starts_with('.')
                && !prefix.ends_with('.')
                && !prefix.contains("..")
        })
}

pub fn validate_download_url(url: &str, allow_loopback: bool) -> Result<(), AppError> {
    let parsed = reqwest::Url::parse(url).map_err(|_| {
        AppError::Update(format!("refused update download from untrusted URL: {url}"))
    })?;
    if is_loopback_http(&parsed, allow_loopback) {
        return Ok(());
    }
    let allowed = is_clean_https(&parsed) && {
        let segments: Vec<&str> = parsed
            .path_segments()
            .map(Iterator::collect)
            .unwrap_or_default();
        match parsed.host_str() {
            Some("github.com") => {
                !has_encoded_separator(&segments)
                    && segments.len() >= 4
                    && is_trusted_owner(segments[0])
                    && is_trusted_repo(segments[1])
                    && segments[2] == "releases"
                    && !segments[3].is_empty()
            }
            Some("api.github.com") => {
                !has_encoded_separator(&segments)
                    && ((segments.len() >= 6
                        && segments[0] == "repos"
                        && is_trusted_owner(segments[1])
                        && is_trusted_repo(segments[2])
                        && segments[3] == "releases"
                        && segments[4] == "assets"
                        && !segments[5].is_empty())
                        || (segments.len() >= 5
                            && segments[0] == "repositories"
                            && is_trusted_repo_id(segments[1])
                            && segments[2] == "releases"
                            && segments[3] == "assets"
                            && !segments[4].is_empty()))
            }
            Some("objects.githubusercontent.com" | "release-assets.githubusercontent.com") => {
                segments.first().is_some_and(|first| !first.is_empty())
            }
            _ => false,
        }
    };
    if allowed {
        Ok(())
    } else {
        Err(AppError::Update(format!(
            "refused update download from untrusted URL: {url}"
        )))
    }
}

pub(super) fn is_allowed_redirect_url(url: &reqwest::Url, allow_loopback: bool) -> bool {
    if is_loopback_http(url, allow_loopback) {
        return true;
    }
    if !is_clean_https(url) {
        return false;
    }
    let segments: Vec<&str> = url
        .path_segments()
        .map(Iterator::collect)
        .unwrap_or_default();
    match url.host_str() {
        Some(host) if is_githubusercontent_subdomain(host) => true,
        Some("github.com") => {
            !has_encoded_separator(&segments)
                && segments.len() >= 3
                && is_trusted_owner(segments[0])
                && is_trusted_repo(segments[1])
                && !segments[2].is_empty()
        }
        Some("api.github.com") => {
            !has_encoded_separator(&segments)
                && ((segments.len() >= 3
                    && segments[0] == "repositories"
                    && is_trusted_repo_id(segments[1])
                    && !segments[2].is_empty())
                    || (segments.len() >= 4
                        && segments[0] == "repos"
                        && is_trusted_owner(segments[1])
                        && is_trusted_repo(segments[2])
                        && !segments[3].is_empty()))
        }
        _ => false,
    }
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

impl AppUpdater {
    pub(super) async fn check_releases(
        &self,
        settings: &Settings,
    ) -> Result<UpdateCheckResult, AppError> {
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
        // An installer would leave a portable copy as it is and add a second OpenPly beside it.
        let portable = self.build.install_kind == InstallKind::Portable;
        let (asset, checksum) = if portable {
            (None, None)
        } else {
            select_release_asset(
                &release.assets,
                &self.build.target_os,
                &self.build.target_arch,
                self.build.install_kind,
            )
        };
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
        } else if portable {
            (
                CheckStatus::UpdateAvailable,
                format!(
                    "OpenPly {} is available (installed: v{}). This is a portable copy, which cannot update itself: download the new version from the releases page.",
                    release.tag_name, self.build.version
                ),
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

    pub(super) async fn run_release_update(
        &self,
        settings: &Settings,
    ) -> Result<StagedInstaller, AppError> {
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
            CheckStatus::UpdateAvailable if self.build.install_kind == InstallKind::Portable => {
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
        let api_client = self.http_client(token)?;
        let public_client = if token.is_some() {
            self.http_client(None)?
        } else {
            api_client.clone()
        };
        let client_for = |url: &str| {
            if token.is_some() && self.is_api_origin(url) {
                (&api_client, token)
            } else {
                (&public_client, None)
            }
        };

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
            let (checksum_client, checksum_token) = client_for(checksum_url);
            let manifest_bytes = self
                .fetch_release_text(
                    checksum_client,
                    checksum_url,
                    checksum_token,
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
                let (sig_client, sig_token) = client_for(signature_url);
                let signature = self
                    .fetch_release_text(
                        sig_client,
                        signature_url,
                        sig_token,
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
        let not_saved =
            |error: std::io::Error| AppError::Update(format!("could not save the update: {error}"));
        tokio::fs::create_dir_all(&staged_dir)
            .await
            .map_err(not_saved)?;
        let target_path = staged_dir.join(&safe_name);

        self.mutate_and_emit(|inner| {
            inner.job.phase = UpdatePhase::Downloading;
            inner.job.target_label = Some(release.tag.clone());
            inner.job.step = Some(format!("Downloading {safe_name}…"));
            inner.job.downloaded_bytes = 0;
            inner.job.total_bytes = release.asset_size.unwrap_or(0);
        });

        let (asset_client, asset_token) = client_for(asset_url);
        let mut req = asset_client.get(asset_url);
        if asset_token.is_some() && asset_url.contains("/releases/assets/") {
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
                asset_token.is_some(),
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
        let (file, partial_path) = tempfile::NamedTempFile::new_in(&staged_dir)
            .map_err(not_saved)?
            .into_parts();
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
            file.write_all(&chunk).await.map_err(not_saved)?;
            downloaded += chunk.len() as u64;
            if last_tick.elapsed() >= LOG_EMIT_INTERVAL {
                last_tick = Instant::now();
                self.mutate_and_emit(|inner| {
                    inner.job.downloaded_bytes = downloaded;
                });
            }
        }
        file.flush().await.map_err(not_saved)?;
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
            .map_err(|error| not_saved(error.error))?;
        clear_older_staged_files(&staged_dir, &target_path).await;

        let kind = install_kind_from_asset_name(&safe_name, self.build.install_kind);
        Ok(StagedInstaller {
            path: target_path,
            kind,
            label: release.tag,
            sha256: actual,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use super::super::tests::{
        TestUpdaterSink, release_updater, serve_routes, serve_status_with_headers, test_build,
    };
    use super::super::{DEFAULT_GIT_REMOTE_URL, NullUpdaterSink, RELEASE_SIGNING_KEYS};
    use super::*;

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
    fn updates_follow_the_repository_to_its_organization_and_nowhere_else() {
        let redirect =
            |url: &str| is_allowed_redirect_url(&reqwest::Url::parse(url).unwrap(), false);
        for owner in ["ExperiencesXP", "OpenPly-app"] {
            let download =
                format!("https://github.com/{owner}/OpenPly/releases/download/v0.3.0/a.exe");
            assert!(validate_download_url(&download, false).is_ok(), "{owner}");
            assert!(redirect(&download), "{owner}");
            let api = format!("https://api.github.com/repos/{owner}/OpenPly/releases/assets/1");
            assert!(validate_download_url(&api, false).is_ok(), "{owner}");
            assert!(redirect(&api), "{owner}");
        }
        // Where GitHub's API sends requests for a transferred repository.
        assert!(redirect(
            "https://api.github.com/repositories/1457426633/releases?per_page=100"
        ));
        assert!(redirect(
            "https://api.github.com/repositories/1457426633/branches/main"
        ));
        assert!(redirect(
            "https://api.github.com/repositories/1457426633/commits/abcdef1"
        ));
        assert!(
            validate_download_url(
                "https://api.github.com/repositories/1457426633/releases/assets/42",
                false
            )
            .is_ok()
        );
        assert!(redirect(
            "https://api.github.com/repositories/1457426633/releases/assets/42"
        ));
        assert!(
            validate_download_url(
                "https://objects.githubusercontent.com/github-production-release-asset/1?X-Amz-Credential=a%2Fb",
                false
            )
            .is_ok()
        );
        assert!(redirect(
            "https://release-assets.githubusercontent.com/github-production-release-asset/1"
        ));
        for url in [
            "https://api.github.com/repositories/14574266330/releases",
            "https://api.github.com/repositories/01457426633/releases",
            "https://api.github.com/repositories/1/releases",
            "https://api.github.com/repositories/1457426633/../1/releases",
            "https://api.github.com/repos/OpenPly-app/OpenPly/../../other/repo/releases",
            "https://api.github.com/repos/OpenPly-app/OpenPly/releases/assets/../../../../../repos/other/repo/releases/assets/1",
            "https://api.github.com/repos/OpenPly-app/OpenPly/releases/assets/..%2F..%2Fother",
            "https://github.com/OpenPly-app/OpenPly/releases/../../../other/repo/releases/download/v1.0.0/a.exe",
            "https://github.com/OpenPly-app/OpenPly/releases/%2e%2e/%2e%2e/%2e%2e/other/repo/releases/download/v1.0.0/a.exe",
            "https://github.com/OpenPly-app/OpenPly/releases/..%2f..%2fother",
            "https://github.com/OpenPly-app/OpenPly/releases/..%5c..%5cother",
            "https://github.com/OpenPly-app/Other/releases/download/v1.0.0/a.exe",
            "https://github.com/OpenPly-app-fake/OpenPly/releases/download/v1.0.0/a.exe",
            "https://github.com/OpenPly/OpenPly/releases/download/v1.0.0/a.exe",
            "https://github.com.evil.example/OpenPly-app/OpenPly/releases/a.exe",
            "https://user@github.com/OpenPly-app/OpenPly/releases/download/v1.0.0/a.exe",
            "https://github.com@evil.example/OpenPly-app/OpenPly/releases/download/v1.0.0/a.exe",
            "https://user:pass@objects.githubusercontent.com/release/a.exe",
            "https://github.com:8443/OpenPly-app/OpenPly/releases/download/v1.0.0/a.exe",
            "https://api.github.com:8443/repositories/1457426633/releases",
            "https://objects.githubusercontent.com:8443/release/a.exe",
            "https://evilgithubusercontent.com/release/a.exe",
            "https://.githubusercontent.com/release/a.exe",
            "http://github.com/OpenPly-app/OpenPly/releases/download/v1.0.0/a.exe",
            "http://api.github.com/repositories/1457426633/releases",
        ] {
            assert!(!redirect(url), "{url}");
            assert!(validate_download_url(url, false).is_err(), "{url}");
        }
        // Even in loopback test mode, userinfo smuggling is refused.
        assert!(validate_download_url("http://127.0.0.1:80@evil.example/a.exe", true).is_err());
        assert!(!is_allowed_redirect_url(
            &reqwest::Url::parse("http://user@127.0.0.1:8080/a.exe").unwrap(),
            true
        ));
    }

    #[tokio::test]
    async fn release_pagination_and_downloads_follow_transfer_redirects_without_leaking_tokens() {
        let dir = tempfile::tempdir().unwrap();
        let installer_bytes = b"transferred-installer-payload".to_vec();
        let good_sha = hex(&Sha256::digest(&installer_bytes));
        let manifest = format!("{good_sha}  OpenPly_0.3.0_x64-setup.exe\n");

        // Second host simulates GitHub's release CDN (must never receive Authorization).
        let cdn_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let cdn_base = format!("http://{}", cdn_listener.local_addr().unwrap());
        let cdn_saw_auth = Arc::new(Mutex::new(false));
        let cdn_saw_auth_srv = Arc::clone(&cdn_saw_auth);
        let cdn_installer = installer_bytes.clone();
        let cdn_manifest = manifest.clone();
        std::thread::spawn(move || {
            for _ in 0..2 {
                let Ok((mut stream, _)) = cdn_listener.accept() else {
                    return;
                };
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req.to_ascii_lowercase().contains("authorization:") {
                    *cdn_saw_auth_srv.lock().unwrap() = true;
                }
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                let body = if path == "/cdn/SHA256SUMS.txt" {
                    cdn_manifest.as_bytes()
                } else {
                    cdn_installer.as_slice()
                };
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(body);
            }
        });

        // Primary host simulates api.github.com 301-redirecting the old slug to /repositories/<id>.
        let api_listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let api_base = format!("http://{}", api_listener.local_addr().unwrap());
        let api_auth_count = Arc::new(Mutex::new(0usize));
        let api_auth_count_srv = Arc::clone(&api_auth_count);
        let page1 = serde_json::json!([{
            "tag_name": "v0.1.0",
            "draft": false,
            "prerelease": false,
            "html_url": "https://github.com/OpenPly-app/OpenPly/releases/tag/v0.1.0",
            "assets": []
        }])
        .to_string();
        let page2 = serde_json::json!([{
            "tag_name": "v0.3.0",
            "name": "OpenPly v0.3.0",
            "draft": false,
            "prerelease": false,
            "published_at": "2026-12-01T18:00:00Z",
            "html_url": "https://github.com/OpenPly-app/OpenPly/releases/tag/v0.3.0",
            "assets": [
                {
                    "name": "OpenPly_0.3.0_x64-setup.exe",
                    // API asset URL redirects 301 -> /repositories/<id> -> 302 -> CDN.
                    "url": format!("{api_base}/repos/ExperiencesXP/OpenPly/releases/assets/10"),
                    "browser_download_url": format!("{cdn_base}/cdn/OpenPly_0.3.0_x64-setup.exe"),
                    "size": installer_bytes.len()
                },
                {
                    "name": "SHA256SUMS.txt",
                    // Direct cross-host URL must also never receive Authorization.
                    "url": format!("{cdn_base}/cdn/SHA256SUMS.txt"),
                    "browser_download_url": format!("{cdn_base}/cdn/SHA256SUMS.txt"),
                    "size": manifest.len()
                }
            ]
        }])
        .to_string();
        let api_base_srv = api_base.clone();
        let cdn_base_srv = cdn_base.clone();
        std::thread::spawn(move || {
            for _ in 0..6 {
                let Ok((mut stream, _)) = api_listener.accept() else {
                    return;
                };
                let mut buf = [0_u8; 4096];
                let n = stream.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                if req
                    .to_ascii_lowercase()
                    .contains("authorization: bearer ghp_test_secret")
                {
                    *api_auth_count_srv.lock().unwrap() += 1;
                }
                let path = req
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/");
                match path {
                    "/repos/ExperiencesXP/OpenPly/releases?per_page=100" => {
                        let loc = format!(
                            "{api_base_srv}/repositories/{GITHUB_REPO_ID}/releases?per_page=100"
                        );
                        let _ = write!(
                            stream,
                            "HTTP/1.1 301 Moved Permanently\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                    p if p == format!("/repositories/{GITHUB_REPO_ID}/releases?per_page=100") => {
                        let next = format!(
                            "<{api_base_srv}/repositories/{GITHUB_REPO_ID}/releases?per_page=100&page=2>; rel=\"next\""
                        );
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nLink: {next}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page1}",
                            page1.len()
                        );
                    }
                    "/repos/ExperiencesXP/OpenPly/releases?per_page=100&page=2" => {
                        let loc = format!(
                            "{api_base_srv}/repositories/{GITHUB_REPO_ID}/releases?per_page=100&page=2"
                        );
                        let _ = write!(
                            stream,
                            "HTTP/1.1 301 Moved Permanently\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                    p if p
                        == format!(
                            "/repositories/{GITHUB_REPO_ID}/releases?per_page=100&page=2"
                        ) =>
                    {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{page2}",
                            page2.len()
                        );
                    }
                    "/repos/ExperiencesXP/OpenPly/releases/assets/10" => {
                        let loc = format!(
                            "{api_base_srv}/repositories/{GITHUB_REPO_ID}/releases/assets/10"
                        );
                        let _ = write!(
                            stream,
                            "HTTP/1.1 301 Moved Permanently\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                    p if p == format!("/repositories/{GITHUB_REPO_ID}/releases/assets/10") => {
                        let loc = format!("{cdn_base_srv}/cdn/OpenPly_0.3.0_x64-setup.exe");
                        let _ = write!(
                            stream,
                            "HTTP/1.1 302 Found\r\nLocation: {loc}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                    _ => {
                        let _ = write!(
                            stream,
                            "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                        );
                    }
                }
            }
        });

        let updater = release_updater(dir.path(), api_base);
        let settings = Settings {
            update_github_token: Some("ghp_test_secret".into()),
            ..Settings::default()
        };
        let staged = updater.run_release_update(&settings).await.unwrap();
        assert_eq!(staged.label, "v0.3.0");
        assert_eq!(std::fs::read(&staged.path).unwrap(), installer_bytes);
        assert_eq!(
            *api_auth_count.lock().unwrap(),
            6,
            "same-host API redirects must keep Authorization"
        );
        assert!(
            !*cdn_saw_auth.lock().unwrap(),
            "token must never be sent to another host (direct or redirected)"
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

    #[tokio::test]
    async fn a_portable_copy_is_sent_to_the_releases_page_and_runs_no_installer() {
        let dir = tempfile::tempdir().unwrap();
        let bytes = b"installer".to_vec();
        let manifest = format!("{}  OpenPly_x64-setup.exe\n", hex(&Sha256::digest(&bytes)));
        let base = release_fixture(
            "v0.2.0",
            &[
                ("OpenPly_x64-setup.exe", bytes),
                ("SHA256SUMS.txt", manifest.into_bytes()),
            ],
            4,
        );
        let mut updater = release_updater(dir.path(), base);
        updater.build.install_kind = InstallKind::Portable;
        let check = updater.check_releases(&Settings::default()).await.unwrap();
        assert_eq!(check.status, CheckStatus::UpdateAvailable);
        assert!(check.summary.contains("portable copy"));
        assert_eq!(check.release.unwrap().asset_url, None);
        let err = updater
            .run_release_update(&Settings::default())
            .await
            .unwrap_err();
        assert!(err.to_string().contains("portable copy"), "{err}");
        assert!(!dir.path().join("staged").exists());
    }

    #[tokio::test]
    async fn a_folder_that_cannot_be_written_is_an_update_error() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("staged"), b"a file in the way").unwrap();
        let bytes = b"installer".to_vec();
        let manifest = format!("{}  OpenPly_x64-setup.exe\n", hex(&Sha256::digest(&bytes)));
        let base = release_fixture(
            "v0.2.0",
            &[
                ("OpenPly_x64-setup.exe", bytes),
                ("SHA256SUMS.txt", manifest.into_bytes()),
            ],
            3,
        );
        let err = release_updater(dir.path(), base)
            .run_release_update(&Settings::default())
            .await
            .unwrap_err();
        assert!(matches!(err, AppError::Update(_)), "{err:?}");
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
