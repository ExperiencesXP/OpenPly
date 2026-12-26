//! One-click Stockfish installs for every official release, including ones published later.
//!
//! The webview selects a release version and a compatible build ID, never a URL, digest or
//! destination. Releases compiled into OpenPly pin both the release asset and its executable, so
//! later launches need no writable receipt. Releases published after this OpenPly build are found
//! through GitHub's Releases API: the archive must match the SHA-256 GitHub computed for the asset,
//! and the extracted executable's digest is then recorded in a receipt. A receipt never vouches for
//! a version that has compiled pins, so it cannot replace or weaken them.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use openply_engine::discover::Candidate;
use reqwest::{Client, Response, Url, header, redirect};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::{engine_path, error::AppError};

pub const DIRECTORY: &str = "managed_engines";
const DOWNLOADS: &str = "https://github.com/official-stockfish/Stockfish/releases/download/";
const RELEASES_API: &str =
    "https://api.github.com/repos/official-stockfish/Stockfish/releases?per_page=20";
/// Digests of executables from releases discovered after this build, written by the installer.
const RECEIPTS: &str = "discovered.json";
const LIMIT: u64 = 160 * 1024 * 1024;
/// A `.tar.gz` holds sources and the wiki next to the executable. Bound what it may inflate to.
const INFLATED_LIMIT: u64 = 1024 * 1024 * 1024;
const API_LIMIT: usize = 4 * 1024 * 1024;
const RECEIPTS_LIMIT: u64 = 1024 * 1024;
const MAX_DISCOVERED: usize = 5;
const DISCOVERY_TTL: Duration = Duration::from_secs(60 * 60);

/// Official release tags are `sf_X` or `sf_X.Y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Version(u32, u32);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let number = |part: &str| {
            let canonical = !part.is_empty()
                && part.len() <= 4
                && part.bytes().all(|b| b.is_ascii_digit())
                && (part == "0" || !part.starts_with('0'));
            canonical.then(|| part.parse().ok()).flatten()
        };
        match text.split_once('.') {
            Some((major, minor)) => Some(Self(number(major)?, number(minor)?)),
            None => Some(Self(number(text)?, 0)),
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Build {
    pub version: String,
    pub id: String,
    pub url: String,
    pub archive_sha256: String,
    /// Absent for a discovered release until it has been installed.
    pub binary_sha256: Option<String>,
    pub member: String,
}

impl Build {
    fn new(version: &str, id: &str, extension: &str, archive: &str, binary: Option<&str>) -> Self {
        Self {
            version: version.into(),
            id: id.into(),
            url: format!("{DOWNLOADS}sf_{version}/stockfish-{id}.{extension}"),
            member: format!("stockfish/stockfish-{id}{}", exe_suffix(id)),
            archive_sha256: archive.into(),
            binary_sha256: binary.map(Into::into),
        }
    }

    fn filename(&self) -> String {
        format!(
            "stockfish-{}-{}{}",
            self.version,
            self.id,
            exe_suffix(&self.id)
        )
    }

    fn extension(&self) -> &str {
        let asset = self.url.rsplit('/').next().unwrap_or_default();
        asset
            .strip_prefix("stockfish-")
            .and_then(|rest| rest.strip_prefix(self.id.as_str()))
            .and_then(|rest| rest.strip_prefix('.'))
            .unwrap_or_default()
    }
}

fn exe_suffix(id: &str) -> &'static str {
    if id.starts_with("windows-") {
        ".exe"
    } else {
        ""
    }
}

