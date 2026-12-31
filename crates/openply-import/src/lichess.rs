//! Lichess export API: `GET /api/games/user/{user}` as NDJSON with `pgnInJson=true`,
//! `clocks=true`, `opening=true`. Keeps `speed` as the platform speed.
//!
//! [`LichessClient::with_evals`] adds `evals=true`, which makes Lichess write its own server
//! analysis into the PGN as `[%eval …]` comments for every game it analysed; the comments stay in
//! `Game::pgn` and [`crate::server_evals`] turns them into an analysis seed.
//!
//! The body is newline-delimited JSON and is read incrementally, so a long export starts arriving
//! in the first batch instead of after the whole download.

use std::collections::{BTreeMap, BTreeSet};
use std::net::IpAddr;
use std::time::Duration;

use reqwest::RequestBuilder;
use reqwest::header::{ACCEPT, AUTHORIZATION, CONTENT_TYPE, HeaderValue};

use openply_core::archive::AccountSyncCheckpoint;
use openply_core::{Color, Game, Platform, Speed, SpeedOrigin};
use serde_json::Value;

use crate::chesscom::SyncOptions;
use crate::net::{failure, host_of, send};
use crate::pgn::{parse_pgn, reidentify};
use crate::{
    ImportError, READ_TIMEOUT, Result, api_client_builder, client_or_error, username_segment,
};

/// How messages name the platform.
const SERVICE: &str = "Lichess";

/// Lichess API root.
pub const DEFAULT_BASE_URL: &str = "https://lichess.org";

/// Games per `on_batch` call. Lichess hands out whole exports; 50 keeps each store small enough
/// that an interrupted sync keeps most of what it fetched.
const BATCH_SIZE: usize = 50;
const MAX_IDS: usize = 300;

// Keep recent creations in the normal export's window to allow for replication lag
// and clock differences when taking the ongoing-game snapshot.
const CREATION_OVERLAP_MS: i64 = 5 * 60 * 1000;
/// How long a pending game may be missing from every Lichess answer before it counts as deleted. A
/// game still being played is listed as ongoing however slow it is, so this only has to outlast a
/// replica that lags or an outage.
const ABSENT_LIMIT_MS: i64 = 14 * 24 * 60 * 60 * 1000;
const EXPORT_QUERY: &str = "pgnInJson=true&clocks=true&opening=true&moves=true";

#[derive(Clone, PartialEq, Eq)]
struct AllowedOrigin {
    scheme: String,
    host: String,
    port: Option<u16>,
}

impl AllowedOrigin {
    fn from_url(url: &reqwest::Url) -> Option<Self> {
        if !url.username().is_empty() || url.password().is_some() {
            return None;
        }
        let host = url.host_str()?.to_ascii_lowercase();
        Some(Self {
            scheme: url.scheme().to_ascii_lowercase(),
            host,
            port: url.port_or_known_default(),
        })
    }

    fn matches(&self, url: &reqwest::Url) -> bool {
        Self::from_url(url).is_some_and(|other| other == *self)
    }

    /// Tokens may only be sent to `https://lichess.org` (default port 443), or to an IP loopback
    /// literal (`127.0.0.1` / `[::1]`) for local contract tests.
    fn allows_token(&self) -> bool {
        if self.scheme == "https" && self.host == "lichess.org" && self.port == Some(443) {
            return true;
        }
        let host_ip = self.host.trim_start_matches('[').trim_end_matches(']');
        matches!(self.scheme.as_str(), "http" | "https")
            && host_ip.parse::<IpAddr>().is_ok_and(|ip| ip.is_loopback())
    }
}

fn lichess_http_client(
    expected: Option<AllowedOrigin>,
    read_timeout: Duration,
) -> std::result::Result<reqwest::Client, String> {
    let policy = reqwest::redirect::Policy::custom(move |attempt| {
        if attempt.previous().len() >= 5 {
            return attempt.error("too many redirects");
        }
        if expected
            .as_ref()
            .is_some_and(|origin| origin.matches(attempt.url()))
        {
            attempt.follow()
        } else {
            attempt.error("blocked redirect to another host")
        }
    });
    api_client_builder(read_timeout)
        .redirect(policy)
        .build()
        .map_err(|error| error.to_string())
}

pub struct LichessClient {
    base: String,
    origin: Option<AllowedOrigin>,
    http: std::result::Result<reqwest::Client, String>,
    /// Ask for Lichess's own analysis in the export (`evals=true`).
    evals: bool,
    /// Optional Lichess personal access token, sent only to [`Self::origin`] when allowed.
    token: Option<String>,
}

