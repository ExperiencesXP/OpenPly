//! Bounded PGN imports for watched files and explicitly requested public URLs.

use std::{io::BufRead, net::IpAddr, sync::Arc, time::Duration};

use openply_core::{Platform, archive::ImportMode};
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
    mode: ImportMode,
) -> Result<ImportOutcome, AppError> {
    let mut outcome = ImportOutcome::default();
    let result = openply_import::pgn::parse_pgn_reader(reader, platform, crate::now_ms(), |game| {
        let single = backend.store_parsed_with_mode(vec![game], mode);
        outcome.incomplete |= single.incomplete;
        outcome.parsed += single.parsed;
        outcome.inserted += single.inserted;
        outcome.updated += single.updated;
        outcome.duplicates += single.duplicates;
        outcome.game_id = single.game_id.or(outcome.game_id.take());
        if outcome.errors.len() < 100 {
            outcome.errors.extend(single.errors);
        }
    });
    if let Err(error) = result {
        if outcome.parsed == 0 {
            return Err(AppError::Import(error.to_string()));
        }
        outcome.incomplete = true;
        outcome.errors.push(format!(
            "Import stopped before the end of the source: {error}"
        ));
    }
    Ok(outcome)
}

/// Resolve public study links using the same download endpoint as Lichess's chapter export.
fn download_url(input: &str) -> Result<(Url, Option<Platform>), AppError> {
    let mut url = Url::parse(input.trim())
        .map_err(|_| AppError::Invalid("Enter a complete HTTPS URL.".into()))?;
    if !public_https(&url) {
        return Err(AppError::Invalid(
            "Enter an HTTPS URL without embedded credentials.".into(),
        ));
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
        _ => {
            return Err(AppError::Invalid(
                "Use a Lichess study or chapter link.".into(),
            ));
        }
    };
    url.set_path(&path);
    url.set_query(Some(
        "clocks=true&comments=true&variations=true&source=true",
    ));
    Ok((url, Some(Platform::Lichess)))
}

fn public_https(url: &Url) -> bool {
    url.scheme() == "https" && url.username().is_empty() && url.password().is_none()
}

/// Whether `ip` is an ordinary public internet address: not loopback, private, link-local,
/// carrier-grade NAT, multicast, documentation or otherwise reserved. A PGN link may only reach
/// such an address, so a page cannot use the import to probe the user's own network.
pub(crate) fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => {
            let [a, b, c, _] = v4.octets();
            !(v4.is_unspecified()
                || v4.is_loopback()
                || v4.is_private()
                || v4.is_link_local()
                || v4.is_broadcast()
                || v4.is_documentation()
                || v4.is_multicast()
                || a == 0
                || (a == 100 && (64..128).contains(&b)) // 100.64.0.0/10 shared address space
                || (a == 192 && b == 0 && c == 0) // 192.0.0.0/24 IETF protocol assignments
                || (a == 198 && (b == 18 || b == 19)) // 198.18.0.0/15 benchmarking
                || a >= 240) // 240.0.0.0/4 reserved
        }
        IpAddr::V6(v6) => {
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_ip(IpAddr::V4(v4));
            }
            let first = v6.segments()[0];
            !(v6.is_unspecified()
                || v6.is_loopback()
                || v6.is_multicast()
                || (first & 0xfe00) == 0xfc00 // fc00::/7 unique local
                || (first & 0xffc0) == 0xfe80 // fe80::/10 link-local
                || (first & 0xffc0) == 0xfec0 // fec0::/10 site-local (deprecated)
                || (first == 0x2001 && v6.segments()[1] == 0x0db8) // 2001:db8::/32 documentation
                || (first == 0x0064 && v6.segments()[1] == 0xff9b)) // 64:ff9b::/96 NAT64
        }
    }
}

