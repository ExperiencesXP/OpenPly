//! Opt-in English opening notes from Wikibooks ("Chess Opening Theory", CC BY-SA 4.0).
//!
//! Nothing leaves the machine unless `cloud.opening_wikibooks` is turned on. When on, only the
//! opening moves played from the standard starting position are sent—never player names, game IDs,
//! accounts, custom FENs, or screenshot-derived positions.
//!
//! Answers (including "no page" misses) are cached in the existing `position_cache` table under the
//! `"wikibooks.opening.v1:"` prefix with expiry, so no archive schema change is required. Responses
//! are treated as untrusted: body size and timeout are strictly bounded, excerpts are converted to
//! plain text with scripts/HTML stripped, and page links are validated against `en.wikibooks.org`.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use openply_analysis::book::OpeningBook;
use openply_cloud::throttle::{Clock, SystemClock};
use openply_core::archive::Archive;
use reqwest::header::{ACCEPT, RETRY_AFTER};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::San;
use shakmaty::{Chess, EnPassantMode, Position};

use crate::error::AppError;

/// Default Wikimedia API root for English Wikibooks.
pub const DEFAULT_BASE_URL: &str = "https://en.wikibooks.org";

/// Generic app User-Agent complying with Wikimedia's User-Agent policy (no user details).
pub const USER_AGENT: &str = concat!(
    "OpenPly/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/ExperiencesXP/OpenPly)"
);

/// Exact licence reported by `en.wikibooks.org` (`meta=siteinfo&siprop=rightsinfo`).
pub const LICENSE_NAME: &str = "CC BY-SA 4.0";
pub const LICENSE_URL: &str = "https://creativecommons.org/licenses/by-sa/4.0/";

/// Archive `position_cache` namespace prefix (reuses existing table; no schema change).
pub const CACHE_PREFIX: &str = "wikibooks.opening.v1:";

/// Maximum opening depth accepted for a Wikibooks lookup (40 plies = 20 full moves).
pub const MAX_MOVES: usize = 40;

/// Largest response body read from Wikibooks (128 KiB).
pub const MAX_BODY_BYTES: usize = 128 * 1024;

/// Default total request timeout (connect + read).
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(8);
const CONNECT_TIMEOUT: Duration = Duration::from_secs(5);

/// Minimum gap between outbound Wikibooks requests (Wikimedia unauthenticated Action API etiquette).
const DEFAULT_MIN_INTERVAL_MS: i64 = 500;

/// Base and maximum pause after HTTP 429 / 503 rate limiting.
const DEFAULT_BACKOFF_MS: i64 = 60_000;
const MAX_BACKOFF_MS: i64 = 600_000;
/// Longest `Retry-After` that is honoured, so a broken header cannot switch the feature off for good.
const MAX_RETRY_AFTER_MS: i64 = 24 * 60 * 60 * 1000;

/// Cached hits refresh after 14 days; cached misses ("no page") expire after 7 days.
pub const HIT_TTL_MS: i64 = 14 * 24 * 60 * 60 * 1000;
pub const MISS_TTL_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// Shortest line taken for prose rather than an epigraph or a caption.
const MIN_PROSE_CHARS: usize = 40;

/// Maximum displayed excerpt length in Unicode scalar values.
const MAX_EXCERPT_CHARS: usize = 320;

/// Sanitized Wikibooks opening excerpt returned to the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WikibooksExcerpt {
    /// Sanitized plain-text excerpt in English (never raw HTML).
    pub text: String,
    /// Verified `https://en.wikibooks.org/wiki/...` page URL.
    pub page_url: String,
    /// Exact CC licence name (`"CC BY-SA 4.0"`).
    pub license: String,
    /// Exact CC licence URL.
    pub license_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct CachedWikibooks {
    fetched_at_ms: i64,
    hit: Option<WikibooksExcerpt>,
}

impl CachedWikibooks {
    fn is_fresh(&self, now_ms: i64) -> bool {
        let ttl = if self.hit.is_some() {
            HIT_TTL_MS
        } else {
            MISS_TTL_MS
        };
        now_ms.saturating_sub(self.fetched_at_ms) < ttl
    }
}

#[derive(Debug, Default)]
struct RateState {
    earliest_next_ms: i64,
    paused_until_ms: i64,
    consecutive_limits: u32,
}

/// Serial, rate-limited, caching client for Wikibooks "Chess Opening Theory".
pub struct WikibooksClient {
    base: String,
    http: std::result::Result<reqwest::Client, String>,
    gate: tokio::sync::Mutex<()>,
    rate: Mutex<RateState>,
    clock: Arc<dyn Clock>,
    min_interval_ms: i64,
    base_backoff_ms: i64,
    max_body_bytes: usize,
}

impl Default for WikibooksClient {
    fn default() -> Self {
        Self::with_base_url(DEFAULT_BASE_URL)
    }
}

impl WikibooksClient {
    pub fn with_base_url(base: &str) -> Self {
        Self::build(
            base,
            REQUEST_TIMEOUT,
            MAX_BODY_BYTES,
            DEFAULT_MIN_INTERVAL_MS,
            DEFAULT_BACKOFF_MS,
            Arc::new(SystemClock),
        )
    }

