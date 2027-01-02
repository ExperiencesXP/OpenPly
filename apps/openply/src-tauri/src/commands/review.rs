//! Review bundles, zero-wait review seeds, branch grading, cloud evaluations, openings,
//! Wikibooks excerpts, threat/candidate explanations and Coach AI commands on [`Backend`].

use std::collections::BTreeMap;
use std::sync::Arc;

use openply_analysis::book::OpeningBook;
use openply_analysis::{GradeOptions, grade_available_plies, grade_context, grade_game};
use openply_coach::{CoachLanguage, CoachNote, CoachVoice, coach_notes_with_evals};
use openply_core::archive::OwnerSide;
use openply_core::{
    AccuracyMethod, AccuracyReport, AnalysisStatus, Backend as EvalBackend, Color, EngineProfile,
    Game, GameAnalysis, GameEvals, GameRatings, GameResult, MoveClass, MoveRecord, Opening,
    PositionEval, SideAccuracy,
};
use serde::{Deserialize, Serialize};

use super::{Backend, lock};
use crate::bundle::{ReviewBundle, build_bundle_with_voice};
use crate::error::AppError;
use crate::settings::Settings;

/// Result of grading one branch move through the mainline grading pipeline.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BranchGrade {
    pub analysis: openply_core::PlyAnalysis,
    pub note: Option<CoachNote>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub opening: Option<Opening>,
    #[serde(default)]
    pub is_last_book: bool,
}

/// Zero-wait partial review hydration returned by `get_review_seed`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct ReviewSeed {
    pub openings: Vec<Option<Opening>>,
    pub positions: BTreeMap<usize, PositionEval>,
    pub grades: BTreeMap<u16, BranchGrade>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub sources: BTreeMap<usize, EvalBackend>,
    pub live_count: usize,
    pub total_positions: usize,
}

/// The id the UI gives the Analysis board's own game, which the archive does not hold
/// (`analysisBoardGame.ts`).
const ANALYSIS_BOARD_GAME: &str = "analysis-board";

impl Backend {
    pub async fn review_cloud_eval(
        &self,
        id: &str,
        ply: usize,
    ) -> Result<Option<PositionEval>, AppError> {
        if !self.settings.get().cloud_evals_enabled() {
            return Ok(None);
        }
        let game = self.game(id)?;
        let positions = openply_engine::analyze::game_positions(&game)?;
        let fen = positions
            .get(ply)
            .ok_or_else(|| AppError::Invalid("invalid review ply".into()))?;
        self.refuse_local_only(Some(id), fen)?;
        Ok(crate::cloud::review_position(&self.archive, fen).await)
    }

