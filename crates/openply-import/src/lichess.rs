//! Lichess export API: `GET /api/games/user/{user}` as NDJSON with `pgnInJson=true`,
//! `clocks=true`, `opening=true`. Keeps `speed` as the platform speed.
//!
//! [`LichessClient::with_evals`] adds `evals=true`, which makes Lichess write its own server
//! analysis into the PGN as `[%eval …]` comments for every game it analysed; the comments stay in
//! `Game::pgn` and [`crate::server_evals`] turns them into an analysis seed.
//!
//! The body is newline-delimited JSON and is read incrementally, so a long export starts arriving
//! in the first batch instead of after the whole download.

use reqwest::header::ACCEPT;

use openply_core::{Color, Game, Opening, Platform, Speed, SpeedOrigin};
use serde_json::Value;

use crate::chesscom::SyncOptions;
use crate::pgn::{parse_pgn, reidentify};
use crate::{ImportError, Result, USER_AGENT};

/// Lichess API root.
pub const DEFAULT_BASE_URL: &str = "https://lichess.org";

/// Games per `on_batch` call. Lichess hands out whole exports; 50 keeps each store small enough
/// that an interrupted sync keeps most of what it fetched.
const BATCH_SIZE: usize = 50;

pub struct LichessClient {
    base: String,
    http: reqwest::Client,
    /// Ask for Lichess's own analysis in the export (`evals=true`).
    evals: bool,
}

impl LichessClient {
    pub fn new() -> LichessClient {
        LichessClient::with_base_url(DEFAULT_BASE_URL)
    }

    pub fn with_base_url(base: &str) -> LichessClient {
        let http = reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .build()
            .unwrap_or_default();
        LichessClient {
            base: base.trim_end_matches('/').to_string(),
            http,
            evals: false,
        }
    }

    /// Include Lichess's server analysis (`evals=true`) in the export. Off by default: the setting
    /// that turns it on is the user's, and the annotations are only useful to an analysis run.
    pub fn with_evals(mut self, evals: bool) -> LichessClient {
        self.evals = evals;
        self
    }

    /// Whether this client asks for `evals=true`.
    pub fn wants_evals(&self) -> bool {
        self.evals
    }

    /// The API root this client talks to.
    pub fn base_url(&self) -> &str {
        &self.base
    }

    pub async fn fetch_games(
        &self,
        username: &str,
        options: &SyncOptions,
        now_ms: i64,
        on_batch: &mut (dyn FnMut(Vec<Game>) + Send),
    ) -> Result<usize> {
        let user = normalize_username(username)?;
        let url = self.export_url(&user, options);

        let mut response = self
            .http
            .get(&url)
            .header(ACCEPT, "application/x-ndjson")
            .send()
            .await
            .map_err(|error| ImportError::Network(error.to_string()))?;

        match response.status().as_u16() {
            200 => {}
            404 => return Err(ImportError::UserNotFound(user)),
            // Lichess asks clients to wait a full minute after a 429; retrying fast makes it worse.
            429 => return Err(ImportError::RateLimited("lichess.org".to_string())),
            status => {
                return Err(ImportError::Http {
                    status,
                    url: url.clone(),
                });
            }
        }

        let mut total = 0usize;
        let mut batch = Vec::new();
        let mut pending: Vec<u8> = Vec::new();

        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| ImportError::Network(error.to_string()))?
        {
            pending.extend_from_slice(&chunk);
            while let Some(end) = pending.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = pending.drain(..=end).collect();
                if let Some(game) = read_line(&line, &user, now_ms)? {
                    batch.push(game);
                    total += 1;
                    if batch.len() >= BATCH_SIZE {
                        on_batch(std::mem::take(&mut batch));
                    }
                }
                if reached_limit(options, total) {
                    break;
                }
            }
            if reached_limit(options, total) {
                break;
            }
        }
        // A body that does not end in a newline still carries one last game.
        if !reached_limit(options, total)
            && let Some(game) = read_line(&pending, &user, now_ms)?
        {
            batch.push(game);
            total += 1;
        }
        if !batch.is_empty() {
            on_batch(batch);
        }
        Ok(total)
    }

    fn export_url(&self, user: &str, options: &SyncOptions) -> String {
        let mut url = format!(
            "{}/api/games/user/{user}?pgnInJson=true&clocks=true&opening=true&moves=true",
            self.base
        );
        if let Some(since) = options.since_ms {
            url.push_str(&format!("&since={since}"));
        }
        if let Some(max) = options.max_games {
            url.push_str(&format!("&max={max}"));
        }
        if self.evals {
            url.push_str("&evals=true");
        }
        url
    }
}

impl Default for LichessClient {
    fn default() -> Self {
        LichessClient::new()
    }
}

