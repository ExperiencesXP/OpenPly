//! chess.com Published-Data API: `/pub/player/{user}/games/archives` then each monthly archive.
//! Serial requests only (the API rate-limits parallel requests with 429). Keeps `time_class` as
//! the platform speed, `url` as the link, `uuid`/numeric id as external id.

use std::time::Duration;

use reqwest::header::{ACCEPT, RETRY_AFTER};
use serde_json::Value;
use time::OffsetDateTime;

use openply_core::{Color, Game, Platform, Speed, SpeedOrigin};

use crate::net::{failure, host_of, send};
use crate::pgn::{parse_pgn, reidentify};
use crate::{ImportError, Result, api_client, client_or_error, username_segment};

/// Published-Data API root (`https://www.chess.com/news/view/published-data-api`).
pub const DEFAULT_BASE_URL: &str = "https://api.chess.com/pub";

/// How messages name the platform.
const SERVICE: &str = "Chess.com";
/// Longest `Retry-After` this client waits out. A longer one is reported as
/// [`ImportError::RateLimited`] rather than blocking the caller for an hour.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
/// Whole-request bound for one archive download (on top of the client's connect/read timeouts).
const REQUEST_TIMEOUT: Duration = Duration::from_secs(5 * 60);
/// Wait used for a 429 that carries no usable `Retry-After` header.
const FALLBACK_RETRY_AFTER: Duration = Duration::from_secs(10);

// The archive index and monthly archives are cached separately (up to 12 hours).
// Revisit a two-day overlap so a cached response cannot advance past a recent finish.
const ARCHIVE_OVERLAP_MS: i64 = 2 * 24 * 60 * 60 * 1000;

pub struct ChessComClient {
    base: String,
    http: std::result::Result<reqwest::Client, String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncOptions {
    /// Only games that started at or after this Unix ms.
    pub since_ms: Option<i64>,
    /// Stop after this many games (newest first). None = all.
    pub max_games: Option<usize>,
}

impl ChessComClient {
    pub fn new() -> ChessComClient {
        ChessComClient::with_base_url(DEFAULT_BASE_URL)
    }

    /// Override the API base URL (tests point it at a local fixture server). The `/pub` root is
    /// appended when the argument does not already end with it, so both `https://api.chess.com`
    /// and `https://api.chess.com/pub` name the same API.
    pub fn with_base_url(base: &str) -> ChessComClient {
        let http = api_client();
        let base = base.trim_end_matches('/');
        let base = if base.ends_with("/pub") {
            base.to_string()
        } else {
            format!("{base}/pub")
        };
        ChessComClient { base, http }
    }

    /// The API root this client talks to.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    /// Newest-first games for `username`, calling `on_batch` after each monthly archive so the
    /// caller can store progressively.
    pub async fn fetch_games(
        &self,
        username: &str,
        options: &SyncOptions,
        now_ms: i64,
        on_batch: &mut (dyn FnMut(Vec<Game>) + Send),
    ) -> Result<usize> {
        self.fetch_archives(username, options, None, now_ms, on_batch)
            .await
    }

    /// Sync finished games since the previous successful scan began, with a cache overlap.
    pub async fn sync_finished_games(
        &self,
        username: &str,
        previous_scan_ms: Option<i64>,
        now_ms: i64,
        on_batch: &mut (dyn FnMut(Vec<Game>) + Send),
    ) -> Result<usize> {
        // A future checkpoint after a clock correction requires a backfill.
        let since_end_ms = previous_scan_ms
            .filter(|ms| *ms <= now_ms)
            .map(|ms| ms.saturating_sub(ARCHIVE_OVERLAP_MS));
        self.fetch_archives(
            username,
            &SyncOptions::default(),
            since_end_ms,
            now_ms,
            on_batch,
        )
        .await
    }