/// Refuse a URL whose host is (or resolves to) anything but a public address. Every redirect hop
/// is checked the same way. (A DNS answer that changes between this check and the connection is
/// not caught; the check is about keeping casual requests off the local network.)
async fn ensure_public_host(url: &Url) -> Result<(), AppError> {
    let refused = || AppError::Invalid("PGN links must point to a public internet address.".into());
    let Some(host) = url.host_str() else {
        return Err(refused());
    };
    if let Ok(ip) = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .parse::<IpAddr>()
    {
        return is_public_ip(ip).then_some(()).ok_or_else(refused);
    }
    let domain = host.trim_end_matches('.').to_ascii_lowercase();
    if domain == "localhost" || domain.ends_with(".localhost") {
        return Err(refused());
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let addresses: Vec<_> = tokio::net::lookup_host((domain.as_str(), port))
        .await
        .map_err(|_| AppError::Import(format!("could not resolve {domain}")))?
        .collect();
    if addresses.is_empty() || !addresses.iter().all(|addr| is_public_ip(addr.ip())) {
        return Err(refused());
    }
    Ok(())
}

const MAX_REDIRECTS: usize = 5;

pub(crate) async fn import_url(
    backend: Arc<Backend>,
    input: &str,
) -> Result<ImportOutcome, AppError> {
    let (mut url, platform) = download_url(input)?;
    let http = reqwest::Client::builder()
        .user_agent(openply_import::USER_AGENT)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .timeout(Duration::from_secs(15 * 60))
        // Redirects are followed by hand below, so each hop's host is checked first.
        .redirect(redirect::Policy::none())
        .build()
        .map_err(|error| AppError::Import(error.without_url().to_string()))?;
    let mut hops = 0;
    let mut response = loop {
        ensure_public_host(&url).await?;
        let response = http
            .get(url.clone())
            .header(
                reqwest::header::ACCEPT,
                "application/x-chess-pgn, text/plain, application/octet-stream",
            )
            .send()
            .await
            .map_err(|error| AppError::Import(error.without_url().to_string()))?;
        if !response.status().is_redirection() {
            break response
                .error_for_status()
                .map_err(|error| AppError::Import(error.without_url().to_string()))?;
        }
        hops += 1;
        let next = response
            .headers()
            .get(reqwest::header::LOCATION)
            .and_then(|value| value.to_str().ok())
            .and_then(|location| url.join(location).ok())
            .filter(|next| hops <= MAX_REDIRECTS && public_https(next))
            .ok_or_else(|| {
                AppError::Import("PGN redirect must use HTTPS and no credentials".into())
            })?;
        url = next;
    };
    if response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|kind| kind.starts_with("text/html") || kind.starts_with("application/json"))
    {
        return Err(AppError::Import(
            "The URL returned a web page or JSON instead of PGN.".into(),
        ));
    }
    if response
        .content_length()
        .is_some_and(|size| size > MAX_REMOTE_BYTES)
    {
        return Err(AppError::Import("The remote PGN exceeds 1 GiB.".into()));
    }

    // Download the complete response before importing to avoid partial archive writes on a network
    // disconnect. A temporary file keeps memory bounded and is released on every exit path.
    let mut file = tokio::fs::File::from_std(tempfile::tempfile()?);
    let mut received = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| AppError::Import(error.without_url().to_string()))?
    {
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
        import_reader(&backend, BufReader::new(file), platform, ImportMode::Manual)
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

    #[test]
    fn only_public_addresses_are_reachable() {
        for private in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.1",
            "169.254.169.254",
            "0.0.0.0",
            "100.64.0.1",
            "255.255.255.255",
            "224.0.0.1",
            "::1",
            "::",
            "fe80::1",
            "fd00::1",
            "::ffff:127.0.0.1",
            "::ffff:192.168.0.1",
        ] {
            assert!(!is_public_ip(private.parse().unwrap()), "{private}");
        }
        for public in [
            "1.1.1.1",
            "140.82.112.3",
            "2606:4700::1111",
            "::ffff:8.8.8.8",
        ] {
            assert!(is_public_ip(public.parse().unwrap()), "{public}");
        }
    }

    #[tokio::test]
    async fn private_and_local_hosts_are_refused_before_any_request() {
        for url in [
            "https://127.0.0.1/a.pgn",
            "https://[::1]/a.pgn",
            "https://192.168.1.10/a.pgn",
            "https://169.254.169.254/latest/meta-data",
            "https://localhost:8443/a.pgn",
            "https://printer.localhost/a.pgn",
        ] {
            let parsed = Url::parse(url).unwrap();
            assert!(ensure_public_host(&parsed).await.is_err(), "{url}");
        }
    }
}