    fn build(
        base: &str,
        timeout: Duration,
        max_body_bytes: usize,
        min_interval_ms: i64,
        base_backoff_ms: i64,
        clock: Arc<dyn Clock>,
    ) -> Self {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            // The API answers directly. A redirect would send the moves somewhere else.
            .redirect(reqwest::redirect::Policy::none())
            .connect_timeout(CONNECT_TIMEOUT.min(timeout))
            .timeout(timeout)
            .build()
            .map_err(|error| format!("could not build Wikibooks HTTP client: {error}"));
        Self {
            base: base.trim_end_matches('/').to_string(),
            http,
            gate: tokio::sync::Mutex::new(()),
            rate: Mutex::new(RateState::default()),
            clock,
            min_interval_ms,
            base_backoff_ms,
            max_body_bytes,
        }
    }

    /// Look up the Wikibooks opening note for a validated standard-start opening move sequence.
    ///
    /// Returns `None` on missing page, offline, timeout, rate-limit backoff, or invalid payload —
    /// never errors out so the Analysis board falls back silently to OpenPly's own description.
    pub async fn lookup(
        &self,
        archive: &Arc<Mutex<Archive>>,
        moves: &[String],
    ) -> Option<WikibooksExcerpt> {
        let title = moves_to_title(moves)?;
        let cache_key = format!("{CACHE_PREFIX}{title}");
        let now = self.clock.now_ms();

        if let Some(cached) = read_cache(archive, &cache_key)
            && cached.is_fresh(now)
        {
            return cached.hit;
        }

        // Fast fail while paused after a 429/503 without blocking the caller.
        if self.is_paused(now) {
            return None;
        }

        let _gate = self.gate.lock().await;
        let now = self.clock.now_ms();
        if let Some(cached) = read_cache(archive, &cache_key)
            && cached.is_fresh(now)
        {
            return cached.hit;
        }
        if self.is_paused(now) {
            return None;
        }

        let wait_ms = self.spacing_wait_ms(now);
        if wait_ms > 0 {
            tokio::time::sleep(Duration::from_millis(u64::try_from(wait_ms).unwrap_or(500))).await;
        }
        let req_now = self.clock.now_ms();
        self.record_request(req_now);

        match self.fetch(&title).await {
            FetchOutcome::Hit(excerpt) => {
                write_cache(
                    archive,
                    &cache_key,
                    &CachedWikibooks {
                        fetched_at_ms: self.clock.now_ms(),
                        hit: Some(excerpt.clone()),
                    },
                );
                Some(excerpt)
            }
            FetchOutcome::Miss => {
                write_cache(
                    archive,
                    &cache_key,
                    &CachedWikibooks {
                        fetched_at_ms: self.clock.now_ms(),
                        hit: None,
                    },
                );
                None
            }
            FetchOutcome::Transient => None,
        }
    }

    fn is_paused(&self, now_ms: i64) -> bool {
        let rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        rate.paused_until_ms > now_ms
    }

    fn spacing_wait_ms(&self, now_ms: i64) -> i64 {
        let rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        (rate.earliest_next_ms - now_ms).max(0)
    }

    fn record_request(&self, now_ms: i64) {
        let mut rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        rate.earliest_next_ms = now_ms.saturating_add(self.min_interval_ms);
    }

    fn record_success(&self) {
        let mut rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        rate.consecutive_limits = 0;
        rate.paused_until_ms = 0;
    }

    fn record_rate_limit(&self, now_ms: i64, retry_after_ms: Option<i64>) {
        let mut rate = self.rate.lock().unwrap_or_else(|e| e.into_inner());
        let exp = rate.consecutive_limits.min(4);
        rate.consecutive_limits = rate.consecutive_limits.saturating_add(1);
        let backoff = self
            .base_backoff_ms
            .saturating_mul(1i64 << exp)
            .min(MAX_BACKOFF_MS);
        let pause = retry_after_ms
            .unwrap_or(0)
            .min(MAX_RETRY_AFTER_MS)
            .max(backoff);
        rate.paused_until_ms = now_ms.saturating_add(pause);
    }

    fn api_url(&self, title: &str) -> Option<reqwest::Url> {
        let mut url = reqwest::Url::parse(&format!("{}/w/api.php", self.base)).ok()?;
        url.query_pairs_mut()
            .append_pair("action", "query")
            .append_pair("prop", "extracts|info")
            .append_pair("inprop", "url")
            .append_pair("redirects", "1")
            .append_pair("explaintext", "1")
            .append_pair("exchars", "1200")
            .append_pair("exlimit", "1")
            .append_pair("titles", title)
            .append_pair("format", "json")
            .append_pair("formatversion", "2");
        Some(url)
    }

    async fn fetch(&self, title: &str) -> FetchOutcome {
        let Ok(http) = self.http.as_ref() else {
            return FetchOutcome::Transient;
        };
        let Some(url) = self.api_url(title) else {
            return FetchOutcome::Transient;
        };
        let response = match http
            .get(url)
            .header(ACCEPT, "application/json")
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(error) => {
                tracing::debug!(%error, "wikibooks lookup failed");
                return FetchOutcome::Transient;
            }
        };
        let status = response.status().as_u16();
        if status == 429 || status == 503 {
            let retry_after = parse_retry_after_ms(&response);
            self.record_rate_limit(self.clock.now_ms(), retry_after);
            tracing::debug!(status, ?retry_after, "wikibooks rate limited");
            return FetchOutcome::Transient;
        }
        if status != 200 {
            tracing::debug!(status, "wikibooks returned unexpected status");
            return FetchOutcome::Transient;
        }

