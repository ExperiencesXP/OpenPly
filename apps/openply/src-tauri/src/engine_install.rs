//! The webview can select a compatible build ID, never a URL, digest or destination.
//! Pin both the release asset and its executable so later launches need no writable receipt.

use std::fs::{self, File};
use std::io::{self, BufReader, Read};
use std::path::Path;
use std::time::Duration;

use openply_engine::discover::Candidate;
use reqwest::{Client, Response, Url, redirect};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::{engine_path, error::AppError};

pub const DIRECTORY: &str = "managed_engines";
const RELEASE: &str = "https://github.com/official-stockfish/Stockfish/releases/download/sf_18/";
const LIMIT: u64 = 160 * 1024 * 1024;

#[derive(Clone, Debug, Serialize)]
pub struct Build {
    pub id: &'static str,
    pub url: String,
    pub archive_sha256: String,
    pub binary_sha256: String,
    pub member: String,
}

impl Build {
    fn new(id: &'static str, archive: &str, binary: &str) -> Self {
        let windows = id.starts_with("windows-");
        let extension = if windows { "zip" } else { "tar" };
        let suffix = if windows { ".exe" } else { "" };
        Self {
            id,
            url: format!("{RELEASE}stockfish-{id}.{extension}"),
            member: format!("stockfish/stockfish-{id}{suffix}"),
            archive_sha256: archive.into(),
            binary_sha256: binary.into(),
        }
    }

    fn filename(&self) -> String {
        let suffix = if self.member.ends_with(".exe") {
            ".exe"
        } else {
            ""
        };
        format!("stockfish-18-{}{suffix}", self.id)
    }
}

// GitHub release sf_18 asset digests, paired with the SHA-256 of the named member
// extracted from each matching archive. List optimized builds before their fallback.
fn catalog(os: &str, arch: &str, avx2: bool) -> Vec<Build> {
    let mut builds = Vec::new();
    match (os, arch) {
        ("windows", "x86_64") => {
            if avx2 {
                builds.push(Build::new(
                    "windows-x86-64-avx2",
                    "6f6c272ebd6ea594377715235c8a7326f75940ef4f4f856f45106028fe6ae900",
                    "c86215fa1977d53b82ed854540a4c7b025be4cd042276c85ba3de53fb9118911",
                ));
            }
            builds.push(Build::new(
                "windows-x86-64",
                "40cc975817e7eee270b03f354810d20956df565420d320f6dd37d454dc81a139",
                "9bde420202717ce083412027fbfb8c5c935b537591d712be8a8a8bae92f6e8d6",
            ));
        }
        ("linux", "x86_64") => {
            if avx2 {
                builds.push(Build::new(
                    "ubuntu-x86-64-avx2",
                    "536c0c2c0cf06450df0bfb5e876ef0d3119950703a8f143627f990c7b5417964",
                    "6b087694916228c905a5e14db74cca8c7e5643602226af1fa5d42353c455b9f9",
                ));
            }
            builds.push(Build::new(
                "ubuntu-x86-64",
                "5c6f38b02a4da5f3ffe763f27da6c3e743eebefd92b50cb3661623b96696adff",
                "7a44d64fd877ee888a5160349827563444e1935ca6c1095d0f8e0859d57101c7",
            ));
        }
        ("macos", "aarch64") => {
            builds.push(Build::new(
                "macos-m1-apple-silicon",
                "4d77c4aa3ad9bd1ea8111f2ac5a4620fe7ebf998d6893bf828d49ccd579c8cb0",
                "bc0cac905ecdf2147fe22055c733bcd999b1e3f7c399fbaf7fb9055786563590",
            ));
        }
        ("macos", "x86_64") => {
            builds.push(Build::new(
                "macos-x86-64",
                "e7d7a2bca13915419d41ac6cb8cedb123dd2ba1c39a22c574df7a2aa3f526592",
                "b272a010918b4580ac671bbdc111320ed85b7679f7522471bccaa5dba0e7ddc4",
            ));
        }
        _ => {}
    }
    builds
}