fn normalize_username(username: &str) -> Result<String> {
    let trimmed = username.trim();
    if trimmed.is_empty() {
        return Err(ImportError::Format("empty Lichess username".to_string()));
    }
    Ok(trimmed.to_string())
}

fn reached_limit(options: &SyncOptions, count: usize) -> bool {
    options.max_games.is_some_and(|max| count >= max)
}

/// One NDJSON line as a [`Game`]; `Ok(None)` for blank lines and for games we intentionally skip.
fn read_line(line: &[u8], user: &str, now_ms: i64) -> Result<Option<Game>> {
    let line = std::str::from_utf8(line)
        .map_err(|error| ImportError::Format(format!("NDJSON line is not UTF-8: {error}")))?
        .trim();
    if line.is_empty() {
        return Ok(None);
    }
    let value: Value = serde_json::from_str(line)
        .map_err(|error| ImportError::Format(format!("invalid NDJSON line: {error}")))?;
    Ok(read_game(&value, user, now_ms))
}

/// One `{"id": …}` export record as a [`Game`], or `None` for variants and unparsable PGNs.
fn read_game(value: &Value, user: &str, now_ms: i64) -> Option<Game> {
    let variant = value
        .get("variant")
        .and_then(Value::as_str)
        .unwrap_or("standard");
    if !matches!(variant, "standard" | "fromPosition") {
        tracing::debug!(variant, "skipping a Lichess variant");
        return None;
    }
    let id = value.get("id").and_then(Value::as_str)?;
    let pgn = value
        .get("pgn")
        .and_then(Value::as_str)
        .filter(|pgn| !pgn.trim().is_empty())?;

    let mut parsed = parse_pgn(pgn, Some(Platform::Lichess), now_ms);
    let mut game = match parsed.len() {
        1 => match parsed.pop() {
            Some(Ok(game)) => game,
            Some(Err(error)) => {
                tracing::warn!(%error, id, "skipping a Lichess game whose PGN does not parse");
                return None;
            }
            None => return None,
        },
        count => {
            tracing::warn!(
                games = count,
                id,
                "skipping an export record with an unexpected PGN"
            );
            return None;
        }
    };

    let url = format!("https://lichess.org/{id}");
    game.url = Some(url.clone());
    reidentify(&mut game, Some(&url));

    if let Some(speed) = value
        .get("speed")
        .and_then(Value::as_str)
        .and_then(parse_speed)
    {
        game.time_control.speed = Some(speed);
        game.time_control.speed_origin = SpeedOrigin::Platform;
    }
    if let Some(rated) = value.get("rated").and_then(Value::as_bool) {
        game.rated = Some(rated);
    }
    if let Some(created) = value.get("createdAt").and_then(Value::as_i64) {
        game.started_at = Some(created);
    }
    if let Some(opening) = value.get("opening") {
        let eco = opening
            .get("eco")
            .and_then(Value::as_str)
            .map(str::to_string);
        let name = opening
            .get("name")
            .and_then(Value::as_str)
            .map(str::to_string);
        if eco.is_some() || name.is_some() {
            game.opening = Some(Opening {
                eco: eco.or_else(|| game.opening.as_ref().and_then(|o| o.eco.clone())),
                name: name.unwrap_or_else(|| {
                    game.opening
                        .as_ref()
                        .map(|opening| opening.name.clone())
                        .unwrap_or_default()
                }),
                book_plies: opening
                    .get("ply")
                    .and_then(Value::as_u64)
                    .and_then(|ply| u16::try_from(ply).ok()),
            });
        }
    }

    // Players: the export names and ratings are authoritative, the PGN's may be stale.
    let mut user_color = None;
    for (side, color) in [("white", Color::White), ("black", Color::Black)] {
        let Some(player) = value.get("players").and_then(|players| players.get(side)) else {
            continue;
        };
        let target = match color {
            Color::White => &mut game.white,
            Color::Black => &mut game.black,
        };
        if let Some(account) = player.get("user") {
            if let Some(name) = account.get("name").and_then(Value::as_str) {
                target.name = name.to_string();
                if name.eq_ignore_ascii_case(user) {
                    user_color = Some(color);
                }
            }
            if let Some(title) = account.get("title").and_then(Value::as_str) {
                target.title = Some(title.to_string());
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
    game.updated_at = now_ms;
    Some(game)
}

/// Lichess `speed` → [`Speed`].
fn parse_speed(value: &str) -> Option<Speed> {
    Some(match value.trim().to_ascii_lowercase().as_str() {
        "ultrabullet" => Speed::UltraBullet,
        "bullet" => Speed::Bullet,
        "blitz" => Speed::Blitz,
        "rapid" => Speed::Rapid,
        "classical" => Speed::Classical,
        "correspondence" => Speed::Correspondence,
        _ => return None,
    })
}
