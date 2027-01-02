//! Practice services shared by the Tauri commands. Engine searches go through [`Backend`], so a
//! practice opponent uses the same single Stockfish process as review analysis.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_coach::{CoachLanguage, CoachNote, coach_notes_with_voice};
use openply_core::archive::{Archive, GameQuery, GameSort, ImportMode, mark_pgn_local_only};
use openply_core::{
    Backend as EngineBackend, Color, DelayKind, EngineProfile, Game, GameEvals, GameId, GameOrigin,
    GameResult, GradingContext, MoveClass, MoveRecord, Platform, Player, PositionEval, Source,
    SpeedOrigin, TimeControl,
};
use openply_engine::process::{SearchLimit, Strength};
use openply_practice::conversion::{ConversionChallenge, extract_conversion_challenges};
use openply_practice::lessons::{Lesson, lessons};
use openply_practice::maia::{
    HumanMovePrediction, MaiaPolicy, predict_human_moves_from_eval, predict_human_moves_with_policy,
};
use openply_practice::repertoire::{
    MoveStat, Repertoire, ReviewSchedule, position_stats, repertoire_from_pgn,
};
use openply_practice::session::{
    MiniReview, PracticeGameInput, build_practice_game, game_fens, grade_practice, mini_review,
    practice_evals,
};
use openply_practice::store::{LessonProgress, PracticeOverview, PracticeStore, ReviewItem};
use openply_practice::strength::{MoveChoice, choose_engine_move};
use openply_practice::tablebase::{TablebaseClient, TablebaseResponse};
use openply_practice::{PracticeError, repertoire};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, FromSetup, Position};

use crate::commands::Backend;
use crate::error::AppError;
use crate::settings::Settings;

/// Live Play Coach evaluation for a single user move in Practice.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PracticeCoachFeedback {
    pub class: MoveClass,
    /// `true` when the user made a mistake, miss, or blunder that merits a live coach nudge.
    pub is_nudge: bool,
    pub ep_loss: f64,
    pub best_uci: Option<String>,
    pub best_san: Option<String>,
    pub note: Option<CoachNote>,
    pub before_eval: PositionEval,
    pub after_eval: PositionEval,
}

/// A Stockfish opponent whose strength and thinking the player set.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
pub struct EngineOpponent {
    pub strength: OpponentStrength,
    pub thinking: OpponentThinking,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum OpponentStrength {
    Full,
    Elo(u16),
    Skill(u16),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", content = "value", rename_all = "snake_case")]
pub enum OpponentThinking {
    Depth(u16),
    TimeMs(u64),
}

impl EngineOpponent {
    /// The opponent holds an engine that game analysis needs too, so its search stays short. The
    /// engine pool stops a deep one after 15 seconds.
    fn limit(&self) -> SearchLimit {
        match self.thinking {
            OpponentThinking::Depth(depth) => SearchLimit::Depth(depth.clamp(1, 30)),
            OpponentThinking::TimeMs(ms) => SearchLimit::MoveTimeMs(ms.clamp(100, 10_000)),
        }
    }

    fn strength(&self) -> Strength {
        match self.strength {
            OpponentStrength::Full => Strength::Full,
            OpponentStrength::Elo(elo) => Strength::Elo(elo),
            OpponentStrength::Skill(level) => Strength::Skill(level),
        }
    }
}

/// The strength limits the engine offers, as lowest and highest value. `None`: not available.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct EngineStrength {
    pub elo: Option<(u16, u16)>,
    pub skill: Option<(u16, u16)>,
}

pub struct PracticeBackend {
    archive_path: PathBuf,
    store: Mutex<PracticeStore>,
    tablebase: TablebaseClient,
}

impl PracticeBackend {
    pub fn open(path: &Path) -> Result<PracticeBackend, AppError> {
        Ok(PracticeBackend {
            archive_path: path.to_path_buf(),
            store: Mutex::new(PracticeStore::open(path)?),
            tablebase: TablebaseClient::lichess()?,
        })
    }

    /// Repair practice games archived before origins were stored, once per archive. Reads up to
    /// 10,000 games: run it off the UI thread. A failed scan is tried again at the next start.
    pub fn backfill_origins_once(&self) -> Result<(), AppError> {
        if self.store().origins_backfilled()? {
            return Ok(());
        }
        self.backfill_origins()?;
        Ok(self.store().set_origins_backfilled()?)
    }

    pub fn lessons() -> &'static [Lesson] {
        lessons()
    }

