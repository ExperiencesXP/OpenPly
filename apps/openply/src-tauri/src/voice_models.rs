//! Neural voice models for read-aloud: download on first use, verify, serve to the webview.
//!
//! The catalogue (`ui/src/tts/catalog.json`, compiled in) is the allow-list: only files it lists
//! are downloaded, each from its pinned Hugging Face URL, and each is checked against its pinned
//! size and sha256 before it is kept. Files live under `<data dir>/voices/<path>`; models that share
//! files (the three Kokoro precisions share tokenizer and voices) share them on disk too.
//!
//! The webview reads them through the `openply-voice` URI scheme, which serves catalogue paths only.
//! Inference runs in the webview (onnxruntime-web); nothing about the text being read leaves the
//! computer. The only network traffic is the one-off download the user starts.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::error::AppError;

/// URI scheme the webview fetches model files from.
pub const VOICE_SCHEME: &str = "openply-voice";

const CATALOG_JSON: &str = include_str!("../../ui/src/tts/catalog.json");

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogFile {
    pub path: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CatalogModel {
    pub source: String,
    #[serde(rename = "modelCard")]
    pub model_card: Option<String>,
    pub id: String,
    pub files: Vec<CatalogFile>,
}

#[derive(Debug, Deserialize)]
struct Catalog {
    models: Vec<CatalogModel>,
}

/// The compiled-in catalogue. Panics only if the bundled JSON is malformed, which a test catches.
pub fn catalog() -> &'static [CatalogModel] {
    static CATALOG: OnceLock<Vec<CatalogModel>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str::<Catalog>(CATALOG_JSON)
            .expect("bundled voice catalogue is valid JSON")
            .models
    })
}

fn find_model(id: &str) -> Result<&'static CatalogModel, AppError> {
    catalog()
        .iter()
        .find(|model| model.id == id)
        .ok_or_else(|| AppError::Invalid(format!("unknown voice model {id}")))
}