impl LichessClient {
    pub fn new() -> LichessClient {
        LichessClient::with_base_url(DEFAULT_BASE_URL)
    }

    pub fn with_base_url(base: &str) -> LichessClient {
        let base = base.trim_end_matches('/').to_string();
        let origin = reqwest::Url::parse(&base)
            .ok()
            .and_then(|url| AllowedOrigin::from_url(&url));
        let http = lichess_http_client(origin.clone(), READ_TIMEOUT);
        LichessClient {
            base,
            origin,
            http,
            evals: false,
            token: None,
        }
    }

    /// Include Lichess's server analysis (`evals=true`) in the export. Off by default: the setting
    /// that turns it on is the user's, and the annotations are only useful to an analysis run.
    pub fn with_evals(mut self, evals: bool) -> LichessClient {
        self.evals = evals;
        self
    }

    /// Attach an optional Lichess personal access token. Sent only to `https://lichess.org` (or a
    /// local loopback test server), and never across a redirect to another host.
    pub fn with_token(mut self, token: impl Into<String>) -> LichessClient {
        let trimmed = token.into().trim().to_string();
        self.token = (!trimmed.is_empty()).then_some(trimmed);
        self
    }

    /// Whether this client will send a Lichess token.
    pub fn has_token(&self) -> bool {
        self.token.is_some()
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
        let url = self.export_url(&user, options)?;
        let mut total = 0usize;
        let mut batch = Vec::new();
        if !reached_limit(options, total) {
            self.read_export(
                client_or_error(&self.http)?.get(&url),
                &url,
                &user,
                |value| {
                    if let Some(game) = read_game(&value, &user, now_ms) {
                        push_game(&mut batch, game, on_batch);
                        total += 1;
                    }
                    Ok(!reached_limit(options, total))
                },
            )
            .await?;
        }
        if !batch.is_empty() {
            on_batch(batch);
        }
        Ok(total)
    }