    /// Lichess cloud evaluation of any position (the analysis board). `None` when cloud evaluations
    /// are off or the cloud has no entry for the position.
    pub async fn cloud_eval_fen(
        &self,
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<Option<PositionEval>, AppError> {
        if !self.settings.get().cloud_evals_enabled() {
            return Ok(None);
        }
        let parsed = shakmaty::fen::Fen::from_ascii(fen.trim().as_bytes())
            .map_err(|error| AppError::Invalid(format!("invalid FEN: {error}")))?;
        parsed
            .into_position::<shakmaty::Chess>(shakmaty::CastlingMode::Standard)
            .map_err(|error| AppError::Invalid(format!("invalid chess position: {error}")))?;
        self.refuse_local_only(game_id, fen)?;
        Ok(crate::cloud::review_position(&self.archive, fen.trim()).await)
    }

    pub fn archive_opening_explorer(
        &self,
        fen: &str,
    ) -> Result<crate::openings::ArchiveExplorer, AppError> {
        let mut result = crate::openings::archive_opening_explorer(&lock(&self.archive), fen)?;
        result.cached_lichess = self.explorer.cached_lichess(&result.fen);
        Ok(result)
    }

    pub fn lookup_openings(&self, fens: &[String]) -> Vec<Option<Opening>> {
        crate::openings::lookup_openings(fens)
    }

    #[cfg(test)]
    pub(crate) fn with_wikibooks(mut self, client: crate::wikibooks::WikibooksClient) -> Self {
        self.wikibooks = client;
        self
    }

    /// Opt-in English opening note from Wikibooks ("Chess Opening Theory"). Returns `None` when
    /// disabled, for custom FEN / non-book lines, or on network errors; refuses screenshot /
    /// local-only positions so they never leave the computer.
    pub async fn wikibooks_opening_description(
        &self,
        moves: &[String],
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<Option<crate::wikibooks::WikibooksExcerpt>, AppError> {
        if !self.wikibooks_allowed(moves, fen, game_id)? {
            return Ok(None);
        }
        Ok(self.wikibooks.lookup(&self.archive, moves).await)
    }

    /// Whether Wikibooks descriptions are on and `moves` are a known opening that may leave this
    /// computer.
    fn wikibooks_allowed(
        &self,
        moves: &[String],
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<bool, AppError> {
        if !self.settings.get().opening_wikibooks_enabled()
            || moves.is_empty()
            || moves.len() > crate::wikibooks::MAX_MOVES
        {
            return Ok(false);
        }
        self.refuse_local_only(game_id, fen)?;
        let Some(final_fen) = crate::wikibooks::verify_standard_book_line(moves) else {
            return Ok(false);
        };
        self.refuse_local_only(game_id, &final_fen)?;
        Ok(true)
    }

    /// The excerpt already fetched for this opening, under the same conditions. No request.
    pub(crate) fn cached_wikibooks_excerpt(
        &self,
        moves: &[String],
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<Option<crate::wikibooks::WikibooksExcerpt>, AppError> {
        if !self.wikibooks_allowed(moves, fen, game_id)? {
            return Ok(None);
        }
        Ok(crate::wikibooks::cached_excerpt(&self.archive, moves))
    }

    #[cfg(test)]
    pub(crate) fn store_wikibooks_excerpt(&self, moves: &[String], text: &str) {
        crate::wikibooks::store_excerpt(&self.archive, moves, text);
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn review_threat(
        &self,
        game_id: Option<&str>,
        ply: Option<usize>,
        fen_before: &str,
        fen_after: &str,
        played_uci: Option<&str>,
        depth: Option<u16>,
        language: CoachLanguage,
    ) -> Result<crate::review_tools::ThreatReport, AppError> {
        crate::review_tools::compute_threat_report(
            self, game_id, ply, fen_before, fen_after, played_uci, depth, language,
        )
        .await
    }

    /// "Why not <move>?": the local engine's verdict on any legal candidate, with its refutation.
    #[allow(clippy::too_many_arguments)]
    pub async fn explain_candidate_move(
        &self,
        fen: &str,
        played_uci: Option<&str>,
        candidate_uci: &str,
        depth: Option<u16>,
        game_id: Option<&str>,
        ply: Option<usize>,
        language: CoachLanguage,
    ) -> Result<crate::review_tools::CandidateExplanation, AppError> {
        crate::review_tools::explain_candidate_move(
            self,
            fen,
            played_uci,
            candidate_uci,
            depth,
            game_id,
            ply,
            language,
        )
        .await
    }

    /// One grounded "Ask Coach" answer (opt-in; refused while Coach AI is off).
    pub async fn coach_ai_chat(
        self: &Arc<Self>,
        request: crate::coach_ai::CoachChatRequest,
        report: impl FnMut(crate::coach_ai::CoachProgress) + Send,
    ) -> Result<crate::coach_ai::CoachChatReply, AppError> {
        crate::coach_ai::chat(self, request, report).await
    }

    /// The models a Coach AI server offers, for Settings to pin.
    pub async fn coach_ai_list_models(
        &self,
        request: crate::coach_ai::ListModelsRequest,
    ) -> Result<crate::coach_ai::ModelList, AppError> {
        crate::coach_ai::list_models(&self.get_settings(), request).await
    }

    /// Whether a Coach AI server answers, for Settings. Sends no chess data.
    pub async fn coach_ai_test_connection(
        &self,
        request: crate::coach_ai::TestConnectionRequest,
    ) -> Result<crate::coach_ai::ConnectionTest, AppError> {
        crate::coach_ai::test_connection(&self.get_settings(), request).await
    }

    pub async fn opening_explorer(
        &self,
        database: crate::openings::ExplorerDatabase,
        fen: &str,
        game_id: Option<&str>,
    ) -> Result<crate::openings::RemoteExplorer, AppError> {
        self.refuse_local_only(game_id, fen)?;
        let token = self.settings.get().lichess_explorer_token;
        self.explorer.lookup(database, fen, token.as_deref()).await
    }

    /// Grade one branch move through the exact mainline pipeline (sacrifice detection, missed
    /// brilliants, coach text). Branch play is not a special case: a brilliant in the review must
    /// also be brilliant when the user tries it. The one-move game is only a grading input; it is
    /// never written to the archive.
    #[allow(clippy::too_many_arguments)]
    pub fn grade_branch_move(
        &self,
        game_id: &str,
        fen_before: String,
        uci: String,
        san: String,
        before: PositionEval,
        after: PositionEval,
        ply: Option<usize>,
        language: CoachLanguage,
    ) -> Result<BranchGrade, AppError> {
        let real_game = if game_id == ANALYSIS_BOARD_GAME {
            openply_coach::board_game(&fen_before, Vec::new())
        } else {
            self.game(game_id)?
        };
        let fens = openply_engine::analyze::game_positions(&real_game).ok();
        let matched_ply = ply.filter(|&p| {
            p >= 1
                && p <= real_game.moves.len()
                && real_game.moves[p - 1].uci == uci
                && fens
                    .as_ref()
                    .and_then(|list| list.get(p - 1))
                    .is_some_and(|expected| epd4(expected) == epd4(&fen_before))
        });

        let (clock_ms, think_ms, opening, is_last_book) = if let Some(p) = matched_ply {
            let record = &real_game.moves[p - 1];
            let clocks: Vec<Option<u64>> = real_game.moves.iter().map(|m| m.clock_ms).collect();
            let derived_think = openply_core::timecontrol::think_times(
                &clocks,
                real_game.side_to_move_at_start(),
                &real_game.time_control,
            );
            let think_ms = record
                .think_ms
                .or_else(|| derived_think.get(p - 1).copied().flatten());
            let clock_ms = record.clock_ms;
            let book = openply_analysis::book::OpeningBook::bundled();
            let in_book = fens.as_ref().is_some_and(|list| {
                list.get(p - 1).is_some_and(|b| book.grades_as_book(b))
                    && list.get(p).is_some_and(|a| book.grades_as_book(a))
            });
            let is_last_book = in_book
                && fens.as_ref().is_some_and(|list| {
                    p == real_game.moves.len()
                        || list
                            .get(p + 1)
                            .is_none_or(|next| !book.grades_as_book(next))
                });
            let opening = crate::bundle::opening_history(&real_game)
                .into_iter()
                .take(p + 1)
                .rev()
                .flatten()
                .next();
            (clock_ms, think_ms, opening, is_last_book)
        } else {
            (None, None, None, false)
        };

        let ply_number = matched_ply
            .map(|p| u16::try_from(p).unwrap_or(u16::MAX))
            .unwrap_or(1);

        let mut eval_game = real_game;
        eval_game.initial_fen = fen_before;
        eval_game.moves = vec![MoveRecord {
            ply: ply_number,
            san,
            uci,
            fen_after: after.fen.clone(),
            clock_ms,
            think_ms,
        }];
        eval_game.result = GameResult::Unknown;
        eval_game.termination = None;
        let evals = GameEvals {
            game_id: eval_game.id.clone(),
            profile: openply_core::EngineProfile {
                id: "branch".to_string(),
                version: "local".to_string(),
                weights_hash: String::new(),
                backend: openply_core::Backend::Desktop,
                threads: 2,
                hash_mb: 512,
                skill_limit: None,
                ep_curve_version: "1".to_string(),
                protocol_version: 2,
            },
            positions: vec![before, after],
        };
        let settings = self.settings.get();
        let options = GradeOptions {
            accuracy_method: settings.accuracy_method,
            turning_points: settings.turning_point_layer,
            boundary_margin_ep: settings.boundary_margin_ep(),
        };
        let mut analysis = grade_game(
            &eval_game,
            &evals,
            &grade_context(&eval_game),
            &options,
            crate::now_ms(),
        )
        .map_err(|error| AppError::Archive(format!("could not grade the branch move: {error}")))?;
        if let Some(first_ply) = analysis.plies.first_mut() {
            first_ply.ply = ply_number;
        }
        let ply_analysis = analysis
            .plies
            .first()
            .cloned()
            .ok_or_else(|| AppError::Archive("branch grading returned no ply".to_string()))?;
        let note = coach_notes_with_evals(
            &eval_game,
            &analysis,
            Some(&evals),
            settings.coach_voice_in(language),
        )
        .into_iter()
        .next();
        let is_last_book = is_last_book && ply_analysis.class == openply_core::MoveClass::Book;
        Ok(BranchGrade {
            analysis: ply_analysis,
            note,
            opening,
            is_last_book,
        })
    }

    /// The whole review in one round trip. Falls back to the analysis' own best line when the raw
    /// evals are no longer stored.
    pub fn get_bundle(&self, id: &str) -> Result<ReviewBundle, AppError> {
        self.get_bundle_with_owner(id, None)
    }

    /// Build a review bundle with an optional session-only owner override (does not modify the
    /// archive).
    pub fn get_bundle_with_owner(
        &self,
        id: &str,
        owner_override: Option<OwnerSide>,
    ) -> Result<ReviewBundle, AppError> {
        self.get_bundle_in(id, owner_override, CoachLanguage::En)
    }

    /// The same bundle with the coach speaking `language`.
    pub fn get_bundle_in(
        &self,
        id: &str,
        owner_override: Option<OwnerSide>,
        language: CoachLanguage,
    ) -> Result<ReviewBundle, AppError> {
        let mut game = self.game(id)?;
        if let Some(side) = owner_override {
            game.user_color = match side {
                OwnerSide::White => Some(Color::White),
                OwnerSide::Black => Some(Color::Black),
                OwnerSide::Both | OwnerSide::Neither => None,
            };
        }
        let analysis = self.analysis(id)?;
        let evals = {
            let archive = lock(&self.archive);
            archive.get_evals(&game.id, None)?
        };
        let voice = self.settings.get().coach_voice_in(language);
        build_bundle_with_voice(&game, &analysis, evals.as_ref(), voice)
    }

    /// Instant, zero-wait partial review seed (<15ms, 0 HTTP calls, no cold engine probe).
    ///
    /// Merges live Pass-0 worker evals, stored evals, retained/server evals, local L1+L2 cache
    /// hits, and cache-only SQLite cloud entries, then grades every available `(i, i + 1)` pair
    /// without writing incomplete `GameAnalysis` rows to SQLite.
    pub fn get_review_seed(
        &self,
        id: &str,
        owner_override: Option<OwnerSide>,
    ) -> Result<ReviewSeed, AppError> {
        self.get_review_seed_in(id, owner_override, CoachLanguage::En)
    }

    /// [`Self::get_review_seed`] with the coach speaking `language`.
    pub fn get_review_seed_in(
        &self,
        id: &str,
        owner_override: Option<OwnerSide>,
        language: CoachLanguage,
    ) -> Result<ReviewSeed, AppError> {
        let mut game = self.game(id)?;
        if let Some(side) = owner_override {
            game.user_color = match side {
                OwnerSide::White => Some(Color::White),
                OwnerSide::Black => Some(Color::Black),
                OwnerSide::Both | OwnerSide::Neither => None,
            };
        }
        let fens = openply_engine::analyze::game_positions(&game)?;
        let total_positions = fens.len();
        let settings = self.settings.get();

        let (stored_evals, retained_evals, local_only) = {
            let archive = lock(&self.archive);
            let stored = archive.get_evals(&game.id, None)?;
            let retained = archive.get_retained_evals(&game.id)?;
            let local_only = !matches!(archive.is_local_only(&game), Ok(false));
            (stored, retained, local_only)
        };

        let mut merged: Vec<Option<PositionEval>> = vec![None; total_positions];
        let mut slot_sources: Vec<Option<EvalBackend>> = vec![None; total_positions];

        // 1) Live in-memory Worker `live_evals` (only if game fingerprint matches).
        if let Some(live) = self.queue.live_evals_for(&game)
            && live.len() == total_positions
        {
            for ((slot, src_slot), eval) in merged.iter_mut().zip(&mut slot_sources).zip(live) {
                if let Some(eval) = eval.filter(|e| !e.lines.is_empty())
                    && eval_allowed(eval.source, None, &settings, local_only)
                {
                    *src_slot = Some(effective_eval_source(eval.source, None));
                    *slot = Some(eval);
                }
            }
        }

        // 2) Stored archive.get_evals.
        if let Some(stored) = stored_evals.as_ref()
            && !stored.positions.is_empty()
        {
            let profile_backend =
                is_cloud_source(Some(stored.profile.backend)).then_some(stored.profile.backend);
            fill_seed_slots(
                &mut merged,
                &mut slot_sources,
                &fens,
                &stored.positions,
                true,
                &settings,
                local_only,
                profile_backend,
            );
        }

        // 3) archive.get_retained_evals + openply_import::server_evals.
        if !retained_evals.is_empty() {
            fill_seed_slots(
                &mut merged,
                &mut slot_sources,
                &fens,
                &retained_evals,
                false,
                &settings,
                local_only,
                None,
            );
        }
        if !local_only && settings.cloud_import_evals_enabled() {
            let server = openply_import::server_evals::server_evals(
                &game,
                openply_import::server_evals::SERVER_ANALYSIS_DEPTH,
            );
            if !server.is_empty() {
                fill_seed_slots(
                    &mut merged,
                    &mut slot_sources,
                    &fens,
                    &server,
                    false,
                    &settings,
                    false,
                    Some(EvalBackend::Cloud),
                );
            }
        }

        // 4) Arc<LocalEvalCache> L1 + L2 (cached profile key only, no cold engine probe).
        if merged.iter().any(Option::is_none) {
            let chosen = self.engine.chosen();
            let profile_key = self
                .queue
                .local_cache()
                .cached_profile_key(chosen.as_deref())
                .or_else(|| self.engine.cached_profile_key());
            if let Some(profile_key) = profile_key {
                let cached =
                    self.queue
                        .local_cache()
                        .lookup(&self.archive, &profile_key, &fens, 1, 1);
                if !cached.is_empty() {
                    fill_seed_slots(
                        &mut merged,
                        &mut slot_sources,
                        &fens,
                        &cached,
                        false,
                        &settings,
                        local_only,
                        None,
                    );
                }
            }
        }

        // 5) Cache-only cloud lookup (position_cache "" + "chessdb.cn:", 0 HTTP calls).
        if !local_only
            && merged.iter().any(Option::is_none)
            && (settings.cloud_evals_enabled() || settings.cdb_evals_enabled())
        {
            let cloud = crate::cloud::cached_for_positions_with_sources(
                &self.archive,
                &game,
                &fens,
                &settings,
            );
            if !cloud.is_empty() {
                fill_seed_cloud_slots(&mut merged, &mut slot_sources, &fens, &cloud);
            }
        }

        let mut positions: BTreeMap<usize, PositionEval> = BTreeMap::new();
        let mut sources: BTreeMap<usize, EvalBackend> = BTreeMap::new();
        for (idx, (slot, src)) in merged.iter().zip(slot_sources).enumerate() {
            if let Some(eval) = slot.as_ref().filter(|eval| !eval.lines.is_empty()) {
                positions.insert(idx, eval.clone());
                sources.insert(idx, src.unwrap_or(EvalBackend::Desktop));
            }
        }
        let live_count = positions.len();

        let options = GradeOptions {
            accuracy_method: settings.accuracy_method,
            turning_points: settings.turning_point_layer,
            boundary_margin_ep: settings.boundary_margin_ep(),
        };
        let partial = grade_available_plies(
            &game,
            &merged,
            &grade_context(&game),
            &options,
            crate::now_ms(),
        )
        .map_err(|error| AppError::Archive(format!("could not grade review seed: {error}")))?;

        let openings = if game.moves.iter().all(|mv| !mv.fen_after.trim().is_empty()) {
            crate::bundle::opening_history(&game)
        } else {
            partial.openings.clone()
        };

        let grades = build_seed_grades(
            &game,
            &fens,
            &merged,
            &partial.plies,
            &openings,
            settings.coach_voice_in(language),
        );

        Ok(ReviewSeed {
            openings,
            positions,
            grades,
            sources,
            live_count,
            total_positions,
        })
    }
}

fn is_cloud_source(source: Option<EvalBackend>) -> bool {
    matches!(
        source,
        Some(EvalBackend::Cloud | EvalBackend::Lichess | EvalBackend::Cdb)
    )
}

fn eval_allowed(
    eval_source: Option<EvalBackend>,
    default_source: Option<EvalBackend>,
    settings: &Settings,
    local_only: bool,
) -> bool {
    let source = eval_source.or(default_source);
    if local_only && is_cloud_source(source) {
        return false;
    }
    match source {
        Some(EvalBackend::Lichess) => settings.cloud_evals_enabled(),
        Some(EvalBackend::Cdb) => settings.cdb_evals_enabled(),
        Some(EvalBackend::Cloud | EvalBackend::Desktop | EvalBackend::Wasm) | None => true,
    }
}

fn effective_eval_source(
    eval_source: Option<EvalBackend>,
    default_source: Option<EvalBackend>,
) -> EvalBackend {
    if is_cloud_source(eval_source) {
        return eval_source.expect("cloud source is Some");
    }
    if is_cloud_source(default_source) {
        return default_source.expect("default cloud source is Some");
    }
    eval_source
        .or(default_source)
        .unwrap_or(EvalBackend::Desktop)
}

#[allow(clippy::too_many_arguments)]
fn fill_seed_slots(
    merged: &mut [Option<PositionEval>],
    slot_sources: &mut [Option<EvalBackend>],
    fens: &[String],
    source: &[PositionEval],
    aligned: bool,
    settings: &Settings,
    local_only: bool,
    default_source: Option<EvalBackend>,
) {
    if aligned && source.len() == fens.len() {
        for (i, eval) in source.iter().enumerate() {
            if merged[i].is_none()
                && !eval.lines.is_empty()
                && eval_allowed(eval.source, default_source, settings, local_only)
                && epd4(&eval.fen) == epd4(&fens[i])
            {
                let mut cloned = eval.clone();
                cloned.fen = fens[i].clone();
                slot_sources[i] = Some(effective_eval_source(cloned.source, default_source));
                merged[i] = Some(cloned);
            }
        }
        return;
    }

    let mut by_epd: std::collections::HashMap<String, PositionEval> =
        std::collections::HashMap::with_capacity(source.len());
    for eval in source {
        if eval.lines.is_empty() || !eval_allowed(eval.source, default_source, settings, local_only)
        {
            continue;
        }
        let key = epd4(&eval.fen);
        if by_epd
            .get(&key)
            .is_none_or(|existing| eval.depth >= existing.depth)
        {
            by_epd.insert(key, eval.clone());
        }
    }
    for (i, (slot, src_slot)) in merged.iter_mut().zip(slot_sources).enumerate() {
        if slot.is_some() {
            continue;
        }
        if let Some(found) = by_epd.get(&epd4(&fens[i])) {
            let mut cloned = found.clone();
            cloned.fen = fens[i].clone();
            *src_slot = Some(effective_eval_source(cloned.source, default_source));
            *slot = Some(cloned);
        }
    }
}

fn fill_seed_cloud_slots(
    merged: &mut [Option<PositionEval>],
    slot_sources: &mut [Option<EvalBackend>],
    fens: &[String],
    cloud: &[(PositionEval, EvalBackend)],
) {
    let mut by_epd: std::collections::HashMap<String, (PositionEval, EvalBackend)> =
        std::collections::HashMap::with_capacity(cloud.len());
    for (eval, backend) in cloud {
        if eval.lines.is_empty() {
            continue;
        }
        by_epd
            .entry(epd4(&eval.fen))
            .or_insert_with(|| (eval.clone(), *backend));
    }
    for (i, (slot, src_slot)) in merged.iter_mut().zip(slot_sources).enumerate() {
        if slot.is_some() {
            continue;
        }
        if let Some((found, backend)) = by_epd.get(&epd4(&fens[i])) {
            let mut cloned = found.clone();
            cloned.fen = fens[i].clone();
            *src_slot = Some(*backend);
            *slot = Some(cloned);
        }
    }
}

fn build_seed_grades(
    game: &Game,
    fens: &[String],
    merged: &[Option<PositionEval>],
    plies: &BTreeMap<u16, openply_core::PlyAnalysis>,
    openings: &[Option<Opening>],
    voice: CoachVoice,
) -> BTreeMap<u16, BranchGrade> {
    let mut grades = BTreeMap::new();
    if plies.is_empty() {
        return grades;
    }

    let book = OpeningBook::bundled();
    let empty_eval = |fen: &str| PositionEval {
        fen: fen.to_string(),
        depth: 0,
        lines: Vec::new(),
        source: None,
        search_ms: None,
    };
    let seed_profile = EngineProfile {
        id: "review-seed".to_string(),
        version: "local".to_string(),
        weights_hash: String::new(),
        backend: EvalBackend::Desktop,
        threads: 2,
        hash_mb: 512,
        skill_limit: None,
        ep_curve_version: "1".to_string(),
        protocol_version: 2,
    };
    let empty_accuracy = |method| AccuracyReport {
        method,
        white: SideAccuracy {
            overall: None,
            opening: None,
            middlegame: None,
            endgame: None,
        },
        black: SideAccuracy {
            overall: None,
            opening: None,
            middlegame: None,
            endgame: None,
        },
    };

    // Group contiguous graded plies so `coach_notes_with_evals` aligns 1-to-1 with `moves` and
    // `evals.positions` without misindexing across sparse gaps.
    let mut runs: Vec<(usize, Vec<openply_core::PlyAnalysis>)> = Vec::new();
    for (&ply, analysis) in plies {
        let Some(idx) = usize::from(ply).checked_sub(1) else {
            continue;
        };
        if idx >= game.moves.len() {
            continue;
        }
        if let Some((start_idx, list)) = runs.last_mut()
            && *start_idx + list.len() == idx
        {
            list.push(analysis.clone());
        } else {
            runs.push((idx, vec![analysis.clone()]));
        }
    }

    for (start_idx, run_plies) in runs {
        let end_idx = start_idx + run_plies.len();
        let shift = u16::try_from(start_idx).unwrap_or(u16::MAX);
        let original_plies = run_plies;
        let mut local_plies = original_plies.clone();
        let mut run_game = game.clone();
        run_game.initial_fen = fens
            .get(start_idx)
            .cloned()
            .unwrap_or_else(|| game.initial_fen.clone());
        run_game.moves = game.moves[start_idx..end_idx]
            .iter()
            .enumerate()
            .map(|(offset, mv)| {
                let mut record = mv.clone();
                if start_idx > 0 {
                    record.ply = u16::try_from(offset + 1).unwrap_or(u16::MAX);
                }
                if record.fen_after.trim().is_empty()
                    && let Some(fen) = fens.get(start_idx + offset + 1)
                {
                    record.fen_after = fen.clone();
                }
                record
            })
            .collect();
        if start_idx > 0 {
            for (offset, ply_item) in local_plies.iter_mut().enumerate() {
                ply_item.ply = u16::try_from(offset + 1).unwrap_or(u16::MAX);
            }
        }

        let run_evals = GameEvals {
            game_id: game.id.clone(),
            profile: seed_profile.clone(),
            positions: (start_idx..=end_idx)
                .map(|i| {
                    merged
                        .get(i)
                        .and_then(|slot| slot.clone())
                        .unwrap_or_else(|| {
                            empty_eval(fens.get(i).map(String::as_str).unwrap_or(""))
                        })
                })
                .collect(),
        };
        let run_analysis = GameAnalysis {
            game_id: game.id.clone(),
            profile: seed_profile.clone(),
            grading: grade_context(game),
            status: AnalysisStatus::Partial,
            depth: 0,
            search_ms: None,
            plies: local_plies,
            accuracy: empty_accuracy(AccuracyMethod::Lichess),
            alt_accuracy: empty_accuracy(AccuracyMethod::ChessComStyle),
            ratings: GameRatings {
                white: game.white.rating,
                black: game.black.rating,
                method: "acpl-exp-anchored-v1".to_string(),
            },
            phase_starts: [None, None],
            created_at: 0,
        };
        let notes = coach_notes_with_evals(&run_game, &run_analysis, Some(&run_evals), voice);
        for (ply_analysis, mut note) in original_plies.into_iter().zip(notes) {
            if start_idx > 0 {
                note.ply = ply_analysis.ply;
                for reply in &mut note.replies {
                    shift_reply_plies(reply, shift);
                }
            }
            let p = usize::from(ply_analysis.ply);
            let opening = openings.iter().take(p + 1).rev().flatten().next().cloned();
            let in_book = fens
                .get(p.saturating_sub(1))
                .is_some_and(|b| book.grades_as_book(b))
                && fens.get(p).is_some_and(|a| book.grades_as_book(a));
            let is_last_book = ply_analysis.class == MoveClass::Book
                && in_book
                && (p == game.moves.len()
                    || fens
                        .get(p + 1)
                        .is_none_or(|next| !book.grades_as_book(next)));
            grades.insert(
                ply_analysis.ply,
                BranchGrade {
                    analysis: ply_analysis,
                    note: Some(note),
                    opening,
                    is_last_book,
                },
            );
        }
    }

    grades
}

fn shift_reply_plies(reply: &mut openply_coach::CoachReply, shift: u16) {
    if let Some(about) = reply.about.as_mut() {
        about.ply = about.ply.saturating_add(shift);
    }
    for next in &mut reply.next {
        shift_reply_plies(next, shift);
    }
}

fn epd4(fen: &str) -> String {
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::super::tests::{archive_in, backend, with_fixture_game};
    use super::*;
    use crate::engine::PositionAnalyser;
    use crate::queue::BoxFuture;
    use crate::testing;
    use openply_core::{BlunderCause, GameId, Line, Platform, START_FEN, Score};
    use openply_engine::EngineError;
    use std::sync::Mutex;

    #[test]
    fn a_branch_move_uses_the_same_brilliant_rules_as_the_review() {
        #[derive(serde::Deserialize)]
        struct Case {
            game: Game,
            evals: GameEvals,
        }
        let fixture: serde_json::Value = serde_json::from_str(include_str!(
            "../../../../../spec/grading/chesscom-reference-games.json"
        ))
        .unwrap();
        let case: Case = serde_json::from_value(fixture["cases"][0].clone()).unwrap();
        let (_dir, backend) = backend();
        lock(&backend.archive).upsert_game(&case.game).unwrap();
        // Grading-14's declined-decoy guard keeps Bxf7+ Best rather than Brilliant:
        // Black declines with Ke7 and allows an immediate Qxd8+. A non-Brilliant
        // alternative has no `best_class`; playing the branch must report Best too.
        let review = testing::grade(&case.game, &case.evals);
        let played = &review.plies[14];
        assert_eq!(played.san, "Qxd8+");
        assert_eq!(played.class, openply_core::MoveClass::Miss);
        assert_eq!(played.best_class, None);
        let before = case.evals.positions[14].clone();
        let best = before.lines.first().unwrap();
        assert_eq!(best.uci, "c4f7");
        // Evaluate the position after the branch move, from the new side to move: the negated
        // score of Stockfish's own Bxf7+ line, with the PV that follows it.
        let position = <shakmaty::Chess as shakmaty::FromSetup>::from_setup(
            shakmaty::fen::Fen::from_ascii(before.fen.as_bytes())
                .unwrap()
                .into_setup(),
            shakmaty::CastlingMode::Standard,
        )
        .unwrap();
        let mv = shakmaty::uci::UciMove::from_ascii(b"c4f7")
            .unwrap()
            .to_move(&position)
            .unwrap();
        let after_position = shakmaty::Position::play(position, mv).unwrap();
        let after = openply_core::PositionEval {
            fen: shakmaty::fen::Fen::from_position(&after_position, shakmaty::EnPassantMode::Legal)
                .to_string(),
            depth: before.depth,
            source: before.source,
            search_ms: None,
            lines: vec![openply_core::Line {
                uci: best.pv[1].clone(),
                score: best.score.negate(),
                pv: best.pv[1..].to_vec(),
                depth: before.depth,
                nodes: None,
            }],
        };
        let result = backend
            .grade_branch_move(
                case.game.id.as_str(),
                before.fen.clone(),
                "c4f7".to_string(),
                "Bxf7+".to_string(),
                before,
                after,
                None,
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(result.analysis.class, openply_core::MoveClass::Best);
        assert!(
            result.note.is_some(),
            "the coach must explain the branch move"
        );
        assert!(result.opening.is_none());
        assert!(!result.is_last_book);
    }

    #[test]
    fn a_move_on_the_analysis_board_is_graded_without_a_stored_game() {
        let (_dir, backend) = backend();
        let eval = |fen: &str, uci: &str, cp: i32| openply_core::PositionEval {
            lines: vec![openply_core::Line {
                uci: uci.to_string(),
                score: openply_core::Score::Cp(cp),
                pv: vec![uci.to_string()],
                depth: 18,
                nodes: None,
            }],
            ..serde_json::from_value(serde_json::json!({ "fen": fen, "depth": 18, "lines": [] }))
                .unwrap()
        };
        // 1. e4 e5 2. Ke2, which only costs White time and safety.
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
        let after = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPPKPPP/RNBQ1BNR b kq - 1 2";
        let grade = |id: &str, language| {
            backend.grade_branch_move(
                id,
                fen.to_string(),
                "e1e2".to_string(),
                "Ke2".to_string(),
                eval(fen, "g1f3", 35),
                eval(after, "g8f6", 90),
                Some(3),
                language,
            )
        };
        let english = grade(ANALYSIS_BOARD_GAME, CoachLanguage::En).unwrap();
        assert!(english.analysis.ep_loss > 0.0);
        let note = english.note.expect("the coach explains the move");
        assert!(!note.why.is_empty() && !note.deeper.is_empty());
        let german = grade(ANALYSIS_BOARD_GAME, CoachLanguage::De).unwrap();
        assert_ne!(german.note.unwrap().why, note.why);
        assert!(grade("no-such-game", CoachLanguage::En).is_err());
    }

    #[test]
    fn grade_branch_move_handles_checkmate_stalemate_and_dead_draw_without_after_lines() {
        let (_dir, backend) = backend();
        let before_eval = |fen: &str, uci: &str, score: Score| PositionEval {
            search_ms: None,
            fen: fen.to_string(),
            depth: 18,
            source: None,
            lines: vec![Line {
                uci: uci.to_string(),
                score,
                pv: vec![uci.to_string()],
                depth: 18,
                nodes: None,
            }],
        };
        let empty_after = |fen: &str| PositionEval {
            search_ms: None,
            fen: fen.to_string(),
            depth: 0,
            source: None,
            lines: Vec::new(),
        };

        // 1. Checkmate (Scholar's mate: 4. Qxf7#).
        let mate_before = "r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4";
        let mate_after = "r1bqkb1r/pppp1Qpp/2n2n2/4p3/2B1P3/8/PPPP1PPP/RNB1K1NR b KQkq - 0 4";
        let mate = backend
            .grade_branch_move(
                ANALYSIS_BOARD_GAME,
                mate_before.to_string(),
                "h5f7".to_string(),
                "Qxf7#".to_string(),
                before_eval(mate_before, "h5f7", Score::Mate(1)),
                empty_after(mate_after),
                Some(7),
                CoachLanguage::En,
            )
            .expect("checkmate must grade without after lines");
        assert_eq!(mate.analysis.class, MoveClass::Best);
        assert_eq!(mate.analysis.score_after, Score::Mate(1));
        assert!(mate.note.is_some());

        // 2. Stalemate from a winning position (7k/5Q2/8/6K1/8/8/8/8 w - - 0 1, Qg6 stalemate).
        let stale_before = "7k/5Q2/8/6K1/8/8/8/8 w - - 0 1";
        let stale_after = "7k/8/6Q1/6K1/8/8/8/8 b - - 1 1";
        let stale = backend
            .grade_branch_move(
                ANALYSIS_BOARD_GAME,
                stale_before.to_string(),
                "f7g6".to_string(),
                "Qg6".to_string(),
                before_eval(stale_before, "f7f8", Score::Mate(2)),
                empty_after(stale_after),
                Some(1),
                CoachLanguage::En,
            )
            .expect("stalemate must grade without after lines");
        assert_eq!(stale.analysis.score_after, Score::Cp(0));
        assert!(
            matches!(
                stale.analysis.class,
                MoveClass::Blunder | MoveClass::Miss | MoveClass::Mistake
            ),
            "throwing away mate into stalemate should be an error, got {:?}",
            stale.analysis.class
        );
        assert!(stale.note.is_some());

        // 3. Dead draw (insufficient material: K vs K after Kxe5).
        let draw_before = "4k3/8/8/4n3/4K3/8/8/8 w - - 0 1";
        let draw_after = "4k3/8/8/4K3/8/8/8/8 b - - 0 1";
        let draw = backend
            .grade_branch_move(
                ANALYSIS_BOARD_GAME,
                draw_before.to_string(),
                "e4e5".to_string(),
                "Kxe5".to_string(),
                before_eval(draw_before, "e4e5", Score::Cp(0)),
                empty_after(draw_after),
                Some(1),
                CoachLanguage::En,
            )
            .expect("dead draw must grade without after lines");
        assert_eq!(draw.analysis.score_after, Score::Cp(0));
        assert_eq!(draw.analysis.class, MoveClass::Best);
        assert!(draw.note.is_some());
    }

    #[test]
    fn branch_grade_with_matched_ply_preserves_opening_last_book_clocks_multipv_and_ply() {
        let (_dir, backend) = backend();
        let pgn = "[Event \"Opening Test\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n[TimeControl \"180+0\"]\n\n\
                   1. e4 {[%clk 0:03:00]} e5 {[%clk 0:02:59]} 2. h4 {[%clk 0:02:50]} *\n";
        let game = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .expect("PGN parses");
        lock(&backend.archive).upsert_game(&game).unwrap();
        let fens = openply_engine::analyze::game_positions(&game).unwrap();

        let mk_eval = |fen: &str, ucis: &[&str]| PositionEval {
            fen: fen.to_string(),
            depth: 20,
            source: Some(openply_core::Backend::Cloud),
            search_ms: None,
            lines: ucis
                .iter()
                .enumerate()
                .map(|(i, u)| Line {
                    uci: (*u).to_string(),
                    score: Score::Cp(25 - i as i32 * 10),
                    pv: vec![(*u).to_string()],
                    depth: 20,
                    nodes: None,
                })
                .collect(),
        };

        // Ply 1 (1. e4): book move, not the last book move because 1...e5 is also book.
        let g1 = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[0].clone(),
                "e2e4".to_string(),
                "e4".to_string(),
                mk_eval(&fens[0], &["e2e4", "d2d4"]),
                mk_eval(&fens[1], &["e7e5", "c7c5"]),
                Some(1),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(g1.analysis.ply, 1);
        assert_eq!(g1.analysis.class, MoveClass::Book);
        assert!(!g1.is_last_book);
        assert!(g1.opening.is_some());
        assert_eq!(g1.note.as_ref().unwrap().ply, 1);

        // Ply 2 (1...e5): last book move because 2. h4 leaves grades_as_book.
        let g2 = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[1].clone(),
                "e7e5".to_string(),
                "e5".to_string(),
                mk_eval(&fens[1], &["e7e5", "c7c5"]),
                mk_eval(&fens[2], &["g1f3", "f1c4"]),
                Some(2),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(g2.analysis.ply, 2);
        assert_eq!(g2.analysis.class, MoveClass::Book);
        assert!(g2.is_last_book);
        assert!(g2.opening.is_some());
        assert_eq!(g2.note.as_ref().unwrap().ply, 2);
        let g2_json = serde_json::to_value(&g2).unwrap();
        assert_eq!(g2_json["is_last_book"], true);
        assert!(g2_json.get("isLastBook").is_none());
        assert!(g2_json["opening"].is_object());

        // Ply 3 (2. h4): non-book move; derived think_ms (180_000 - 170_000 = 10_000) & MultiPV replies.
        let g3 = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[2].clone(),
                "h2h4".to_string(),
                "h4".to_string(),
                mk_eval(&fens[2], &["g1f3", "f1c4", "d2d4"]),
                mk_eval(&fens[3], &["d7d5", "g8f6"]),
                Some(3),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(g3.analysis.ply, 3);
        assert_ne!(g3.analysis.class, MoveClass::Book);
        assert!(!g3.is_last_book);
        assert_eq!(g3.analysis.think_ms, Some(10_000));
        let note3 = g3.note.as_ref().unwrap();
        assert_eq!(note3.ply, 3);
        assert!(
            !note3.replies.is_empty(),
            "MultiPV replies should be populated via coach_notes_with_evals"
        );

        // Unnamed master-book position: is_last_book uses grades_as_book, not opening_history[p].is_some().
        let master_fen = "1r1qkb1r/p2bpppp/2n2n2/3p4/3P4/2N1P3/PP3PPP/R1BQKBNR b KQk - 0 7";
        let master_pgn = format!(
            "[Event \"Master Book\"]\n[SetUp \"1\"]\n[FEN \"{master_fen}\"]\n\n7... e5 8. h4 *\n"
        );
        let master_game = openply_import::pgn::parse_pgn(&master_pgn, None, 10)
            .remove(0)
            .expect("master PGN parses");
        lock(&backend.archive).upsert_game(&master_game).unwrap();
        let master_fens = openply_engine::analyze::game_positions(&master_game).unwrap();
        let book = openply_analysis::book::OpeningBook::bundled();
        assert!(book.grades_as_book(&master_fens[0]));
        assert!(book.grades_as_book(&master_fens[1]));
        assert!(!book.grades_as_book(&master_fens[2]));
        assert!(book.at(&master_fens[1]).is_none());

        let gm = backend
            .grade_branch_move(
                master_game.id.as_str(),
                master_fens[0].clone(),
                "e7e5".to_string(),
                "e5".to_string(),
                mk_eval(&master_fens[0], &["e7e5", "e7e6"]),
                mk_eval(&master_fens[1], &["d4e5", "g1f3"]),
                Some(1),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(gm.analysis.class, MoveClass::Book);
        assert!(gm.is_last_book);
        assert!(gm.opening.is_none());
    }

    #[test]
    fn branch_grade_with_mismatched_ply_falls_back_to_single_move() {
        let (_dir, backend) = backend();
        let pgn = "[Event \"Fallback Test\"]\n\n1. e4 e5 2. Nf3 Nc6 *\n";
        let game = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .expect("PGN parses");
        lock(&backend.archive).upsert_game(&game).unwrap();
        let fens = openply_engine::analyze::game_positions(&game).unwrap();

        let mk_eval = |fen: &str, uci: &str| PositionEval {
            fen: fen.to_string(),
            depth: 18,
            source: None,
            search_ms: None,
            lines: vec![Line {
                uci: uci.to_string(),
                score: Score::Cp(20),
                pv: vec![uci.to_string()],
                depth: 18,
                nodes: None,
            }],
        };

        // Explore transposition: ply=1 is passed, but fen_before is actually ply 3's position!
        let transposed = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[2].clone(),
                "f1b5".to_string(),
                "Bb5".to_string(),
                mk_eval(&fens[2], "f1b5"),
                mk_eval(&fens[3], "a7a6"),
                Some(1),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(transposed.analysis.ply, 1);
        assert_eq!(transposed.note.as_ref().unwrap().ply, 1);
        assert!(transposed.opening.is_none());
        assert!(!transposed.is_last_book);

        // Same fen_before at ply=2, but different UCI move than mainline (1...c5 instead of 1...e5).
        let alt_move = backend
            .grade_branch_move(
                game.id.as_str(),
                fens[1].clone(),
                "c7c5".to_string(),
                "c5".to_string(),
                mk_eval(&fens[1], "c7c5"),
                mk_eval(
                    "rnbqkbnr/pp1ppppp/8/2p5/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2",
                    "g1f3",
                ),
                Some(2),
                CoachLanguage::En,
            )
            .unwrap();
        assert_eq!(alt_move.analysis.ply, 1);
        assert_eq!(alt_move.note.as_ref().unwrap().ply, 1);
        assert!(alt_move.opening.is_none());
        assert!(!alt_move.is_last_book);
    }

    #[test]
    fn the_bundle_round_trips_all_five_parts() {
        let (_dir, backend, game) = with_fixture_game();
        let bundle = backend.get_bundle(game.id.as_str()).unwrap();
        assert_eq!(bundle.game.id, game.id);
        assert_eq!(bundle.analysis.plies.len(), game.moves.len());
        assert_eq!(bundle.coach.len(), game.moves.len());
        assert!(!bundle.summary_line.is_empty());
        assert_eq!(bundle.positions.len(), game.moves.len());
    }

    #[test]
    fn the_individual_reads_agree_with_the_bundle() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let bundle = backend.get_bundle(id).unwrap();
        assert_eq!(backend.get_game(id).unwrap(), bundle.game);
        assert_eq!(backend.get_analysis(id).unwrap(), bundle.analysis);
    }

    #[test]
    fn per_game_owner_override_and_coach_addressing_shape_the_review_bundle() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();

        // Fixture links White as owner, so default bundle has user_color = Some(White).
        let default_bundle = backend.get_bundle(id).unwrap();
        assert_eq!(
            default_bundle.game.user_color,
            Some(openply_core::Color::White)
        );

        // Session-only override changes the bundle without mutating the archive.
        let session_bundle = backend
            .get_bundle_with_owner(id, Some(OwnerSide::Black))
            .unwrap();
        assert_eq!(
            session_bundle.game.user_color,
            Some(openply_core::Color::Black)
        );
        assert_eq!(
            backend.get_bundle(id).unwrap().game.user_color,
            Some(openply_core::Color::White)
        );

        // Persisted per-game override updates the archive and list_games.
        let effective = backend
            .set_game_owner_override(id, Some(OwnerSide::Black))
            .unwrap();
        assert_eq!(effective, OwnerSide::Black);
        assert_eq!(
            backend.get_bundle(id).unwrap().game.user_color,
            Some(openply_core::Color::Black)
        );

        // Clearing override falls back to linked account ownership (White).
        let cleared = backend.set_game_owner_override(id, None).unwrap();
        assert_eq!(cleared, OwnerSide::White);
        assert_eq!(
            backend.get_bundle(id).unwrap().game.user_color,
            Some(openply_core::Color::White)
        );

        // Coach addressing setting flows into bundle coach notes.
        let mut settings = backend.get_settings();
        settings.coach_addressing = openply_coach::CoachAddressing::Colors;
        backend.set_settings(settings, None).unwrap();
        let colors_bundle = backend.get_bundle(id).unwrap();
        let notes_text: String = colors_bundle
            .coach
            .iter()
            .flat_map(|note| note.why.iter())
            .filter_map(|span| match span {
                openply_coach::Span::Text { text } => Some(text.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>()
            .join(" ");
        assert!(
            !notes_text.to_lowercase().contains("your opponent"),
            "colors mode must not use 'your opponent': {notes_text}"
        );

        // So do the personality and the amount of detail.
        let mut settings = backend.get_settings();
        settings.coach_persona = openply_coach::CoachPersona::Mentor;
        settings.coach_detail = openply_coach::CoachDetail::Detailed;
        backend.set_settings(settings, None).unwrap();
        let mentor = backend.get_bundle(id).unwrap();
        assert_ne!(mentor.coach, colors_bundle.coach);
        assert_ne!(mentor.summary_line, colors_bundle.summary_line);
    }

    #[test]
    fn the_page_chooses_the_language_and_the_facts_for_a_model_stay_english() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let english = backend.get_bundle(id).unwrap();
        let everything = |bundle: &ReviewBundle| {
            serde_json::to_string(&(&bundle.coach, &bundle.summary_line, &bundle.talk)).unwrap()
        };
        for language in [CoachLanguage::Es, CoachLanguage::De] {
            let bundle = backend.get_bundle_in(id, None, language).unwrap();
            assert_ne!(everything(&bundle), everything(&english));
            assert_eq!(bundle.coach.len(), english.coach.len());
            for (ours, theirs) in bundle.coach.iter().zip(&english.coach) {
                assert_eq!(ours.arrows, theirs.arrows);
                assert_eq!(ours.class, theirs.class);
            }
            assert_eq!(bundle.analysis, english.analysis);
        }
        // The page asks each time and nothing is kept, so what Ask Coach reads does not change.
        assert_eq!(
            everything(&backend.get_bundle(id).unwrap()),
            everything(&english)
        );
        assert_eq!(
            backend.get_settings().coach_voice().language,
            CoachLanguage::En
        );
    }

    /// Side-to-move lines for the start position and the position after 1.g4, nothing else.
    #[derive(Default)]
    struct WhyNotPositions {
        calls: Mutex<Vec<String>>,
    }

    impl PositionAnalyser for WhyNotPositions {
        fn analyse_position<'a>(
            &'a self,
            fen: &'a str,
            depth: u16,
        ) -> BoxFuture<'a, Result<PositionEval, EngineError>> {
            Box::pin(async move {
                lock(&self.calls).push(fen.to_string());
                let line = |uci: &str, cp: i32, pv: &[&str]| Line {
                    uci: uci.to_string(),
                    score: Score::Cp(cp),
                    pv: pv.iter().map(|m| (*m).to_string()).collect(),
                    depth,
                    nodes: None,
                };
                let lines = if fen == START_FEN {
                    vec![
                        line("e2e4", 30, &["e2e4", "e7e5"]),
                        line("d2d4", 25, &["d2d4"]),
                    ]
                } else if fen.starts_with("rnbqkbnr/pppppppp/8/8/6P1/") {
                    vec![line("d7d5", 300, &["d7d5", "h2h3"])]
                } else if fen.starts_with("rnbqkbnr/pppppppp/8/8/3P4/") {
                    vec![line("d7d5", -25, &["d7d5"])]
                } else {
                    return Err(EngineError::Cancelled);
                };
                Ok(PositionEval {
                    fen: fen.to_string(),
                    depth,
                    lines,
                    source: Some(openply_core::Backend::Desktop),
                    search_ms: None,
                })
            })
        }
    }

    #[tokio::test]
    async fn explain_candidate_move_uses_the_local_engine_and_never_mutates_the_game() {
        let (_dir, backend) = backend();
        let scripted = Arc::new(WhyNotPositions::default());
        let backend = backend.with_position_analyser(scripted.clone());

        let report = backend
            .explain_candidate_move(
                START_FEN,
                Some("d2d4"),
                "g2g4",
                Some(12),
                None,
                None,
                CoachLanguage::En,
            )
            .await
            .unwrap();

        assert_eq!(report.source, "engine");
        assert_eq!(report.depth, 12);
        assert_eq!(report.best.as_ref().unwrap().uci, "e2e4");
        assert_eq!(report.played.as_ref().unwrap().score, Some(Score::Cp(25)));
        assert_eq!(report.refutation.unwrap().sans, ["g4", "d5", "h3"]);
        assert_eq!(report.class, MoveClass::Blunder);
        let calls = lock(&scripted.calls).clone();
        assert_eq!(
            calls.len(),
            3,
            "before, after the candidate, after the played move: {calls:?}"
        );

        let illegal = backend
            .explain_candidate_move(START_FEN, None, "e1e8", None, None, None, CoachLanguage::En)
            .await;
        assert!(matches!(illegal, Err(AppError::Invalid(_))));
    }

    #[tokio::test]
    async fn cloud_preview_reads_the_cached_review_position_only_when_enabled() {
        use openply_cloud::{CachedEntry, CloudEval, CloudPv, EvalCache};

        let (_dir, backend, game) = with_fixture_game();
        let fen = openply_engine::analyze::game_positions(&game).unwrap()[0].clone();
        let entry = CachedEntry::hit(
            CloudEval {
                fen: fen.clone(),
                knodes: 12,
                depth: 30,
                pvs: vec![CloudPv {
                    moves: "e2e4".into(),
                    cp: Some(42),
                    mate: None,
                }],
                source: None,
            },
            crate::now_ms(),
        );
        crate::cloud::ArchiveCache::new(backend.archive.clone()).put(&fen, &entry);
        let id = game.id.as_str();
        assert!(backend.review_cloud_eval(id, 0).await.unwrap().is_none());
        let mut settings = backend.get_settings();
        settings.cloud_evals = Some(true);
        backend.set_settings(settings, None).unwrap();
        let preview = backend.review_cloud_eval(id, 0).await.unwrap().unwrap();
        assert_eq!(preview.fen, fen);
        assert_eq!(preview.depth, 30);
        assert!(
            backend
                .review_cloud_eval(id, game.moves.len() + 1)
                .await
                .is_err()
        );
    }

    #[test]
    fn get_review_seed_returns_openings_with_zero_evals_and_never_writes_analysis() {
        let (_dir, backend) = backend();
        let pgn = "[Event \"Opening Seed\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n\n\
                   1. e4 e5 2. Nf3 Nc6 *\n";
        let game = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .expect("PGN parses");
        lock(&backend.archive).upsert_game(&game).unwrap();

        let seed = backend.get_review_seed(game.id.as_str(), None).unwrap();
        assert_eq!(seed.live_count, 0);
        assert_eq!(seed.total_positions, 5);
        assert!(seed.positions.is_empty());
        assert!(seed.sources.is_empty());
        assert!(seed.grades.is_empty());
        assert_eq!(seed.openings.len(), 5);
        assert!(seed.openings[1].is_some(), "opening detected with 0 evals");
        assert!(
            lock(&backend.archive)
                .get_analysis(&game.id, None)
                .unwrap()
                .is_none(),
            "get_review_seed never persists GameAnalysis"
        );
    }

    /// Store the fixture game with evaluations kept from before a PGN edit.
    fn store_game_with_retained_evals(backend: &Backend) -> Game {
        let (game, evals) = crate::testing::analysed_fixture();
        let archive = lock(&backend.archive);
        archive.upsert_game(&game).unwrap();
        archive.put_evals(&evals).unwrap();
        let edited =
            openply_import::pgn::edit_game_pgn(&game, "1. f3 e6 2. g4 Qh4# 0-1", 1).unwrap();
        let edit = archive.save_game_pgn_with_outcome(&game, &edited).unwrap();
        assert!(edit.retained_positions > 0);
        game
    }

    #[test]
    fn unreadable_kept_evaluations_fail_the_review_seed() {
        let (dir, backend) = backend();
        let game = store_game_with_retained_evals(&backend);
        assert!(backend.get_review_seed(game.id.as_str(), None).is_ok());
        crate::testing::damage_records(&archive_in(dir.path()), "retained_evals");
        assert!(matches!(
            backend.get_review_seed(game.id.as_str(), None),
            Err(AppError::Archive(_))
        ));
    }

    #[test]
    fn get_review_seed_merges_sources_in_priority_order_and_respects_local_only() {
        use openply_cloud::{CachedEntry, CloudEval, CloudPv, EvalCache};
        use openply_core::archive::mark_pgn_local_only;

        let (_dir, backend) = backend();
        let pgn = "[Event \"Priority Merge\"]\n[Site \"https://lichess.org/seedtest1\"]\n\
                   [White \"Alice\"]\n[Black \"Bob\"]\n\n\
                   1. e4 { [%eval 0.25] } 1... e5 { [%eval 0.20] } 2. Nf3 { [%eval 0.30] } \
                   2... Nc6 { [%eval 0.25] } 3. Bb5 { [%eval 0.35] } *\n";
        let game = openply_import::pgn::parse_pgn(pgn, Some(Platform::Lichess), 10)
            .remove(0)
            .expect("PGN parses");
        let fens = openply_engine::analyze::game_positions(&game).unwrap();
        assert_eq!(fens.len(), 6);

        let mk_eval =
            |fen: &str, uci: &str, depth: u16, source: Option<EvalBackend>| PositionEval {
                fen: fen.to_string(),
                depth,
                source,
                search_ms: None,
                lines: vec![Line {
                    uci: uci.to_string(),
                    score: Score::Cp(25),
                    pv: vec![uci.to_string()],
                    depth,
                    nodes: None,
                }],
            };

        // Enable cloud evals + cdb evals + cloud import evals.
        let mut settings = backend.get_settings();
        settings.cloud_evals = Some(true);
        settings.cloud_cdb_evals = Some(true);
        settings.cloud_import_evals = Some(true);
        backend.set_settings(settings, None).unwrap();

        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();

            // Source 2: stored archive.get_evals (fill positions 0 and 1 only; leave 2..6 empty).
            let mut stored_positions: Vec<PositionEval> = fens
                .iter()
                .map(|fen| PositionEval {
                    fen: fen.clone(),
                    depth: 0,
                    lines: Vec::new(),
                    source: None,
                    search_ms: None,
                })
                .collect();
            stored_positions[0] = mk_eval(&fens[0], "d2d4", 12, Some(EvalBackend::Desktop));
            stored_positions[1] = mk_eval(&fens[1], "e7e5", 14, Some(EvalBackend::Desktop));
            archive
                .put_evals(&GameEvals {
                    game_id: game.id.clone(),
                    profile: testing::profile(),
                    positions: stored_positions,
                })
                .unwrap();
        }

        // Source 3: retained_evals (after a simulated move edit retaining positions 0, 1, 2).
        // `put_evals` cleared retained_evals, so insert retained rows directly via save_game_pgn_with_outcome:
        // Actually easier: test retained via an edited game OR test priority 1 -> 2 -> 3b(server) -> 4(local_cache) -> 5(cloud),
        // AND test retained separately below.
        // Source 4: local_cache (record positions 0..=4 with depth 18 and profile_key).
        let profile_key = crate::local_cache::profile_cache_key(&testing::profile());
        backend
            .queue()
            .local_cache()
            .set_profile_key(None, profile_key.clone());
        let local_positions: Vec<PositionEval> = (0..=4)
            .map(|i| mk_eval(&fens[i], &game.moves[i].uci, 18, Some(EvalBackend::Desktop)))
            .collect();
        backend.queue().local_cache().record(
            &backend.archive(),
            &profile_key,
            &local_positions,
            [0, 1, 2, 3, 4],
            1,
        );

        // Source 5: cloud position_cache — Lichess on 0..5, CDB on 5 (with Lichess miss on 5).
        let cloud_cache = crate::cloud::ArchiveCache::new(backend.archive());
        let cdb_cache = crate::cloud::ArchiveCache::cdb(backend.archive());
        for (i, fen) in fens.iter().enumerate() {
            let uci = game.moves.get(i).map(|m| m.uci.as_str()).unwrap_or("a7a6");
            if i == 5 {
                cloud_cache.put(fen, &CachedEntry::miss(1_000));
                cdb_cache.put(
                    fen,
                    &CachedEntry::hit(
                        CloudEval {
                            fen: fen.clone(),
                            knodes: 50,
                            depth: 60,
                            pvs: vec![CloudPv {
                                moves: uci.to_string(),
                                cp: Some(30),
                                mate: None,
                            }],
                            source: None,
                        },
                        1_000,
                    ),
                );
            } else {
                cloud_cache.put(
                    fen,
                    &CachedEntry::hit(
                        CloudEval {
                            fen: fen.clone(),
                            knodes: 50,
                            depth: 60,
                            pvs: vec![CloudPv {
                                moves: uci.to_string(),
                                cp: Some(30),
                                mate: None,
                            }],
                            source: None,
                        },
                        1_000,
                    ),
                );
            }
        }

        // Source 1: live_evals for position 0 ONLY (depth 10, uci "c2c4").
        let mut live = vec![None; fens.len()];
        live[0] = Some(mk_eval(&fens[0], "c2c4", 10, Some(EvalBackend::Desktop)));
        backend.queue().set_live_evals_for_test(&game, live);

        let seed = backend
            .get_review_seed(game.id.as_str(), Some(OwnerSide::Black))
            .unwrap();
        assert_eq!(seed.live_count, 6);
        assert_eq!(seed.total_positions, 6);
        // Position 0: live_evals wins over stored, server, local_cache, cloud.
        assert_eq!(seed.positions[&0].best().unwrap().uci, "c2c4");
        assert_eq!(seed.positions[&0].depth, 10);
        assert_eq!(seed.sources[&0], EvalBackend::Desktop);
        // Position 1: stored archive.get_evals wins over server, local_cache, cloud.
        assert_eq!(seed.positions[&1].depth, 14);
        assert_eq!(seed.sources[&1], EvalBackend::Desktop);
        // Positions 2, 3, 4: server_evals (depth 18, Backend::Cloud, score-only uci=="") wins
        // over local_cache and cloud because priority 3 > priority 4 > priority 5.
        assert_eq!(seed.positions[&2].source, Some(EvalBackend::Cloud));
        assert_eq!(seed.positions[&3].source, Some(EvalBackend::Cloud));
        assert_eq!(seed.positions[&4].source, Some(EvalBackend::Cloud));
        assert_eq!(seed.sources[&2], EvalBackend::Cloud);
        assert_eq!(seed.sources[&3], EvalBackend::Cloud);
        assert_eq!(seed.sources[&4], EvalBackend::Cloud);
        // Position 5: server_evals (for ply 5 fen_after) covers position 5; disable server_evals
        // to also verify priority 4 (local_cache) vs priority 5 (cloud)!
        let mut no_import = backend.get_settings();
        no_import.cloud_import_evals = Some(false);
        backend.set_settings(no_import, None).unwrap();

        let seed_no_import = backend.get_review_seed(game.id.as_str(), None).unwrap();
        // Now position 2..=4 come from LocalEvalCache (depth 18, Desktop) over cloud (depth 60).
        assert_eq!(seed_no_import.positions[&2].depth, 18);
        assert_eq!(
            seed_no_import.positions[&2].source,
            Some(EvalBackend::Desktop)
        );
        assert_eq!(seed_no_import.sources[&2], EvalBackend::Desktop);
        // Position 5 wasn't in local_cache -> falls back to cloud position_cache (depth 60, Cdb)!
        assert_eq!(seed_no_import.positions[&5].depth, 60);
        assert_eq!(seed_no_import.positions[&5].source, Some(EvalBackend::Cdb));
        assert_eq!(seed_no_import.sources[&5], EvalBackend::Cdb);

        // Verify retained_evals (priority 3) beats local_cache (4) and cloud (5) on an edited game:
        let (_, backend_ret, game_ret) = with_fixture_game();
        let editable_ret = backend_ret.get_editable_pgn(game_ret.id.as_str()).unwrap();
        let edited_pgn = editable_ret.pgn.replace("Qh4# 0-1", "d6 *");
        let edit_out = backend_ret
            .save_game_pgn(game_ret.id.as_str(), &editable_ret.pgn, &edited_pgn)
            .unwrap();
        assert!(edit_out.analysis_invalidated);
        let edited_game = backend_ret.get_game(game_ret.id.as_str()).unwrap();
        let edited_fens = openply_engine::analyze::game_positions(&edited_game).unwrap();
        let mut ret_settings = backend_ret.get_settings();
        ret_settings.cloud_evals = Some(true);
        backend_ret.set_settings(ret_settings, None).unwrap();
        // Put a deeper cloud entry on position 2 (retained has depth 12, cloud has depth 60)
        // and a Lichess cloud entry on position 4 (after 2...d6, not in retained_evals).
        let ret_cloud = crate::cloud::ArchiveCache::new(backend_ret.archive());
        ret_cloud.put(
            &edited_fens[2],
            &CachedEntry::hit(
                CloudEval {
                    fen: edited_fens[2].clone(),
                    knodes: 50,
                    depth: 60,
                    pvs: vec![CloudPv {
                        moves: "g2g4".to_string(),
                        cp: Some(10),
                        mate: None,
                    }],
                    source: None,
                },
                1_000,
            ),
        );
        ret_cloud.put(
            &edited_fens[4],
            &CachedEntry::hit(
                CloudEval {
                    fen: edited_fens[4].clone(),
                    knodes: 50,
                    depth: 60,
                    pvs: vec![CloudPv {
                        moves: "e2e4".to_string(),
                        cp: Some(15),
                        mate: None,
                    }],
                    source: None,
                },
                1_000,
            ),
        );
        let ret_seed = backend_ret
            .get_review_seed(edited_game.id.as_str(), None)
            .unwrap();
        assert_eq!(
            ret_seed.positions[&2].depth, 12,
            "retained_evals (priority 3) wins over cloud position_cache (priority 5)"
        );
        assert_eq!(ret_seed.sources[&2], EvalBackend::Desktop);
        assert_eq!(ret_seed.sources[&4], EvalBackend::Lichess);

        // Verify local_only game never surfaces cloud position_cache or server_evals!
        let mut local_game = game.clone();
        local_game.id = GameId("pgn:local-seed-test".to_string());
        local_game.alternate_ids.clear();
        local_game.external_id = None;
        local_game.pgn = mark_pgn_local_only(&local_game.pgn);
        lock(&backend.archive).upsert_game(&local_game).unwrap();
        let mut re_enable_import = backend.get_settings();
        re_enable_import.cloud_import_evals = Some(true);
        backend.set_settings(re_enable_import, None).unwrap();
        let local_seed = backend
            .get_review_seed(local_game.id.as_str(), None)
            .unwrap();
        // Position 5 had ONLY cloud + server_evals -> must NOT appear on local_only game!
        assert!(!local_seed.positions.contains_key(&5));
        assert!(local_seed.openings[1].is_some());

        // Toggling cloud_evals / cloud_cdb_evals off filters Lichess / Cdb entries even from
        // live_evals, stored evals, and retained evals!
        let mut cloud_live = vec![None; fens.len()];
        cloud_live[0] = Some(mk_eval(&fens[0], "e2e4", 60, Some(EvalBackend::Lichess)));
        cloud_live[1] = Some(mk_eval(&fens[1], "e7e5", 30, Some(EvalBackend::Cdb)));
        backend.queue().set_live_evals_for_test(&game, cloud_live);
        let mut cloud_off = backend.get_settings();
        cloud_off.cloud_evals = Some(false);
        cloud_off.cloud_cdb_evals = Some(false);
        cloud_off.cloud_import_evals = Some(false);
        backend.set_settings(cloud_off, None).unwrap();
        let filtered_seed = backend.get_review_seed(game.id.as_str(), None).unwrap();
        assert_eq!(filtered_seed.sources[&0], EvalBackend::Desktop);
        assert_eq!(filtered_seed.sources[&1], EvalBackend::Desktop);
        assert!(!filtered_seed.positions.contains_key(&5));
    }

    #[test]
    fn get_review_seed_sparse_run_preserves_full_game_plies_and_move_numbers() {
        let pgn = "[Event \"Sparse Run\"]\n[White \"Alice\"]\n[Black \"Bob\"]\n\n\
                   1. e4 e5 2. Nf3 Nc6 3. Bb5 a6 4. Ba4 b5 *\n";
        let game = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .expect("PGN parses");
        let fens = openply_engine::analyze::game_positions(&game).unwrap();
        let openings = crate::bundle::opening_history(&game);

        let mut merged: Vec<Option<PositionEval>> = vec![None; fens.len()];
        let mut plies = BTreeMap::new();
        for idx in 2..6 {
            let ply = u16::try_from(idx + 1).unwrap();
            let mv = &game.moves[idx];
            merged[idx] = Some(PositionEval {
                fen: fens[idx].clone(),
                depth: 18,
                source: Some(EvalBackend::Desktop),
                search_ms: None,
                lines: vec![Line {
                    uci: "d2d4".to_string(),
                    score: Score::Cp(50),
                    pv: vec!["d2d4".to_string()],
                    depth: 18,
                    nodes: None,
                }],
            });
            let is_white_err = ply == 3 || ply == 5;
            plies.insert(
                ply,
                openply_core::PlyAnalysis {
                    ply,
                    color: if idx % 2 == 0 {
                        Color::White
                    } else {
                        Color::Black
                    },
                    san: mv.san.clone(),
                    uci: mv.uci.clone(),
                    phase: openply_core::Phase::Opening,
                    score_before: Score::Cp(30),
                    score_after: Score::Cp(if is_white_err { -200 } else { 30 }),
                    ep_before: 0.55,
                    ep_after: if is_white_err { 0.25 } else { 0.55 },
                    ep_loss: if is_white_err { 0.30 } else { 0.0 },
                    class: if is_white_err {
                        MoveClass::Blunder
                    } else {
                        MoveClass::Best
                    },
                    overridden_band: None,
                    turning_point: false,
                    best_uci: Some(if is_white_err {
                        "d2d4".to_string()
                    } else {
                        mv.uci.clone()
                    }),
                    best_pv: vec![if is_white_err {
                        "d2d4".to_string()
                    } else {
                        mv.uci.clone()
                    }],
                    ep_if_best: Some(0.55),
                    think_ms: None,
                    pressure: None,
                    motifs: Vec::new(),
                    blunder_cause: is_white_err.then_some(BlunderCause::HungPiece),
                    error_cause: None,
                    sacrificed_material: 0,
                    best_class: None,
                    move_accuracy: if is_white_err { 40.0 } else { 100.0 },
                    boundary: None,
                },
            );
        }

        let grades = build_seed_grades(
            &game,
            &fens,
            &merged,
            &plies,
            &openings,
            openply_coach::CoachVoice::default(),
        );
        assert_eq!(grades.keys().copied().collect::<Vec<_>>(), vec![3, 4, 5, 6]);
        for (&ply, grade) in &grades {
            assert_eq!(grade.analysis.ply, ply);
            assert_eq!(grade.note.as_ref().unwrap().ply, ply);
        }
        let note5 = grades[&5].note.as_ref().unwrap();
        let aside_text = crate::review_tools::spans_text(&note5.aside);
        assert!(
            aside_text.contains("move 2"),
            "expected move 2 (not shifted to move 3) in repeat aside: {aside_text:?}"
        );
        assert!(
            !aside_text.contains("move 3"),
            "move number must not be double-counted: {aside_text:?}"
        );
        if let Some(seen) = note5
            .replies
            .iter()
            .find(|r| r.question == openply_coach::CoachQuestion::SeenBefore)
            && let Some(about) = seen.about.as_ref()
        {
            assert_eq!(about.ply, 3, "SeenBefore about.ply must be full-game ply 3");
        }
    }
}