        let Some(body) = read_bounded_body(response, self.max_body_bytes).await else {
            tracing::debug!("wikibooks response exceeded size limit or failed to read");
            return FetchOutcome::Transient;
        };
        let Ok(payload) = serde_json::from_str::<WikiApiResponse>(&body) else {
            tracing::debug!("wikibooks response was not valid JSON");
            return FetchOutcome::Transient;
        };
        // The API reports its own errors, rate limiting included, with status 200.
        if let Some(error) = payload.error {
            tracing::debug!(code = %error.code, "wikibooks returned an API error");
            if error.code == "ratelimited" {
                self.record_rate_limit(self.clock.now_ms(), None);
            }
            return FetchOutcome::Transient;
        }
        self.record_success();
        // Only a page marked missing is "no page"; any other shape is not worth remembering.
        let Some(page) = payload.query.and_then(|q| q.pages.into_iter().next()) else {
            return FetchOutcome::Transient;
        };
        if page.missing {
            return FetchOutcome::Miss;
        }
        let Some(text) = page.extract.as_deref().and_then(sanitize_extract) else {
            tracing::debug!("wikibooks page has no usable extract");
            return FetchOutcome::Transient;
        };
        let page_url = verified_page_url(
            page.canonicalurl.as_deref().or(page.fullurl.as_deref()),
            title,
        );
        FetchOutcome::Hit(WikibooksExcerpt {
            text,
            page_url,
            license: LICENSE_NAME.to_string(),
            license_url: LICENSE_URL.to_string(),
        })
    }
}

enum FetchOutcome {
    Hit(WikibooksExcerpt),
    Miss,
    Transient,
}

#[derive(Deserialize)]
struct WikiApiResponse {
    query: Option<WikiQuery>,
    error: Option<WikiError>,
}

#[derive(Deserialize)]
struct WikiError {
    #[serde(default)]
    code: String,
}

#[derive(Deserialize)]
struct WikiQuery {
    #[serde(default)]
    pages: Vec<WikiPage>,
}

#[derive(Deserialize)]
struct WikiPage {
    #[serde(default)]
    missing: bool,
    extract: Option<String>,
    fullurl: Option<String>,
    canonicalurl: Option<String>,
}

fn read_cache(archive: &Arc<Mutex<Archive>>, key: &str) -> Option<CachedWikibooks> {
    let guard = archive.lock().unwrap_or_else(|e| e.into_inner());
    match guard.get_cached_position(key) {
        Ok(Some(value)) => serde_json::from_value(value).ok(),
        _ => None,
    }
}

/// The excerpt last fetched for `moves`, however old: it is what the page shows.
pub(crate) fn cached_excerpt(
    archive: &Arc<Mutex<Archive>>,
    moves: &[String],
) -> Option<WikibooksExcerpt> {
    let title = moves_to_title(moves)?;
    read_cache(archive, &format!("{CACHE_PREFIX}{title}"))?.hit
}

#[cfg(test)]
pub(crate) fn store_excerpt(archive: &Arc<Mutex<Archive>>, moves: &[String], text: &str) {
    let title = moves_to_title(moves).unwrap();
    let hit = WikibooksExcerpt {
        text: text.to_string(),
        page_url: verified_page_url(None, &title),
        license: LICENSE_NAME.to_string(),
        license_url: LICENSE_URL.to_string(),
    };
    let entry = CachedWikibooks {
        fetched_at_ms: 0,
        hit: Some(hit),
    };
    write_cache(archive, &format!("{CACHE_PREFIX}{title}"), &entry);
}

fn write_cache(archive: &Arc<Mutex<Archive>>, key: &str, entry: &CachedWikibooks) {
    let Ok(value) = serde_json::to_value(entry) else {
        return;
    };
    let guard = archive.lock().unwrap_or_else(|e| e.into_inner());
    if let Err(error) = guard.put_cached_position(key, &value) {
        tracing::debug!(%error, "could not cache wikibooks opening note");
    }
}

fn parse_retry_after_ms(response: &reqwest::Response) -> Option<i64> {
    let raw = response.headers().get(RETRY_AFTER)?.to_str().ok()?;
    let seconds = raw.trim().parse::<i64>().ok()?;
    (seconds >= 0).then(|| seconds.saturating_mul(1000))
}

async fn read_bounded_body(mut response: reqwest::Response, max_bytes: usize) -> Option<String> {
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return None;
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if body.len().saturating_add(chunk.len()) > max_bytes {
            return None;
        }
        body.extend_from_slice(&chunk);
    }
    String::from_utf8(body).ok()
}

/// Replay `moves` (SAN) from the standard starting position and confirm the resulting position
/// belongs to the bundled opening book. Returns the resulting normalized FEN if valid & in book.
pub fn verify_standard_book_line(moves: &[String]) -> Option<String> {
    if moves.is_empty() || moves.len() > MAX_MOVES {
        return None;
    }
    let mut pos = Chess::default();
    for raw in moves {
        let san = San::from_ascii(raw.trim().as_bytes()).ok()?;
        let mv = san.to_move(&pos).ok()?;
        pos = pos.play(mv).ok()?;
    }
    let fen = Fen::from_position(&pos, EnPassantMode::Legal).to_string();
    OpeningBook::bundled().at(&fen)?;
    Some(fen)
}