/// Every file path the catalogue knows, with its expected size: what may be served or deleted.
fn known_files() -> &'static HashMap<String, u64> {
    static FILES: OnceLock<HashMap<String, u64>> = OnceLock::new();
    FILES.get_or_init(|| {
        catalog()
            .iter()
            .flat_map(|model| model.files.iter())
            .map(|file| (file.path.clone(), file.size))
            .collect()
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VoiceDownloadPhase {
    #[default]
    Idle,
    Downloading,
    Complete,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct VoiceDownload {
    pub model_id: Option<String>,
    pub phase: VoiceDownloadPhase,
    /// Bytes of this model already on disk or downloaded so far.
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    /// The file being fetched now.
    pub file: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct VoiceModelsStatus {
    /// Models whose every file is on disk with the right size.
    pub installed: Vec<String>,
    /// Catalogue paths present on disk (lets the UI show what a download would still cost).
    pub present_files: Vec<String>,
    pub download: VoiceDownload,
    /// Bytes the voices folder holds.
    pub disk_bytes: u64,
    /// Where the files are, for the settings text.
    pub folder: String,
}

pub struct VoiceModels {
    root: PathBuf,
    download: Mutex<VoiceDownload>,
    cancel: AtomicBool,
}

impl VoiceModels {
    pub fn new(root: PathBuf) -> VoiceModels {
        VoiceModels {
            root,
            download: Mutex::new(VoiceDownload::default()),
            cancel: AtomicBool::new(false),
        }
    }

    /// `<data dir>/voices`, next to the archive.
    pub fn default_root(archive: &Path) -> PathBuf {
        archive
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("voices")
    }

    fn update(&self, f: impl FnOnce(&mut VoiceDownload)) {
        f(&mut self.download.lock().unwrap_or_else(|e| e.into_inner()));
    }

    fn snapshot(&self) -> VoiceDownload {
        self.download
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// A catalogue path resolved under the root; `None` for anything the catalogue does not list.
    pub fn file_path(&self, path: &str) -> Option<PathBuf> {
        known_files()
            .contains_key(path)
            .then(|| self.root.join(path))
    }

    fn present(&self, file: &CatalogFile) -> bool {
        std::fs::metadata(self.root.join(&file.path))
            .map(|m| m.is_file() && m.len() == file.size)
            .unwrap_or(false)
    }

    pub fn status(&self) -> VoiceModelsStatus {
        let present_files: BTreeSet<String> = known_files()
            .iter()
            .filter(|(path, size)| {
                std::fs::metadata(self.root.join(path))
                    .map(|m| m.len() == **size)
                    .unwrap_or(false)
            })
            .map(|(path, _)| path.clone())
            .collect();
        let installed = catalog()
            .iter()
            .filter(|model| model.files.iter().all(|f| present_files.contains(&f.path)))
            .map(|model| model.id.clone())
            .collect();
        VoiceModelsStatus {
            installed,
            disk_bytes: dir_size(&self.root),
            present_files: present_files.into_iter().collect(),
            download: self.snapshot(),
            folder: self.root.display().to_string(),
        }
    }

    pub fn cancel(&self) -> bool {
        let active = self.snapshot().phase == VoiceDownloadPhase::Downloading;
        if active {
            self.cancel.store(true, Ordering::Relaxed);
        }
        active
    }

    /// Download every missing file of a model. One download runs at a time.
    pub async fn download(&self, id: &str) -> Result<VoiceModelsStatus, AppError> {
        let model = find_model(id)?;
        {
            let mut current = self.download.lock().unwrap_or_else(|e| e.into_inner());
            if current.phase == VoiceDownloadPhase::Downloading {
                return Err(AppError::Invalid(
                    "another voice is already downloading".into(),
                ));
            }
            let total: u64 = model.files.iter().map(|f| f.size).sum();
            *current = VoiceDownload {
                model_id: Some(id.to_string()),
                phase: VoiceDownloadPhase::Downloading,
                total_bytes: total,
                ..VoiceDownload::default()
            };
        }
        self.cancel.store(false, Ordering::Relaxed);
        let result = self.download_files(model).await;
        self.update(|d| match &result {
            Ok(()) => {
                d.phase = VoiceDownloadPhase::Complete;
                d.downloaded_bytes = d.total_bytes;
                d.file = None;
                d.error = None;
            }
            Err(error) => {
                d.phase = if self.cancel.load(Ordering::Relaxed) {
                    VoiceDownloadPhase::Cancelled
                } else {
                    VoiceDownloadPhase::Failed
                };
                d.error = Some(error.to_string());
            }
        });
        result.map(|()| self.status())
    }

    async fn download_files(&self, model: &CatalogModel) -> Result<(), AppError> {
        let client = reqwest::Client::builder()
            .user_agent("OpenPly voice download")
            .connect_timeout(std::time::Duration::from_secs(15))
            // A stalled transfer fails instead of hanging the download (and Cancel) forever.
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| AppError::Import(format!("voice download: {e}")))?;
        let mut done = 0_u64;
        for file in &model.files {
            if self.present(file) {
                done += file.size;
                self.update(|d| d.downloaded_bytes = done);
                continue;
            }
            self.update(|d| d.file = Some(file.path.clone()));
            self.fetch_file(&client, file, done).await?;
            done += file.size;
            self.update(|d| d.downloaded_bytes = done);
        }
        Ok(())
    }

    /// Fetch one file to `<path>.partial`, hashing as it streams, and keep it only if it matches.
    /// A partial file from an interrupted download is resumed with a range request.
    async fn fetch_file(
        &self,
        client: &reqwest::Client,
        file: &CatalogFile,
        done_before: u64,
    ) -> Result<(), AppError> {
        validate_url(&file.url)?;
        self.fetch_file_from(client, file, done_before, &file.url)
            .await
    }

    async fn fetch_file_from(
        &self,
        client: &reqwest::Client,
        file: &CatalogFile,
        done_before: u64,
        url: &str,
    ) -> Result<(), AppError> {
        let target = self
            .file_path(&file.path)
            .ok_or_else(|| AppError::Invalid(format!("not a catalogue path: {}", file.path)))?;
        let partial = partial_of(&target);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let (mut hasher, mut offset) = hash_partial(&partial, file.size).await;
        let mut request = client.get(url);
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let mut response = request
            .send()
            .await
            .map_err(|e| AppError::Import(format!("voice download failed: {e}")))?;
        if !response.status().is_success() {
            return Err(AppError::Import(format!(
                "voice download of {} returned {}",
                file.path,
                response.status()
            )));
        }
        let resumed = offset > 0 && response.status() == reqwest::StatusCode::PARTIAL_CONTENT;
        if !resumed {
            hasher = Sha256::new();
            offset = 0;
        }
        let mut out = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(resumed)
            .truncate(!resumed)
            .open(&partial)
            .await?;
        let mut written = offset;
        self.update(|d| d.downloaded_bytes = done_before + written);
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|e| AppError::Import(format!("voice download interrupted: {e}")))?
        {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(AppError::Import("voice download cancelled".into()));
            }
            written += chunk.len() as u64;
            if written > file.size {
                drop(out);
                let _ = tokio::fs::remove_file(&partial).await;
                return Err(AppError::Import(format!(
                    "{} is larger than the catalogue says",
                    file.path
                )));
            }
            hasher.update(&chunk);
            out.write_all(&chunk).await?;
            self.update(|d| d.downloaded_bytes = done_before + written);
        }
        out.flush().await?;
        drop(out);
        let digest = hex(&hasher.finalize());
        if written != file.size || digest != file.sha256 {
            let _ = tokio::fs::remove_file(&partial).await;
            return Err(AppError::Import(format!(
                "{} did not match its checksum and was discarded",
                file.path
            )));
        }
        tokio::fs::rename(&partial, &target).await?;
        Ok(())
    }

    /// Remove a model's files that no other installed model uses. Returns the bytes freed.
    pub fn delete(&self, id: &str) -> Result<u64, AppError> {
        let model = find_model(id)?;
        let download = self.snapshot();
        if download.phase == VoiceDownloadPhase::Downloading
            && download.model_id.as_deref() == Some(id)
        {
            return Err(AppError::Invalid(
                "cancel the download before deleting the voice".into(),
            ));
        }
        let installed = self.status().installed;
        let keep: BTreeSet<&str> = catalog()
            .iter()
            .filter(|other| other.id != id && installed.contains(&other.id))
            .flat_map(|other| other.files.iter().map(|f| f.path.as_str()))
            .collect();
        let mut freed = 0;
        for file in &model.files {
            if keep.contains(file.path.as_str()) {
                continue;
            }
            let path = self.root.join(&file.path);
            for candidate in [path.clone(), partial_of(&path)] {
                if let Ok(meta) = std::fs::metadata(&candidate) {
                    std::fs::remove_file(&candidate)?;
                    freed += meta.len();
                }
            }
        }
        if download.model_id.as_deref() == Some(id) {
            self.update(|d| *d = VoiceDownload::default());
        }
        Ok(freed)
    }

    /// Bytes of a catalogue file, for the URI scheme.
    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let file = self.file_path(path)?;
        let expected = *known_files().get(path)?;
        let bytes = std::fs::read(file).ok()?;
        (bytes.len() as u64 == expected).then_some(bytes)
    }
}

/// The hash and size of what an interrupted download left behind, read in pieces off the async
/// threads: a model file runs to hundreds of megabytes. Empty when there is nothing to resume.
pub(crate) async fn hash_partial(partial: &Path, full_size: u64) -> (Sha256, u64) {
    let partial = partial.to_path_buf();
    let hashed = tokio::task::spawn_blocking(move || {
        use std::io::Read;
        let mut file = std::fs::File::open(&partial).ok()?;
        if file.metadata().ok()?.len() >= full_size {
            return None;
        }
        let mut hasher = Sha256::new();
        let mut offset = 0_u64;
        let mut buffer = vec![0_u8; 256 * 1024];
        loop {
            let read = match file.read(&mut buffer) {
                Ok(read) => read,
                Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
                Err(_) => return None,
            };
            if read == 0 {
                return Some((hasher, offset));
            }
            hasher.update(&buffer[..read]);
            offset += read as u64;
        }
    })
    .await;
    hashed.ok().flatten().unwrap_or_default()
}

fn partial_of(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".partial");
    PathBuf::from(s)
}