    async fn fetch_archives(
        &self,
        username: &str,
        options: &SyncOptions,
        since_end_ms: Option<i64>,
        now_ms: i64,
        on_batch: &mut (dyn FnMut(Vec<Game>) + Send),
    ) -> Result<usize> {
        let first_month = since_end_ms.or(options.since_ms).and_then(archive_month);
        let user = normalize_username(username)?;
        let archives = self.archives(&user).await?;

        let mut total = 0usize;
        // The archive list is oldest-first; the newest month is the one we want first.
        for archive in archives.iter().rev() {
            if reached_limit(options, total) {
                break;
            }
            let url = self.archive_url(archive)?;
            // Archives are keyed by UTC end month. Rows in earlier months cannot meet either
            // cutoff. The order of start times within or between archives is irrelevant.
            if first_month.as_ref().is_some_and(|month| {
                url.rsplit_once("/games/")
                    .is_some_and(|(_, path)| path < month.as_str())
            }) {
                break;
            }
            let payload = self.get_json(&url).await?;
            let entries = payload
                .get("games")
                .and_then(Value::as_array)
                .ok_or_else(|| {
                    ImportError::Format(format!("no games array from {}", host_of(&url)))
                })?;

            let mut batch = Vec::new();
            // The archive is ordered by end time, oldest first.
            for entry in entries.iter().rev() {
                if reached_limit(options, total + batch.len()) {
                    break;
                }
                if let Some(since) = since_end_ms
                    && end_time_ms(entry).is_some_and(|ended| ended < since)
                {
                    continue;
                }
                let Some(game) = read_game(entry, &user, now_ms) else {
                    continue;
                };
                if let Some(since) = options.since_ms
                    && game.started_at.is_some_and(|started| started < since)
                {
                    continue;
                }
                batch.push(game);
            }

            total += batch.len();
            if !batch.is_empty() {
                on_batch(batch);
            }
        }
        Ok(total)
    }

    async fn archives(&self, user: &str) -> Result<Vec<String>> {
        let url = format!(
            "{}/player/{}/games/archives",
            self.base,
            username_segment(user)?
        );
        let payload = match self.get_json(&url).await {
            Ok(payload) => payload,
            Err(ImportError::Http { status: 404, .. }) => {
                return Err(ImportError::UserNotFound(user.to_string()));
            }
            Err(error) => return Err(error),
        };
        let entries = payload
            .get("archives")
            .and_then(Value::as_array)
            .ok_or_else(|| {
                ImportError::Format(format!("no archives array from {}", host_of(&url)))
            })?;
        let mut archives: Vec<String> = entries
            .iter()
            .filter_map(Value::as_str)
            .filter(|entry| archive_path(entry).is_some())
            .map(str::to_string)
            .collect();
        archives.sort_by_key(|archive| archive_path(archive));
        // An unknown player is a 404 above. An account without games has an empty list, but a list
        // of which nothing can be read is not an empty account.
        if archives.is_empty() && !entries.is_empty() {
            return Err(ImportError::Format(format!(
                "no usable archives from {}",
                host_of(&url)
            )));
        }
        Ok(archives)
    }

    /// The archive URL on this client's base, so a fixture base serves its own months.
    fn archive_url(&self, archive: &str) -> Result<String> {
        let path = archive_path(archive)
            .ok_or_else(|| ImportError::Format("not a public archive URL".to_string()))?;
        Ok(format!("{}/{}", self.base, path))
    }

