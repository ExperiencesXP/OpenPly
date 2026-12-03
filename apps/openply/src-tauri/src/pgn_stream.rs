//! Bounded PGN imports for watched files and explicitly requested public URLs.

use std::{io::BufRead, sync::Arc, time::Duration};

use openply_core::Platform;
use reqwest::{Url, redirect};
use tokio::io::AsyncWriteExt;

use crate::{
    commands::{Backend, ImportOutcome},
    error::AppError,
};

const MAX_REMOTE_BYTES: u64 = 1024 * 1024 * 1024;

pub(crate) fn import_reader(
    backend: &Backend,
    reader: impl BufRead,
    platform: Option<Platform>,
) -> Result<ImportOutcome, AppError> {
    let mut outcome = ImportOutcome::default();
    let result = openply_import::pgn::parse_pgn_reader(reader, platform, crate::now_ms(), |game| {
        let single = backend.store_parsed(vec![game]);
        outcome.parsed += single.parsed;
        outcome.inserted += single.inserted;
        outcome.updated += single.updated;
        outcome.duplicates += single.duplicates;
        if outcome.errors.len() < 100 {
            outcome.errors.extend(single.errors);
        }
    });
    if let Err(error) = result {
        if outcome.parsed == 0 {
            return Err(AppError::Import(error.to_string()));
        }
        outcome.errors.push(format!("Import stopped before the end of the source: {error}"));
    }
    Ok(outcome)
}

/// Resolve public study links using the same download endpoint as Lichess's chapter export.
fn download_url(input: &str) -> Result<(Url, Option<Platform>), AppError> {
    let mut url = Url::parse(input.trim())
        .map_err(|_| AppError::Invalid("Enter a complete HTTPS URL.".into()))?;
    if !public_https(&url) {
        return Err(AppError::Invalid("Enter an HTTPS URL without embedded credentials.".into()));
    }
    url.set_fragment(None);
    if url.host_str() != Some("lichess.org") || !url.path().starts_with("/study/") {
        return Ok((url, None));
    }
    let parts: Vec<_> = url.path().trim_end_matches('/').split('/').collect();
    let is_id = |id: &str| id.len() == 8 && id.bytes().all(|byte| byte.is_ascii_alphanumeric());
    let path = match parts.as_slice() {
        ["", "study", study] if is_id(study) => format!("/api/study/{study}.pgn"),
        ["", "study", study, chapter] if is_id(study) && is_id(chapter) => {
            format!("/api/study/{study}/{chapter}.pgn")
        }
        _ => return Err(AppError::Invalid("Use a Lichess study or chapter link.".into())),
    };
    url.set_path(&path);
    url.set_query(Some("clocks=true&comments=true&variations=true&source=true"));
    Ok((url, Some(Platform::Lichess)))
}

fn public_https(url: &Url) -> bool {
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
}

pub(crate) async fn import_url(backend: Arc<Backend>, input: &str) -> Result<ImportOutcome, AppError> {
    let (url, platform) = download_url(input)?;
    let http = reqwest::Client::builder()
        .user_agent(openply_import::USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(15 * 60))
        .redirect(redirect::Policy::custom(|attempt| {
            if attempt.previous().len() >= 5 || !public_https(attempt.url()) {
                attempt.error("PGN redirect must use HTTPS and no credentials")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|error| AppError::Import(error.without_url().to_string()))?;
    let mut response = http.get(url)
        .header(reqwest::header::ACCEPT, "application/x-chess-pgn, text/plain, application/octet-stream")
        .send().await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| AppError::Import(error.without_url().to_string()))?;
    if response.headers().get(reqwest::header::CONTENT_TYPE).and_then(|value| value.to_str().ok())
        .is_some_and(|kind| kind.starts_with("text/html") || kind.starts_with("application/json"))
    {
        return Err(AppError::Import("The URL returned a web page or JSON instead of PGN.".into()));
    }
    if response.content_length().is_some_and(|size| size > MAX_REMOTE_BYTES) {
        return Err(AppError::Import("The remote PGN exceeds 1 GiB.".into()));
    }

    // Download the complete response before importing to avoid partial archive writes on a network
    // disconnect. A temporary file keeps memory bounded and is released on every exit path.
    let mut file = tokio::fs::File::from_std(tempfile::tempfile()?);
    let mut received = 0u64;
    while let Some(chunk) = response.chunk().await.map_err(|error| AppError::Import(error.without_url().to_string()))? {
        received += chunk.len() as u64;
        if received > MAX_REMOTE_BYTES {
            return Err(AppError::Import("The remote PGN exceeds 1 GiB.".into()));
        }
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    let file = file.into_std().await;
    tokio::task::spawn_blocking(move || {
        use std::io::{BufReader, Seek};
        let mut file = file;
        file.rewind()?;
        import_reader(&backend, BufReader::new(file), platform)
    })
    .await
    .map_err(|error| AppError::Import(error.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_whole_study_and_one_chapter_without_forwarding_link_query() {
        let (study, platform) = download_url("https://lichess.org/study/Ab12Cd34?mode=1").unwrap();
        assert_eq!(study.path(), "/api/study/Ab12Cd34.pgn");
        assert_eq!(platform, Some(Platform::Lichess));
        let (chapter, _) = download_url("https://lichess.org/study/Ab12Cd34/ef56Gh78#3").unwrap();
        assert_eq!(chapter.path(), "/api/study/Ab12Cd34/ef56Gh78.pgn");
        assert!(chapter.fragment().is_none());
        assert!(chapter.query().unwrap().contains("variations=true"));
    }

    #[test]
    fn accepts_direct_pgn_urls_and_rejects_non_https_or_credentials() {
        let (pgn, hint) = download_url("https://example.com/export.pgn?download=1").unwrap();
        assert_eq!(pgn.query(), Some("download=1"));
        assert_eq!(hint, None);
        for url in [
            "file:///tmp/archive.pgn",
            "http://example.com/archive.pgn",
            "https://user@example.com/archive.pgn",
        ] {
            assert!(download_url(url).is_err());
        }
    }
}