pub fn available() -> Vec<Build> {
    #[cfg(target_arch = "x86_64")]
    let avx2 = std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("popcnt");
    #[cfg(not(target_arch = "x86_64"))]
    let avx2 = false;
    catalog(std::env::consts::OS, std::env::consts::ARCH, avx2)
}

#[derive(Clone, Serialize)]
pub struct Progress {
    phase: &'static str,
    downloaded: u64,
    total: Option<u64>,
}

fn verify(path: &Path, expected: &str) -> Result<(), AppError> {
    let mut file = File::open(path)?;
    let metadata = file.metadata()?;
    if !metadata.is_file() || metadata.len() > LIMIT {
        return Err(AppError::Engine("Invalid Stockfish file or size".into()));
    }
    let mut digest = Sha256::new();
    io::copy(&mut file, &mut digest)?;
    if format!("{:x}", digest.finalize()) != expected {
        return Err(AppError::Engine(
            "Stockfish SHA-256 checksum mismatch".into(),
        ));
    }
    Ok(())
}

pub fn verify_managed(path: &Path) -> Result<(), AppError> {
    let build = available()
        .into_iter()
        .find(|b| {
            path.file_name()
                .is_some_and(|name| name == b.filename().as_str())
        })
        .ok_or_else(|| AppError::Invalid("Unknown build in OpenPly's data folder".into()))?;
    verify(path, &build.binary_sha256)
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

pub async fn install(
    data: &Path,
    id: &str,
    report: impl Fn(Progress),
) -> Result<Candidate, AppError> {
    let build = available()
        .into_iter()
        .find(|build| build.id == id)
        .ok_or_else(|| AppError::Invalid("Unsupported Stockfish build".into()))?;
    let url = Url::parse(&build.url).map_err(|e| AppError::Engine(e.to_string()))?;
    if !trusted_host(&url, "github.com") || !build.url.starts_with(RELEASE) {
        return Err(AppError::Engine("Invalid Stockfish source".into()));
    }
    let response = client()?.get(url).send().await.map_err(download_error)?;
    install_response(data, build, response, report).await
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
    let destination = data.join(DIRECTORY);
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
    tokio::task::spawn_blocking(move || {
        verify(&archive, &build.archive_sha256)?;
        extract(&archive, &binary, &build)?;
        verify(&binary, &build.binary_sha256)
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
    fs::create_dir_all(&destination)?;
    if destination.canonicalize()? != destination
        || fs::symlink_metadata(&destination)?.is_symlink()
    {
        return Err(AppError::Engine("Invalid managed engine directory".into()));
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
    if build.url.ends_with(".zip") {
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
    } else {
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
    }
    if !found {
        return Err(unsafe_entry());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn only_compatible_official_assets_are_offered() {
        for os in ["windows", "linux"] {
            let builds = catalog(os, "x86_64", true);
            assert_eq!(builds.len(), 2);
            assert!(builds[0].id.ends_with("-avx2"));
            let generic = catalog(os, "x86_64", false);
            assert_eq!(generic.len(), 1);
            assert_eq!(generic[0].id, builds[1].id);
            assert!(catalog(os, "aarch64", true).is_empty());
        }
        for (os, arch) in [
            ("windows", "x86_64"),
            ("linux", "x86_64"),
            ("macos", "aarch64"),
            ("macos", "x86_64"),
        ] {
            let builds = catalog(os, arch, true);
            assert!(!builds.is_empty());
            for b in builds {
                let url = Url::parse(&b.url).unwrap();
                assert!(trusted_host(&url, "github.com"));
                assert!(b.url.starts_with(RELEASE));
                assert!(b.member.starts_with("stockfish/stockfish-"));
                assert_eq!(b.member.ends_with(".exe"), os == "windows");
                for pin in [&b.archive_sha256, &b.binary_sha256] {
                    assert_eq!(pin.len(), 64);
                    assert!(pin.bytes().all(|c| c.is_ascii_hexdigit()));
                }
            }
        }
        for url in [
            "http://github.com",
            "https://github.com.invalid",
            "https://github.com:8443",
            "https://user@github.com",
        ] {
            assert!(!trusted_host(&Url::parse(url).unwrap(), "github.com"));
        }
    }

    /// Optional offline release check, also useful when updating the catalog.
    #[tokio::test]
    async fn local_release_archives_match_the_pinned_executables() {
        let Some(root) = std::env::var_os("OPENPLY_STOCKFISH_ARCHIVES") else {
            return;
        };
        for (os, arch) in [
            ("windows", "x86_64"),
            ("linux", "x86_64"),
            ("macos", "aarch64"),
            ("macos", "x86_64"),
        ] {
            for b in catalog(os, arch, true) {
                let archive = Path::new(&root).join(b.url.strip_prefix(RELEASE).unwrap());
                verify(&archive, &b.archive_sha256).unwrap();
                let data = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
                let managed = data.path().join(DIRECTORY);
                fs::create_dir(&managed).unwrap();
                let binary = managed.join(b.filename());
                extract(&archive, &binary, &b).unwrap();
                verify(&binary, &b.binary_sha256).unwrap();
                if available().iter().any(|compatible| compatible.id == b.id) {
                    #[cfg(unix)]
                    {
                        use std::os::unix::fs::PermissionsExt;
                        fs::set_permissions(&binary, fs::Permissions::from_mode(0o700)).unwrap();
                    }
                    engine_path::check_path(&binary, data.path()).unwrap();
                    assert!(
                        engine_path::probe(&binary)
                            .await
                            .unwrap()
                            .starts_with("Stockfish 18")
                    );
                    fs::write(&binary, b"tampered").unwrap();
                    assert!(engine_path::check_path(&binary, data.path()).is_err());
                }
            }
        }
    }

    fn zip_fixture(name: &str, data: &[u8]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(data).unwrap();
        zip.finish().unwrap().into_inner()
    }

    #[test]
    fn zip_slip_and_wrong_members_are_refused() {
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        let binary = dir.path().join("binary");
        let mut build = catalog("windows", "x86_64", false).remove(0);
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
    fn tar_only_copies_regular_members() {
        let build = catalog("linux", "x86_64", false).remove(0);
        let dir = tempfile::tempdir().unwrap();
        let archive = dir.path().join("archive");
        let binary = dir.path().join("binary");
        for kind in [
            tar::EntryType::Symlink,
            tar::EntryType::Link,
            tar::EntryType::Regular,
        ] {
            let mut tar = tar::Builder::new(Vec::new());
            let mut header = tar::Header::new_gnu();
            header.set_entry_type(kind);
            header.set_size(3);
            tar.append_data(&mut header, &build.member, &b"ELF"[..])
                .unwrap();
            fs::write(&archive, tar.into_inner().unwrap()).unwrap();
            assert_eq!(extract(&archive, &binary, &build).is_ok(), kind.is_file());
        }
        assert_eq!(fs::read(binary).unwrap(), b"ELF");
    }

    #[test]
    fn a_matching_filename_or_local_receipt_is_not_authority() {
        let dir = tempfile::tempdir().unwrap();
        let managed = dir.path().join(DIRECTORY);
        fs::create_dir(&managed).unwrap();
        let Some(build) = available().into_iter().next() else {
            return;
        };
        let path = managed.join(build.filename());
        fs::write(&path, b"tampered").unwrap();
        fs::write(
            managed.join("manifest.json"),
            format!("{:x}", Sha256::digest(b"tampered")),
        )
        .unwrap();
        let error = engine_path::check_path(&path, dir.path()).unwrap_err();
        assert!(error.to_string().contains("SHA-256"));
        assert!(verify_managed(&managed.join("unknown")).is_err());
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
        let mut b = catalog("windows", "x86_64", false).remove(0);
        let archive = zip_fixture(&b.member, bytes);
        b.archive_sha256 = format!("{:x}", Sha256::digest(&archive));
        b.binary_sha256 = format!("{:x}", Sha256::digest(bytes));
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
                bad.binary_sha256.clear();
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
}
