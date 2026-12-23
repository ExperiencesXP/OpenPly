//! An in-memory [`Backend`] for tests, the golden transcripts in `spec/link/transcripts/` and the
//! fair-play assertions. Never used by the shipped binary (`main` builds
//! [`crate::backend::LiveBackend`]), but compiled with the crate so integration tests and the
//! transcript runner can drive the real dispatcher.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use openply_core::{Backend as ProfileBackend, EngineProfile};
use serde_json::{Value, json};

use crate::protocol::{
    self, AnalysisDone, AnalysisPayload, AnalysisUpdate, ConfigError, ErrorCode, GamePresence,
    GameState, GameStatus, HostDescription, InsightClaim, InsightCounts, InsightRecord,
    InsightSummary, LivePly, PrincipalVariation, PushResult, RequestError, UpsertStatus,
};
use crate::server::{AnalyzeJob, Backend};

/// Deterministic analysis numbers the fake reports; the transcripts pin them.
pub const FAKE_DEPTH: u16 = 12;
pub const FAKE_NODES: u64 = 1_234_567;
pub const FAKE_BEST_MOVE: &str = "e2e4";

/// The configured engine stamp every fixture uses.
pub fn standard_profile() -> EngineProfile {
    EngineProfile {
        id: "stockfish-17".to_string(),
        version: "17".to_string(),
        weights_hash: "nnue-default".to_string(),
        backend: ProfileBackend::Desktop,
        threads: 4,
        hash_mb: 512,
        skill_limit: None,
        ep_curve_version: "lichess-win-percent-v1".to_string(),
        protocol_version: 1,
    }
}

#[derive(Debug, Clone)]
struct StoredAnalysis {
    profile: EngineProfile,
    depth: u16,
    complete: bool,
    evals: Vec<protocol::PlyEval>,
}

#[derive(Debug, Clone, Default)]
struct LiveSession {
    initial_fen: String,
    plies: Vec<(u16, String)>,
}

/// Backend double. Every knob is explicit so a test can see exactly which behaviour it exercises.
pub struct FakeBackend {
    description: HostDescription,
    games: Mutex<HashMap<String, StoredAnalysis>>,
    live: Mutex<HashMap<String, LiveSession>>,
    pushed: Mutex<Vec<Value>>,
    cancelled: Mutex<Vec<String>>,
    opened: Mutex<Vec<String>>,
    /// Games with a review waiting (queued by `live.end` or [`FakeBackend::queue_review`]).
    queued: Mutex<HashSet<String>>,
    /// When set, `analyze` answers with one `update` and never finishes (an in-flight stream).
    hold: AtomicBool,
    fail_open: AtomicBool,
}

impl Default for FakeBackend {
    fn default() -> Self {
        FakeBackend::standard()
    }
}

impl FakeBackend {
    /// One engine profile, an archive, sealed live enabled.
    pub fn standard() -> FakeBackend {
        let profile = standard_profile();
        FakeBackend::with_description(HostDescription {
            backends: vec!["desktop".to_string()],
            max_depth: 40,
            threads: profile.threads,
            engine: protocol::ENGINE_NAME.to_string(),
            version: protocol::HOST_VERSION.to_string(),
            profiles: vec![profile],
            config_errors: Vec::new(),
            archive_available: true,
            sealed_live: true,
        })
    }

    pub fn with_description(description: HostDescription) -> FakeBackend {
        FakeBackend {
            description,
            games: Mutex::new(HashMap::new()),
            live: Mutex::new(HashMap::new()),
            pushed: Mutex::new(Vec::new()),
            cancelled: Mutex::new(Vec::new()),
            opened: Mutex::new(Vec::new()),
            queued: Mutex::new(HashSet::new()),
            hold: AtomicBool::new(false),
            fail_open: AtomicBool::new(false),
        }
    }

    /// A host that already holds one analysed game (`chesscom:123`), so `analysis.get` and
    /// `archive.has` have something to answer with.
    pub fn with_sample_analysis() -> FakeBackend {
        let backend = FakeBackend::standard();
        backend.insert_analysis("chesscom:123", 20, true, vec![sample_ply_eval()]);
        backend
    }

    /// A host with no engine profiles and a reported config problem.
    pub fn unconfigured() -> FakeBackend {
        FakeBackend::with_description(HostDescription {
            profiles: Vec::new(),
            config_errors: vec![ConfigError::new(
                "engines[0].executable",
                "executable not found: missing.exe",
            )],
            archive_available: false,
            sealed_live: false,
            ..HostDescription::empty()
        })
    }

    pub fn set_hold(&self, hold: bool) {
        self.hold.store(hold, Ordering::SeqCst);
    }