fn validate_url(url: &str) -> Result<(), AppError> {
    if url.starts_with("https://huggingface.co/") {
        Ok(())
    } else {
        Err(AppError::Invalid(format!(
            "voice files come from huggingface.co only: {url}"
        )))
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn dir_size(path: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(path) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(t) if t.is_dir() => dir_size(&entry.path()),
            Ok(_) => entry.metadata().map(|m| m.len()).unwrap_or(0),
            Err(_) => 0,
        })
        .sum()
}

/// Answer an `openply-voice://localhost/<catalogue path>` request.
pub fn serve(models: &VoiceModels, uri_path: &str) -> tauri::http::Response<Vec<u8>> {
    let path = percent_decode(uri_path.trim_start_matches('/'));
    let builder = tauri::http::Response::builder()
        // The page is cross-origin isolated (for threaded WebAssembly), so a cross-origin resource
        // must say it may be embedded.
        .header("Cross-Origin-Resource-Policy", "cross-origin")
        .header("Access-Control-Allow-Origin", "*");
    match models.read(&path) {
        Some(bytes) => builder
            .status(200)
            .header("Content-Type", content_type(&path))
            .body(bytes),
        None => builder.status(404).body(Vec::new()),
    }
    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
}

fn content_type(path: &str) -> &'static str {
    if path.ends_with(".json") {
        "application/json"
    } else {
        "application/octet-stream"
    }
}