    /// Sync finished games and return the creation cutoff and unresolved case-sensitive IDs for
    /// the next successful sync. The caller must commit them only after storing all batches.
    pub async fn sync_finished_games(
        &self,
        username: &str,
        previous: Option<&AccountSyncCheckpoint>,
        now_ms: i64,
        on_batch: &mut (dyn FnMut(Vec<Game>) + Send),
    ) -> Result<AccountSyncCheckpoint> {
        let user = normalize_username(username)?;
        let cutoff = now_ms.saturating_sub(CREATION_OVERLAP_MS);
        // After a clock correction, rescan without the future cutoff but keep known IDs.
        let previous_cutoff = previous
            .map(|checkpoint| checkpoint.through_ms)
            .filter(|old| *old <= now_ms);
        let cutoff = previous_cutoff.map_or(cutoff, |old| old.max(cutoff));
        let snapshot = format!(
            "{}/api/games/user/{}?ongoing=true&finished=false&moves=false",
            self.base,
            username_segment(&user)?
        );
        let mut pending = BTreeSet::new();
        // Take this snapshot before reading finished games. A game that finishes during or
        // after the snapshot is either in the finished export or represented by its ID here.
        self.read_export(
            client_or_error(&self.http)?.get(&snapshot),
            &snapshot,
            &user,
            |value| {
                track_if_old(&value, cutoff, &mut pending)?;
                Ok(true)
            },
        )
        .await?;

        let options = SyncOptions {
            // Lichess may apply a strict lower bound.
            since_ms: previous_cutoff.map(|old| old.saturating_sub(1)),
            max_games: None,
        };
        // Include active records in the dated export too: the two reads can see different
        // replicas during a finish. Active PGNs never enter the archive.
        let url = format!("{}&ongoing=true", self.export_url(&user, &options)?);
        let mut batch = Vec::new();
        let mut resolved = BTreeSet::new();
        self.read_export(
            client_or_error(&self.http)?.get(&url),
            &url,
            &user,
            |value| {
                match value.get("status").and_then(Value::as_str) {
                    Some("created" | "started") => track_if_old(&value, cutoff, &mut pending)?,
                    status => {
                        let game = (status != Some("aborted"))
                            .then(|| read_game(&value, &user, now_ms))
                            .flatten();
                        // A final status settles the game, whether or not it can be imported.
                        if let Some(id) = value.get("id").and_then(Value::as_str)
                            && (status.is_some() || game.is_some())
                            && (pending.remove(id)
                                || previous.is_some_and(|old| old.pending_game_ids.contains(id)))
                        {
                            resolved.insert(id.to_string());
                        }
                        if let Some(game) = game {
                            push_game(&mut batch, game, on_batch);
                        }
                    }
                }
                Ok(true)
            },
        )
        .await?;
        if !batch.is_empty() {
            on_batch(batch);
        }

        let mut absent_since = BTreeMap::new();
        if let Some(previous) = previous {
            let disappeared: Vec<&str> = previous
                .pending_game_ids
                .iter()
                .filter(|id| !pending.contains(*id) && !resolved.contains(*id))
                .map(String::as_str)
                .collect();
            for ids in disappeared.chunks(MAX_IDS) {
                // A missing ID can be replication lag. Keep it until the by-ID export
                // confirms a terminal state. Ordinary active games only use the cheap snapshot.
                pending.extend(ids.iter().map(|id| (*id).to_string()));
                let url = self.with_export_evals(format!(
                    "{}/api/games/export/_ids?{EXPORT_QUERY}",
                    self.base
                ));
                let request = client_or_error(&self.http)?
                    .post(&url)
                    .header(CONTENT_TYPE, "text/plain")
                    .body(ids.join(","));
                let mut batch = Vec::new();
                let mut reported = BTreeSet::new();
                self.read_export(request, &url, &user, |value| {
                    let id = value.get("id").and_then(Value::as_str);
                    let status = value.get("status").and_then(Value::as_str);
                    if let Some(id) = id {
                        reported.insert(id.to_string());
                    }
                    if let (Some(id), Some(status)) = (id, status)
                        && ids.contains(&id)
                        && !matches!(status, "created" | "started")
                    {
                        // Final, so asking again would give the same answer.
                        pending.remove(id);
                        if status != "aborted"
                            && let Some(game) = read_game(&value, &user, now_ms)
                        {
                            push_game(&mut batch, game, on_batch);
                        }
                    }
                    Ok(true)
                })
                .await?;
                if !batch.is_empty() {
                    on_batch(batch);
                }
                for id in ids.iter().filter(|id| !reported.contains(**id)) {
                    let since = previous
                        .absent_since
                        .get(*id)
                        .copied()
                        .filter(|since| *since <= now_ms)
                        .unwrap_or(now_ms);
                    if now_ms - since >= ABSENT_LIMIT_MS {
                        pending.remove(*id);
                    } else {
                        absent_since.insert((*id).to_string(), since);
                    }
                }
            }
        }
        Ok(AccountSyncCheckpoint {
            through_ms: cutoff,
            pending_game_ids: pending,
            absent_since,
        })
    }

    async fn read_export(
        &self,
        mut request: RequestBuilder,
        url: &str,
        user: &str,
        mut on_record: impl FnMut(Value) -> Result<bool> + Send,
    ) -> Result<()> {
        if let Some(token) = &self.token {
            let parsed = reqwest::Url::parse(url)
                .map_err(|_| ImportError::Network("invalid Lichess export URL".to_string()))?;
            let allowed = self
                .origin
                .as_ref()
                .is_some_and(|origin| origin.allows_token() && origin.matches(&parsed));
            if !allowed {
                return Err(ImportError::Network(
                    "refused to send Lichess token to untrusted host".to_string(),
                ));
            }
            if !token.bytes().all(|b| b.is_ascii_graphic()) {
                return Err(ImportError::InvalidToken);
            }
            let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
                .map_err(|_| ImportError::InvalidToken)?;
            value.set_sensitive(true);
            request = request.header(AUTHORIZATION, value);
        }

        let request = request.header(ACCEPT, "application/x-ndjson");
        let mut response = send(SERVICE, request).await?;

        match response.status().as_u16() {
            200 => {}
            401 if self.token.is_some() => return Err(ImportError::InvalidToken),
            404 => return Err(ImportError::UserNotFound(user.to_string())),
            // Lichess asks clients to wait a full minute after a 429; retrying fast makes it worse.
            429 => return Err(ImportError::RateLimited("lichess.org".to_string())),
            status => {
                return Err(ImportError::Http {
                    status,
                    host: host_of(url),
                });
            }
        }

        let mut pending = Vec::new();
        while let Some(chunk) = response
            .chunk()
            .await
            .map_err(|error| failure(SERVICE, error))?
        {
            // Only keep the incomplete line between chunks.
            for part in chunk.split_inclusive(|byte| *byte == b'\n') {
                pending.extend_from_slice(part);
                if part.ends_with(b"\n") {
                    if let Some(value) = read_line(&pending)?
                        && !on_record(value)?
                    {
                        return Ok(());
                    }
                    pending.clear();
                }
            }
        }
        if let Some(value) = read_line(&pending)? {
            on_record(value)?;
        }
        Ok(())
    }

