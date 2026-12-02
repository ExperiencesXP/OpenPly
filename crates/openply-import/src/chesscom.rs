//! chess.com Published-Data API: `/pub/player/{user}/games/archives` then each monthly archive.
//! Serial requests only (the API rate-limits parallel requests with 429). Keeps `time_class` as
//! the platform speed, `url` as the link, `uuid`/numeric id as external id.

use std::time::Duration;

use reqwest::header::{ACCEPT, RETRY_AFTER};
use serde_json::Value;
use time::OffsetDateTime;

use openply_core::{Color, Game, Platform, Speed, SpeedOrigin};

use crate::pgn::{parse_pgn, reidentify};
use crate::{ImportError, Result, USER_AGENT};

/// Published-Data API root (`https://www.chess.com/news/view/published-data-api`).
pub const DEFAULT_BASE_URL: &str = "https://api.chess.com/pub";

/// Longest `Retry-After` this client waits out. A longer one is reported as
/// [`ImportError::RateLimited`] rather than blocking the caller for an hour.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(60);
/// Wait used for a 429 that carries no usable `Retry-After` header.
const FALLBACK_RETRY_AFTER: Duration = Duration::from_secs(10);

// The archive index and monthly archives are cached separately (up to 12 hours).
// Revisit a two-day overlap so a cached response cannot advance past a recent finish.
const ARCHIVE_OVERLAP_MS: i64 = 2 * 24 * 60 * 60 * 1000;

pub struct ChessComClient {
    base: String,
    http: reqwest::Client,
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
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .build()
            .unwrap_or_default();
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
                .ok_or_else(|| ImportError::Format(format!("no games array at {url}")))?;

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
        let url = format!("{}/player/{user}/games/archives", self.base);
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
            .ok_or_else(|| ImportError::Format(format!("no archives array at {url}")))?;
        let mut archives: Vec<String> = entries
            .iter()
            .filter_map(Value::as_str)
            .filter(|entry| archive_path(entry).is_some())
            .map(str::to_string)
            .collect();
        archives.sort_by_key(|archive| archive_path(archive));
        if archives.is_empty() {
            return Err(ImportError::UserNotFound(user.to_string()));
        }
        Ok(archives)
    }

    /// The archive URL on this client's base, so a fixture base serves its own months.
    fn archive_url(&self, archive: &str) -> Result<String> {
        let path = archive_path(archive)
            .ok_or_else(|| ImportError::Format(format!("not a public archive URL: {archive}")))?;
        Ok(format!("{}/{}", self.base, path))
    }

    /// One JSON GET, with chess.com's documented 429 handling: a single retry after `Retry-After`.
    async fn get_json(&self, url: &str) -> Result<Value> {
        let mut retried = false;
        loop {
            let response = self
                .http
                .get(url)
                .header(ACCEPT, "application/json")
                .send()
                .await
                .map_err(|error| ImportError::Network(error.to_string()))?;
            let status = response.status();
            if status.is_success() {
                return response.json::<Value>().await.map_err(|error| {
                    ImportError::Format(format!("invalid JSON from {url}: {error}"))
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
                url: url.to_string(),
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