    pub fn set_fail_open(&self, fail: bool) {
        self.fail_open.store(fail, Ordering::SeqCst);
    }

    /// Records a stored analysis the host can serve from `analysis.get`.
    pub fn insert_analysis(
        &self,
        game_id: &str,
        depth: u16,
        complete: bool,
        evals: Vec<protocol::PlyEval>,
    ) {
        let mut games = self.games.lock().expect("games lock");
        games.insert(
            game_id.to_string(),
            StoredAnalysis {
                profile: self.description.profiles[0].clone(),
                depth,
                complete,
                evals,
            },
        );
    }

    /// Marks a stored game as waiting for analysis, as the app's queue would.
    pub fn queue_review(&self, game_id: &str) {
        self.queued
            .lock()
            .expect("queued lock")
            .insert(game_id.to_string());
    }

    pub fn pushed(&self) -> Vec<Value> {
        self.pushed.lock().expect("pushed lock").clone()
    }

    pub fn cancelled(&self) -> Vec<String> {
        self.cancelled.lock().expect("cancelled lock").clone()
    }

    pub fn opened(&self) -> Vec<String> {
        self.opened.lock().expect("opened lock").clone()
    }

    /// `(ply, san)` pairs recorded for a live game.
    pub fn live_plies(&self, live_id: &str) -> Option<Vec<(u16, String)>> {
        self.live
            .lock()
            .expect("live lock")
            .get(live_id)
            .map(|session| session.plies.clone())
    }

    /// The start position a live game was begun with.
    pub fn live_initial_fen(&self, live_id: &str) -> Option<String> {
        self.live
            .lock()
            .expect("live lock")
            .get(live_id)
            .map(|session| session.initial_fen.clone())
    }

    pub fn has_live(&self, live_id: &str) -> bool {
        self.live.lock().expect("live lock").contains_key(live_id)
    }
}

impl Backend for FakeBackend {
    fn describe(&self) -> HostDescription {
        self.description.clone()
    }

    fn analyze(&self, job: AnalyzeJob) -> Result<(), RequestError> {
        let depth = job.params.depth.unwrap_or(FAKE_DEPTH).min(FAKE_DEPTH);
        let pvs: Vec<PrincipalVariation> = (0..job.params.multipv.min(2))
            .map(|index| PrincipalVariation {
                mv: if index == 0 { FAKE_BEST_MOVE } else { "d2d4" }.to_string(),
                cp: if index == 0 { 28 } else { 12 },
                mate: None,
                pv: if index == 0 {
                    vec![FAKE_BEST_MOVE.to_string(), "e7e5".to_string()]
                } else {
                    vec!["d2d4".to_string()]
                },
            })
            .collect();
        job.sink.send(protocol::update_frame(
            &job.request_id,
            &AnalysisUpdate {
                depth,
                nodes: Some(FAKE_NODES),
                pvs,
            },
        ));
        if self.hold.load(Ordering::SeqCst) {
            return Ok(());
        }
        job.sink.send(protocol::done_frame(
            &job.request_id,
            &AnalysisDone {
                best_move: Some(FAKE_BEST_MOVE.to_string()),
                cancelled: false,
                depth: Some(depth),
                nodes: Some(FAKE_NODES),
            },
        ));
        Ok(())
    }

    fn cancel(&self, request_id: &str) {
        self.cancelled
            .lock()
            .expect("cancelled lock")
            .push(request_id.to_string());
    }

    fn push(&self, envelope: &Value) -> Result<Vec<PushResult>, RequestError> {
        let format = envelope.get("format").and_then(Value::as_str);
        if format != Some(openply_core::envelope::COLLECTION_FORMAT)
            && format != Some(openply_core::envelope::GAME_FORMAT)
        {
            return Err(RequestError::invalid(
                "envelope.format must be openskak.games.v1 or openskak.game.v1",
            ));
        }
        let games = match envelope.get("games") {
            Some(Value::Array(games)) => games.clone(),
            None if envelope.get("game").is_some() => vec![envelope["game"].clone()],
            _ => return Err(RequestError::invalid("envelope.games must be an array")),
        };
        let mut results = Vec::with_capacity(games.len());
        for game in &games {
            let id = game.get("id").and_then(Value::as_str);
            match id {
                Some(id) => {
                    results.push(PushResult {
                        game_id: Some(id.to_string()),
                        status: if id.starts_with("pgn:") {
                            UpsertStatus::Duplicate
                        } else {
                            UpsertStatus::Inserted
                        },
                        error: None,
                    });
                    if let Ok(mut map) = self.games.lock() {
                        map.entry(id.to_string()).or_insert(StoredAnalysis {
                            profile: self.description.profiles[0].clone(),
                            depth: 0,
                            complete: false,
                            evals: Vec::new(),
                        });
                    }
                }
                None => results.push(PushResult {
                    game_id: None,
                    status: UpsertStatus::Failed,
                    error: Some("game is missing its id".to_string()),
                }),
            }
        }
        self.pushed
            .lock()
            .expect("pushed lock")
            .push(envelope.clone());
        Ok(results)
    }

