//! Optional Maia-2 ONNX human-like chess weights: download on user request, verify SHA-256,
//! and serve locally to the webview's ONNX Runtime worker.
//!
//! Mirrors [`crate::voice_models`]: the compiled-in catalogue (`ui/src/maia/catalog.json`) is the
//! strict allow-list. Only files listed there are downloaded from pinned HTTPS Hugging Face URLs,
//! verified against their exact byte size and SHA-256 digest before being kept, stored under
//! `<data dir>/maia/<path>`, and served exclusively via the `openply-maia` URI scheme.

use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::io::AsyncWriteExt;

use crate::error::AppError;

/// URI scheme the webview fetches verified Maia ONNX weights from.
pub const MAIA_SCHEME: &str = "openply-maia";

const CATALOG_JSON: &str = include_str!("../../ui/src/maia/catalog.json");

#[derive(Debug, Clone, Deserialize)]
pub struct MaiaCatalogFile {
    pub path: String,
    pub url: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MaiaCatalogModel {
    pub id: String,
    pub files: Vec<MaiaCatalogFile>,
}

#[derive(Debug, Deserialize)]
struct MaiaCatalog {
    models: Vec<MaiaCatalogModel>,
}

/// The compiled-in Maia catalogue.
pub fn catalog() -> &'static [MaiaCatalogModel] {
    static CATALOG: OnceLock<Vec<MaiaCatalogModel>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str::<MaiaCatalog>(CATALOG_JSON)
            .expect("bundled Maia catalogue is valid JSON")
            .models
    })
}

