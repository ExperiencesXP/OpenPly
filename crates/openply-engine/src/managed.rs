//! The Stockfish builds OpenPly installs into its data folder: the compiled release pins, the
//! receipts for later releases, and the digest check before one of them is started. Downloading
//! and installing them is the app's part.

use std::collections::BTreeMap;
use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::trust::EngineFileError;

pub const DIRECTORY: &str = "managed_engines";
pub const DOWNLOADS: &str = "https://github.com/official-stockfish/Stockfish/releases/download/";
/// Digests of executables from releases discovered after this build, written by the installer.
pub const RECEIPTS: &str = "discovered.json";
pub const LIMIT: u64 = 160 * 1024 * 1024;
pub const RECEIPTS_LIMIT: u64 = 1024 * 1024;

/// Official release tags are `sf_X` or `sf_X.Y`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Version(pub u32, pub u32);

impl Version {
    pub fn parse(text: &str) -> Option<Self> {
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
    pub fn new(
        version: &str,
        id: &str,
        extension: &str,
        archive: &str,
        binary: Option<&str>,
    ) -> Self {
        Self {
            version: version.into(),
            id: id.into(),
            url: format!("{DOWNLOADS}sf_{version}/stockfish-{id}.{extension}"),
            member: format!("stockfish/stockfish-{id}{}", exe_suffix(id)),
            archive_sha256: archive.into(),
            binary_sha256: binary.map(Into::into),
        }
    }

    pub fn filename(&self) -> String {
        format!(
            "stockfish-{}-{}{}",
            self.version,
            self.id,
            exe_suffix(&self.id)
        )
    }

    pub fn extension(&self) -> &str {
        let asset = self.url.rsplit('/').next().unwrap_or_default();
        asset
            .strip_prefix("stockfish-")
            .and_then(|rest| rest.strip_prefix(self.id.as_str()))
            .and_then(|rest| rest.strip_prefix('.'))
            .unwrap_or_default()
    }
}

pub fn exe_suffix(id: &str) -> &'static str {
    if id.starts_with("windows-") {
        ".exe"
    } else {
        ""
    }
}

pub fn valid_extension(id: &str, extension: &str) -> bool {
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
pub const PINS: &[(&str, &str, &str, &str, &str)] = &[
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
pub fn preference(os: &str, arch: &str, avx2: bool) -> Vec<&'static str> {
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

pub fn platform() -> (&'static str, &'static str, bool) {
    #[cfg(target_arch = "x86_64")]
    let avx2 = std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("popcnt");
    #[cfg(not(target_arch = "x86_64"))]
    let avx2 = false;
    (std::env::consts::OS, std::env::consts::ARCH, avx2)
}

pub fn newest_pinned() -> Version {
    PINS.iter()
        .filter_map(|pin| Version::parse(pin.0))
        .max()
        .unwrap_or(Version(0, 0))
}

/// Compiled releases with a build for this machine, newest first.
pub fn catalog(os: &str, arch: &str, avx2: bool) -> Vec<Release> {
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

pub fn is_digest(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// What the installer recorded for an executable from a discovered release.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Receipt {
    pub version: String,
    pub id: String,
    pub extension: String,
    pub archive_sha256: String,
    pub binary_sha256: String,
}

impl Receipt {
    /// Only for releases newer than the compiled catalog and builds this machine would pick.
    pub fn build(&self, ids: &[&str]) -> Option<Build> {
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

pub fn read_receipts(managed: &Path) -> BTreeMap<String, Receipt> {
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

pub fn sha256(path: &Path) -> Result<String, EngineFileError> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err(EngineFileError::Engine(
            "Invalid Stockfish file or size".into(),
        ));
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

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn verify(path: &Path, expected: &str) -> Result<(), EngineFileError> {
    if sha256(path)? != expected {
        return Err(EngineFileError::Engine(
            "Stockfish SHA-256 checksum mismatch".into(),
        ));
    }
    Ok(())
}

pub fn verify_managed(path: &Path) -> Result<(), EngineFileError> {
    let unknown = || EngineFileError::Invalid("Unknown build in OpenPly's data folder".into());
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