    fn add(&self, games: &[Value]) -> Result<Vec<PushResult>, RequestError> {
        let mut results = Vec::with_capacity(games.len());
        for entry in games {
            results.push(match crate::finished::read(entry, 0) {
                Ok(game) => {
                    let id = game.id.to_string();
                    let mut map = self.games.lock().expect("games lock");
                    let known = map.contains_key(&id);
                    map.entry(id.clone()).or_insert(StoredAnalysis {
                        profile: self.description.profiles[0].clone(),
                        depth: 0,
                        complete: false,
                        evals: Vec::new(),
                    });
                    PushResult {
                        game_id: Some(id),
                        status: if known {
                            UpsertStatus::Duplicate
                        } else {
                            UpsertStatus::Inserted
                        },
                        error: None,
                    }
                }
                Err(error) => PushResult {
                    game_id: None,
                    status: UpsertStatus::Failed,
                    error: Some(error),
                },
            });
        }
        Ok(results)
    }

    fn has(&self, game_ids: &[String]) -> Result<Vec<GamePresence>, RequestError> {
        let games = self.games.lock().expect("games lock");
        Ok(game_ids
            .iter()
            .map(|id| match games.get(id) {
                Some(stored) => GamePresence {
                    game_id: id.clone(),
                    present: true,
                    analysed_depth: Some(stored.depth),
                    profile: Some(stored.profile.clone()),
                },
                None => GamePresence {
                    game_id: id.clone(),
                    present: false,
                    analysed_depth: None,
                    profile: None,
                },
            })
            .collect())
    }

    fn analysis(&self, game_id: &str) -> Result<AnalysisPayload, RequestError> {
        let games = self.games.lock().expect("games lock");
        Ok(match games.get(game_id) {
            Some(stored) => AnalysisPayload {
                game_id: game_id.to_string(),
                present: true,
                profile: Some(stored.profile.clone()),
                depth: Some(stored.depth),
                complete: Some(stored.complete),
                evals: stored.evals.clone(),
            },
            None => AnalysisPayload {
                game_id: game_id.to_string(),
                present: false,
                profile: None,
                depth: None,
                complete: None,
                evals: Vec::new(),
            },
        })
    }

    fn insights(&self, limit: usize) -> Result<InsightSummary, RequestError> {
        let games = self.games.lock().expect("games lock");
        let analysed = games.values().filter(|stored| stored.depth > 0).count() as u64;
        // A fixed, deterministic report once anything is analysed: the transcripts pin it.
        let (claims, record) = if analysed > 0 {
            (sample_insights(), Some(sample_record()))
        } else {
            (Vec::new(), None)
        };
        Ok(InsightSummary {
            generated_at: 0,
            counts: InsightCounts {
                games: games.len() as u64,
                analysed,
                insights: claims.len() as u64,
            },
            insights: claims.into_iter().take(limit).collect(),
            record,
        })
    }

    fn status(&self, game_ids: &[String]) -> Result<Vec<GameStatus>, RequestError> {
        let games = self.games.lock().expect("games lock");
        let queued = self.queued.lock().expect("queued lock");
        Ok(game_ids
            .iter()
            .map(|id| match games.get(id) {
                None => GameStatus::not_archived(id),
                Some(stored) => {
                    let analysed = stored.depth > 0;
                    let state = if queued.contains(id) {
                        GameState::Queued
                    } else if analysed {
                        GameState::ReviewReady
                    } else {
                        GameState::Archived
                    };
                    GameStatus {
                        game_id: id.clone(),
                        state,
                        analysed_depth: analysed.then_some(stored.depth),
                        complete: analysed.then_some(stored.complete),
                        active: (state == GameState::Queued).then_some(false),
                    }
                }
            })
            .collect())
    }

    fn open_app(&self, route: &str) -> Result<String, RequestError> {
        if self.fail_open.load(Ordering::SeqCst) {
            return Err(RequestError::new(
                ErrorCode::AppOpenFailed,
                "no desktop app is registered for openply://",
            ));
        }
        self.opened
            .lock()
            .expect("opened lock")
            .push(route.to_string());
        Ok(route.to_string())
    }

    fn live_begin(&self, live_id: &str, initial_fen: &str) -> Result<(), RequestError> {
        if !self.description.sealed_live {
            return Err(RequestError::new(
                ErrorCode::Disabled,
                "sealed live analysis is disabled in OpenPly's settings",
            ));
        }
        self.live.lock().expect("live lock").insert(
            live_id.to_string(),
            LiveSession {
                initial_fen: initial_fen.to_string(),
                plies: Vec::new(),
            },
        );
        Ok(())
    }