    /// One JSON GET, with chess.com's documented 429 handling: a single retry after `Retry-After`.
    async fn get_json(&self, url: &str) -> Result<Value> {
        let mut retried = false;
        loop {
            let request = client_or_error(&self.http)?
                .get(url)
                .header(ACCEPT, "application/json")
                // A monthly archive is one JSON document: bound the whole exchange too.
                .timeout(REQUEST_TIMEOUT);
            let response = send(SERVICE, request).await?;
            let status = response.status();
            if status.is_success() {
                let body = response
                    .bytes()
                    .await
                    .map_err(|error| failure(SERVICE, error))?;
                return serde_json::from_slice(&body).map_err(|error| {
                    ImportError::Format(format!("invalid JSON from {}: {error}", host_of(url)))
                });
            }
            if status.as_u16() == 429 {
                let wait = retry_after(&response).unwrap_or(FALLBACK_RETRY_AFTER);
                if !retried && wait <= MAX_RETRY_AFTER {
                    retried = true;
                    tokio::time::sleep(wait).await;
                    continue;
                }
                return Err(ImportError::RateLimited("chess.com".to_string()));
            }
            return Err(ImportError::Http {
                status: status.as_u16(),
                host: host_of(url),
            });
        }
    }
}

impl Default for ChessComClient {
    fn default() -> Self {
        ChessComClient::new()
    }
}

/// `player/<user>/games/<year>/<month>` from a published archive URL.
fn archive_path(archive: &str) -> Option<String> {
    let (_, path) = archive.split_once("/pub/")?;
    let mut segments = path.trim_end_matches('/').split('/');
    let root = segments.next()?;
    let user = segments.next()?;
    let games = segments.next()?;
    let year = segments.next()?;
    let month = segments.next()?;
    if segments.next().is_some()
        || !root.eq_ignore_ascii_case("player")
        || user.is_empty()
        || games != "games"
        || year.len() != 4
        || month.len() != 2
        || !year.chars().all(|c| c.is_ascii_digit())
        || !month.chars().all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(format!("player/{user}/games/{year}/{month}"))
}

fn archive_month(ms: i64) -> Option<String> {
    let date = OffsetDateTime::from_unix_timestamp_nanos(i128::from(ms) * 1_000_000).ok()?;
    (0..=9999)
        .contains(&date.year())
        .then(|| format!("{:04}/{:02}", date.year(), u8::from(date.month())))
}

fn end_time_ms(entry: &Value) -> Option<i64> {
    entry
        .get("end_time")
        .and_then(Value::as_i64)
        .and_then(|seconds| seconds.checked_mul(1000))
}

fn normalize_username(username: &str) -> Result<String> {
    let trimmed = username.trim();
    if trimmed.is_empty() {
        return Err(ImportError::Format("empty chess.com username".to_string()));
    }
    Ok(trimmed.to_ascii_lowercase())
}

fn reached_limit(options: &SyncOptions, count: usize) -> bool {
    options.max_games.is_some_and(|max| count >= max)
}

fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    let raw = response.headers().get(RETRY_AFTER)?.to_str().ok()?;
    let seconds: u64 = raw.trim().parse().ok()?;
    Some(Duration::from_secs(seconds))
}