fn percent_decode(s: &str) -> String {
    fn hex_value(byte: u8) -> Option<u8> {
        char::from(byte)
            .to_digit(16)
            .and_then(|v| u8::try_from(v).ok())
    }
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // Works on bytes, so a non-ASCII character after `%` can never split a UTF-8 sequence.
        if bytes[i] == b'%'
            && let (Some(&high), Some(&low)) = (bytes.get(i + 1), bytes.get(i + 2))
            && let (Some(high), Some(low)) = (hex_value(high), hex_value(low))
        {
            out.push(high << 4 | low);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;

    #[test]
    fn the_bundled_catalogue_parses_and_pins_every_file() {
        let models = catalog();
        assert!(models.len() >= 10);
        for model in models {
            assert!(!model.files.is_empty(), "{}", model.id);
            for file in &model.files {
                assert_eq!(file.sha256.len(), 64, "{}", file.path);
                assert!(file.size > 0, "{}", file.path);
                assert!(validate_url(&file.url).is_ok(), "{}", file.url);
                assert!(
                    !file.path.contains("..") && !file.path.starts_with('/'),
                    "{}",
                    file.path
                );
            }
        }
        assert!(models.iter().any(|m| m.id == "kokoro-fp32"));
    }

    #[test]
    fn only_catalogue_paths_resolve_or_serve() {
        let dir = tempfile::tempdir().unwrap();
        let models = VoiceModels::new(dir.path().to_path_buf());
        assert!(models.file_path("kokoro-82m-v1.0/tokenizer.json").is_some());
        assert!(models.file_path("../openply.sqlite").is_none());
        assert!(models.file_path("kokoro-82m-v1.0/../../x").is_none());
        assert_eq!(serve(&models, "/../openply.sqlite").status(), 404);
        // Listed but not downloaded yet.
        assert_eq!(
            serve(&models, "/kokoro-82m-v1.0/tokenizer.json").status(),
            404
        );
    }

    #[test]
    fn a_complete_file_is_served_and_counts_toward_installed() {
        let dir = tempfile::tempdir().unwrap();
        let models = VoiceModels::new(dir.path().to_path_buf());
        let model = find_model("kitten-nano-int8").unwrap();
        for file in &model.files {
            let path = dir.path().join(&file.path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(&path, vec![0_u8; file.size as usize]).unwrap();
        }
        let status = models.status();
        assert!(status.installed.contains(&"kitten-nano-int8".to_string()));
        let config = &model.files[0].path;
        let response = serve(&models, &format!("/{config}"));
        assert_eq!(response.status(), 200);
        assert_eq!(
            response
                .headers()
                .get("Cross-Origin-Resource-Policy")
                .unwrap(),
            "cross-origin"
        );
        // Deleting frees the files; a truncated file no longer counts.
        let freed = models.delete("kitten-nano-int8").unwrap();
        assert_eq!(freed, model.files.iter().map(|f| f.size).sum::<u64>());
        assert!(models.status().installed.is_empty());
    }

    #[test]
    fn deleting_keeps_files_another_installed_model_needs() {
        let dir = tempfile::tempdir().unwrap();
        let models = VoiceModels::new(dir.path().to_path_buf());
        for id in ["kokoro-q8", "kokoro-fp32"] {
            for file in &find_model(id).unwrap().files {
                let path = dir.path().join(&file.path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                // Sparse: the right length without writing hundreds of megabytes.
                std::fs::File::create(&path)
                    .unwrap()
                    .set_len(file.size)
                    .unwrap();
            }
        }
        models.delete("kokoro-q8").unwrap();
        let status = models.status();
        assert_eq!(status.installed, vec!["kokoro-fp32".to_string()]);
        assert!(
            status
                .present_files
                .contains(&"kokoro-82m-v1.0/voices/af_heart.bin".to_string())
        );
    }

    #[test]
    fn percent_decoding_handles_escapes() {
        assert_eq!(percent_decode("a%20b%2Fc"), "a b/c");
        assert_eq!(percent_decode("plain"), "plain");
        // A trailing escape decodes too, and a non-ASCII byte after `%` never panics.
        assert_eq!(percent_decode("a%2F"), "a/");
        assert_eq!(percent_decode("%aé"), "%aé");
        assert_eq!(percent_decode("%é1"), "%é1");
        assert_eq!(percent_decode("%"), "%");
    }

    /// Serve `body` once per connection on a loopback port, as the download path expects.
    fn serve_fixture(body: Vec<u8>, connections: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/f.bin", listener.local_addr().unwrap());
        std::thread::spawn(move || {
            for _ in 0..connections {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut request = [0_u8; 2048];
                let _ = stream.read(&mut request);
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                );
                let _ = stream.write_all(&body);
            }
        });
        url
    }

    #[tokio::test]
    async fn a_download_is_kept_only_when_its_checksum_matches() {
        let dir = tempfile::tempdir().unwrap();
        let models = VoiceModels::new(dir.path().to_path_buf());
        let body = b"voice bytes".to_vec();
        let real = find_model("kitten-nano-int8").unwrap().files[0].clone();
        let client = reqwest::Client::new();

        // Loopback URLs fail the huggingface.co check, so these call the fetch behind it.
        let good = CatalogFile {
            url: serve_fixture(body.clone(), 1),
            size: body.len() as u64,
            sha256: hex(&Sha256::digest(&body)),
            ..real.clone()
        };
        let result = models.fetch_file_from(&client, &good, 0, &good.url).await;
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(std::fs::read(dir.path().join(&real.path)).unwrap(), body);

        std::fs::remove_file(dir.path().join(&real.path)).unwrap();
        let bad = CatalogFile {
            url: serve_fixture(body.clone(), 1),
            size: body.len() as u64,
            sha256: "0".repeat(64),
            ..real.clone()
        };
        let error = models
            .fetch_file_from(&client, &bad, 0, &bad.url)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("checksum"), "{error}");
        assert!(!dir.path().join(&real.path).exists());
    }

    #[tokio::test]
    async fn an_interrupted_download_is_hashed_and_resumed() {
        let dir = tempfile::tempdir().unwrap();
        let models = VoiceModels::new(dir.path().to_path_buf());
        // Longer than one read of the partial file.
        let body: Vec<u8> = (0..700_000_u32).map(|i| (i % 251) as u8).collect();
        let kept = 600_001;
        let real = find_model("kitten-nano-int8").unwrap().files[0].clone();
        let target = dir.path().join(&real.path);
        std::fs::create_dir_all(target.parent().unwrap()).unwrap();
        std::fs::write(partial_of(&target), &body[..kept]).unwrap();

        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/f.bin", listener.local_addr().unwrap());
        let rest = body[kept..].to_vec();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0_u8; 2048];
            let read = stream.read(&mut request).unwrap();
            write!(
                stream,
                "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                rest.len()
            )
            .unwrap();
            stream.write_all(&rest).unwrap();
            String::from_utf8_lossy(&request[..read]).to_lowercase()
        });
        let file = CatalogFile {
            url,
            size: body.len() as u64,
            sha256: hex(&Sha256::digest(&body)),
            ..real
        };
        let client = reqwest::Client::new();
        models
            .fetch_file_from(&client, &file, 0, &file.url)
            .await
            .unwrap();
        assert!(server.join().unwrap().contains("range: bytes=600001-"));
        assert_eq!(std::fs::read(&target).unwrap(), body);

        // Nothing to resume: no file, or one that is already too long.
        let full = file.size;
        assert_eq!(hash_partial(&partial_of(&target), full).await.1, 0);
        assert_eq!(hash_partial(&target, full).await.1, 0);
    }

    #[test]
    fn foreign_hosts_are_refused() {
        assert!(validate_url("https://example.com/model.onnx").is_err());
        assert!(validate_url("http://huggingface.co/x").is_err());
        assert!(validate_url("https://huggingface.co/x").is_ok());
    }
}