    fn export_url(&self, user: &str, options: &SyncOptions) -> Result<String> {
        let mut url = format!(
            "{}/api/games/user/{}?{EXPORT_QUERY}",
            self.base,
            username_segment(user)?
        );
        if let Some(since) = options.since_ms {
            url.push_str(&format!("&since={since}"));
        }
        if let Some(max) = options.max_games {
            url.push_str(&format!("&max={max}"));
        }
        Ok(self.with_export_evals(url))
    }

    fn with_export_evals(&self, mut url: String) -> String {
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

fn track_if_old(value: &Value, cutoff: i64, pending: &mut BTreeSet<String>) -> Result<()> {
    if supported_variant(value)
        && value
            .get("createdAt")
            .and_then(Value::as_i64)
            .is_none_or(|created| created < cutoff)
    {
        let id = value
            .get("id")
            .and_then(Value::as_str)
            .ok_or_else(|| ImportError::Format("missing game ID in Lichess export".into()))?;
        pending.insert(id.to_string());
    }
    Ok(())
}

fn push_game(batch: &mut Vec<Game>, game: Game, on_batch: &mut (dyn FnMut(Vec<Game>) + Send)) {
    batch.push(game);
    if batch.len() >= BATCH_SIZE {
        on_batch(std::mem::take(batch));
    }
}

/// One NDJSON record, ignoring blank lines (including keepalives).
fn read_line(line: &[u8]) -> Result<Option<Value>> {
    let line = std::str::from_utf8(line)
        .map_err(|error| ImportError::Format(format!("NDJSON line is not UTF-8: {error}")))?
        .trim();
    if line.is_empty() {
        return Ok(None);
    }
    let value: Value = serde_json::from_str(line)
        .map_err(|error| ImportError::Format(format!("invalid NDJSON line: {error}")))?;
    Ok(Some(value))
}

fn supported_variant(value: &Value) -> bool {
    matches!(
        value.get("variant").and_then(Value::as_str),
        None | Some("standard" | "fromPosition")
    )
}

/// One `{"id": …}` export record as a [`Game`], or `None` for variants and unparsable PGNs.
fn read_game(value: &Value, user: &str, now_ms: i64) -> Option<Game> {
    if !supported_variant(value) {
        tracing::debug!(variant = ?value.get("variant"), "skipping a Lichess variant");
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
    game.pgn = pgn.to_string();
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

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::time::{Duration, Instant};

    use super::*;

    /// A server that answers 200 and starts an NDJSON body, then goes silent without closing.
    fn stalling_server() -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            if let Ok((mut socket, _)) = listener.accept() {
                let mut request = [0u8; 4096];
                let _ = socket.read(&mut request);
                let _ = socket.write_all(
                    b"HTTP/1.1 200 OK\r\ncontent-type: application/x-ndjson\r\ntransfer-encoding: chunked\r\n\r\n1\r\n\n\r\n",
                );
                let _ = socket.flush();
                std::thread::sleep(Duration::from_secs(30));
            }
        });
        format!("http://{address}")
    }

    #[tokio::test]
    async fn a_stalled_export_fails_instead_of_hanging() {
        let mut client = LichessClient::with_base_url(&stalling_server());
        client.http = crate::api_client_with(Duration::from_millis(300));
        let started = Instant::now();
        let result = client
            .fetch_games("someone", &SyncOptions::default(), 0, &mut |_| {})
            .await;
        assert!(
            matches!(result, Err(ImportError::Unreachable(_))),
            "{result:?}"
        );
        assert!(started.elapsed() < Duration::from_secs(10));
    }

    #[test]
    fn the_username_is_encoded_into_one_path_segment() {
        let client = LichessClient::with_base_url("https://lichess.example");
        let url = client
            .export_url("x/../../api/account?max=1", &SyncOptions::default())
            .unwrap();
        assert!(
            url.starts_with(
                "https://lichess.example/api/games/user/x%2F..%2F..%2Fapi%2Faccount%3Fmax%3D1?"
            ),
            "{url}"
        );
        assert!(client.export_url("..", &SyncOptions::default()).is_err());
    }
}