/// Convert a sequence of SAN moves from the standard starting position into a Wikibooks
/// `Chess_Opening_Theory/...` page title. Rejects empty, oversized, or non-SAN tokens.
pub fn moves_to_title(moves: &[String]) -> Option<String> {
    if moves.is_empty() || moves.len() > MAX_MOVES {
        return None;
    }
    let mut title = String::from("Chess_Opening_Theory");
    for (index, raw) in moves.iter().enumerate() {
        let trimmed = raw.trim();
        let clean = trimmed.trim_end_matches(['+', '#']);
        if clean.is_empty()
            || clean.len() > 8
            || !clean.bytes().all(|b| {
                matches!(
                    b,
                    b'a'..=b'h' | b'1'..=b'8' | b'K' | b'Q' | b'R' | b'B' | b'N' | b'O' | b'x' | b'-' | b'='
                )
            })
        {
            return None;
        }
        let move_no = index / 2 + 1;
        if index % 2 == 0 {
            title.push_str(&format!("/{move_no}._{clean}"));
        } else {
            title.push_str(&format!("/{move_no}...{clean}"));
        }
    }
    Some(title)
}

/// Validate that a URL returned by the API is an `https://en.wikibooks.org/wiki/...` URL.
/// Falls back to a safely built URL for `fallback_title` if the response URL is missing or untrusted.
pub fn verified_page_url(candidate: Option<&str>, fallback_title: &str) -> String {
    if let Some(url) = candidate.and_then(external_page)
        && url.host_str() == Some("en.wikibooks.org")
    {
        return url.to_string();
    }
    format!("https://en.wikibooks.org/wiki/{fallback_title}")
}

/// Whether `raw` is a page this module links to: an English Wikibooks page or a Creative Commons
/// licence. Returns the parsed form, which holds no quotes, spaces or control characters.
fn external_page(raw: &str) -> Option<reqwest::Url> {
    let url = reqwest::Url::parse(raw).ok()?;
    let page = matches!(
        (url.host_str(), url.path()),
        (Some("en.wikibooks.org"), path) if path.starts_with("/wiki/")
    ) || matches!(
        (url.host_str(), url.path()),
        (Some("creativecommons.org"), path) if path.starts_with("/licenses/")
    );
    (page
        && url.scheme() == "https"
        && url.port().is_none()
        && url.username().is_empty()
        && url.password().is_none()
        && !url.as_str().contains(['"', '\'']))
    .then_some(url)
}

/// OpenPly's own pages, as Settings links to them (`aboutSection.ts`).
const OWN_PAGES: [&str; 5] = [
    "https://openply.app/",
    "https://openply.app/discord",
    "https://github.com/ExperiencesXP/OpenPly",
    "https://github.com/ExperiencesXP/OpenPly/issues",
    "https://github.com/ExperiencesXP/OpenPly/releases",
];

fn allowed_link(raw: &str) -> Option<reqwest::Url> {
    if raw == "https://lichess.org/api#tag/Opening-Explorer"
        || OWN_PAGES.contains(&raw)
        || crate::voice_models::catalog()
            .iter()
            .any(|model| model.source == raw || model.model_card.as_deref() == Some(raw))
    {
        return reqwest::Url::parse(raw).ok();
    }
    external_page(raw)
}

/// The webview blocks new windows. Only open destinations approved by the desktop.
#[tauri::command(rename_all = "snake_case")]
pub async fn open_external_link(url: String) -> Result<(), AppError> {
    let page =
        allowed_link(&url).ok_or_else(|| AppError::Invalid("unsupported external link".into()))?;
    crate::diagnostics::open_with_os(page.as_str())
        .map_err(|error| AppError::Invalid(format!("could not open the browser: {error}")))
}

/// First real paragraph of an untrusted extract as plain text of at most [`MAX_EXCERPT_CHARS`].
///
/// The API is asked for plain text, in which every line is a paragraph, but nothing relies on that:
/// markup is dropped here, and the UI only ever inserts the result as text.
pub fn sanitize_extract(raw: &str) -> Option<String> {
    without_markup(raw)
        .lines()
        .map(clean_line)
        .find(|line| is_prose(line))
        .map(|line| truncate_excerpt(&line, MAX_EXCERPT_CHARS))
}

/// Untrusted text in any script as one plain line, without markup or invisible characters. The two
/// joiners stay: Persian and several Indian languages are misspelt without them.
pub(crate) fn plain_paragraph(raw: &str) -> String {
    visible_line(&without_markup(raw), |c| JOINERS.contains(&c))
}

fn without_markup(raw: &str) -> String {
    let mut text = raw.to_string();
    for (open, close) in [
        ("<script", "</script>"),
        ("<style", "</style>"),
        ("<!--", "-->"),
    ] {
        text = strip_blocks(&text, open, close);
    }
    strip_tags(&text)
}

/// Headings, table rows, epigraphs and other short lines are not an opening description.
fn is_prose(line: &str) -> bool {
    line.chars().count() >= MIN_PROSE_CHARS && !line.starts_with(['=', '|', '!', '{', '['])
}