fn valid_extension(id: &str, extension: &str) -> bool {
    if id.starts_with("windows-") {
        extension == "zip"
    } else {
        matches!(extension, "tar" | "tar.gz")
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Release {
    pub version: String,
    /// Compiled into this OpenPly build. Otherwise discovered on GitHub after it.
    pub pinned: bool,
    /// Compatible builds, fastest first.
    pub builds: Vec<Build>,
    /// The managed executable of this release, when one is installed.
    pub installed: Option<String>,
}

// Official GitHub release asset digests, each paired with the SHA-256 of the named member
// extracted from that archive: (version, build ID, archive extension, archive, executable).
// Add a row set for each new release; until then, OpenPly discovers it through the API.
#[rustfmt::skip]
const PINS: &[(&str, &str, &str, &str, &str)] = &[
    ("19", "windows-x86-64-universal", "zip", "3c8bf1f9ea66a09350a40df4f632288285ac206d99f33ab5842c408fc30b48a7", "45bc8e4969147db9c2eb533810637994619bff0eacc81ccfd9854394901bcbd0"),
    ("19", "windows-arm64-universal", "zip", "8372ad3f0d7276deb2c70f801f541ec7db463219fc6d9c7592864e542aa4f401", "3b5881df3d6f92817cf6664a6a18a473b50d424c71a1247fe4268090db281413"),
    ("19", "linux-x86-64-universal", "tar.gz", "9defc0d4e55d49c65a6d042f3e571a39fcea499ade6dbe741b53b8c65e03611f", "0f83d24cc46d2c66c60f16001af5444873bc112b7d028594513426894c12da19"),
    ("19", "linux-arm64-universal", "tar.gz", "fe26cfd1d9db4c8af3d21e24d9ff34cacb31c1f940085a7583da11796f2bac01", "bb6599ef38b7a4ae79200a601c40e81a854219a49dba78b1110e7eb4620609bf"),
    ("19", "macos-universal", "tar.gz", "a1f0e3bcc5a6927a11fe6fc8e54a779754645f3c2bae2cf13420fd1957adaa77", "8eed61129d1493c5d1f2fd9323f0c54c47ac49319911fbde18c6b9c87e8b13c5"),
    ("18", "windows-x86-64-avx2", "zip", "6f6c272ebd6ea594377715235c8a7326f75940ef4f4f856f45106028fe6ae900", "c86215fa1977d53b82ed854540a4c7b025be4cd042276c85ba3de53fb9118911"),
    ("18", "windows-x86-64", "zip", "40cc975817e7eee270b03f354810d20956df565420d320f6dd37d454dc81a139", "9bde420202717ce083412027fbfb8c5c935b537591d712be8a8a8bae92f6e8d6"),
    ("18", "ubuntu-x86-64-avx2", "tar", "536c0c2c0cf06450df0bfb5e876ef0d3119950703a8f143627f990c7b5417964", "6b087694916228c905a5e14db74cca8c7e5643602226af1fa5d42353c455b9f9"),
    ("18", "ubuntu-x86-64", "tar", "5c6f38b02a4da5f3ffe763f27da6c3e743eebefd92b50cb3661623b96696adff", "7a44d64fd877ee888a5160349827563444e1935ca6c1095d0f8e0859d57101c7"),
    ("18", "macos-m1-apple-silicon", "tar", "4d77c4aa3ad9bd1ea8111f2ac5a4620fe7ebf998d6893bf828d49ccd579c8cb0", "bc0cac905ecdf2147fe22055c733bcd999b1e3f7c399fbaf7fb9055786563590"),
    ("18", "macos-x86-64", "tar", "e7d7a2bca13915419d41ac6cb8cedb123dd2ba1c39a22c574df7a2aa3f526592", "b272a010918b4580ac671bbdc111320ed85b7679f7522471bccaa5dba0e7ddc4"),
    ("17.1", "windows-x86-64-avx2", "zip", "92a77f8d8116b4331696eeb7b232bd03db30d6641a6ce1be1759478b8931d28b", "5f95eaea0d4eb697381989187ce6eb4d6ad59283c34421765ecc73cdb09ba766"),
    ("17.1", "windows-x86-64", "zip", "8b5c6ebd90684ea0900729d955eb9a426557b5f88fa05772404ac7bbe8e9b5cb", "55aa40c857de30b79dbe4f8e4c335ee2b23815cf2f100a6630d54761fcad3b85"),
    ("17.1", "ubuntu-x86-64-avx2", "tar", "09e953222dbe80aaea5c33dab265413b295cb8376418445c877708c61e31987d", "7fecbc0b26454b62be5e3b237b58dc5666401b56e520aeb1b0bf8f53fa8f2ef3"),
    ("17.1", "ubuntu-x86-64", "tar", "4dafdd04f71e70755a327b5be258937b281e60ba87bc0a5801399908240d4a73", "4e7507c0b1d3a3020e16b212101c0ba8c8cbff5ea87764bd56301c7d53bfa10c"),
    ("17.1", "macos-m1-apple-silicon", "tar", "4e23165eb8f353c221ff7ab6716f0a160c3993dadf90d0c0ad982a7ade4091c9", "9345c44970093cabed9757be86a9ca86809a5b6ca1bdc654cf51a5eed7568858"),
    ("17.1", "macos-x86-64", "tar", "067f100a31d3d6f0e45826e6495513c3e0518044e006caa3477993689049d658", "4167f9489e6d5230723c969a6d29e23c825fd8a1268ce6b32e0d7687d476b22e"),
    ("17", "windows-x86-64-avx2", "zip", "918ef7568b23d5f1a22ec188eefe7a2b19aa2fc81f132bafc60c58669c1b7d12", "0b24c22f7894fa13ab27e32a29763055d0867dfb123d8763579dea5b7a91f419"),
    ("17", "windows-x86-64", "zip", "641719d7b00ceb3b3a8927cb31a251bcd0688ab0f57d2c1df5a18b4b61442024", "5ab5c8095ea3c17cab5d67e1e5a1c6085f75bc46f8f8cd40b334527df6a93e8c"),
    ("17", "ubuntu-x86-64-avx2", "tar", "6c9aaaf4c7db0f6934a5f7c29a06172f9d22c1e6db68dfdf22f69ae60341cdde", "4c22bce76bb3b08b20d761e5c268b802df2d52bdbbd98494d558e880bd6beceb"),
    ("17", "ubuntu-x86-64", "tar", "b2d3984eefddd03fbbc3767d03f28c358970570487d952d698eda670f5016c20", "899cea73e5051510809e75efce1f01af4b8edb1d2dba0f3a4cdc9db344fdbc4c"),
    ("17", "macos-m1-apple-silicon", "tar", "f8d61c4ab49205b9774a08e1ee4ed0bc0df1a1de2382f403dd2525e3f0ec77e4", "e2f919149c9e55f016c9338952fdab947842d6ab437c719b2beed9350e798704"),
    ("17", "macos-x86-64", "tar", "3c1fe600bf53495fcdc86aa6b3d1379437b4eae94ef04eaec2919ec6b65cb2ad", "250ee24c2c1a698cc7463082c48e5b91a87a499086400e65985bb80d6ae312ef"),
    ("16.1", "windows-x86-64-avx2", "zip", "569d3c9db5a949f223f9b28c5c4be949b83aa468e1447cd30f55b0bf65ecdcf9", "ade84959e2e1517ca0bcd596cb6a7dea8ffc22b2341c1f2e4f8f8001e3e4c99f"),
    ("16.1", "windows-x86-64", "zip", "f9a2fa3f7a47b64367927f207e15f0642955da4c36a3f0b04940b93da1a679b5", "e384c82c3b016a29273f927b7b58c2ef5ac90222414d0b6c5c237dd85850baa2"),
    ("16.1", "ubuntu-x86-64-avx2", "tar", "4fc468eb2830db08c7340aa16a9f53f99c1847ddd8083e8c7ae84860fcde6417", "01a8cbe27fabf6aad1c6393d2510982805f682c8c61243cad2e84f51e974505a"),
    ("16.1", "ubuntu-x86-64", "tar", "7103b61fcf796e7121b2b6962a90de423021b90ac6b754765ef1389c5d5402c6", "9a54b1c5925caf5e2bededdf69b6b877d0bf62af491581abb45bb5d4d14a442e"),
    ("16.1", "macos-m1-apple-silicon", "tar", "386a05c06cb837d793c04e5f36e94b39586f5abc291fffe53ac74b16455a2308", "76818cdea969be3aa16aa1b5b51aba687980f2deda78ac37cbfbe677adb2098f"),
    ("16.1", "macos-x86-64", "tar", "c280496904d4513acb7d1aeec19e56584e71a833a9bc3f2d44e803cef3b148be", "ef3de9eda5b5e960b02857676b81e90def4c09d5a534580b59fc886ebc8c7550"),
    ("16", "windows-x86-64-avx2", "zip", "93f7095c3ee370e8d8fc90ba9af995001578f0339ed43cf963b9d5b4246ffd58", "2f6d7e8f3ff3260c68d6f59f7c7c0014ea06dfb55da8de1f577919b4c31b8b44"),
    ("16", "windows-x86-64", "zip", "1a39b928669ee38b68a5a9be8ce0481e2325eaefbca4188af0c3078ba0280a4c", "5568b400df3425718d310050b5b77fcc81d30b82fdf231a90f40b520c74de3bf"),
    ("16", "ubuntu-x86-64-avx2", "tar", "9a461f249ccf64689706782b12e0d00e47cb9474b67ea77f2ba1a66b1e793b17", "8f60a016dc767e0d648a8665b8ede3e6e4d28c086ad90517ad26f55b9960bd84"),
    ("16", "ubuntu-x86-64", "tar", "efca1c60ec11fd9628425f3ee40644ad1618535ddf881c16385a86f7fc9e0983", "4350672d7314ad71965affc31fb46cebfbebfe6288083188b62aa3a79f8b4b23"),
    ("16", "macos-x86-64", "tar", "6a163c4ac6b32c91d56ef424e69b473c27d3ce98675299d1856432a400ec19a6", "01930d03b908f1d28d03c392a496828859c81a10d4099505e148e4e5207422c0"),
];

/// Build IDs this machine can run, fastest first. Stockfish 19 replaced per-CPU builds with
/// universal ones that select the instruction set at startup. Older releases only have the rest.
fn preference(os: &str, arch: &str, avx2: bool) -> Vec<&'static str> {
    let mut ids = Vec::new();
    match (os, arch) {
        ("windows", "x86_64") => {
            ids.push("windows-x86-64-universal");
            if avx2 {
                ids.push("windows-x86-64-avx2");
            }
            ids.push("windows-x86-64");
        }
        ("linux", "x86_64") => {
            ids.push("linux-x86-64-universal");
            if avx2 {
                ids.push("ubuntu-x86-64-avx2");
            }
            ids.push("ubuntu-x86-64");
        }
        ("windows", "aarch64") => ids.push("windows-arm64-universal"),
        ("linux", "aarch64") => ids.push("linux-arm64-universal"),
        ("macos", "aarch64") => ids.extend(["macos-universal", "macos-m1-apple-silicon"]),
        ("macos", "x86_64") => ids.extend(["macos-universal", "macos-x86-64"]),
        _ => {}
    }
    ids
}

fn platform() -> (&'static str, &'static str, bool) {
    #[cfg(target_arch = "x86_64")]
    let avx2 = std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("popcnt");
    #[cfg(not(target_arch = "x86_64"))]
    let avx2 = false;
    (std::env::consts::OS, std::env::consts::ARCH, avx2)
}

fn newest_pinned() -> Version {
    PINS.iter()
        .filter_map(|pin| Version::parse(pin.0))
        .max()
        .unwrap_or(Version(0, 0))
}

/// Compiled releases with a build for this machine, newest first.
fn catalog(os: &str, arch: &str, avx2: bool) -> Vec<Release> {
    let ids = preference(os, arch, avx2);
    let mut versions: Vec<&str> = PINS.iter().map(|pin| pin.0).collect();
    versions.dedup();
    let mut releases: Vec<Release> = versions
        .into_iter()
        .filter_map(|version| {
            let builds: Vec<Build> = ids
                .iter()
                .filter_map(|id| PINS.iter().find(|pin| pin.0 == version && pin.1 == *id))
                .map(|pin| Build::new(pin.0, pin.1, pin.2, pin.3, Some(pin.4)))
                .collect();
            (!builds.is_empty()).then(|| Release {
                version: version.into(),
                pinned: true,
                builds,
                installed: None,
            })
        })
        .collect();
    releases.sort_by_key(|release| std::cmp::Reverse(Version::parse(&release.version)));
    releases
}

fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[derive(Deserialize)]
struct GithubRelease {
    tag_name: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<GithubAsset>,
}

#[derive(Deserialize)]
struct GithubAsset {
    name: String,
    #[serde(default)]
    digest: Option<String>,
    #[serde(default)]
    size: u64,
}

/// Final releases newer than the compiled catalog. Names and digests come from the listing, but
/// the URL is always built from the validated tag and build ID, so only official assets qualify.
fn discovered(listing: &[GithubRelease], ids: &[&str]) -> Vec<Release> {
    let newest = newest_pinned();
    let mut found: Vec<(Version, Release)> = Vec::new();
    for release in listing {
        if release.draft || release.prerelease {
            continue;
        }
        let Some(label) = release.tag_name.strip_prefix("sf_") else {
            continue;
        };
        let Some(version) = Version::parse(label) else {
            continue;
        };
        if version <= newest || found.iter().any(|(known, _)| *known == version) {
            continue;
        }
        let builds: Vec<Build> = ids
            .iter()
            .filter_map(|id| {
                release.assets.iter().find_map(|asset| {
                    let extension = asset
                        .name
                        .strip_prefix("stockfish-")?
                        .strip_prefix(id)?
                        .strip_prefix('.')?;
                    let digest = asset.digest.as_deref()?.strip_prefix("sha256:")?;
                    (valid_extension(id, extension) && asset.size <= LIMIT && is_digest(digest))
                        .then(|| Build::new(label, id, extension, digest, None))
                })
            })
            .collect();
        if !builds.is_empty() {
            found.push((
                version,
                Release {
                    version: label.into(),
                    pinned: false,
                    builds,
                    installed: None,
                },
            ));
        }
    }
    found.sort_by_key(|(version, _)| std::cmp::Reverse(*version));
    found.truncate(MAX_DISCOVERED);
    found.into_iter().map(|(_, release)| release).collect()
}

static DISCOVERED: Mutex<Option<(Instant, Vec<Release>)>> = Mutex::new(None);

// Hide stale discoveries on the next list, but keep the last explicit check's
// digests available to install a build still displayed in an open Settings page.
fn cached_releases(for_install: bool) -> Vec<Release> {
    DISCOVERED
        .lock()
        .ok()
        .and_then(|cache| {
            cache
                .as_ref()
                .filter(|(expires, _)| for_install || *expires > Instant::now())
                .map(|(_, releases)| releases.clone())
        })
        .unwrap_or_default()
}

async fn fetch_listing() -> Result<Vec<GithubRelease>, AppError> {
    if cfg!(test) {
        return Err(AppError::Engine("tests never contact GitHub".into()));
    }
    let mut response = Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(20))
        .redirect(redirect::Policy::none())
        .user_agent(concat!("OpenPly/", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(download_error)?
        .get(RELEASES_API)
        .header(header::ACCEPT, "application/vnd.github+json")
        .header("X-GitHub-Api-Version", "2022-11-28")
        .send()
        .await
        .map_err(download_error)?;
    if response.status() != reqwest::StatusCode::OK {
        return Err(AppError::Engine(format!(
            "GitHub release listing failed: {}",
            response.status()
        )));
    }
    let mut body = Vec::new();
    while let Some(bytes) = response.chunk().await.map_err(download_error)? {
        if body.len() + bytes.len() > API_LIMIT {
            return Err(AppError::Engine(
                "GitHub release listing is too large".into(),
            ));
        }
        body.extend_from_slice(&bytes);
    }
    serde_json::from_slice(&body).map_err(|e| AppError::Engine(e.to_string()))
}

/// What the installer recorded for an executable from a discovered release.
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Receipt {
    version: String,
    id: String,
    extension: String,
    archive_sha256: String,
    binary_sha256: String,
}

impl Receipt {
    /// Only for releases newer than the compiled catalog and builds this machine would pick.
    fn build(&self, ids: &[&str]) -> Option<Build> {
        let newer = Version::parse(&self.version).is_some_and(|v| v > newest_pinned());
        (newer
            && ids.contains(&self.id.as_str())
            && valid_extension(&self.id, &self.extension)
            && is_digest(&self.archive_sha256)
            && is_digest(&self.binary_sha256))
        .then(|| {
            Build::new(
                &self.version,
                &self.id,
                &self.extension,
                &self.archive_sha256,
                Some(&self.binary_sha256),
            )
        })
    }
}

fn read_receipts(managed: &Path) -> BTreeMap<String, Receipt> {
    let path = managed.join(RECEIPTS);
    let Ok(metadata) = fs::symlink_metadata(&path) else {
        return BTreeMap::new();
    };
    if !metadata.is_file() || metadata.len() > RECEIPTS_LIMIT {
        return BTreeMap::new();
    }
    fs::read(&path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn write_receipt(managed: &Path, filename: &str, receipt: Receipt) -> Result<(), AppError> {
    let mut receipts = read_receipts(managed);
    receipts.insert(filename.into(), receipt);
    let json = serde_json::to_vec_pretty(&receipts).map_err(|e| AppError::Engine(e.to_string()))?;
    let mut file = tempfile::NamedTempFile::new_in(managed)?;
    io::Write::write_all(&mut file, &json)?;
    file.as_file().sync_all()?;
    file.persist(managed.join(RECEIPTS))
        .map_err(|e| AppError::Engine(e.to_string()))?;
    Ok(())
}

/// Builds from receipts, so discovered releases stay listed and switchable while offline.
fn receipt_releases(managed: &Path, ids: &[&str]) -> Vec<Release> {
    let mut releases: Vec<Release> = Vec::new();
    for receipt in read_receipts(managed).values() {
        let Some(build) = receipt.build(ids) else {
            continue;
        };
        match releases.iter_mut().find(|r| r.version == build.version) {
            Some(release) => release.builds.push(build),
            None => releases.push(Release {
                version: build.version.clone(),
                pinned: false,
                builds: vec![build],
                installed: None,
            }),
        }
    }
    releases
}

fn is_regular_file(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|metadata| metadata.is_file())
}

/// Every release this machine can install, newest first, with what is already installed.
pub async fn releases(data: &Path, check: bool) -> Result<Vec<Release>, AppError> {
    let (os, arch, avx2) = platform();
    let ids = preference(os, arch, avx2);
    let managed = data.canonicalize().ok().map(|data| data.join(DIRECTORY));
    let mut all = if check {
        let found = discovered(&fetch_listing().await?, &ids);
        if let Ok(mut cache) = DISCOVERED.lock() {
            *cache = Some((Instant::now() + DISCOVERY_TTL, found.clone()));
        }
        found
    } else {
        cached_releases(false)
    };
    if let Some(managed) = &managed {
        for offline in receipt_releases(managed, &ids) {
            if !all.iter().any(|r| r.version == offline.version) {
                all.push(offline);
            }
        }
    }
    all.sort_by_key(|release| std::cmp::Reverse(Version::parse(&release.version)));
    all.extend(catalog(os, arch, avx2));
    if let Some(managed) = &managed {
        for release in &mut all {
            release.installed = release
                .builds
                .iter()
                .map(|build| managed.join(build.filename()))
                .find(|path| is_regular_file(path))
                .map(|path| path.to_string_lossy().into_owned());
        }
    }
    Ok(all)
}

#[derive(Clone, Serialize)]
pub struct Progress {
    phase: &'static str,
    downloaded: u64,
    total: Option<u64>,
}

fn sha256(path: &Path) -> Result<String, AppError> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err(AppError::Engine("Invalid Stockfish file or size".into()));
    }
    let mut digest = Sha256::new();
    let mut buffer = vec![0; 64 * 1024];
    loop {
        match file.read(&mut buffer) {
            Ok(0) => break,
            Ok(read) => digest.update(&buffer[..read]),
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(hex(&digest.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn verify(path: &Path, expected: &str) -> Result<(), AppError> {
    if sha256(path)? != expected {
        return Err(AppError::Engine(
            "Stockfish SHA-256 checksum mismatch".into(),
        ));
    }
    Ok(())
}

pub fn verify_managed(path: &Path) -> Result<(), AppError> {
    let unknown = || AppError::Invalid("Unknown build in OpenPly's data folder".into());
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or_else(unknown)?;
    let (os, arch, avx2) = platform();
    let pinned = catalog(os, arch, avx2)
        .into_iter()
        .flat_map(|release| release.builds)
        .find(|build| build.filename() == name);
    let build = match pinned {
        Some(build) => build,
        None => {
            let managed = path.parent().ok_or_else(unknown)?;
            read_receipts(managed)
                .remove(name)
                .and_then(|receipt| receipt.build(&preference(os, arch, avx2)))
                .filter(|build| build.filename() == name)
                .ok_or_else(unknown)?
        }
    };
    verify(path, build.binary_sha256.as_deref().ok_or_else(unknown)?)
}

fn trusted_host(url: &Url, host: &str) -> bool {
    url.scheme() == "https"
        && url.host_str() == Some(host)
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
}

fn client() -> Result<Client, AppError> {
    Client::builder()
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(300))
        .redirect(redirect::Policy::custom(|attempt| {
            if attempt.previous().len() == 1
                && trusted_host(attempt.url(), "release-assets.githubusercontent.com")
            {
                attempt.follow()
            } else {
                attempt.error("Unexpected Stockfish release redirect")
            }
        }))
        .build()
        .map_err(download_error)
}

fn download_error(error: reqwest::Error) -> AppError {
    AppError::Engine(format!(
        "Stockfish download failed: {}",
        error.without_url()
    ))
}

/// Resolve a version and build ID chosen in the webview against what OpenPly would offer.
fn find(data: &Path, version: &str, id: &str) -> Result<Build, AppError> {
    let unsupported = || AppError::Invalid("Unsupported Stockfish build".into());
    let parsed = Version::parse(version).ok_or_else(unsupported)?;
    let (os, arch, avx2) = platform();
    let ids = preference(os, arch, avx2);
    let releases = if parsed <= newest_pinned() {
        catalog(os, arch, avx2)
    } else {
        // An installed build keeps the executable digest recorded when it was installed.
        let mut releases = data
            .canonicalize()
            .map(|data| receipt_releases(&data.join(DIRECTORY), &ids))
            .unwrap_or_default();
        releases.extend(cached_releases(true));
        releases
    };
    releases
        .into_iter()
        .filter(|release| release.version == version)
        .flat_map(|release| release.builds)
        .find(|build| build.id == id)
        .ok_or_else(unsupported)
}

/// Install a release, or switch to it without a download when it is already installed.
pub async fn install(
    data: &Path,
    version: &str,
    id: &str,
    report: impl Fn(Progress),
) -> Result<Candidate, AppError> {
    let build = find(data, version, id)?;
    if let Some(candidate) = reuse(data, &build, &report).await? {
        return Ok(candidate);
    }
    let url = Url::parse(&build.url).map_err(|e| AppError::Engine(e.to_string()))?;
    if !trusted_host(&url, "github.com") || !build.url.starts_with(DOWNLOADS) {
        return Err(AppError::Engine("Invalid Stockfish source".into()));
    }
    let response = client()?.get(url).send().await.map_err(download_error)?;
    install_response(data, build, response, report).await
}

fn managed_directory(data: &Path) -> Result<PathBuf, AppError> {
    let destination = data.join(DIRECTORY);
    fs::create_dir_all(&destination)?;
    if destination.canonicalize()? != destination
        || fs::symlink_metadata(&destination)?.is_symlink()
    {
        return Err(AppError::Engine("Invalid managed engine directory".into()));
    }
    Ok(destination)
}

/// An installed executable that still verifies is probed and reused. Anything else is replaced.
async fn reuse(
    data: &Path,
    build: &Build,
    report: &impl Fn(Progress),
) -> Result<Option<Candidate>, AppError> {
    let path = data.canonicalize()?.join(DIRECTORY).join(build.filename());
    if !is_regular_file(&path) {
        return Ok(None);
    }
    report(Progress {
        phase: "verifying",
        downloaded: 0,
        total: None,
    });
    let checked = path.clone();
    let verified = tokio::task::spawn_blocking(move || verify_managed(&checked))
        .await
        .map_err(|e| AppError::Engine(e.to_string()))?;
    if let Err(error) = verified {
        tracing::warn!(%error, "replacing an installed Stockfish that no longer verifies");
        return Ok(None);
    }
    report(Progress {
        phase: "probing",
        downloaded: 0,
        total: None,
    });
    let name = engine_path::probe(&path).await?;
    Ok(Some(Candidate { path, name }))
}

async fn install_response(
    data: &Path,
    build: Build,
    mut response: Response,
    report: impl Fn(Progress),
) -> Result<Candidate, AppError> {
    if response.status() != reqwest::StatusCode::OK {
        return Err(AppError::Engine(format!(
            "Stockfish download failed: {}",
            response.status()
        )));
    }
    let data = data.canonicalize()?;
    // Keep unverified data outside the allowlist but on the same filesystem for rename.
    let mut staging = tempfile::Builder::new();
    staging.prefix(".stockfish-");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        staging.permissions(fs::Permissions::from_mode(0o700));
    }
    let staging = staging.tempdir_in(&data)?;
    let archive = staging.path().join("download");
    let filename = build.filename();
    let staged = staging.path().join(&filename);
    let total = response.content_length();
    let mut downloaded = 0;
    let mut next = 0;
    let mut file = tokio::io::BufWriter::with_capacity(
        256 * 1024,
        tokio::fs::File::create_new(&archive).await?,
    );
    while let Some(bytes) = response.chunk().await.map_err(download_error)? {
        downloaded += bytes.len() as u64;
        if downloaded > LIMIT || total.is_some_and(|n| n > LIMIT) {
            return Err(AppError::Engine("Stockfish download is too large".into()));
        }
        file.write_all(&bytes).await?;
        if downloaded >= next || Some(downloaded) == total {
            report(Progress {
                phase: "downloading",
                downloaded,
                total,
            });
            next = downloaded + 1024 * 1024;
        }
    }
    file.flush().await?;
    drop(file);
    report(Progress {
        phase: "verifying",
        downloaded,
        total,
    });
    let binary = staged.clone();
    let checked = build.clone();
    let binary_sha256 = tokio::task::spawn_blocking(move || {
        verify(&archive, &checked.archive_sha256)?;
        extract(&archive, &binary, &checked)?;
        match &checked.binary_sha256 {
            Some(expected) => verify(&binary, expected).map(|()| expected.clone()),
            None => sha256(&binary),
        }
    })
    .await
    .map_err(|e| AppError::Engine(e.to_string()))??;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o700))?;
    }
    report(Progress {
        phase: "probing",
        downloaded,
        total,
    });
    let name = engine_path::probe(&staged).await?;
    let destination = managed_directory(&data)?;
    if build.binary_sha256.is_none() {
        write_receipt(
            &destination,
            &filename,
            Receipt {
                version: build.version.clone(),
                id: build.id.clone(),
                extension: build.extension().into(),
                archive_sha256: build.archive_sha256.clone(),
                binary_sha256,
            },
        )?;
    }
    let path = destination.join(filename);
    fs::rename(staged, &path)?;
    Ok(Candidate { path, name })
}

fn unsafe_entry() -> AppError {
    AppError::Engine("Unsafe or unexpected Stockfish archive entry".into())
}

fn check_name(name: &[u8]) -> Result<(), AppError> {
    if name.starts_with(b"/")
        || name.contains(&b'\\')
        || name.contains(&b':')
        || name.contains(&0)
        || name.split(|b| *b == b'/').any(|part| part == b"..")
    {
        return Err(unsafe_entry());
    }
    Ok(())
}

// Never unpack an archive tree or use an entry name as an output path. Ignore source
// files, permissions and other metadata. Only copy one bounded regular file.
fn extract(archive: &Path, binary: &Path, build: &Build) -> Result<(), AppError> {
    let input = BufReader::new(File::open(archive)?);
    let mut found = false;
    let mut copy = |entry: &mut dyn Read| -> Result<(), AppError> {
        if found {
            return Err(unsafe_entry());
        }
        found = true;
        let mut file = File::create_new(binary)?;
        if io::copy(&mut entry.take(LIMIT + 1), &mut file)? > LIMIT {
            return Err(unsafe_entry());
        }
        file.sync_all()?;
        Ok(())
    };
    match build.extension() {
        "zip" => {
            let mut zip = zip::ZipArchive::new(input).map_err(|_| unsafe_entry())?;
            for index in 0..zip.len() {
                let mut entry = zip.by_index(index).map_err(|_| unsafe_entry())?;
                check_name(entry.name_raw())?;
                if entry.name_raw() == build.member.as_bytes() {
                    if !entry.is_file() || entry.is_symlink() {
                        return Err(unsafe_entry());
                    }
                    copy(&mut entry)?;
                }
            }
        }
        "tar" => copy_tar_member(input, build, &mut copy)?,
        "tar.gz" => copy_tar_member(
            flate2::read::GzDecoder::new(input).take(INFLATED_LIMIT),
            build,
            &mut copy,
        )?,
        _ => return Err(unsafe_entry()),
    }
    if !found {
        return Err(unsafe_entry());
    }
    Ok(())
}

fn copy_tar_member(
    input: impl Read,
    build: &Build,
    copy: &mut dyn FnMut(&mut dyn Read) -> Result<(), AppError>,
) -> Result<(), AppError> {
    for entry in tar::Archive::new(input).entries()? {
        let mut entry = entry?;
        check_name(&entry.path_bytes())?;
        if entry.path_bytes().as_ref() == build.member.as_bytes() {
            if !entry.header().entry_type().is_file() {
                return Err(unsafe_entry());
            }
            copy(&mut entry)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    const PLATFORMS: [(&str, &str); 6] = [
        ("windows", "x86_64"),
        ("linux", "x86_64"),
        ("windows", "aarch64"),
        ("linux", "aarch64"),
        ("macos", "aarch64"),
        ("macos", "x86_64"),
    ];

    fn versions(releases: &[Release]) -> Vec<&str> {
        releases.iter().map(|r| r.version.as_str()).collect()
    }

    fn pinned(version: &str, os: &str, avx2: bool) -> Build {
        catalog(os, "x86_64", avx2)
            .into_iter()
            .find(|release| release.version == version)
            .unwrap()
            .builds
            .remove(0)
    }

    #[tokio::test]
    async fn automatic_lists_and_install_lookup_are_offline() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        assert!(releases(data, true).await.is_err()); // fetch_listing refuses network in tests
        let local = releases(data, false).await.unwrap();
        let Some(build) = local.first().and_then(|r| r.builds.first()) else {
            return;
        };
        let id = &build.id;
        let digest = "a".repeat(64);
        let listing = listing(serde_json::json!([{
            "tag_name": "sf_19.1", "assets": [{
                "name": format!("stockfish-{id}.{}", build.extension()),
                "digest": format!("sha256:{digest}"), "size": 1
            }]
        }]));
        let found = discovered(&listing, &[id]);
        *DISCOVERED.lock().unwrap() = Some((Instant::now() + DISCOVERY_TTL, found));
        let listed = releases(data, false).await.unwrap();
        let found = find(data, "19.1", id);
        DISCOVERED.lock().unwrap().as_mut().unwrap().0 = Instant::now();
        assert_eq!(listed[0].version, "19.1");
        assert_eq!(found.unwrap().archive_sha256, digest);
        assert!(cached_releases(false).is_empty());
        assert_eq!(find(data, "19.1", id).unwrap().archive_sha256, digest);
        *DISCOVERED.lock().unwrap() = None;
        assert!(find(data, "19.1", id).is_err());
    }

    #[test]
    fn versions_parse_and_order_like_release_tags() {
        assert!(Version::parse("19") > Version::parse("18"));
        assert!(Version::parse("17.1") > Version::parse("17"));
        assert!(Version::parse("20") > Version::parse("19.10"));
        assert!(Version::parse("100") > Version::parse("99"));
        for bad in [
            "", "dev", "19-rc1", "1.2.3", "019", "19.", ".1", "+1", "99999",
        ] {
            assert_eq!(Version::parse(bad), None, "{bad}");
        }
        assert_eq!(newest_pinned(), Version(19, 0));
    }

    #[test]
    fn only_compatible_official_assets_are_offered() {
        for os in ["windows", "linux"] {
            let fast = catalog(os, "x86_64", true);
            assert_eq!(versions(&fast), ["19", "18", "17.1", "17", "16.1", "16"]);
            assert_eq!(fast[0].builds.len(), 1);
            assert!(fast[0].builds[0].id.ends_with("-x86-64-universal"));
            for release in &fast[1..] {
                assert_eq!(release.builds.len(), 2);
                assert!(release.builds[0].id.ends_with("-avx2"));
            }
            for release in catalog(os, "x86_64", false) {
                assert_eq!(release.builds.len(), 1);
                assert!(!release.builds[0].id.ends_with("-avx2"));
            }
            let arm = catalog(os, "aarch64", false);
            assert_eq!(versions(&arm), ["19"]);
            assert!(arm[0].builds[0].id.ends_with("-arm64-universal"));
        }
        let apple = catalog("macos", "aarch64", false);
        assert_eq!(versions(&apple), ["19", "18", "17.1", "17", "16.1"]);
        assert_eq!(apple[0].builds[0].id, "macos-universal");
        assert_eq!(apple[1].builds[0].id, "macos-m1-apple-silicon");
        assert_eq!(catalog("macos", "x86_64", false).len(), 6);
        assert!(catalog("freebsd", "x86_64", true).is_empty());

        let mut seen = std::collections::BTreeSet::new();
        for pin in PINS {
            assert!(seen.insert((pin.0, pin.1)), "duplicate pin {pin:?}");
            assert!(Version::parse(pin.0).is_some());
            assert!(valid_extension(pin.1, pin.2), "{pin:?}");
            assert!(is_digest(pin.3) && is_digest(pin.4), "{pin:?}");
            assert!(
                PLATFORMS
                    .iter()
                    .any(|(os, arch)| preference(os, arch, true).contains(&pin.1)),
                "{pin:?} is never offered"
            );
        }
        for (os, arch) in PLATFORMS {
            for b in catalog(os, arch, true).into_iter().flat_map(|r| r.builds) {
                let url = Url::parse(&b.url).unwrap();
                assert!(trusted_host(&url, "github.com"));
                assert!(b.url.starts_with(&format!("{DOWNLOADS}sf_{}/", b.version)));
                assert!(b.member.starts_with("stockfish/stockfish-"));
                assert_eq!(b.member.ends_with(".exe"), os == "windows");
                assert!(valid_extension(&b.id, b.extension()));
                assert!(
                    b.filename()
                        .starts_with(&format!("stockfish-{}-", b.version))
                );
            }
        }
        // Executables installed by OpenPly 0.2 keep their names and stay valid.
        assert_eq!(
            pinned("18", "linux", true).filename(),
            "stockfish-18-ubuntu-x86-64-avx2"
        );
        for url in [
            "http://github.com",
            "https://github.com.invalid",
            "https://github.com:8443",
            "https://user@github.com",
        ] {
            assert!(!trusted_host(&Url::parse(url).unwrap(), "github.com"));
        }
    }

    fn listing(value: serde_json::Value) -> Vec<GithubRelease> {
        serde_json::from_value(value).unwrap()
    }

    #[test]
    fn later_releases_are_discovered_with_github_digests() {
        let digest = |c: char| format!("sha256:{}", c.to_string().repeat(64));
        let releases = listing(serde_json::json!([
            { "tag_name": "sf_21", "prerelease": true, "assets": [
                { "name": "stockfish-linux-x86-64-universal.tar.gz", "digest": digest('1'), "size": 1 }] },
            { "tag_name": "sf_20.1", "draft": true, "assets": [
                { "name": "stockfish-linux-x86-64-universal.tar.gz", "digest": digest('2'), "size": 1 }] },
            { "tag_name": "sf_20", "assets": [
                { "name": "stockfish-linux-x86-64-universal.tar.gz", "digest": digest('a'), "size": 1 },
                { "name": "stockfish-linux-x86-64-universal.zip", "digest": digest('b'), "size": 1 },
                { "name": "stockfish-windows-x86-64-universal.zip", "digest": digest('c'), "size": 1 },
                { "name": "stockfish-macos-universal.tar.gz", "size": 1 }] },
            { "tag_name": "sf_20.2", "assets": [
                { "name": "stockfish-ubuntu-x86-64-avx2.tar", "digest": digest('d'), "size": 1 },
                { "name": "stockfish-ubuntu-x86-64.tar", "digest": "sha256:ABC", "size": 1 },
                { "name": "stockfish-ubuntu-x86-64-avx512.tar", "digest": digest('e'), "size": 1 }] },
            { "tag_name": "sf_22", "assets": [
                { "name": "stockfish-linux-x86-64-universal.tar.gz", "digest": digest('f'), "size": LIMIT + 1 },
                { "name": "stockfish-linux-x86-64-universal/../x.tar.gz", "digest": digest('f'), "size": 1 }] },
            { "tag_name": "sf_19", "assets": [
                { "name": "stockfish-linux-x86-64-universal.tar.gz", "digest": digest('9'), "size": 1 }] },
            { "tag_name": "sf_../20", "assets": [] },
            { "tag_name": "stockfish-dev-20261201", "assets": [] },
        ]));
        let found = discovered(&releases, &preference("linux", "x86_64", true));
        assert_eq!(versions(&found), ["20.2", "20"]);
        assert!(found.iter().all(|r| !r.pinned));
        let newer_names = &found[1].builds;
        assert_eq!(newer_names.len(), 1);
        assert_eq!(
            newer_names[0].url,
            format!("{DOWNLOADS}sf_20/stockfish-linux-x86-64-universal.tar.gz")
        );
        assert_eq!(newer_names[0].archive_sha256, "a".repeat(64));
        assert_eq!(newer_names[0].binary_sha256, None);
        assert_eq!(
            newer_names[0].filename(),
            "stockfish-20-linux-x86-64-universal"
        );
        // A release that keeps the older naming still offers its fastest build.
        let older_names = &found[0].builds;
        assert_eq!(older_names.len(), 1);
        assert_eq!(older_names[0].id, "ubuntu-x86-64-avx2");
        assert_eq!(older_names[0].extension(), "tar");

        let windows = discovered(&releases, &preference("windows", "x86_64", false));
        assert_eq!(versions(&windows), ["20"]);
        assert_eq!(
            windows[0].builds[0].member,
            "stockfish/stockfish-windows-x86-64-universal.exe"
        );
        assert!(discovered(&releases, &preference("macos", "aarch64", false)).is_empty());
    }

    /// Optional offline release check, also useful when adding a release to the catalog.
    /// Point `OPENPLY_STOCKFISH_ARCHIVES` at a folder of `sf_<version>/<asset>` downloads.
    #[tokio::test]
    async fn local_release_archives_match_the_pinned_executables() {
        let Some(root) = std::env::var_os("OPENPLY_STOCKFISH_ARCHIVES") else {
            return;
        };
        let (os, arch, avx2) = platform();
        let compatible = catalog(os, arch, avx2);
        let mut checked = 0;
        for (os, arch) in PLATFORMS {
            for b in catalog(os, arch, true).into_iter().flat_map(|r| r.builds) {
                let archive = Path::new(&root).join(b.url.strip_prefix(DOWNLOADS).unwrap());
                if !archive.exists() {
                    continue;
                }
                checked += 1;
                verify(&archive, &b.archive_sha256).unwrap();
                let data = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
                let managed = data.path().join(DIRECTORY);
                fs::create_dir_all(&managed).unwrap();
                let binary = managed.join(b.filename());
                if binary.exists() {
                    continue;
                }
                extract(&archive, &binary, &b).unwrap();
                verify(&binary, b.binary_sha256.as_deref().unwrap()).unwrap();
                if compatible
                    .iter()
                    .flat_map(|r| &r.builds)
                    .any(|c| c.filename() == b.filename())
                {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
                    }
                    engine_path::check_path(&binary, data.path()).unwrap();
                    let name = engine_path::probe(&binary).await.unwrap();
                    assert!(
                        name.starts_with(&format!("Stockfish {}", b.version)),
                        "{name}"
                    );
                    fs::write(&binary, b"tampered").unwrap();
                    assert!(engine_path::check_path(&binary, data.path()).is_err());
                }
            }
        }
        assert!(checked > 0, "no pinned archives found");
    }

    fn zip_fixture(name: &str, data: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
        zip.finish().unwrap().into_inner()
    }

    fn tar_fixture(name: &str, kind: tar::EntryType, data: &[u8]) -> Vec<u8> {
        let mut tar = tar::Builder::new(Vec::new());
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(kind);
        header.set_size(data.len() as u64);
        tar.append_data(&mut header, name, data).unwrap();
        tar.into_inner().unwrap()
    }

    fn gzip(bytes: &[u8]) -> Vec<u8> {
        let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        encoder.write_all(bytes).unwrap();
        encoder.finish().unwrap()
    }

    // Only the Unix-only release test uses it; without the cfg, Windows fails on dead code.
    #[cfg(unix)]
    fn archive_fixture(build: &Build, data: &[u8]) -> Vec<u8> {
        match build.extension() {
            "zip" => zip_fixture(&build.member, data),
            "tar" => tar_fixture(&build.member, tar::EntryType::Regular, data),
            "tar.gz" => gzip(&tar_fixture(&build.member, tar::EntryType::Regular, data)),
            other => panic!("unexpected extension {other}"),
        }
    }

    #[test]
    fn zip_slip_and_wrong_members_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        let binary = dir.path().join("binary");
        let mut build = pinned("18", "windows", false);
        for bad in [
            "../escape",
            "/absolute",
            "stockfish/../escape",
            r"..\escape",
            "C:/escape",
        ] {
            // Even if a malicious name was mistakenly pinned, do not extract it.
            build.member = bad.into();
            fs::write(&archive, zip_fixture(bad, b"MZ")).unwrap();
            assert!(extract(&archive, &binary, &build).is_err());
            assert!(!binary.exists());
        }
        build.member = "stockfish/a.exe".into();
        fs::write(&archive, zip_fixture("stockfish/b.exe", b"MZ")).unwrap();
        assert!(extract(&archive, &binary, &build).is_err());
        fs::write(&archive, zip_fixture(&build.member, b"MZ")).unwrap();
        extract(&archive, &binary, &build).unwrap();
        assert_eq!(fs::read(binary).unwrap(), b"MZ");
    }

    #[test]
    fn tar_and_tar_gz_only_copy_regular_members() {
        for build in [pinned("18", "linux", false), pinned("19", "linux", false)] {
            let compressed = build.extension() == "tar.gz";
            let dir = tempfile::tempdir().unwrap();
            let archive = dir.path().join("archive");
            let binary = dir.path().join("binary");
            for kind in [
                tar::EntryType::Symlink,
                tar::EntryType::Link,
                tar::EntryType::Regular,
            ] {
                let tar = tar_fixture(&build.member, kind, b"ELF");
                fs::write(&archive, if compressed { gzip(&tar) } else { tar }).unwrap();
                assert_eq!(extract(&archive, &binary, &build).is_ok(), kind.is_file());
            }
            assert_eq!(fs::read(&binary).unwrap(), b"ELF");
            // A plain tar is not accepted where a compressed one is pinned, nor the reverse.
            fs::remove_file(&binary).unwrap();
            let tar = tar_fixture(&build.member, tar::EntryType::Regular, b"ELF");
            fs::write(&archive, if compressed { tar } else { gzip(&tar) }).unwrap();
            assert!(extract(&archive, &binary, &build).is_err());
        }
    }

    fn receipt_for(version: &str, id: &str, binary: &[u8]) -> Receipt {
        Receipt {
            version: version.into(),
            id: id.into(),
            extension: if id.starts_with("windows-") {
                "zip"
            } else {
                "tar.gz"
            }
            .into(),
            archive_sha256: "a".repeat(64),
            binary_sha256: hex(&Sha256::digest(binary)),
        }
    }

    #[test]
    fn a_receipt_never_vouches_for_a_pinned_release() {
        let dir = tempfile::tempdir().unwrap();
        let managed = dir.path().join(DIRECTORY);
        fs::create_dir(&managed).unwrap();
        let (os, arch, avx2) = platform();
        let Some(build) = catalog(os, arch, avx2)
            .into_iter()
            .flat_map(|r| r.builds)
            .next()
        else {
            return;
        };
        let path = managed.join(build.filename());
        fs::write(&path, b"tampered").unwrap();
        let forged = receipt_for(&build.version, &build.id, b"tampered");
        write_receipt(&managed, &build.filename(), forged.clone()).unwrap();
        let error = engine_path::check_path(&path, dir.path()).unwrap_err();
        assert!(error.to_string().contains("SHA-256"));
        // Nor for an unpinned build of a pinned version.
        let other = format!("stockfish-{}-other", build.version);
        fs::write(managed.join(&other), b"tampered").unwrap();
        write_receipt(&managed, &other, forged).unwrap();
        assert!(verify_managed(&managed.join(&other)).is_err());
        assert!(verify_managed(&managed.join("unknown")).is_err());
        assert!(receipt_releases(&managed, &preference(os, arch, avx2)).is_empty());
    }

    #[test]
    fn a_receipt_vouches_only_for_the_recorded_discovered_executable() {
        let dir = tempfile::tempdir().unwrap();
        let managed = dir.path().join(DIRECTORY);
        fs::create_dir(&managed).unwrap();
        let (os, arch, avx2) = platform();
        let ids = preference(os, arch, avx2);
        let Some(id) = ids.first() else {
            return;
        };
        let receipt = receipt_for("20", id, b"engine");
        let build = receipt.build(&ids).unwrap();
        let path = managed.join(build.filename());
        fs::write(&path, b"engine").unwrap();
        assert!(verify_managed(&path).is_err(), "no receipt yet");
        write_receipt(&managed, &build.filename(), receipt.clone()).unwrap();
        verify_managed(&path).unwrap();
        let listed = receipt_releases(&managed, &ids);
        assert_eq!(versions(&listed), ["20"]);
        assert_eq!(listed[0].builds[0].url, build.url);
        fs::write(&path, b"tampered").unwrap();
        assert!(
            verify_managed(&path)
                .unwrap_err()
                .to_string()
                .contains("SHA-256")
        );

        // A receipt filed under another name, or for a build this machine never picks, is ignored.
        let renamed = managed.join("stockfish-21-renamed");
        fs::write(&renamed, b"engine").unwrap();
        write_receipt(&managed, "stockfish-21-renamed", receipt).unwrap();
        assert!(verify_managed(&renamed).is_err());
        let foreign = receipt_for("20", "windows-x86-64-avx512", b"engine");
        assert!(foreign.build(&ids).is_none());
        fs::write(managed.join(RECEIPTS), b"{ not json").unwrap();
        assert!(receipt_releases(&managed, &ids).is_empty());
        assert!(verify_managed(&path).is_err());
    }

    // Only the transport is substituted. Neither DNS, proxies nor GitHub participate in tests.
    #[cfg(unix)]
    async fn local_response(bytes: Vec<u8>) -> Response {
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = server.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut client, _) = server.accept().unwrap();
            let mut request = [0; 4096];
            assert!(client.read(&mut request).unwrap() > 0);
            write!(
                client,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                bytes.len()
            )
            .unwrap();
            client.write_all(&bytes).unwrap();
        });
        Client::builder()
            .no_proxy()
            .redirect(redirect::Policy::none())
            .build()
            .unwrap()
            .get(format!("http://{address}/release"))
            .send()
            .await
            .unwrap()
    }

    #[cfg(unix)]
    fn fixture(bytes: &[u8]) -> (Build, Vec<u8>) {
        let mut b = pinned("18", "windows", false);
        let archive = zip_fixture(&b.member, bytes);
        b.archive_sha256 = hex(&Sha256::digest(&archive));
        b.binary_sha256 = Some(hex(&Sha256::digest(bytes)));
        (b, archive)
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn only_a_verified_uci_engine_replaces_the_previous_file() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let engine = fs::read(engine_path::tests::fake_engine(data)).unwrap();
        let (build, archive) = fixture(&engine);
        let managed = data.join(DIRECTORY);
        fs::create_dir(&managed).unwrap();
        let old = managed.join(build.filename());
        fs::write(&old, b"previous").unwrap();

        for archive_mismatch in [true, false] {
            let mut bad = build.clone();
            if archive_mismatch {
                bad.archive_sha256.clear();
            } else {
                bad.binary_sha256 = Some(String::new());
            }
            let error =
                install_response(data, bad, local_response(archive.clone()).await, |event| {
                    assert_ne!(event.phase, "probing");
                })
                .await
                .unwrap_err();
            assert!(error.to_string().contains("SHA-256"));
            assert_eq!(fs::read(&old).unwrap(), b"previous");
        }
        let (invalid, bytes) = fixture(b"#!/bin/sh\nexit 1\n");
        let error = install_response(data, invalid, local_response(bytes).await, |_| {})
            .await
            .unwrap_err();
        assert!(error.to_string().contains("UCI"));
        assert_eq!(fs::read(&old).unwrap(), b"previous");

        let phases = std::cell::RefCell::new(Vec::new());
        let installed = install_response(data, build, local_response(archive).await, |event| {
            assert_eq!(fs::read(&old).unwrap(), b"previous");
            phases.borrow_mut().push(event.phase);
        })
        .await
        .unwrap();
        assert_eq!(installed.name, "Fake Engine");
        assert_eq!(installed.path, old.canonicalize().unwrap());
        assert_eq!(fs::read(old).unwrap(), engine);
        assert_eq!(fs::read_dir(managed).unwrap().count(), 1);
        assert_eq!(fs::read_dir(data).unwrap().count(), 2);
        let mut phases = phases.into_inner();
        phases.dedup();
        assert_eq!(phases, ["downloading", "verifying", "probing"]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn a_discovered_release_is_recorded_and_then_switched_to_offline() {
        let dir = tempfile::tempdir().unwrap();
        let data = dir.path();
        let engine = fs::read(engine_path::tests::fake_engine(data)).unwrap();
        let (os, arch, avx2) = platform();
        let ids = preference(os, arch, avx2);
        let Some(id) = ids.first() else {
            return;
        };
        let extension = if id.starts_with("windows-") {
            "zip"
        } else {
            "tar.gz"
        };
        let mut build = Build::new("20", id, extension, "", None);
        let archive = archive_fixture(&build, &engine);
        build.archive_sha256 = hex(&Sha256::digest(&archive));

        let mut corrupt = build.clone();
        corrupt.archive_sha256 = "0".repeat(64);
        assert!(
            install_response(data, corrupt, local_response(archive.clone()).await, |_| {})
                .await
                .is_err()
        );
        assert!(!data.join(DIRECTORY).join(RECEIPTS).exists());

        let installed =
            install_response(data, build.clone(), local_response(archive).await, |_| {})
                .await
                .unwrap();
        let managed = data.canonicalize().unwrap().join(DIRECTORY);
        let receipts = read_receipts(&managed);
        let receipt = &receipts[&build.filename()];
        assert_eq!(receipt.binary_sha256, hex(&Sha256::digest(&engine)));
        assert_eq!(receipt.archive_sha256, build.archive_sha256);
        engine_path::check_path(&installed.path, data).unwrap();

        // Switching back needs neither GitHub nor a download.
        let found = find(data, "20", id).unwrap();
        assert_eq!(
            found.binary_sha256.as_deref(),
            Some(receipt.binary_sha256.as_str())
        );
        let phases = std::cell::RefCell::new(Vec::new());
        let reused = reuse(data, &found, &|event: Progress| {
            phases.borrow_mut().push(event.phase)
        })
        .await
        .unwrap()
        .unwrap();
        assert_eq!(reused.path, installed.path);
        assert_eq!(phases.into_inner(), ["verifying", "probing"]);
        let listed = releases(data, false).await.unwrap();
        let twenty = listed.iter().find(|r| r.version == "20").unwrap();
        assert_eq!(
            twenty.installed.as_deref(),
            Some(&*installed.path.to_string_lossy())
        );
        assert_eq!(listed.first().map(|r| r.version.as_str()), Some("20"));

        // A tampered executable is not reused; installing replaces it.
        fs::write(&installed.path, b"tampered").unwrap();
        assert!(reuse(data, &found, &|_| {}).await.unwrap().is_none());
    }
}