fn find_model(id: &str) -> Result<&'static MaiaCatalogModel, AppError> {
    catalog()
        .iter()
        .find(|model| model.id == id)
        .ok_or_else(|| AppError::Invalid(format!("unknown Maia model {id}")))
}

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
pub enum MaiaDownloadPhase {
    #[default]
    Idle,
    Downloading,
    Complete,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct MaiaDownload {
    pub model_id: Option<String>,
    pub phase: MaiaDownloadPhase,
    pub downloaded_bytes: u64,
    pub total_bytes: u64,
    pub file: Option<String>,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct MaiaModelsStatus {
    pub installed: Vec<String>,
    pub present_files: Vec<String>,
    pub download: MaiaDownload,
    pub disk_bytes: u64,
    pub folder: String,
}

pub struct MaiaModels {
    root: PathBuf,
    download: Mutex<MaiaDownload>,
    cancel: AtomicBool,
}

impl MaiaModels {
    pub fn new(root: PathBuf) -> MaiaModels {
        MaiaModels {
            root,
            download: Mutex::new(MaiaDownload::default()),
            cancel: AtomicBool::new(false),
        }
    }

    /// `<data dir>/maia`, next to the archive.
    pub fn default_root(archive: &Path) -> PathBuf {
        archive
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join("maia")
    }

    fn update(&self, f: impl FnOnce(&mut MaiaDownload)) {
        f(&mut self.download.lock().unwrap_or_else(|e| e.into_inner()));
    }

    fn snapshot(&self) -> MaiaDownload {
        self.download
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    /// Resolve a catalogue path under the root; `None` for anything outside the catalogue.
    pub fn file_path(&self, path: &str) -> Option<PathBuf> {
        known_files()
            .contains_key(path)
            .then(|| self.root.join(path))
    }

    fn present(&self, file: &MaiaCatalogFile) -> bool {
        std::fs::metadata(self.root.join(&file.path))
            .map(|m| m.is_file() && m.len() == file.size)
            .unwrap_or(false)
    }

    pub fn status(&self) -> MaiaModelsStatus {
        let present_files: BTreeSet<String> = known_files()
            .iter()
            .filter(|(path, size)| {
                std::fs::metadata(self.root.join(path))
                    .map(|m| m.is_file() && m.len() == **size)
                    .unwrap_or(false)
            })
            .map(|(path, _)| path.clone())
            .collect();
        let installed = catalog()
            .iter()
            .filter(|model| model.files.iter().all(|f| present_files.contains(&f.path)))
            .map(|model| model.id.clone())
            .collect();
        MaiaModelsStatus {
            installed,
            disk_bytes: dir_size(&self.root),
            present_files: present_files.into_iter().collect(),
            download: self.snapshot(),
            folder: self.root.display().to_string(),
        }
    }

    pub fn cancel(&self) -> bool {
        let active = self.snapshot().phase == MaiaDownloadPhase::Downloading;
        if active {
            self.cancel.store(true, Ordering::Relaxed);
        }
        active
    }

    /// Download every missing file of a Maia model with SHA-256 verification.
    pub async fn download(&self, id: &str) -> Result<MaiaModelsStatus, AppError> {
        let model = find_model(id)?;
        {
            let mut current = self.download.lock().unwrap_or_else(|e| e.into_inner());
            if current.phase == MaiaDownloadPhase::Downloading {
                return Err(AppError::Invalid(
                    "another Maia model is already downloading".into(),
                ));
            }
            let total: u64 = model.files.iter().map(|f| f.size).sum();
            *current = MaiaDownload {
                model_id: Some(id.to_string()),
                phase: MaiaDownloadPhase::Downloading,
                total_bytes: total,
                ..MaiaDownload::default()
            };
        }
        self.cancel.store(false, Ordering::Relaxed);
        let result = self.download_files(model).await;
        self.update(|d| match &result {
            Ok(()) => {
                d.phase = MaiaDownloadPhase::Complete;
                d.downloaded_bytes = d.total_bytes;
                d.file = None;
                d.error = None;
            }
            Err(error) => {
                d.phase = if self.cancel.load(Ordering::Relaxed) {
                    MaiaDownloadPhase::Cancelled
                } else {
                    MaiaDownloadPhase::Failed
                };
                d.error = Some(error.to_string());
            }
        });
        result.map(|()| self.status())
    }

    async fn download_files(&self, model: &MaiaCatalogModel) -> Result<(), AppError> {
        let client = reqwest::Client::builder()
            .user_agent("OpenPly Maia model download")
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .map_err(|e| AppError::Import(format!("Maia download: {e}")))?;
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

    async fn fetch_file(
        &self,
        client: &reqwest::Client,
        file: &MaiaCatalogFile,
        done_before: u64,
    ) -> Result<(), AppError> {
        validate_url(&file.url)?;
        self.fetch_file_from(client, file, done_before, &file.url)
            .await
    }

    async fn fetch_file_from(
        &self,
        client: &reqwest::Client,
        file: &MaiaCatalogFile,
        done_before: u64,
        url: &str,
    ) -> Result<(), AppError> {
        let target = self.file_path(&file.path).ok_or_else(|| {
            AppError::Invalid(format!("not a Maia catalogue path: {}", file.path))
        })?;
        let partial = partial_of(&target);
        if let Some(parent) = target.parent() {
            tokio::fs::create_dir_all(parent).await?;
        }
        let mut hasher = Sha256::new();
        let mut offset = 0_u64;
        if let Ok(existing) = tokio::fs::read(&partial).await
            && (existing.len() as u64) < file.size
        {
            hasher.update(&existing);
            offset = existing.len() as u64;
        }
        let mut request = client.get(url);
        if offset > 0 {
            request = request.header(reqwest::header::RANGE, format!("bytes={offset}-"));
        }
        let mut response = request
            .send()
            .await
            .map_err(|e| AppError::Import(format!("Maia download failed: {e}")))?;
        if !response.status().is_success() {
            return Err(AppError::Import(format!(
                "Maia download of {} returned {}",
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
            .map_err(|e| AppError::Import(format!("Maia download interrupted: {e}")))?
        {
            if self.cancel.load(Ordering::Relaxed) {
                return Err(AppError::Import("Maia download cancelled".into()));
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

    pub fn delete(&self, id: &str) -> Result<u64, AppError> {
        let model = find_model(id)?;
        let download = self.snapshot();
        if download.phase == MaiaDownloadPhase::Downloading
            && download.model_id.as_deref() == Some(id)
        {
            return Err(AppError::Invalid(
                "cancel the download before deleting the Maia model".into(),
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
            self.update(|d| *d = MaiaDownload::default());
        }
        Ok(freed)
    }

    pub fn read(&self, path: &str) -> Option<Vec<u8>> {
        let file = self.file_path(path)?;
        let expected = *known_files().get(path)?;
        let bytes = std::fs::read(file).ok()?;
        (bytes.len() as u64 == expected).then_some(bytes)
    }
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
            "Maia files come from huggingface.co only: {url}"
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

/// Answer an `openply-maia://localhost/<catalogue path>` request.
pub fn serve(models: &MaiaModels, uri_path: &str) -> tauri::http::Response<Vec<u8>> {
    let path = percent_decode(uri_path.trim_start_matches('/'));
    let builder = tauri::http::Response::builder()
        .header("Cross-Origin-Resource-Policy", "cross-origin")
        .header("Access-Control-Allow-Origin", "*");
    match models.read(&path) {
        Some(bytes) => builder
            .status(200)
            .header("Content-Type", "application/octet-stream")
            .body(bytes),
        None => builder.status(404).body(Vec::new()),
    }
    .unwrap_or_else(|_| tauri::http::Response::new(Vec::new()))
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
    fn maia_catalogue_parses_and_pins_every_file() {
        let models = catalog();
        assert!(!models.is_empty());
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
        assert!(models.iter().any(|m| m.id == "maia2-rapid-fp16"));
    }

    #[test]
    fn only_catalogue_paths_resolve_or_serve() {
        let dir = tempfile::tempdir().unwrap();
        let models = MaiaModels::new(dir.path().to_path_buf());
        assert!(
            models
                .file_path("maia2-rapid/maia2-rapid.fp16.onnx")
                .is_some()
        );
        assert!(models.file_path("../openply.sqlite").is_none());
        assert_eq!(serve(&models, "/../openply.sqlite").status(), 404);
        assert_eq!(
            serve(&models, "/maia2-rapid/maia2-rapid.fp16.onnx").status(),
            404
        );
    }

    fn serve_fixture(body: Vec<u8>, connections: usize) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/maia.onnx", listener.local_addr().unwrap());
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
    async fn maia_download_is_kept_only_when_sha256_matches() {
        let dir = tempfile::tempdir().unwrap();
        let models = MaiaModels::new(dir.path().to_path_buf());
        let body = b"mock maia onnx bytes".to_vec();
        let real = find_model("maia2-rapid-fp16").unwrap().files[0].clone();
        let client = reqwest::Client::new();

        let good = MaiaCatalogFile {
            url: serve_fixture(body.clone(), 1),
            size: body.len() as u64,
            sha256: hex(&Sha256::digest(&body)),
            ..real.clone()
        };
        let result = models.fetch_file_from(&client, &good, 0, &good.url).await;
        assert!(result.is_ok(), "{result:?}");
        assert_eq!(std::fs::read(dir.path().join(&real.path)).unwrap(), body);

        std::fs::remove_file(dir.path().join(&real.path)).unwrap();
        let bad = MaiaCatalogFile {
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

    #[test]
    fn foreign_hosts_are_refused() {
        assert!(validate_url("https://example.com/maia.onnx").is_err());
        assert!(validate_url("http://huggingface.co/x").is_err());
        assert!(validate_url("https://huggingface.co/x").is_ok());
    }
}