    fn store(&self) -> MutexGuard<'_, PracticeStore> {
        self.store.lock().unwrap_or_else(|error| error.into_inner())
    }

    /// Fill `origin` on legacy practice games by locating the position they started from in the
    /// archive. Candidates are visited newest first and must not start after the practice, so the
    /// game most recently reviewed is the one chosen when positions transposed. A practice from
    /// the normal start position is left alone: every game has it, so it says nothing. Only the
    /// stored game JSON is rewritten; no analysis is touched.
    fn backfill_origins(&self) -> Result<(), AppError> {
        let archive = Archive::open(&self.archive_path)?;
        let practice = archive.list_games(&GameQuery {
            tag: Some("practice".into()),
            limit: Some(2_000),
            ..GameQuery::default()
        })?;
        let practice_ids: HashSet<&str> = practice.iter().map(|row| row.id.as_str()).collect();
        let mut wanted: HashMap<String, Vec<(GameId, Option<i64>)>> = HashMap::new();
        for row in &practice {
            if row.origin.is_some() {
                continue;
            }
            let Some(game) = archive.get_game(&row.id)? else {
                continue;
            };
            let start = fen_key(&game.initial_fen);
            if start.is_empty() || start == fen_key(openply_core::START_FEN) {
                continue;
            }
            wanted
                .entry(start)
                .or_default()
                .push((row.id.clone(), row.started_at));
        }
        if wanted.is_empty() {
            return Ok(());
        }

        // A deep archive is capped: a source older than this many games is left alone.
        let candidates = archive.list_games(&GameQuery {
            sort: Some(GameSort::NewestFirst),
            limit: Some(10_000),
            ..GameQuery::default()
        })?;
        for summary in candidates {
            if practice_ids.contains(summary.id.as_str()) {
                continue;
            }
            let relevant = wanted
                .values()
                .flatten()
                .any(|(_, started)| source_started_before(summary.started_at, *started));
            if !relevant {
                continue;
            }
            let Some(game) = archive.get_game(&summary.id)? else {
                continue;
            };
            let Ok(fens) = game_fens(&game) else {
                continue;
            };
            let label = format!("{} vs {}", summary.white.name, summary.black.name);
            for (index, fen) in fens.iter().enumerate() {
                let Some(bucket) = wanted.remove(&fen_key(fen)) else {
                    continue;
                };
                let mut keep = Vec::new();
                for (practice_id, started_at) in bucket {
                    if !source_started_before(summary.started_at, started_at) {
                        keep.push((practice_id, started_at));
                        continue;
                    }
                    let Some(mut stored) = archive.get_game(&practice_id)? else {
                        continue;
                    };
                    if stored.origin.is_some() {
                        continue;
                    }
                    stored.origin = Some(GameOrigin {
                        game_id: summary.id.clone(),
                        ply: u16::try_from(index).unwrap_or(u16::MAX),
                        label: label.clone(),
                        short_label: Self::origin_short_label(&game),
                    });
                    // Automatic: a game deleted in the meantime stays deleted.
                    archive.import_game(&stored, ImportMode::Automatic)?;
                }
                if !keep.is_empty() {
                    wanted.insert(fen_key(fen), keep);
                }
            }
            if wanted.is_empty() {
                break;
            }
        }
        Ok(())
    }

    pub fn overview(&self) -> Result<PracticeOverview, AppError> {
        Ok(self.store().overview()?)
    }

    pub fn set_tablebase_enabled(&self, enabled: bool) -> Result<bool, AppError> {
        self.store().set_tablebase_enabled(enabled)?;
        Ok(self.store().tablebase_enabled()?)
    }

    pub fn tablebase_enabled(&self) -> Result<bool, AppError> {
        Ok(self.store().tablebase_enabled()?)
    }

    pub async fn tablebase(&self, fen: &str) -> Result<TablebaseResponse, AppError> {
        self.tablebase_for(fen, None).await
    }

    /// [`PracticeBackend::tablebase`] for a position of the archived game `game_id`.
    pub async fn tablebase_for(
        &self,
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<TablebaseResponse, AppError> {
        if let Some(cached) = self.store().cached_tablebase(fen)? {
            return Ok(cached);
        }
        if !self.store().tablebase_enabled()? {
            return Err(PracticeError::Tablebase(
                "network judging is off; enable it in Practice settings to send this FEN to Lichess"
                    .to_string(),
            )
            .into());
        }
        // Opened here so that an archive this build cannot read stops the request.
        {
            let archive = Archive::open(&self.archive_path)?;
            crate::commands::refuse_local_only(&archive, game_id, fen)?;
        }
        let response = self.tablebase.fetch(fen).await?;
        self.store()
            .cache_tablebase(fen, &response, crate::now_ms())?;
        Ok(response)
    }

    pub async fn review_tablebase(
        &self,
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<crate::review_tools::ReviewTablebaseReport, AppError> {
        crate::review_tools::compute_review_tablebase(self, fen, game_id).await
    }

    pub fn record_lesson(
        &self,
        lesson_id: &str,
        succeeded: bool,
        plies: u16,
    ) -> Result<LessonProgress, AppError> {
        Ok(self
            .store()
            .record_lesson(lesson_id, succeeded, plies, crate::now_ms())?)
    }

    pub fn mine_repertoire(
        &self,
        name: &str,
        color: Color,
        max_plies: u16,
    ) -> Result<Repertoire, AppError> {
        let archive = Archive::open(&self.archive_path)?;
        let summaries = archive.list_games(&GameQuery {
            user_color: Some(color),
            limit: Some(2_000),
            ..GameQuery::default()
        })?;
        let mut games = Vec::new();
        for summary in summaries {
            if let Some(game) = archive.get_game(&summary.id)?
                && !game
                    .tags
                    .iter()
                    .any(|tag| tag.eq_ignore_ascii_case("practice"))
            {
                games.push(game);
            }
        }
        let mut repertoire = repertoire::mine_repertoire(name, color, &games, max_plies.min(40));
        repertoire.updated_at = crate::now_ms();
        self.store().refresh_repertoire(&mut repertoire)?;
        Ok(repertoire)
    }

    pub fn import_repertoire(
        &self,
        name: &str,
        color: Color,
        pgn: &str,
        max_plies: u16,
    ) -> Result<Repertoire, AppError> {
        let mut repertoire = repertoire_from_pgn(name, color, pgn, max_plies.min(40))?;
        repertoire.updated_at = crate::now_ms();
        self.store().refresh_repertoire(&mut repertoire)?;
        Ok(repertoire)
    }

    pub fn repertoires(&self) -> Result<Vec<Repertoire>, AppError> {
        Ok(self.store().repertoires()?)
    }

    pub fn rename_repertoire(
        &self,
        repertoire_id: &str,
        name: &str,
    ) -> Result<Repertoire, AppError> {
        Ok(self.store().rename_repertoire(repertoire_id, name)?)
    }

    pub fn delete_repertoire(&self, repertoire_id: &str) -> Result<bool, AppError> {
        Ok(self.store().delete_repertoire(repertoire_id)?)
    }

    pub fn review_deviation(&self, game: &Game) -> Option<repertoire::RepertoireDeviation> {
        let color = game.user_color?;
        match self.store().repertoires_for_color(Some(color)) {
            Ok(saved) => repertoire::find_repertoire_deviation(game, &saved),
            Err(error) => {
                tracing::warn!(%error, "could not load repertoires for review");
                None
            }
        }
    }

    pub fn add_repertoire_reply(
        &self,
        repertoire_id: &str,
        fen_before: &str,
        played_uci: &str,
        reply_uci: &str,
        deviation_ply: u16,
    ) -> Result<(), AppError> {
        let store = self.store();
        let mut saved = store
            .get_repertoire(repertoire_id)?
            .ok_or_else(|| AppError::Invalid(format!("unknown repertoire {repertoire_id}")))?;
        repertoire::add_repertoire_reply(
            &mut saved,
            fen_before,
            played_uci,
            reply_uci,
            deviation_ply,
        )?;
        saved.updated_at = crate::now_ms();
        store.put_repertoire(&saved)?;
        Ok(())
    }

    pub fn opening_stats(&self, repertoire_id: &str, fen: &str) -> Result<Vec<MoveStat>, AppError> {
        let repertoire = self
            .store()
            .get_repertoire(repertoire_id)?
            .ok_or_else(|| AppError::Invalid(format!("unknown repertoire {repertoire_id}")))?;
        Ok(position_stats(&repertoire, fen).unwrap_or(&[]).to_vec())
    }

    pub fn review_move(
        &self,
        repertoire_id: &str,
        fen: &str,
        uci: &str,
        correct: bool,
    ) -> Result<ReviewSchedule, AppError> {
        let now = crate::now_ms();
        let key = fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
        let store = self.store();
        let schedule = store
            .review_schedule(repertoire_id, &key, uci)?
            .unwrap_or_else(|| ReviewSchedule::new(now))
            .review(correct, now);
        store.save_review(repertoire_id, &key, uci, &schedule)?;
        Ok(schedule)
    }

    pub fn due_reviews(&self, repertoire_id: &str) -> Result<Vec<ReviewItem>, AppError> {
        Ok(self.store().due_reviews(repertoire_id, crate::now_ms())?)
    }

    /// The move of an opponent whose strength the player set.
    pub async fn choose_opponent_move(
        &self,
        backend: &Backend,
        fen: &str,
        opponent: EngineOpponent,
    ) -> Result<MoveChoice, AppError> {
        let ranges = backend.strength_ranges().await?;
        let offered = match opponent.strength {
            OpponentStrength::Full => true,
            OpponentStrength::Elo(_) => ranges.elo.is_some(),
            OpponentStrength::Skill(_) => ranges.skill.is_some(),
        };
        if !offered {
            return Err(AppError::Engine(
                "the engine cannot play at the chosen strength".to_string(),
            ));
        }
        let uci = backend
            .choose_opponent_move(fen, opponent.limit(), opponent.strength())
            .await?;
        Ok(MoveChoice {
            uci,
            probabilities: vec![1.0],
        })
    }

    /// The move of an opponent with this rating when Maia does not play it. From the engine's
    /// lowest `UCI_Elo` upwards the engine limits itself. Below that it cannot, so the error model
    /// over its first three lines plays, as it does for an engine without that option.
    pub async fn choose_engine_move(
        &self,
        backend: &Backend,
        fen: &str,
        rating: Option<u16>,
        seed: u64,
    ) -> Result<MoveChoice, AppError> {
        if let Some(rating) = rating
            // An engine that does not answer here fails the search below with the real reason.
            && let Some((lowest, _)) = backend.strength_ranges().await.unwrap_or_default().elo
            && rating >= lowest
        {
            let opponent = EngineOpponent {
                strength: OpponentStrength::Elo(rating),
                thinking: OpponentThinking::TimeMs(1_000),
            };
            return self.choose_opponent_move(backend, fen, opponent).await;
        }
        let depth = match rating {
            Some(0..=1_200) => 12,
            Some(1_201..=2_000) => 16,
            _ => 20,
        };
        let evaluation = backend.analyse_position(fen, depth).await?;
        choose_engine_move(&evaluation, rating, seed).ok_or_else(|| {
            AppError::Engine("the shared engine returned no legal practice move".to_string())
        })
    }

    /// Expose a human move-probability distribution `predict_human_moves(fen, target_elo)`.
    ///
    /// Uses Stockfish's Multi-PV 3 softmax fallback when called from the Rust shell directly;
    /// local Maia-2 ONNX weights run in the webview's ONNX Runtime worker when downloaded, or via
    /// [`Self::predict_human_moves_with_policy`] when a native policy backend is supplied.
    pub async fn predict_human_moves(
        &self,
        backend: &Backend,
        fen: &str,
        target_elo: u16,
    ) -> Result<HumanMovePrediction, AppError> {
        let depth = match target_elo {
            0..=1_200 => 12,
            1_201..=2_000 => 16,
            _ => 18,
        };
        let evaluation = backend.analyse_position(fen, depth).await?;
        Ok(predict_human_moves_from_eval(&evaluation, target_elo)?)
    }

    /// Predict human move probabilities with an explicit [`MaiaPolicy`] (e.g. local weights or a
    /// deterministic mock policy fixture in offline tests).
    pub fn predict_human_moves_with_policy(
        &self,
        fen: &str,
        target_elo: u16,
        policy: &dyn MaiaPolicy,
    ) -> Result<HumanMovePrediction, AppError> {
        Ok(predict_human_moves_with_policy(
            fen, target_elo, None, policy,
        )?)
    }

    /// Evaluate a single user move in Play Coach mode using Stockfish + `openply-coach` motifs and
    /// hints, without writing anything to the archive.
    pub async fn evaluate_coach_move(
        &self,
        backend: &Backend,
        fen_before: &str,
        uci: &str,
        user_color: Color,
        before_eval: Option<PositionEval>,
        language: CoachLanguage,
    ) -> Result<PracticeCoachFeedback, AppError> {
        let (san, fen_after) = apply_uci(fen_before, uci)?;
        let before = match before_eval {
            Some(eval) if fen_key(&eval.fen) == fen_key(fen_before) && !eval.lines.is_empty() => {
                eval
            }
            _ => backend.analyse_position(fen_before, 12).await?,
        };
        let after = backend.analyse_position(&fen_after, 12).await?;
        let settings = backend.get_settings();
        grade_coach_move(
            fen_before,
            uci,
            &san,
            user_color,
            before,
            after,
            &settings,
            language,
            crate::now_ms(),
        )
    }

    /// Pull every missed win (`+3.0` or higher thrown away) from analysed owner games in the
    /// archive, restoring exact pre-ply clocks and increments for clock-pressure conversion play.
    pub fn conversion_challenges(
        &self,
        limit: Option<usize>,
    ) -> Result<Vec<ConversionChallenge>, AppError> {
        let cap = limit.unwrap_or(100).clamp(1, 500);
        let archive = Archive::open(&self.archive_path)?;
        let summaries = archive.list_games(&GameQuery {
            sort: Some(GameSort::NewestFirst),
            limit: Some(2_000),
            ..GameQuery::default()
        })?;
        let mut challenges = Vec::new();
        for summary in summaries {
            if challenges.len() >= cap {
                break;
            }
            // Most games of a large archive are not analysed: do not load those at all.
            if summary.analysis_depth.is_none() {
                continue;
            }
            let Some(game) = archive.get_game(&summary.id)? else {
                continue;
            };
            if game
                .tags
                .iter()
                .any(|tag| tag.eq_ignore_ascii_case("practice"))
            {
                continue;
            }
            if game.user_color.is_none() {
                continue;
            }
            let Some(analysis) = archive.get_analysis(&game.id, None)? else {
                continue;
            };
            let Ok(found) = extract_conversion_challenges(&game, &analysis, true) else {
                continue;
            };
            for item in found {
                challenges.push(item);
                if challenges.len() >= cap {
                    break;
                }
            }
        }
        Ok(challenges)
    }

    fn origin_short_label(game: &Game) -> Option<String> {
        match game.user_color {
            Some(Color::White) => Some(game.black.name.clone()),
            Some(Color::Black) => Some(game.white.name.clone()),
            None => None,
        }
    }

    pub fn position_from_game(
        &self,
        backend: &Backend,
        game_id: &str,
        ply: u16,
    ) -> Result<PracticeGameInput, AppError> {
        let game = backend.get_game(game_id)?;
        let fens = game_fens(&game)?;
        let initial_fen = fens
            .get(usize::from(ply))
            .ok_or_else(|| AppError::Invalid(format!("ply {ply} is outside this game")))?
            .clone();
        let user_color = game.user_color.unwrap_or_else(|| {
            if initial_fen.split_whitespace().nth(1) == Some("b") {
                Color::Black
            } else {
                Color::White
            }
        });
        let opponent_rating = match user_color {
            Color::White => game.black.rating,
            Color::Black => game.white.rating,
        };
        Ok(PracticeGameInput {
            initial_fen,
            user_color,
            result: openply_core::GameResult::Unknown,
            started_at: crate::now_ms(),
            moves: Vec::new(),
            origin: Some(openply_core::GameOrigin {
                game_id: game.id.clone(),
                ply,
                label: format!("{} vs {}", game.white.name, game.black.name),
                short_label: Self::origin_short_label(&game),
            }),
            time_control: (game.time_control.initial_ms > 0
                && !game.time_control.is_correspondence())
            .then(|| game.time_control.clone()),
            opponent_name: None,
            opponent_rating,
        })
    }

    pub async fn finish_practice(
        &self,
        backend: &Backend,
        input: PracticeGameInput,
        evaluations: Vec<PositionEval>,
    ) -> Result<MiniReview, AppError> {
        let mut game = build_practice_game(&input, crate::now_ms())?;
        // The webview is not asked: the source game, or else the recorded starting position,
        // says whether this session came from a screenshot.
        let local_only = {
            let archive = backend.archive();
            let archive = lock(&archive);
            let source = input.origin.as_ref().map(|origin| origin.game_id.as_str());
            archive.position_is_local_only(source, &game.initial_fen)?
        };
        if local_only {
            game.pgn = mark_pgn_local_only(&game.pgn);
        }
        let fens = game_fens(&game)?;
        let mut remaining = evaluations;
        let mut positions: Vec<PositionEval> = Vec::with_capacity(fens.len());
        for fen in fens {
            let key = fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ");
            if let Some(index) = remaining.iter().position(|evaluation| {
                evaluation
                    .fen
                    .split_whitespace()
                    .take(4)
                    .collect::<Vec<_>>()
                    .join(" ")
                    == key
            }) {
                positions.push(remaining.remove(index));
            } else {
                positions.push(backend.analyse_position(&fen, 12).await?);
            }
        }
        let evals = practice_evals(&game, positions)?;
        let analysis = grade_practice(&game, &evals, crate::now_ms())?;
        {
            let archive = backend.archive();
            let archive = lock(&archive);
            archive.upsert_game(&game)?;
            archive.put_evals(&evals)?;
            archive.put_analysis(&analysis)?;
        }
        Ok(mini_review(&game, &analysis))
    }
}

fn apply_uci(fen_before: &str, uci: &str) -> Result<(String, String), AppError> {
    let parsed_fen = Fen::from_ascii(fen_before.trim().as_bytes())
        .map_err(|error| AppError::Invalid(format!("invalid FEN: {error}")))?;
    let position = Chess::from_setup(parsed_fen.into_setup(), CastlingMode::Standard)
        .map_err(|error| AppError::Invalid(format!("illegal position: {error}")))?;
    let uci_move = UciMove::from_ascii(uci.trim().as_bytes())
        .map_err(|_| AppError::Invalid(format!("invalid UCI move: {uci}")))?;
    let played = uci_move
        .to_move(&position)
        .map_err(|_| AppError::Invalid(format!("illegal move {uci} in position")))?;
    let san = SanPlus::from_move(position.clone(), played).to_string();
    let after = position
        .play(played)
        .map_err(|error| AppError::Invalid(format!("could not play move {uci}: {error}")))?;
    let fen_after = Fen::from_position(&after, EnPassantMode::Legal).to_string();
    Ok((san, fen_after))
}

fn uci_to_san(fen: &str, uci: &str) -> Option<String> {
    let parsed_fen = Fen::from_ascii(fen.trim().as_bytes()).ok()?;
    let position = Chess::from_setup(parsed_fen.into_setup(), CastlingMode::Standard).ok()?;
    let uci_move = UciMove::from_ascii(uci.trim().as_bytes()).ok()?;
    let played = uci_move.to_move(&position).ok()?;
    Some(SanPlus::from_move(position, played).to_string())
}

/// Pure Play Coach grader: grades one practice move through `openply-analysis` and produces a
/// grounded `openply-coach` note (motifs, arrows, better move) without touching the archive.
#[allow(clippy::too_many_arguments)]
pub fn grade_coach_move(
    fen_before: &str,
    uci: &str,
    san: &str,
    user_color: Color,
    before: PositionEval,
    after: PositionEval,
    settings: &Settings,
    language: CoachLanguage,
    now_ms: i64,
) -> Result<PracticeCoachFeedback, AppError> {
    let user = Player {
        name: "You".to_string(),
        rating: None,
        title: None,
    };
    let opponent = Player {
        name: "Practice Opponent".to_string(),
        rating: None,
        title: None,
    };
    let game = Game {
        id: GameId("practice:coach-probe".to_string()),
        alternate_ids: Vec::new(),
        source: Source::Pgn,
        platform: Platform::Practice,
        external_id: None,
        url: None,
        white: if user_color == Color::White {
            user.clone()
        } else {
            opponent.clone()
        },
        black: if user_color == Color::Black {
            user
        } else {
            opponent
        },
        user_color: Some(user_color),
        result: GameResult::Unknown,
        termination: None,
        time_control: TimeControl {
            raw: "-".to_string(),
            initial_ms: 0,
            increment_ms: 0,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: Vec::new(),
            daily_seconds_per_move: None,
            speed: None,
            speed_origin: SpeedOrigin::Derived,
        },
        rated: Some(false),
        started_at: Some(now_ms),
        initial_fen: fen_before.to_string(),
        moves: vec![MoveRecord {
            ply: 1,
            san: san.to_string(),
            uci: uci.to_string(),
            fen_after: after.fen.clone(),
            clock_ms: None,
            think_ms: None,
        }],
        opening: None,
        origin: None,
        pgn: String::new(),
        tags: vec!["practice".to_string()],
        favourite: false,
        imported_at: now_ms,
        updated_at: now_ms,
    };
    let evals = GameEvals {
        game_id: game.id.clone(),
        profile: EngineProfile {
            id: "practice-coach".to_string(),
            version: "local".to_string(),
            weights_hash: String::new(),
            backend: EngineBackend::Desktop,
            threads: 2,
            hash_mb: 512,
            skill_limit: None,
            ep_curve_version: "1".to_string(),
            protocol_version: 2,
        },
        positions: vec![before.clone(), after.clone()],
    };
    let options = GradeOptions {
        accuracy_method: settings.accuracy_method,
        turning_points: settings.turning_point_layer,
        boundary_margin_ep: settings.boundary_margin_ep(),
    };
    let analysis = grade_game(
        &game,
        &evals,
        &GradingContext {
            white_rating: None,
            black_rating: None,
            rules_version: RULES_VERSION.to_string(),
        },
        &options,
        now_ms,
    )
    .map_err(|error| AppError::Grading(format!("could not grade practice coach move: {error}")))?;
    let ply =
        analysis.plies.first().cloned().ok_or_else(|| {
            AppError::Grading("practice coach grading returned no ply".to_string())
        })?;
    let note = coach_notes_with_voice(&game, &analysis, settings.coach_voice_in(language))
        .into_iter()
        .next();
    let best_uci = ply
        .best_uci
        .clone()
        .or_else(|| before.lines.first().map(|line| line.uci.clone()));
    let best_san = best_uci.as_deref().and_then(|m| uci_to_san(fen_before, m));
    let is_nudge = matches!(
        ply.class,
        MoveClass::Mistake | MoveClass::Blunder | MoveClass::Miss
    );
    Ok(PracticeCoachFeedback {
        class: ply.class,
        is_nudge,
        ep_loss: ply.ep_loss,
        best_uci,
        best_san,
        note,
        before_eval: before,
        after_eval: after,
    })
}

impl From<PracticeError> for AppError {
    fn from(error: PracticeError) -> AppError {
        match error {
            PracticeError::Invalid(message) => AppError::Invalid(message),
            PracticeError::Tablebase(message) => AppError::Import(format!("tablebase: {message}")),
            PracticeError::Archive(error) => AppError::Archive(error.to_string()),
            PracticeError::Core(error) => AppError::from(error),
            PracticeError::Json(error) => AppError::Archive(error.to_string()),
            PracticeError::Grading(message) => AppError::Grading(message),
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|error| error.into_inner())
}

/// Position identity that ignores halfmove and move counters, for matching a practice start.
fn fen_key(fen: &str) -> String {
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
}

/// A source game must not have started after the practice that came from it. An undated game on
/// either side stays eligible rather than silently disabling the repair.
fn source_started_before(source: Option<i64>, practice: Option<i64>) -> bool {
    match (source, practice) {
        (Some(source), Some(practice)) => source <= practice,
        _ => true,
    }
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::{Arc, Mutex};

    use openply_core::archive::{Archive, mark_pgn_local_only};
    use openply_core::{Color, GameEvals, LinkedAccount, Platform};
    use openply_engine::EngineError;
    use openply_engine::analyze::Progress;
    use openply_engine::process::{SearchLimit, Strength, StrengthRanges};
    use openply_practice::session::{PracticeGameInput, build_practice_game, game_fens};
    use openply_practice::store::PracticeStore;
    use openply_practice::tablebase::TablebaseResponse;
    use tokio::sync::{mpsc, watch};

    use crate::commands::Backend;
    use crate::engine::{EngineState, HASH_MB, PositionAnalyser, default_threads};
    use crate::practice::{EngineOpponent, OpponentStrength, OpponentThinking, PracticeBackend};
    use crate::queue::{AnalyseRequest, BoxFuture, EventSink, Runner};
    use crate::testing;

    struct IdleRunner;
    impl Runner for IdleRunner {
        fn analyse<'a>(
            &'a self,
            _request: AnalyseRequest<'a>,
            _progress: mpsc::UnboundedSender<Progress>,
            _cancel: watch::Receiver<bool>,
        ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
            Box::pin(async { Err(EngineError::Cancelled) })
        }
    }

    struct Silent;
    impl EventSink for Silent {
        fn analysis_progress(&self, _progress: &crate::queue::AnalysisProgress) {}
    }

    fn archive_in(dir: &Path) -> PathBuf {
        dir.join("openply.sqlite")
    }

    fn backend_at(path: &Path) -> Backend {
        Backend::open(
            path,
            Arc::new(EngineState::new()),
            Box::new(IdleRunner),
            default_threads(),
            HASH_MB,
            Arc::new(Silent),
        )
        .unwrap()
    }

    /// Records what the practice opponent asks of the engine.
    #[derive(Default)]
    struct OpponentEngine {
        ranges: StrengthRanges,
        chosen: Mutex<Vec<(SearchLimit, Strength)>>,
        analysed: Mutex<usize>,
    }

    impl PositionAnalyser for OpponentEngine {
        fn analyse_position<'a>(
            &'a self,
            fen: &'a str,
            depth: u16,
        ) -> BoxFuture<'a, Result<openply_core::PositionEval, EngineError>> {
            Box::pin(async move {
                *self.analysed.lock().unwrap() += 1;
                Ok(openply_core::PositionEval {
                    fen: fen.to_string(),
                    depth,
                    source: None,
                    search_ms: None,
                    lines: vec![openply_core::Line {
                        uci: "e2e4".into(),
                        score: openply_core::Score::Cp(20),
                        pv: vec!["e2e4".into()],
                        depth,
                        nodes: None,
                    }],
                })
            })
        }

        fn choose_move<'a>(
            &'a self,
            _fen: &'a str,
            limit: SearchLimit,
            strength: Strength,
        ) -> BoxFuture<'a, Result<String, EngineError>> {
            Box::pin(async move {
                self.chosen.lock().unwrap().push((limit, strength));
                Ok("a2a3".to_string())
            })
        }

        fn strength_ranges(&self) -> BoxFuture<'_, Result<StrengthRanges, EngineError>> {
            Box::pin(async { Ok(self.ranges) })
        }
    }

    fn practice_with(
        ranges: StrengthRanges,
    ) -> (
        tempfile::TempDir,
        Backend,
        PracticeBackend,
        Arc<OpponentEngine>,
    ) {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        let engine = Arc::new(OpponentEngine {
            ranges,
            ..OpponentEngine::default()
        });
        let backend = backend_at(&path).with_position_analyser(engine.clone());
        let practice = PracticeBackend::open(&path).unwrap();
        (dir, backend, practice, engine)
    }

    const STOCKFISH: StrengthRanges = StrengthRanges {
        elo: Some((1320, 3190)),
        skill: Some((0, 20)),
    };

    #[tokio::test]
    async fn a_rated_opponent_limits_the_engine_from_its_lowest_elo_upwards() {
        let (_dir, backend, practice, engine) = practice_with(STOCKFISH);
        let start = openply_core::START_FEN;
        for rating in [1320, 2600] {
            let choice = practice
                .choose_engine_move(&backend, start, Some(rating), 1)
                .await
                .unwrap();
            assert_eq!(choice.uci, "a2a3");
        }
        let limit = SearchLimit::MoveTimeMs(1_000);
        assert_eq!(
            *engine.chosen.lock().unwrap(),
            [(limit, Strength::Elo(1320)), (limit, Strength::Elo(2600))]
        );
        assert_eq!(*engine.analysed.lock().unwrap(), 0);

        // Below that, and at full strength, the choice is made from the analysed lines.
        for rating in [Some(1319), None] {
            let choice = practice
                .choose_engine_move(&backend, start, rating, 1)
                .await
                .unwrap();
            assert_eq!(choice.uci, "e2e4");
        }
        assert_eq!(engine.chosen.lock().unwrap().len(), 2);

        // An engine without the option plays every rating that way.
        let (_dir, backend, practice, engine) = practice_with(StrengthRanges::default());
        let choice = practice
            .choose_engine_move(&backend, start, Some(2600), 1)
            .await
            .unwrap();
        assert_eq!(choice.uci, "e2e4");
        assert!(engine.chosen.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn the_player_sets_strength_and_thinking_within_safe_limits() {
        let (_dir, backend, practice, engine) = practice_with(STOCKFISH);
        let start = openply_core::START_FEN;
        for json in [
            r#"{"strength":{"kind":"elo","value":2000},"thinking":{"kind":"time_ms","value":2500}}"#,
            r#"{"strength":{"kind":"skill","value":3},"thinking":{"kind":"depth","value":200}}"#,
            r#"{"strength":{"kind":"full"},"thinking":{"kind":"time_ms","value":600000}}"#,
        ] {
            let opponent: EngineOpponent = serde_json::from_str(json).unwrap();
            practice
                .choose_opponent_move(&backend, start, opponent)
                .await
                .unwrap();
        }
        assert_eq!(
            *engine.chosen.lock().unwrap(),
            [
                (SearchLimit::MoveTimeMs(2_500), Strength::Elo(2000)),
                (SearchLimit::Depth(30), Strength::Skill(3)),
                (SearchLimit::MoveTimeMs(10_000), Strength::Full),
            ]
        );

        // Without the options full strength still plays, and a limit is refused, not ignored.
        let (_dir, backend, practice, engine) = practice_with(StrengthRanges::default());
        for (strength, plays) in [
            (OpponentStrength::Full, true),
            (OpponentStrength::Elo(1500), false),
            (OpponentStrength::Skill(5), false),
        ] {
            let opponent = EngineOpponent {
                strength,
                thinking: OpponentThinking::Depth(5),
            };
            let result = practice
                .choose_opponent_move(&backend, start, opponent)
                .await;
            assert_eq!(result.is_ok(), plays, "{strength:?}");
        }
        assert_eq!(engine.chosen.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn tablebase_network_is_opt_in_and_cached_results_work_offline() {
        let dir = tempfile::tempdir().unwrap();
        let practice = PracticeBackend::open(&archive_in(dir.path())).unwrap();
        assert!(practice.tablebase("any fen").await.is_err());
        let response: TablebaseResponse = serde_json::from_str(include_str!(
            "../../../../crates/openply-practice/fixtures/tablebase-kr.json"
        ))
        .unwrap();
        PracticeStore::open(&archive_in(dir.path()))
            .unwrap()
            .cache_tablebase("cached fen", &response, 0)
            .unwrap();
        let cached = practice.tablebase("cached fen").await.unwrap();
        assert_eq!(cached.dtm, Some(25));
        assert!(!practice.set_tablebase_enabled(false).unwrap());
        assert!(practice.set_tablebase_enabled(true).unwrap());
    }

    #[test]
    fn repertoire_mining_reads_the_owners_real_archive_games() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        let mut game = openply_import::pgn::parse_pgn(
            "[Event \"x\"]\n[White \"Me\"]\n[Black \"A\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0",
            None,
            10,
        )
        .remove(0)
        .unwrap();
        game.user_color = Some(Color::White);
        game.platform = Platform::ChessCom;
        let archive = Archive::open(&path).unwrap();
        archive
            .upsert_account(&LinkedAccount {
                platform: Platform::ChessCom,
                username: "Me".into(),
                synced_until: None,
                last_sync_at: None,
                enabled: true,
                is_owner: true,
            })
            .unwrap();
        archive.upsert_game(&game).unwrap();
        let practice = PracticeBackend::open(&path).unwrap();
        let repertoire = practice
            .mine_repertoire("My lines", Color::White, 12)
            .unwrap();
        let start = repertoire
            .positions
            .iter()
            .find(|position| {
                position
                    .fen
                    .starts_with("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w")
            })
            .unwrap();
        assert_eq!(start.moves[0].uci, "e2e4");
        assert_eq!(start.moves[0].games, 1);
        assert_eq!(practice.repertoires().unwrap().len(), 1);
    }

    #[test]
    fn review_and_reply_commands_round_trip_a_repertoire_without_regrading() {
        use crate::ipc;
        use serde_json::{Value, json};
        use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets};

        let (dir, _archive, game, _) = testing::archive_with_analysis();
        let path = archive_in(dir.path());
        let practice = Arc::new(PracticeBackend::open(&path).unwrap());
        let rep = practice
            .import_repertoire("White", Color::White, "[Event \"Line\"]\n\n1. f3 d5 *", 2)
            .unwrap();
        let app = mock_builder()
            .manage(Arc::new(backend_at(&path)))
            .manage(practice.clone())
            .invoke_handler(tauri::generate_handler![
                ipc::get_bundle,
                ipc::practice_add_repertoire_reply,
                ipc::practice_rename_repertoire,
                ipc::practice_delete_repertoire,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let webview = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let invoke = |cmd: &str, body: Value| {
            get_ipc_response(
                &webview,
                tauri::webview::InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: if cfg!(any(windows, target_os = "android")) {
                        "http://tauri.localhost"
                    } else {
                        "tauri://localhost"
                    }
                    .parse()
                    .unwrap(),
                    body: tauri::ipc::InvokeBody::Json(body),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
            )
            .map(|body| body.deserialize::<Value>().unwrap())
        };
        let review = || invoke("get_bundle", json!({"id": game.id})).unwrap();
        let before = review();
        assert_eq!(before["repertoire_deviation"]["deviation_by"], "opponent");
        let other = invoke(
            "get_bundle",
            json!({"id": game.id, "owner_override": "black"}),
        )
        .unwrap();
        assert!(other.get("repertoire_deviation").is_none());
        let save = |reply: &str| {
            invoke(
                "practice_add_repertoire_reply",
                json!({
                    "repertoire_id": rep.id, "fen_before": game.moves[0].fen_after,
                    "played_uci": "e7e5", "reply_uci": reply, "deviation_ply": 2
                }),
            )
        };
        assert!(save("e7e5").is_err());
        assert_eq!(practice.repertoires().unwrap(), vec![rep.clone()]);
        save("g2g4").unwrap();
        save("g2g4").unwrap();
        let after = review();
        assert!(after.get("repertoire_deviation").is_none());
        assert_eq!(after["analysis"], before["analysis"]);
        let reopened = PracticeBackend::open(&path).unwrap();
        let moves = reopened
            .opening_stats(&rep.id, &game.moves[0].fen_after)
            .unwrap();
        assert_eq!(moves.len(), 2);
        assert_eq!(moves[0].san, "d5");
        assert_eq!(moves[1].san, "e5");
        let replies = reopened
            .opening_stats(&rep.id, &game.moves[1].fen_after)
            .unwrap();
        assert_eq!(replies.len(), 1);
        assert_eq!(replies[0].san, "g4");
        assert_eq!((replies[0].games, replies[0].book_weight), (0, 1));
        let renamed = invoke(
            "practice_rename_repertoire",
            json!({"repertoire_id": rep.id, "name": "  Sharp White "}),
        )
        .unwrap();
        assert_eq!(renamed["id"], rep.id);
        assert_eq!(renamed["name"], "Sharp White");
        assert!(
            invoke(
                "practice_rename_repertoire",
                json!({"repertoire_id": rep.id, "name": ""}),
            )
            .is_err()
        );
        assert_eq!(
            invoke(
                "practice_delete_repertoire",
                json!({"repertoire_id": rep.id}),
            )
            .unwrap(),
            json!(true)
        );
        assert!(reopened.repertoires().unwrap().is_empty());
        assert_eq!(
            invoke("get_bundle", json!({"id": game.id})).unwrap()["game"]["id"],
            json!(game.id)
        );
    }

    #[test]
    fn legacy_practice_games_get_their_origin_back_from_the_archive() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        let mut source = openply_import::pgn::parse_pgn(
            "[Event \"x\"]\n[White \"Me\"]\n[Black \"A\"]\n[Result \"1-0\"]\n\n\
             1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 1-0",
            None,
            10,
        )
        .remove(0)
        .unwrap();
        source.started_at = Some(1_700_000_000_000);
        source.platform = Platform::ChessCom;
        source.user_color = Some(Color::White);
        let fens = game_fens(&source).unwrap();
        {
            let archive = Archive::open(&path).unwrap();
            archive
                .upsert_account(&LinkedAccount {
                    platform: Platform::ChessCom,
                    username: "Me".into(),
                    synced_until: None,
                    last_sync_at: None,
                    enabled: true,
                    is_owner: true,
                })
                .unwrap();
            archive.upsert_game(&source).unwrap();
        }
        let archive = Archive::open(&path).unwrap();
        let practise = |initial_fen: &str, started_at: i64| {
            let input = PracticeGameInput {
                initial_fen: initial_fen.to_string(),
                user_color: Color::White,
                result: openply_core::GameResult::Unknown,
                started_at,
                moves: Vec::new(),
                origin: None,
                time_control: None,
                opponent_name: None,
                opponent_rating: None,
            };
            let game = build_practice_game(&input, started_at).unwrap();
            archive.upsert_game(&game).unwrap().game_id
        };
        let origin_of = |id: &openply_core::GameId| archive.get_game(id).unwrap().unwrap().origin;
        let from_source = practise(&fens[3], 1_700_000_900_000);
        let from_start = practise(&fens[0], 1_700_000_901_000);

        let practice = PracticeBackend::open(&path).unwrap();
        assert_eq!(origin_of(&from_source), None, "opening does not scan");
        practice.backfill_origins_once().unwrap();
        assert_eq!(
            origin_of(&from_start),
            None,
            "every game has the normal start"
        );
        let origin = origin_of(&from_source).expect("origin backfilled");
        assert_eq!(origin.game_id, source.id);
        assert_eq!(origin.ply, 3);
        assert_eq!(origin.label, "Me vs A");
        assert_eq!(origin.short_label.as_deref(), Some("A"));

        // The scan is over for good, also after a restart.
        let later = practise(&fens[4], 1_700_000_902_000);
        let reopened = PracticeBackend::open(&path).unwrap();
        reopened.backfill_origins_once().unwrap();
        assert_eq!(origin_of(&later), None);
    }

    #[tokio::test]
    async fn finishing_a_practice_game_saves_tagged_game_evals_and_analysis() {
        let dir = tempfile::tempdir().unwrap();
        let backend = backend_at(&archive_in(dir.path()));
        let practice = PracticeBackend::open(&archive_in(dir.path())).unwrap();
        let (game, evals) = testing::analysed_fixture();
        let input = PracticeGameInput {
            initial_fen: game.initial_fen.clone(),
            user_color: Color::Black,
            result: game.result,
            started_at: 1_700_000_000_000,
            moves: game.moves.clone(),
            origin: None,
            time_control: None,
            opponent_name: None,
            opponent_rating: None,
        };
        let review = practice
            .finish_practice(&backend, input, evals.positions)
            .await
            .unwrap();
        assert!(review.accuracy.is_some());
        let stored = backend.get_game(&review.game_id).unwrap();
        assert_eq!(stored.tags, vec!["practice"]);
        assert_eq!(stored.platform, Platform::Practice);
        assert_eq!(
            stored.user_color,
            Some(Color::Black),
            "a practice game belongs to the player who played it"
        );
        let archive = backend.archive();
        let archive = archive.lock().unwrap();
        assert!(archive.get_evals(&stored.id, None).unwrap().is_some());
        assert!(archive.get_analysis(&stored.id, None).unwrap().is_some());
    }

    #[test]
    fn play_coach_grading_nudges_on_blunder_with_coach_note_and_best_move() {
        // Out-of-book middlegame position where Black blunders a rook (Re8?? -> Qxe8).
        let fen_before = "4r1k1/5ppp/8/8/8/8/5PPP/3QR1K1 b - - 0 30";
        let (san, fen_after) = super::apply_uci(fen_before, "e8e2").unwrap();
        assert_eq!(san, "Re2");
        let before = openply_core::PositionEval {
            fen: fen_before.into(),
            depth: 12,
            source: None,
            search_ms: None,
            lines: vec![openply_core::Line {
                uci: "e8e1".into(),
                score: openply_core::Score::Cp(0),
                pv: vec!["e8e1".into(), "d1e1".into()],
                depth: 12,
                nodes: None,
            }],
        };
        let after = openply_core::PositionEval {
            fen: fen_after,
            depth: 12,
            source: None,
            search_ms: None,
            lines: vec![openply_core::Line {
                uci: "d1e2".into(),
                score: openply_core::Score::Cp(550),
                pv: vec!["d1e2".into()],
                depth: 12,
                nodes: None,
            }],
        };
        let settings = crate::settings::Settings::default();
        let feedback = super::grade_coach_move(
            fen_before,
            "e8e2",
            &san,
            Color::Black,
            before,
            after,
            &settings,
            openply_coach::CoachLanguage::En,
            1_700_000_000_000,
        )
        .unwrap();
        assert!(feedback.is_nudge, "got class {:?}", feedback.class);
        assert_eq!(feedback.best_uci.as_deref(), Some("e8e1"));
        assert_eq!(feedback.best_san.as_deref(), Some("Rxe1+"));
        assert!(feedback.note.is_some());
    }

    #[test]
    fn maia_mock_policy_predicts_human_moves_offline() {
        let dir = tempfile::tempdir().unwrap();
        let practice = PracticeBackend::open(&archive_in(dir.path())).unwrap();
        let policy = openply_practice::maia::MockMaiaPolicy::new().with_override("e2e4", 5.0);
        let pred = practice
            .predict_human_moves_with_policy(openply_core::START_FEN, 1400, &policy)
            .unwrap();
        assert_eq!(pred.target_elo, 1400);
        assert_eq!(pred.moves[0].uci, "e2e4");
        assert_eq!(pred.moves[0].san, "e4");
    }

    #[test]
    fn archive_conversion_challenges_restore_clocks_for_thrown_wins() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        // Out-of-book game from custom FEN where White throws away a +4.2 winning advantage on ply 5.
        let mut game = openply_import::pgn::parse_pgn(
            "[Event \"Blitz\"]\n[White \"Me\"]\n[Black \"Opp\"]\n[WhiteElo \"1550\"]\n[BlackElo \"1520\"]\n[TimeControl \"180+2\"]\n[Result \"1/2-1/2\"]\n[SetUp \"1\"]\n[FEN \"5k2/8/8/8/8/8/3Q1PPP/4R1K1 w - - 0 30\"]\n\n30. h3 Kg8 31. g3 Kh8 32. Rd1 1/2-1/2",
            None,
            1_700_000_000_000,
        )
        .remove(0)
        .unwrap();
        game.platform = Platform::ChessCom;
        game.user_color = Some(Color::White);
        game.time_control.initial_ms = 180_000;
        game.time_control.increment_ms = 2_000;
        let clocks = [175_000, 170_000, 31_000, 58_000, 26_000];
        for (mv, clk) in game.moves.iter_mut().zip(clocks) {
            mv.clock_ms = Some(clk);
        }
        let fens = game_fens(&game).unwrap();
        let positions: Vec<openply_core::PositionEval> = fens
            .iter()
            .enumerate()
            .map(|(idx, fen)| {
                let score = match idx {
                    4 => openply_core::Score::Cp(420), // White is +4.2 before ply 5
                    5 => openply_core::Score::Cp(50), // Throws it away (Black +0.5 -> White ep_after < 0.50)
                    _ => openply_core::Score::Cp(20),
                };
                openply_core::PositionEval {
                    fen: fen.clone(),
                    depth: 12,
                    source: None,
                    search_ms: None,
                    lines: if idx + 1 == fens.len() {
                        vec![openply_core::Line {
                            uci: "h8g8".into(),
                            score,
                            pv: vec!["h8g8".into()],
                            depth: 12,
                            nodes: None,
                        }]
                    } else {
                        let uci = if idx == 4 {
                            "d2d8".to_string()
                        } else {
                            game.moves[idx].uci.clone()
                        };
                        vec![openply_core::Line {
                            uci: uci.clone(),
                            score,
                            pv: vec![uci],
                            depth: 12,
                            nodes: None,
                        }]
                    },
                }
            })
            .collect();
        let evals = openply_practice::session::practice_evals(&game, positions).unwrap();
        let analysis =
            openply_practice::session::grade_practice(&game, &evals, 1_700_000_000_000).unwrap();
        {
            let archive = Archive::open(&path).unwrap();
            archive
                .upsert_account(&LinkedAccount {
                    platform: Platform::ChessCom,
                    username: "Me".into(),
                    synced_until: None,
                    last_sync_at: None,
                    enabled: true,
                    is_owner: true,
                })
                .unwrap();
            archive.upsert_game(&game).unwrap();
            archive.put_evals(&evals).unwrap();
            archive.put_analysis(&analysis).unwrap();
            // A newer game without an analysis comes first in the list and is passed over.
            let mut unanalysed = game.clone();
            unanalysed.id = openply_core::GameId("chesscom:unanalysed".into());
            unanalysed.external_id = Some("unanalysed".into());
            unanalysed.started_at = Some(1_800_000_000_000);
            archive.upsert_game(&unanalysed).unwrap();
        }
        let practice = PracticeBackend::open(&path).unwrap();
        let challenges = practice.conversion_challenges(Some(20)).unwrap();
        assert_eq!(challenges.len(), 1);
        assert_eq!(challenges[0].ply, 5);
        assert_eq!(challenges[0].white_clock_ms, Some(31_000));
        assert_eq!(challenges[0].black_clock_ms, Some(58_000));
        assert_eq!(challenges[0].increment_ms, 2_000);
        assert_eq!(challenges[0].opponent_rating, Some(1520));
    }

    const SCREEN: &str = "4k3/8/8/3q4/8/8/3R4/4K3 w - - 0 1";
    const ELSEWHERE: &str = "4k3/8/8/8/8/8/4P3/4K3 w - - 0 1";

    fn one_move_session(
        initial_fen: &str,
        uci: &str,
        started_at: i64,
        origin: Option<openply_core::GameOrigin>,
    ) -> PracticeGameInput {
        PracticeGameInput {
            initial_fen: initial_fen.into(),
            user_color: Color::White,
            result: openply_core::GameResult::Unknown,
            started_at,
            moves: vec![openply_core::MoveRecord {
                ply: 1,
                san: String::new(),
                uci: uci.into(),
                fen_after: String::new(),
                clock_ms: None,
                think_ms: None,
            }],
            origin,
            time_control: None,
            opponent_name: None,
            opponent_rating: None,
        }
    }

    /// Evaluations for every position, so that finishing needs no engine.
    fn evaluations(input: &PracticeGameInput) -> Vec<openply_core::PositionEval> {
        let game = build_practice_game(input, 0).unwrap();
        game_fens(&game)
            .unwrap()
            .into_iter()
            .enumerate()
            .map(|(index, fen)| {
                // The reply after each session's one move is a black king step.
                let uci = input
                    .moves
                    .get(index)
                    .map_or_else(|| "e8e7".to_string(), |record| record.uci.clone());
                openply_core::PositionEval {
                    fen,
                    depth: 12,
                    source: None,
                    search_ms: None,
                    lines: vec![openply_core::Line {
                        uci: uci.clone(),
                        score: openply_core::Score::Cp(0),
                        pv: vec![uci],
                        depth: 12,
                        nodes: None,
                    }],
                }
            })
            .collect()
    }

    async fn finish(
        practice: &PracticeBackend,
        backend: &Backend,
        input: PracticeGameInput,
    ) -> String {
        let evals = evaluations(&input);
        practice
            .finish_practice(backend, input, evals)
            .await
            .unwrap()
            .game_id
    }

    #[tokio::test]
    async fn a_session_from_a_screenshot_position_is_saved_as_local_only() {
        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        let backend = backend_at(&path);
        let practice = PracticeBackend::open(&path).unwrap();
        let public = openply_import::pgn::parse_pgn(
            &format!(
                "[Event \"x\"]\n[White \"Ann\"]\n[Black \"Ben\"]\n[Result \"*\"]\n\
                 [SetUp \"1\"]\n[FEN \"{SCREEN}\"]\n\n1. Rxd5 *"
            ),
            None,
            10,
        )
        .remove(0)
        .unwrap();
        backend
            .archive()
            .lock()
            .unwrap()
            .upsert_game(&public)
            .unwrap();
        // What the analysis board does before it hands a screenshot position over.
        backend
            .mark_local_only_positions(&[SCREEN.to_string()])
            .unwrap();

        let input = one_move_session(SCREEN, "d2d5", 1_700_000_000_000, None);
        let shot = finish(&practice, &backend, input).await;
        assert!(backend.game_is_local_only(&shot).unwrap());
        let pgn = backend.get_game(&shot).unwrap().pgn;
        assert!(pgn.contains("[OpenPlyLocalOnly \"1\"]"), "{pgn}");

        // Practised from the public game instead: the source identifies the position.
        let origin = |id: &str| openply_core::GameOrigin {
            game_id: openply_core::GameId(id.to_string()),
            ply: 0,
            label: "source".into(),
            short_label: None,
        };
        let input = one_move_session(
            SCREEN,
            "d2d3",
            1_700_000_100_000,
            Some(origin(public.id.as_str())),
        );
        let ordinary = finish(&practice, &backend, input).await;
        assert!(!backend.game_is_local_only(&ordinary).unwrap());

        // Practised from the screenshot game: local, whatever the position.
        let input = one_move_session(ELSEWHERE, "e2e4", 1_700_000_200_000, Some(origin(&shot)));
        let descendant = finish(&practice, &backend, input).await;
        assert!(backend.game_is_local_only(&descendant).unwrap());

        drop(practice);
        drop(backend);
        let reopened = backend_at(&path);
        let _practice = PracticeBackend::open(&path).unwrap();
        assert!(reopened.game_is_local_only(&shot).unwrap());
        assert!(reopened.game_is_local_only(&descendant).unwrap());
        assert!(!reopened.game_is_local_only(&ordinary).unwrap());
    }

    #[tokio::test]
    async fn the_tablebase_is_asked_only_about_positions_known_to_be_sendable() {
        use openply_core::archive::SCHEMA_VERSION;
        use std::io::{ErrorKind, Read, Write};

        let dir = tempfile::tempdir().unwrap();
        let path = archive_in(dir.path());
        let mut practice = PracticeBackend::open(&path).unwrap();
        // A loopback server stands in for Lichess.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        practice.tablebase = openply_practice::tablebase::TablebaseClient::new(
            format!("http://{}", listener.local_addr().unwrap()),
            std::time::Duration::ZERO,
        )
        .unwrap();
        practice.set_tablebase_enabled(true).unwrap();
        Archive::open(&path)
            .unwrap()
            .mark_local_only_positions(&[SCREEN.to_string()])
            .unwrap();
        let untouched = || {
            listener.set_nonblocking(true).unwrap();
            assert_eq!(listener.accept().unwrap_err().kind(), ErrorKind::WouldBlock);
            listener.set_nonblocking(false).unwrap();
        };

        let asked = practice.tablebase(SCREEN).await.unwrap_err().to_string();
        assert!(asked.contains("screenshot"), "{asked}");
        let reviewed = practice.review_tablebase(SCREEN, None).await.unwrap_err();
        assert!(reviewed.to_string().contains("screenshot"), "{reviewed}");
        untouched();

        // Control: a position with no record does reach the server.
        let accepting = listener.try_clone().unwrap();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = accepting.accept().unwrap();
            let mut buffer = [0; 4096];
            let read = socket.read(&mut buffer).unwrap();
            socket
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
                )
                .unwrap();
            String::from_utf8_lossy(&buffer[..read]).into_owned()
        });
        assert!(practice.tablebase(ELSEWHERE).await.is_err());
        assert!(server.join().unwrap().starts_with("GET /?fen="));

        // An archive from a newer build cannot be opened, so nothing is sent.
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)
            .unwrap();
        assert!(practice.tablebase(ELSEWHERE).await.is_err());
        untouched();

        // Nor when the record itself cannot be read.
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)
            .unwrap();
        conn.execute_batch("DROP TABLE local_only_positions;")
            .unwrap();
        assert!(practice.tablebase(ELSEWHERE).await.is_err());
        untouched();
    }

    /// Today's position exercise hands Practice a position of an example game, without the game.
    #[tokio::test]
    async fn a_position_exercise_from_a_screenshot_game_is_saved_as_local_only() {
        // After 2. d4 in the exercise, which the example game never reached.
        const AFTER: &str = "rnbqkbnr/pppp1ppp/8/4p3/3P4/5P2/PPP1P1PP/RNBQKBNR b KQkq - 0 2";
        for marked in [true, false] {
            let dir = tempfile::tempdir().unwrap();
            let path = archive_in(dir.path());
            let backend = backend_at(&path);
            let practice = PracticeBackend::open(&path).unwrap();
            let mut game = testing::game();
            if marked {
                game.pgn = mark_pgn_local_only(&game.pgn);
            }
            backend
                .archive()
                .lock()
                .unwrap()
                .upsert_game(&game)
                .unwrap();
            assert!(!backend.position_is_local_only(None, AFTER).unwrap());

            let before_third = game.moves[1].fen_after.clone();
            let input = one_move_session(&before_third, "d2d4", 1_700_000_300_000, None);
            let session = finish(&practice, &backend, input).await;
            assert_eq!(backend.game_is_local_only(&session).unwrap(), marked);
            // What was played from there is recorded with the session.
            assert_eq!(backend.position_is_local_only(None, AFTER).unwrap(), marked);
        }
    }
}