    fn live_ply(&self, ply: &LivePly) -> Result<(), RequestError> {
        if !self.description.sealed_live {
            return Err(RequestError::new(
                ErrorCode::Disabled,
                "sealed live analysis is disabled in OpenPly's settings",
            ));
        }
        let mut live = self.live.lock().expect("live lock");
        let session = live.get_mut(&ply.live_id).ok_or_else(|| {
            RequestError::new(
                ErrorCode::Refused,
                format!("live game \"{}\" was not begun", ply.live_id),
            )
        })?;
        session.plies.push((ply.ply, ply.san.clone()));
        Ok(())
    }

    fn live_end(&self, live_id: &str, game_id: &str, _result: &str) -> Result<(), RequestError> {
        if !self.description.sealed_live {
            return Err(RequestError::new(
                ErrorCode::Disabled,
                "sealed live analysis is disabled in OpenPly's settings",
            ));
        }
        let mut live = self.live.lock().expect("live lock");
        if live.remove(live_id).is_none() {
            return Err(RequestError::new(
                ErrorCode::Refused,
                format!("live game \"{live_id}\" was not begun"),
            ));
        }
        let mut games = self.games.lock().expect("games lock");
        games.insert(
            game_id.to_string(),
            StoredAnalysis {
                profile: self.description.profiles[0].clone(),
                depth: 0,
                complete: false,
                evals: Vec::new(),
            },
        );
        self.queued
            .lock()
            .expect("queued lock")
            .insert(game_id.to_string());
        Ok(())
    }

    fn live_abandon(&self, live_id: &str) -> Result<(), RequestError> {
        if !self.description.sealed_live {
            return Err(RequestError::new(
                ErrorCode::Disabled,
                "sealed live analysis is disabled in OpenPly's settings",
            ));
        }
        self.live.lock().expect("live lock").remove(live_id);
        Ok(())
    }
}

/// A tiny helper used by tests and the transcript fixtures to build a `PlyEval` without spelling
/// out twenty fields.
pub fn sample_ply_eval() -> protocol::PlyEval {
    protocol::PlyEval {
        game_id: "chesscom:123".to_string(),
        ply: 0,
        fen_before: openply_core::START_FEN.to_string(),
        fen_after: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1".to_string(),
        san: "e4".to_string(),
        uci: "e2e4".to_string(),
        best: "e2e4".to_string(),
        multipv: vec![PrincipalVariation {
            mv: "e2e4".to_string(),
            cp: 28,
            mate: None,
            pv: vec!["e2e4".to_string(), "e7e5".to_string()],
        }],
        cp_before: 28,
        cp_after: 24,
        depth: 20,
        nodes: Some(1_500_000),
        ep_loss: 0.0,
        grade: "best".to_string(),
        forced: false,
        motifs_before: Vec::new(),
        motifs_after: Vec::new(),
        think_ms: Some(2_400),
        pressure: None,
        profile: standard_profile(),
    }
}

/// The fake's insight report: one focus item and one strength, every optional field exercised
/// on the first and none but the frozen ones on the second.
pub fn sample_insights() -> Vec<InsightClaim> {
    vec![
        InsightClaim {
            title: Some("Low clock costs you points".to_string()),
            action: Some(
                "Bank time in the opening: aim to reach move 15 with two thirds of your clock."
                    .to_string(),
            ),
            status: Some("established".to_string()),
            focus_rank: Some(1),
            rating_points: Some(18.5),
            game_count: Some(24),
            ..InsightClaim::basic(
                "time:scramble:score",
                "weakness",
                "time_pressure",
                "You score 0.31 in games that reach a scramble, against 0.52 in the rest (24 games).",
                vec!["chesscom:123".to_string()],
            )
        },
        InsightClaim::basic(
            "openings:white:italian_game",
            "strength",
            "opening",
            "As White in the Italian Game you score 0.64 over 21 games.",
            vec!["chesscom:123".to_string()],
        ),
    ]
}

pub fn sample_record() -> InsightRecord {
    InsightRecord {
        wins: 12,
        draws: 3,
        losses: 9,
        accuracy: Some(81.4),
        recent_accuracy: Some(83.0),
        previous_accuracy: Some(79.2),
    }
}

/// The `insight` claim shape, for fixtures that need one.
pub fn sample_insight() -> Value {
    json!({
        "id": "insight-1",
        "kind": "weakness",
        "dimension": "time_pressure",
        "text": "You lose 0.18 expected points per move under 10 seconds.",
        "gameIds": ["chesscom:123"],
    })
}