/// Drop everything from `open` to `close`, or to the end when it is never closed.
fn strip_blocks(input: &str, open: &str, close: &str) -> String {
    // ASCII lowercasing keeps byte offsets valid for `input`.
    let lower = input.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut cursor = 0;
    while let Some(start) = lower[cursor..].find(open).map(|at| cursor + at) {
        out.push_str(&input[cursor..start]);
        match lower[start..].find(close) {
            Some(end) => cursor = start + end + close.len(),
            None => return out,
        }
    }
    out.push_str(&input[cursor..]);
    out
}

/// Remove tags. A `<` that does not begin one, as in "a < b", is kept.
fn strip_tags(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut rest = input;
    while let Some(start) = rest.find('<') {
        out.push_str(&rest[..start]);
        rest = &rest[start..];
        let is_tag = rest[1..].starts_with(|c: char| c.is_ascii_alphabetic() || c == '/');
        if !is_tag {
            out.push('<');
            rest = &rest[1..];
        } else if let Some(end) = rest.find('>') {
            rest = &rest[end + 1..];
        } else {
            return out;
        }
    }
    out.push_str(rest);
    out
}

/// Zero-width non-joiner and joiner.
pub(crate) const JOINERS: [char; 2] = ['\u{200C}', '\u{200D}'];

/// Collapse whitespace and drop control characters and invisible ones that can reorder text.
fn clean_line(line: &str) -> String {
    visible_line(line, |_| false)
}

