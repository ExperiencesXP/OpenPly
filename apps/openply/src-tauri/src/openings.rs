//! Opening-book maintenance for existing archives.
//!
//! Game imports classify from positions, but archives written before the embedded book existed
//! carry empty names (not necessarily NULL). A version on each record makes the upgrade lazy:
//! only missing or older classifications are recomputed when the desktop shell opens the archive.

use openply_analysis::book::{BookMove, OPENING_BOOK_VERSION, OpeningBook, normalize_fen};
use openply_core::archive::Archive;
use openply_core::{Color, CoreError, Game, GameResult, MoveRecord, Opening, Result};
use reqwest::header::{ACCEPT, AUTHORIZATION, RETRY_AFTER};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::{CastlingMode, Chess};
use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use crate::error::AppError;

/// Reclassify games whose stored opening came from another book revision. Returns the number of
/// records changed, including unnamed positions the first time they receive a version marker.
pub fn recompute_openings(archive: &Archive) -> Result<usize> {
    let ids = archive.games_with_other_opening_book(OPENING_BOOK_VERSION)?;
    let mut changed = 0usize;
    for id in ids {
        let Some(game) = archive.get_game(&id)? else {
            continue;
        };
        let opening = OpeningBook::bundled()
            .classify(&game.initial_fen, &game.moves)
            .unwrap_or_else(|| {
                Opening::new(None, String::new(), Some(0)).with_book_version(OPENING_BOOK_VERSION)
            });
        if archive.set_opening(&id, Some(opening))? {
            changed += 1;
        }
    }
    Ok(changed)
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ExplorerGame {
    pub id: String,
    pub opponent: String,
    pub color: Color,
    pub result: GameResult,
    pub started_at: Option<i64>,
    /// Ply of the matching position, so the evidence link opens the board at this exact spot.
    pub ply: u16,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArchiveMove {
    pub san: String,
    pub uci: String,
    pub games: u32,
    pub wins: u32,
    pub draws: u32,
    pub losses: u32,
    /// Owner-perspective points (win 1, draw 0.5) divided by decided games.
    pub score: f64,
    pub last_played: Option<i64>,
    pub game_ids: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ArchiveExplorer {
    pub fen: String,
    pub opening: Option<Opening>,
    pub book_moves: Vec<BookMove>,
    pub own_games: Vec<ExplorerGame>,
    pub moves: Vec<ArchiveMove>,
    /// Already available locally. Reading the archive never triggers an Explorer request.
    pub cached_lichess: Option<RemoteExplorer>,
}

#[derive(Debug)]
struct MoveAggregate {
    san: String,
    games: u32,
    wins: u32,
    draws: u32,
    losses: u32,
    points: f64,
    decided: u32,
    last_played: Option<i64>,
    evidence: Vec<ExplorerGame>,
}

/// Own games and next moves at one position. Matching uses normalised EPD fields rather than the
/// game's move order, so direct lines and transpositions land in the same group. Normalisation
/// retains an en-passant target only when its capture is legal: cosmetic FEN differences merge,
/// while a genuinely available en-passant capture remains a different position.
pub fn archive_opening_explorer(archive: &Archive, fen: &str) -> Result<ArchiveExplorer> {
    let parsed = Fen::from_ascii(fen.trim().as_bytes())
        .map_err(|error| CoreError::Invalid(format!("invalid explorer FEN: {error}")))?;
    let _position = parsed
        .into_position::<Chess>(CastlingMode::Standard)
        .map_err(|error| CoreError::Invalid(format!("invalid explorer position: {error}")))?;
    let normalized = normalize_fen(fen);
    let target_epd = fields(&normalized, 4);
    let matches = |candidate: &str| fields(&normalize_fen(candidate), 4) == target_epd;

    let mut own_games = Vec::new();
    let mut groups: BTreeMap<String, MoveAggregate> = BTreeMap::new();
    for id in archive.games_containing_placement(&fields(&normalized, 1))? {
        let Some(game) = archive.get_game(&id)? else {
            continue;
        };
        let Some(color) = game.user_color else {
            continue;
        };
        let Some((position_ply, next)) = next_move_at(&game, &matches) else {
            continue;
        };
        let opponent = match color {
            Color::White => game.black.name.clone(),
            Color::Black => game.white.name.clone(),
        };
        let evidence = ExplorerGame {
            id: game.id.as_str().to_string(),
            opponent,
            color,
            result: game.result,
            started_at: game.started_at,
            ply: position_ply,
        };
        own_games.push(evidence.clone());
        let Some(next) = next else {
            continue;
        };
        let group = groups
            .entry(next.uci.clone())
            .or_insert_with(|| MoveAggregate {
                san: next.san.clone(),
                games: 0,
                wins: 0,
                draws: 0,
                losses: 0,
                points: 0.0,
                decided: 0,
                last_played: None,
                evidence: Vec::new(),
            });
        group.games += 1;
        match (game.result, color) {
            (GameResult::Draw, _) => {
                group.draws += 1;
                group.decided += 1;
                group.points += 0.5;
            }
            (GameResult::WhiteWins, Color::White) | (GameResult::BlackWins, Color::Black) => {
                group.wins += 1;
                group.decided += 1;
                group.points += 1.0;
            }
            (GameResult::WhiteWins, Color::Black) | (GameResult::BlackWins, Color::White) => {
                group.losses += 1;
                group.decided += 1;
            }
            (GameResult::Unknown, _) => {}
        }
        group.last_played = match (group.last_played, game.started_at) {
            (Some(old), Some(new)) => Some(old.max(new)),
            (None, new) => new,
            (old, None) => old,
        };
        group.evidence.push(evidence);
    }
    own_games.sort_by_key(|game| std::cmp::Reverse(game.started_at.unwrap_or(i64::MIN)));
    let mut moves: Vec<ArchiveMove> = groups
        .into_iter()
        .map(|(uci, mut group)| {
            group
                .evidence
                .sort_by_key(|game| std::cmp::Reverse(game.started_at.unwrap_or(i64::MIN)));
            ArchiveMove {
                san: group.san,
                uci,
                games: group.games,
                wins: group.wins,
                draws: group.draws,
                losses: group.losses,
                score: if group.decided == 0 {
                    0.0
                } else {
                    group.points / f64::from(group.decided)
                },
                last_played: group.last_played,
                game_ids: group.evidence.into_iter().map(|game| game.id).collect(),
            }
        })
        .collect();
    moves.sort_by(|a, b| {
        b.games
            .cmp(&a.games)
            .then(b.last_played.cmp(&a.last_played))
            .then(a.san.cmp(&b.san))
    });
    let book = OpeningBook::bundled();
    Ok(ArchiveExplorer {
        opening: book.at(&normalized),
        book_moves: book.continuations(&normalized).to_vec(),
        fen: normalized,
        own_games,
        moves,
        cached_lichess: None,
    })
}

fn next_move_at(game: &Game, matches: &dyn Fn(&str) -> bool) -> Option<(u16, Option<MoveRecord>)> {
    if matches(&game.initial_fen) {
        return Some((0, game.moves.first().cloned()));
    }
    for (index, mv) in game.moves.iter().enumerate() {
        if matches(&mv.fen_after) {
            let ply = u16::try_from(index + 1).unwrap_or(u16::MAX);
            return Some((ply, game.moves.get(index + 1).cloned()));
        }
    }
    None
}

fn fields(fen: &str, count: usize) -> String {
    fen.split_whitespace()
        .take(count)
        .collect::<Vec<_>>()
        .join(" ")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ExplorerDatabase {
    Masters,
    Lichess,
}

impl ExplorerDatabase {
    fn path(self) -> &'static str {
        match self {
            ExplorerDatabase::Masters => "masters",
            ExplorerDatabase::Lichess => "lichess",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteMove {
    pub uci: String,
    pub san: String,
    #[serde(rename = "averageRating")]
    pub average_rating: Option<u32>,
    pub white: u64,
    pub draws: u64,
    pub black: u64,
    pub opening: Option<Opening>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RemoteExplorer {
    pub database: ExplorerDatabase,
    pub fen: String,
    pub opening: Option<Opening>,
    pub white: u64,
    pub draws: u64,
    pub black: u64,
    pub moves: Vec<RemoteMove>,
    /// The Lichess database requires an OAuth token; masters remains public as of 2026-11-19.
    pub requires_token: bool,
    pub cached: bool,
}

#[derive(Deserialize)]
struct RemotePayload {
    opening: Option<Opening>,
    white: u64,
    draws: u64,
    black: u64,
    moves: Vec<RemoteMove>,
}

/// Serial, caching client for the public masters and token-backed Lichess explorer databases.
/// Lichess asks for one request at a time and a slower retry after 429:
/// <https://lichess.org/api> and <https://lichess.org/@/thibault/blog/the-opening-explorer-now-requires-authentication/FSWh9Zg3>.
pub struct OpeningExplorerClient {
    base: String,
    http: reqwest::Client,
    request_gate: tokio::sync::Mutex<()>,
    cache: std::sync::Mutex<HashMap<(ExplorerDatabase, String), RemoteExplorer>>,
    last_request: std::sync::Mutex<Option<Instant>>,
    /// Nothing is sent before this moment, after Lichess answered 429 to the retry as well.
    paused_until: std::sync::Mutex<Option<Instant>>,
    min_interval: Duration,
}

/// How long to send nothing after a 429 that names no time.
const RATE_LIMIT_PAUSE: Duration = Duration::from_secs(60);

impl Default for OpeningExplorerClient {
    fn default() -> Self {
        Self::with_base_url("https://explorer.lichess.org")
    }
}

impl OpeningExplorerClient {
    pub fn with_base_url(base: &str) -> Self {
        // Every request holds the explorer's request gate: a hung connection must time out, or it
        // would block every later lookup.
        let http = reqwest::Client::builder()
            .user_agent(concat!("OpenPly/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(10))
            .timeout(Duration::from_secs(30))
            .build()
            .unwrap_or_default();
        Self {
            base: base.trim_end_matches('/').to_string(),
            http,
            request_gate: tokio::sync::Mutex::new(()),
            cache: std::sync::Mutex::new(HashMap::new()),
            last_request: std::sync::Mutex::new(None),
            paused_until: std::sync::Mutex::new(None),
            min_interval: Duration::from_secs(3),
        }
    }

    /// Override the pacing used between requests. Zero keeps loopback contract tests quick.
    pub fn with_min_interval(mut self, interval: Duration) -> Self {
        self.min_interval = interval;
        self
    }

    pub async fn lookup(
        &self,
        database: ExplorerDatabase,
        fen: &str,
        token: Option<&str>,
    ) -> std::result::Result<RemoteExplorer, AppError> {
        let parsed = Fen::from_ascii(fen.trim().as_bytes())
            .map_err(|error| AppError::Invalid(format!("invalid explorer FEN: {error}")))?;
        let _position = parsed
            .into_position::<Chess>(CastlingMode::Standard)
            .map_err(|error| AppError::Invalid(format!("invalid explorer position: {error}")))?;
        let normalized = normalize_fen(fen);
        let key = (database, normalized.clone());
        if let Some(cached) = self.cached(&key) {
            return Ok(cached);
        }
        let token = token.map(str::trim).filter(|token| !token.is_empty());
        if database == ExplorerDatabase::Lichess && token.is_none() {
            return Ok(RemoteExplorer {
                database,
                fen: normalized,
                opening: None,
                white: 0,
                draws: 0,
                black: 0,
                moves: Vec::new(),
                requires_token: true,
                cached: false,
            });
        }

        // Hold this gate through pacing, the HTTP call, any 429 wait and the cache write. It is the
        // single chokepoint for every explorer request made by this process.
        let _gate = self.request_gate.lock().await;
        if let Some(cached) = self.cached(&key) {
            return Ok(cached);
        }
        let limited = || {
            AppError::Explorer(
                "Lichess asked for a longer retry delay; try again later".to_string(),
            )
        };
        if self.is_paused() {
            return Err(limited());
        }
        self.pace().await;
        let mut retried = false;
        loop {
            let mut query = vec![
                ("fen", normalized.clone()),
                ("moves", "12".to_string()),
                ("topGames", "0".to_string()),
            ];
            if database == ExplorerDatabase::Lichess {
                query.push(("variant", "standard".to_string()));
                query.push(("recentGames", "0".to_string()));
            }
            let mut url = reqwest::Url::parse(&format!("{}/{}", self.base, database.path()))
                .map_err(|error| AppError::Explorer(error.to_string()))?;
            for (key, value) in &query {
                url.query_pairs_mut().append_pair(key, value);
            }
            let mut request = self.http.get(url).header(ACCEPT, "application/json");
            if database == ExplorerDatabase::Lichess
                && let Some(token) = token
            {
                request = request.header(AUTHORIZATION, format!("Bearer {token}"));
            }
            let response = request
                .send()
                .await
                .map_err(|error| AppError::Explorer(error.to_string()))?;
            let status = response.status();
            if status.as_u16() == 429 {
                let wait = retry_after(&response).unwrap_or(RATE_LIMIT_PAUSE);
                if retried || wait > RATE_LIMIT_PAUSE {
                    self.pause_for(wait.max(RATE_LIMIT_PAUSE));
                    return Err(limited());
                }
                retried = true;
                tokio::time::sleep(wait).await;
                continue;
            }
            if status.as_u16() == 401 && database == ExplorerDatabase::Lichess {
                return Err(AppError::Explorer(
                    "Lichess rejected the explorer token; replace it in the explorer panel"
                        .to_string(),
                ));
            }
            if !status.is_success() {
                return Err(AppError::Explorer(format!(
                    "Lichess returned HTTP {status}; try again later"
                )));
            }
            let payload = response.json::<RemotePayload>().await.map_err(|error| {
                AppError::Explorer(format!("invalid explorer response: {error}"))
            })?;
            let explorer = RemoteExplorer {
                database,
                fen: normalized.clone(),
                opening: payload.opening,
                white: payload.white,
                draws: payload.draws,
                black: payload.black,
                moves: payload.moves,
                requires_token: false,
                cached: false,
            };
            self.cache
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .insert(key, explorer.clone());
            return Ok(explorer);
        }
    }

    /// Read previously requested Lichess results without making a network request.
    pub fn cached_lichess(&self, fen: &str) -> Option<RemoteExplorer> {
        self.cached(&(ExplorerDatabase::Lichess, normalize_fen(fen)))
    }

    fn cached(&self, key: &(ExplorerDatabase, String)) -> Option<RemoteExplorer> {
        self.cache
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .get(key)
            .cloned()
            .map(|mut explorer| {
                explorer.cached = true;
                explorer
            })
    }

    fn is_paused(&self) -> bool {
        self.paused_until
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .is_some_and(|until| Instant::now() < until)
    }

    fn pause_for(&self, pause: Duration) {
        *self
            .paused_until
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Instant::now().checked_add(pause);
    }

    async fn pace(&self) {
        let delay = {
            let last = self
                .last_request
                .lock()
                .unwrap_or_else(|error| error.into_inner());
            last.map(|instant| self.min_interval.saturating_sub(instant.elapsed()))
                .unwrap_or(Duration::ZERO)
        };
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        *self
            .last_request
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(Instant::now());
    }
}

/// Offline bundled-book opening lookup for one or more positions, matching the review's
/// `opening_history` semantics (exact named position or inherited book ancestor; transpositions
/// and bogus en-passant fields resolved via `OpeningBook::at`). Never touches the archive or
/// network.
pub fn lookup_openings(fens: &[String]) -> Vec<Option<Opening>> {
    let book = OpeningBook::bundled();
    fens.iter().map(|fen| book.at(fen)).collect()
}

fn retry_after(response: &reqwest::Response) -> Option<Duration> {
    let raw = response.headers().get(RETRY_AFTER)?.to_str().ok()?;
    let seconds = raw.trim().parse::<u64>().ok()?;
    Some(Duration::from_secs(seconds))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lookup_openings_resolves_lines_transpositions_and_misses_offline() {
        let fens = vec![
            // Standard starting position: no opening yet.
            openply_core::START_FEN.to_string(),
            // 1. e4 with a bogus en-passant square (e3 is not a legal capture).
            "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq e3 0 1".to_string(),
            // 1. e4 c5 (Sicilian Defense).
            "rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2".to_string(),
            // 1. e4 c5 2. Nf3 d6 3. d4 cxd4 4. Nxd4 (unnamed book intermediate -> inherits Sicilian).
            "rnbqkbnr/pp2pppp/3p4/8/3NP3/8/PPP2PPP/RNBQKB1R b KQkq - 0 4".to_string(),
            // Transposition into Ruy Lopez: Morphy Defense (1. Nf3 e5 2. e4 Nc6 3. Bb5 a6).
            "r1bqkbnr/1ppp1ppp/p1n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4".to_string(),
            // Custom endgame FEN: no opening.
            "8/8/4k3/8/8/4K3/4P3/8 w - - 0 1".to_string(),
            // Malformed FEN: gracefully returns None.
            "not-a-fen".to_string(),
        ];

        let results = lookup_openings(&fens);
        assert_eq!(results.len(), fens.len());
        assert!(results[0].is_none());
        assert_eq!(
            results[1].as_ref().map(|o| o.name.as_str()),
            Some("King's Pawn Game")
        );
        assert_eq!(
            results[2]
                .as_ref()
                .map(|o| (o.eco.as_deref(), o.name.as_str())),
            Some((Some("B20"), "Sicilian Defense"))
        );
        assert!(
            results[3]
                .as_ref()
                .is_some_and(|o| o.name.starts_with("Sicilian Defense")),
            "expected inherited Sicilian name, got {:?}",
            results[3]
        );
        assert_eq!(
            results[4]
                .as_ref()
                .map(|o| (o.eco.as_deref(), o.name.as_str())),
            Some((Some("C70"), "Ruy Lopez: Morphy Defense"))
        );
        assert!(results[5].is_none());
        assert!(results[6].is_none());
    }
}