/// One archive entry as a [`Game`], or `None` when it is not a standard-chess game we can parse.
fn read_game(entry: &Value, user: &str, now_ms: i64) -> Option<Game> {
    let rules = entry
        .get("rules")
        .and_then(Value::as_str)
        .unwrap_or("chess");
    if !rules.eq_ignore_ascii_case("chess") {
        tracing::debug!(rules, "skipping a non-standard chess.com variant");
        return None;
    }
    let pgn = entry
        .get("pgn")
        .and_then(Value::as_str)
        .filter(|pgn| !pgn.trim().is_empty())?;
    let url = entry.get("url").and_then(Value::as_str)?;

    let mut parsed = parse_pgn(pgn, Some(Platform::ChessCom), now_ms);
    let mut game = match parsed.len() {
        1 => match parsed.pop() {
            Some(Ok(game)) => game,
            Some(Err(error)) => {
                tracing::warn!(%error, %url, "skipping a chess.com game whose PGN does not parse");
                return None;
            }
            None => return None,
        },
        count => {
            tracing::warn!(games = count, %url, "skipping an archive entry with an unexpected PGN");
            return None;
        }
    };

    // The API's stated facts win over the PGN: `time_class` is the platform's own speed category.
    if let Some(speed) = entry
        .get("time_class")
        .and_then(Value::as_str)
        .and_then(parse_time_class)
    {
        game.time_control.speed = Some(speed);
        game.time_control.speed_origin = SpeedOrigin::Platform;
    }
    game.url = Some(url.to_string());
    reidentify(&mut game, Some(url));
    if let Some(uuid) = entry.get("uuid").and_then(Value::as_str)
        && game.external_id.as_deref() != Some(uuid)
    {
        // Same game, other server handle: kept so a record stored under the uuid still dedupes.
        game.alternate_ids.push(format!("chesscom:{uuid}"));
    }

    if let Some(rated) = entry.get("rated").and_then(Value::as_bool) {
        game.rated = Some(rated);
    }
    // `start_time` is authoritative when the archive carries it. Live games often only carry
    // `end_time`, which is the end of the game: fall back to it only when the PGN had no date.
    if let Some(started) = entry.get("start_time").and_then(Value::as_i64) {
        game.started_at = Some(started.saturating_mul(1000));
    } else if game.started_at.is_none() {
        game.started_at = end_time_ms(entry);
    }

    // Players: the API's names and ratings are authoritative, the PGN's may be stale.
    let mut user_color = None;
    for (side, color) in [("white", Color::White), ("black", Color::Black)] {
        let Some(player) = entry.get(side) else {
            continue;
        };
        let target = match color {
            Color::White => &mut game.white,
            Color::Black => &mut game.black,
        };
        if let Some(name) = player.get("username").and_then(Value::as_str) {
            target.name = name.to_string();
            if name.eq_ignore_ascii_case(user) {
                user_color = Some(color);
            }
        }
        if let Some(rating) = player
            .get("rating")
            .and_then(Value::as_u64)
            .and_then(|rating| u16::try_from(rating).ok())
        {
            target.rating = Some(rating);
        }
    }
    game.user_color = user_color;
    game.pgn = pgn.to_string();
    game.updated_at = now_ms;
    Some(game)
}

/// chess.com `time_class` → [`Speed`].
fn parse_time_class(value: &str) -> Option<Speed> {
    Some(match value.trim().to_ascii_lowercase().as_str() {
        "ultrabullet" => Speed::UltraBullet,
        "bullet" => Speed::Bullet,
        "blitz" => Speed::Blitz,
        "rapid" => Speed::Rapid,
        "classical" => Speed::Classical,
        "daily" => Speed::Daily,
        "correspondence" => Speed::Correspondence,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use super::*;

    /// A server that answers one request with 404 and reports its request line.
    fn recording_server() -> (String, std::sync::mpsc::Receiver<String>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let (sender, receiver) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut request = [0u8; 4096];
                let read = socket.read(&mut request).unwrap_or(0);
                let text = String::from_utf8_lossy(&request[..read]);
                let _ = sender.send(text.lines().next().unwrap_or_default().to_string());
                let _ = socket.write_all(b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\n\r\n");
            }
        });
        (format!("http://{address}"), receiver)
    }

    #[tokio::test]
    async fn the_username_cannot_reshape_the_request() {
        let (base, requests) = recording_server();
        let client = ChessComClient::with_base_url(&base);
        let result = client
            .fetch_games("x/../../other?y=1", &SyncOptions::default(), 0, &mut |_| {})
            .await;
        assert!(
            matches!(result, Err(ImportError::UserNotFound(_))),
            "{result:?}"
        );
        assert_eq!(
            requests.recv().unwrap(),
            "GET /pub/player/x%2F..%2F..%2Fother%3Fy%3D1/games/archives HTTP/1.1"
        );
        assert!(matches!(
            client
                .fetch_games("..", &SyncOptions::default(), 0, &mut |_| {})
                .await,
            Err(ImportError::UserNotFound(_))
        ));
    }
}