fn visible_line(line: &str, keep: fn(char) -> bool) -> String {
    let visible: String = line
        .chars()
        .filter(|c| {
            c.is_whitespace()
                || keep(*c)
                || !(c.is_control()
                    || matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}'))
        })
        .collect();
    visible.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn truncate_excerpt(text: &str, max_chars: usize) -> String {
    let Some((cut, _)) = text.char_indices().nth(max_chars) else {
        return text.to_string();
    };
    let slice = &text[..cut];
    // Prefer a sentence end past half the budget. The dot of a move number ("3. d4") is not one.
    let sentence_end = slice.rmatch_indices(['.', '!', '?']).find(|(at, _)| {
        let word = slice[..*at].rsplit(' ').next().unwrap_or_default();
        text[at + 1..].starts_with(' ') && !word.bytes().all(|b| b.is_ascii_digit())
    });
    if let Some((end, _)) = sentence_end
        && end >= slice.len() / 2
    {
        return slice[..=end].to_string();
    }
    let words = slice.rfind(' ').map_or(slice, |at| &slice[..at]);
    format!("{}…", words.trim_end_matches([',', ';', ':']))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_cloud::throttle::ManualClock;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    /// Status, extra headers, body and delay.
    type Reply = (u16, Vec<(String, String)>, String, Duration);

    async fn serve_responses(
        responses: Vec<Reply>,
    ) -> (String, Arc<AtomicUsize>, tokio::task::JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let hits_clone = hits.clone();
        let handle = tokio::spawn(async move {
            for (status, headers, body, delay) in responses {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                hits_clone.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let _ = socket.read(&mut buf).await;
                if !delay.is_zero() {
                    tokio::time::sleep(delay).await;
                }
                let reason = match status {
                    200 => "OK",
                    404 => "Not Found",
                    429 => "Too Many Requests",
                    503 => "Service Unavailable",
                    _ => "Error",
                };
                let mut resp = format!(
                    "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n",
                    body.len()
                );
                for (k, v) in headers {
                    resp.push_str(&format!("{k}: {v}\r\n"));
                }
                resp.push_str("\r\n");
                resp.push_str(&body);
                let _ = socket.write_all(resp.as_bytes()).await;
            }
        });
        (format!("http://{addr}"), hits, handle)
    }

    fn temp_archive() -> (tempfile::TempDir, Arc<Mutex<Archive>>) {
        let dir = tempfile::tempdir().unwrap();
        let archive = Arc::new(Mutex::new(
            Archive::open(&dir.path().join("openply.sqlite")).unwrap(),
        ));
        (dir, archive)
    }

    fn sample_moves() -> Vec<String> {
        vec!["e4".into(), "c5".into()]
    }

    #[test]
    fn user_agent_is_generic_and_identifies_app() {
        assert!(USER_AGENT.starts_with("OpenPly/"));
        assert!(USER_AGENT.contains("github.com/ExperiencesXP/OpenPly"));
    }

    #[test]
    fn moves_to_title_formats_san_and_rejects_bad_tokens() {
        assert_eq!(
            moves_to_title(&["e4".into(), "c5".into(), "Nf3".into(), "d6".into()]).as_deref(),
            Some("Chess_Opening_Theory/1._e4/1...c5/2._Nf3/2...d6")
        );
        // Check and mate symbols are stripped.
        assert_eq!(
            moves_to_title(&[
                "d4".into(),
                "Nf6".into(),
                "c4".into(),
                "e6".into(),
                "Nf3".into(),
                "Bb4+".into()
            ])
            .as_deref(),
            Some("Chess_Opening_Theory/1._d4/1...Nf6/2._c4/2...e6/3._Nf3/3...Bb4")
        );
        assert!(moves_to_title(&[]).is_none());
        assert!(moves_to_title(&["../etc".into()]).is_none());
        assert!(moves_to_title(&["e4?foo=bar".into()]).is_none());
        assert!(moves_to_title(&vec!["e4".into(); MAX_MOVES + 1]).is_none());
    }

    #[test]
    fn verify_standard_book_line_accepts_book_and_rejects_off_book_or_illegal() {
        assert!(verify_standard_book_line(&["e4".into(), "c5".into()]).is_some());
        assert!(verify_standard_book_line(&[]).is_none());
        // Illegal move from start.
        assert!(verify_standard_book_line(&["e5".into()]).is_none());
        // Off-book move sequence.
        assert!(
            verify_standard_book_line(&[
                "a3".into(),
                "h6".into(),
                "h3".into(),
                "a6".into(),
                "a4".into(),
                "h5".into(),
            ])
            .is_none()
        );
    }

    #[test]
    fn sanitize_extract_strips_scripts_styles_html_and_headings() {
        let dirty = "\n== 1...c5 · Test Heading ==\n<script>alert('xss')</script><style>body{display:none}</style><!-- comment --><img src=\"https://evil.example/x.png\" onerror=\"boom()\"><b>Invented test opening note</b> explaining central control and piece development cleanly.\n\n=== Second section ===\nMore text that follows.";
        let clean = sanitize_extract(dirty).expect("sanitized excerpt");
        assert_eq!(
            clean,
            "Invented test opening note explaining central control and piece development cleanly."
        );
        assert!(!clean.contains('<'));
        assert!(!clean.contains("script"));
        assert!(!clean.contains("evil.example"));
    }

    #[test]
    fn sanitize_extract_takes_the_first_paragraph_after_an_epigraph() {
        let raw = "\n== 1. e4 · Test ==\nInvented motto.\nNobody Inparticular\nAn invented first paragraph about the king's pawn.\nA second invented paragraph that must not be joined on.";
        assert_eq!(
            sanitize_extract(raw).as_deref(),
            Some("An invented first paragraph about the king's pawn.")
        );
        assert_eq!(sanitize_extract("== Only a heading ==\nToo short."), None);
    }

    #[test]
    fn sanitize_extract_keeps_comparisons_and_drops_invisible_and_unclosed_markup() {
        assert_eq!(
            sanitize_extract("Invented note:\u{202E} material 3 < 5 favours the\u{7} side with\tmore pawns.<img src=x")
                .as_deref(),
            Some("Invented note: material 3 < 5 favours the side with more pawns.")
        );
        assert_eq!(
            sanitize_extract("<SCRIPT>never closed, long enough to look like real prose"),
            None
        );
    }

    #[test]
    fn long_excerpts_never_end_at_a_move_number() {
        let sentence = "Invented filler words about the centre and quick development. ";
        let raw = format!(
            "{}White then continues with 3. d4 cxd4 4. Nxd4 and more invented words follow here, on and on",
            sentence.repeat(4)
        );
        let short = sanitize_extract(&raw).unwrap();
        assert!(short.chars().count() <= MAX_EXCERPT_CHARS);
        assert!(short.ends_with("development."), "{short}");
        let unbroken = sanitize_extract(&"word ".repeat(200)).unwrap();
        assert!(unbroken.ends_with("word…"), "{unbroken}");
    }

    #[test]
    fn verified_page_url_rejects_javascript_and_foreign_hosts() {
        let fallback = "Chess_Opening_Theory/1._e4/1...c5";
        assert_eq!(
            verified_page_url(Some("javascript:alert(1)"), fallback),
            "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5"
        );
        assert_eq!(
            verified_page_url(Some("https://evil.example/wiki/Foo"), fallback),
            "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5"
        );
        assert_eq!(
            verified_page_url(Some("http://en.wikibooks.org/wiki/Foo"), fallback),
            "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5"
        );
        assert_eq!(
            verified_page_url(
                Some("https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5"),
                fallback
            ),
            "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5"
        );
    }

    #[test]
    fn only_openplys_exact_own_pages_open() {
        for page in OWN_PAGES {
            assert_eq!(allowed_link(page).unwrap().as_str(), page);
            assert!(allowed_link(&format!("{page}?next=x")).is_none());
        }
        for other in [
            "http://openply.app/",
            "https://openply.app.example.com/",
            "https://openply.app@example.com/",
            "https://github.com/ExperiencesXP/Other",
        ] {
            assert!(allowed_link(other).is_none(), "{other}");
        }
    }

    #[test]
    fn only_exact_explorer_and_voice_links_extend_the_allow_list() {
        let explorer = "https://lichess.org/api#tag/Opening-Explorer";
        assert!(allowed_link(explorer).is_some());
        assert!(allowed_link("https://lichess.org/api").is_none());
        for model in crate::voice_models::catalog() {
            for link in std::iter::once(&model.source).chain(&model.model_card) {
                assert_eq!(allowed_link(link).unwrap().as_str(), link);
                assert!(allowed_link(&format!("{link}?other")).is_none());
            }
            assert!(allowed_link(&model.files[0].url).is_none());
        }
    }

    #[test]
    fn only_wikibooks_and_licence_pages_open_in_the_browser() {
        for good in [
            "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5",
            LICENSE_URL,
        ] {
            assert_eq!(external_page(good).unwrap().as_str(), good);
        }
        for bad in [
            "http://en.wikibooks.org/wiki/X",
            "https://en.wikibooks.org/w/api.php",
            "https://en.wikibooks.org.evil.example/wiki/X",
            "https://user@en.wikibooks.org/wiki/X",
            "https://en.wikibooks.org:8443/wiki/X",
            "https://en.wikibooks.org/wiki/X' & calc",
            "file:///C:/Windows/System32/calc.exe",
            "calc.exe",
        ] {
            assert!(external_page(bad).is_none(), "{bad}");
        }
    }

    #[tokio::test]
    async fn caches_hits_and_misses_with_expiry() {
        let (_dir, archive) = temp_archive();
        let clock = Arc::new(ManualClock::new(10_000));
        let hit_body = serde_json::json!({
            "query": {
                "pages": [{
                    "pageid": 1,
                    "title": "Chess Opening Theory/1. e4/1...c5",
                    "extract": "\n== Heading ==\nInvented opening commentary for automated testing only.",
                    "canonicalurl": "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5"
                }]
            }
        })
        .to_string();
        let miss_body = serde_json::json!({
            "query": {
                "pages": [{
                    "missing": true,
                    "title": "Chess Opening Theory/1. f3"
                }]
            }
        })
        .to_string();
        let refreshed_body = serde_json::json!({
            "query": {
                "pages": [{
                    "pageid": 2,
                    "title": "Chess Opening Theory/1. f3",
                    "extract": "Invented refreshed note after cache expiry for testing.",
                    "canonicalurl": "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._f3"
                }]
            }
        })
        .to_string();
        let (base, hits, handle) = serve_responses(vec![
            (200, vec![], hit_body, Duration::ZERO),
            (200, vec![], miss_body, Duration::ZERO),
            (200, vec![], refreshed_body, Duration::ZERO),
        ])
        .await;
        let client = WikibooksClient::build(
            &base,
            Duration::from_secs(2),
            MAX_BODY_BYTES,
            0,
            1_000,
            clock.clone(),
        );

        let first = client.lookup(&archive, &sample_moves()).await.unwrap();
        assert_eq!(
            first.text,
            "Invented opening commentary for automated testing only."
        );
        assert_eq!(first.license, LICENSE_NAME);
        assert_eq!(first.license_url, LICENSE_URL);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Second lookup hits archive cache without HTTP.
        let cached = client.lookup(&archive, &sample_moves()).await.unwrap();
        assert_eq!(cached, first);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        // Missing page is cached and does not re-query before MISS_TTL_MS.
        let missing_moves = vec!["f3".to_string()];
        assert!(client.lookup(&archive, &missing_moves).await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(client.lookup(&archive, &missing_moves).await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 2);

        // After MISS_TTL_MS expires, the client checks again.
        clock.advance(MISS_TTL_MS + 1);
        let refreshed = client.lookup(&archive, &missing_moves).await.unwrap();
        assert_eq!(
            refreshed.text,
            "Invented refreshed note after cache expiry for testing."
        );
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        handle.abort();
    }

    #[tokio::test]
    async fn only_a_missing_page_is_remembered_as_no_page() {
        let (_dir, archive) = temp_archive();
        let page = |extract: &str| {
            serde_json::json!({ "query": { "pages": [{ "pageid": 1, "extract": extract }] } })
                .to_string()
        };
        let text = "Invented opening commentary for automated testing only.";
        let (base, hits, handle) = serve_responses(vec![
            (200, vec![], page("== Heading ==\nStub."), Duration::ZERO),
            (404, vec![], "not the API".into(), Duration::ZERO),
            (200, vec![], page(text), Duration::ZERO),
        ])
        .await;
        let client = WikibooksClient::build(
            &base,
            Duration::from_secs(2),
            MAX_BODY_BYTES,
            0,
            1_000,
            Arc::new(ManualClock::new(10_000)),
        );
        assert!(client.lookup(&archive, &sample_moves()).await.is_none());
        assert!(client.lookup(&archive, &sample_moves()).await.is_none());
        let found = client.lookup(&archive, &sample_moves()).await.unwrap();
        assert_eq!(found.text, text);
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        handle.abort();
    }

    #[tokio::test]
    async fn handles_offline_timeout_rate_limit_oversized_and_malicious_responses() {
        let (_dir, archive) = temp_archive();
        let clock = Arc::new(ManualClock::new(100_000));

        // 1. Offline / closed port -> None, not cached as miss.
        let offline = WikibooksClient::build(
            "http://127.0.0.1:1",
            Duration::from_millis(400),
            MAX_BODY_BYTES,
            0,
            1_000,
            clock.clone(),
        );
        assert!(offline.lookup(&archive, &sample_moves()).await.is_none());

        // 2. Timeout -> None.
        let (slow_base, _, slow_handle) =
            serve_responses(vec![(200, vec![], "{}".into(), Duration::from_millis(600))]).await;
        let timeout_client = WikibooksClient::build(
            &slow_base,
            Duration::from_millis(120),
            MAX_BODY_BYTES,
            0,
            1_000,
            clock.clone(),
        );
        assert!(
            timeout_client
                .lookup(&archive, &sample_moves())
                .await
                .is_none()
        );
        slow_handle.abort();

        // 3. Rate limit (429 with Retry-After) -> backs off, skips second call, resumes after backoff.
        let ok_body = serde_json::json!({
            "query": {
                "pages": [{
                    "pageid": 1,
                    "extract": "Invented recovery text after rate limit backoff.",
                    "canonicalurl": "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._e4/1...c5"
                }]
            }
        })
        .to_string();
        let (rl_base, rl_hits, rl_handle) = serve_responses(vec![
            (
                429,
                vec![("Retry-After".into(), "5".into())],
                "{}".into(),
                Duration::ZERO,
            ),
            (200, vec![], ok_body, Duration::ZERO),
        ])
        .await;
        let rl_client = WikibooksClient::build(
            &rl_base,
            Duration::from_secs(2),
            MAX_BODY_BYTES,
            0,
            2_000,
            clock.clone(),
        );
        assert!(rl_client.lookup(&archive, &sample_moves()).await.is_none());
        assert_eq!(rl_hits.load(Ordering::SeqCst), 1);
        // Still within 5s Retry-After window -> skipped without contacting server.
        clock.advance(4_000);
        assert!(rl_client.lookup(&archive, &sample_moves()).await.is_none());
        assert_eq!(rl_hits.load(Ordering::SeqCst), 1);
        // Past Retry-After -> succeeds.
        clock.advance(2_000);
        assert!(rl_client.lookup(&archive, &sample_moves()).await.is_some());
        assert_eq!(rl_hits.load(Ordering::SeqCst), 2);
        rl_handle.abort();

        // 4. Oversized response -> rejected, returns None.
        let big_body = "x".repeat(512);
        let (big_base, _, big_handle) =
            serve_responses(vec![(200, vec![], big_body, Duration::ZERO)]).await;
        let small_cap = WikibooksClient::build(
            &big_base,
            Duration::from_secs(2),
            128,
            0,
            1_000,
            clock.clone(),
        );
        assert!(
            small_cap
                .lookup(&archive, &["d4".to_string()])
                .await
                .is_none()
        );
        big_handle.abort();

        // 5. Malicious payload (XSS + javascript URL) -> sanitized plain text & safe wikibooks URL.
        let evil_body = serde_json::json!({
            "query": {
                "pages": [{
                    "pageid": 9,
                    "extract": "<script>steal()</script><img src=x onerror=alert(1)>Invented safe opening summary after stripping hostile markup.",
                    "canonicalurl": "javascript:alert(1)"
                }]
            }
        })
        .to_string();
        let (evil_base, _, evil_handle) =
            serve_responses(vec![(200, vec![], evil_body, Duration::ZERO)]).await;
        let evil_client = WikibooksClient::build(
            &evil_base,
            Duration::from_secs(2),
            MAX_BODY_BYTES,
            0,
            1_000,
            clock,
        );
        let cleaned = evil_client
            .lookup(&archive, &["c4".to_string()])
            .await
            .unwrap();
        assert_eq!(
            cleaned.text,
            "Invented safe opening summary after stripping hostile markup."
        );
        assert_eq!(
            cleaned.page_url,
            "https://en.wikibooks.org/wiki/Chess_Opening_Theory/1._c4"
        );
        evil_handle.abort();
    }

    #[tokio::test]
    async fn api_errors_and_redirects_are_not_remembered_as_missing_pages() {
        let (_dir, archive) = temp_archive();
        let clock = Arc::new(ManualClock::new(100_000));
        let limited = r#"{"error":{"code":"ratelimited","info":"invented"}}"#.to_string();
        let (base, hits, handle) = serve_responses(vec![
            (
                302,
                vec![("Location".into(), "/elsewhere".into())],
                String::new(),
                Duration::ZERO,
            ),
            (200, vec![], limited, Duration::ZERO),
            (
                200,
                vec![],
                r#"{"query":{"pages":[{"missing":true}]}}"#.into(),
                Duration::ZERO,
            ),
        ])
        .await;
        let client = WikibooksClient::build(
            &base,
            Duration::from_secs(2),
            MAX_BODY_BYTES,
            0,
            1_000,
            clock.clone(),
        );
        // The redirect is not followed and not cached.
        assert!(client.lookup(&archive, &sample_moves()).await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        // Rate limited inside a 200 response: not cached, and the client pauses.
        assert!(client.lookup(&archive, &sample_moves()).await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        assert!(client.lookup(&archive, &sample_moves()).await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 2);
        clock.advance(1_001);
        assert!(client.lookup(&archive, &sample_moves()).await.is_none());
        assert_eq!(hits.load(Ordering::SeqCst), 3);
        handle.abort();
    }

    /// `cargo test -p openply live_wikibooks -- --ignored --nocapture`
    #[tokio::test]
    #[ignore = "contacts the live Wikibooks service"]
    async fn live_wikibooks_lookup() {
        let (_dir, archive) = temp_archive();
        let client = WikibooksClient::default();
        for line in [
            "e4",
            "e4 c5",
            "e4 c5 Nf3 d6 d4 cxd4 Nxd4 Nf6 Nc3 a6",
            "h4 a5 h5",
        ] {
            let moves: Vec<String> = line.split(' ').map(String::from).collect();
            println!("{line}: {:#?}", client.lookup(&archive, &moves).await);
        }
    }
}
