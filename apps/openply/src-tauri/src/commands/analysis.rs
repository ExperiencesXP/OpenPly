//! Analysis queue control, live and infinite position search, opponent move selection and
//! board-editor FEN validation commands on [`Backend`].

use std::future::Future;
use std::sync::Arc;

use openply_coach::{CoachLanguage, PositionReply, TriedMove, position_talk};
use openply_core::archive::GameQuery;
use openply_core::{GameId, PositionEval, TIMED_SUFFICIENT_DEPTH};
use openply_engine::ladder::AnalysisLimitMode;
use openply_engine::process::{Engine, EngineConfig, SearchLimit, Strength, StrengthRanges};
use serde::Serialize;
use shakmaty::fen::Fen;
use shakmaty::{CastlingMode, Chess, FromSetup, PositionErrorKinds};

use super::{Backend, lock};
use crate::engine::{max_threads, resolve_threads};
use crate::error::AppError;
use crate::queue::{AnalysisPhase, BatchItem, QueueSnapshot, RequestOutcome, Size};
use crate::settings::{AnalysisDepth, QueueOnOpen, QueueOnPause, QueuePrioritisePaused, Settings};

/// What `validate_position` answers: every reason a setup is not a legal standard-chess position.
/// `errors` is empty when `valid` is true.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PositionValidation {
    pub valid: bool,
    pub errors: Vec<String>,
}

/// What `request_analysis_batch` did: where each of the games went.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct BatchReport {
    pub queued: usize,
    pub already_queued: usize,
    pub already_running: usize,
    /// Ids that are not in the archive (never queued).
    pub missing: Vec<String>,
}

impl Backend {
    // ---- analysis ----------------------------------------------------------------------------

    /// Queue a game. `target` is how deep to go; `None` means the depth the user chose in the
    /// settings (never deeper). A deepen action passes an explicit target.
    pub fn request_analysis(
        &self,
        id: &str,
        target: Option<AnalysisDepth>,
    ) -> Result<RequestOutcome, AppError> {
        let game = self.game(id)?;
        let settings = self.settings.get();
        let stored = lock(&self.archive)
            .get_analysis(&game.id, None)?
            .map(|analysis| (analysis.depth, analysis.search_ms));
        let size = Size {
            positions: game.moves.len() + 1,
            first_rung: first_rung(
                &settings,
                stored.map(|(depth, _)| depth),
                stored.and_then(|(_, search_ms)| search_ms),
            ),
        };
        Ok(self
            .queue
            .request_sized(id, target.unwrap_or(settings.analysis_depth), size))
    }

    /// Give a game priority: `asked` when the user pressed Prioritise, else because its review was
    /// opened. The settings decide what each of them does, above all while the queue is paused.
    /// When `focus_ply` is supplied, updates Pass 0's live target position dynamically. Unless
    /// `asked`, it does only that: stepping through moves must not reorder or resume the queue.
    pub fn prioritise_analysis(&self, id: &str, asked: bool, focus_ply: Option<usize>) -> bool {
        let settings = self.settings.get();
        let focus_applied = self.queue.set_focus(id, focus_ply);
        if !asked && (focus_ply.is_some() || settings.queue_on_open == QueueOnOpen::Keep) {
            return focus_applied;
        }
        if !asked && settings.queue_on_open == QueueOnOpen::Front {
            return self.queue.prioritise(id);
        }
        let priority_applied = match settings.queue_prioritise_paused {
            QueuePrioritisePaused::Run => self.queue.run_next(id),
            QueuePrioritisePaused::Wait => self.queue.prioritise(id),
            QueuePrioritisePaused::Resume => {
                // Released first, so that no other game can start in between.
                let released = self.queue.run_next(id);
                if released && self.queue.snapshot().paused {
                    self.queue.set_paused(false);
                }
                released
            }
        };
        priority_applied || focus_applied
    }

    /// Queue many games with one call. The queue still runs one game at a time, in the order
    /// given; games that are queued or running are skipped, unknown ids are reported back.
    pub fn request_analysis_batch(
        &self,
        ids: &[String],
        target: Option<AnalysisDepth>,
    ) -> Result<BatchReport, AppError> {
        let settings = self.settings.get();
        let known: std::collections::HashMap<String, (usize, Option<u16>, Option<u64>)> =
            lock(&self.archive)
                .list_games(&GameQuery::default())?
                .into_iter()
                .map(|summary| {
                    (
                        summary.id.as_str().to_string(),
                        (
                            usize::from(summary.ply_count) + 1,
                            summary.analysis_depth,
                            summary.analysis_search_ms,
                        ),
                    )
                })
                .collect();
        let mut items = Vec::with_capacity(ids.len());
        let mut report = BatchReport::default();
        for id in ids {
            match known.get(id) {
                Some((positions, stored, stored_ms)) => items.push(BatchItem {
                    id: id.clone(),
                    size: Size {
                        positions: *positions,
                        first_rung: first_rung(&settings, *stored, *stored_ms),
                    },
                }),
                None => report.missing.push(id.clone()),
            }
        }
        let outcome = self
            .queue
            .request_batch(&items, target.unwrap_or(settings.analysis_depth));
        report.queued = outcome.queued;
        report.already_queued = outcome.already_queued;
        report.already_running = outcome.already_running;
        Ok(report)
    }

    pub fn cancel_analysis(&self, id: &str) -> bool {
        self.queue.cancel(id)
    }

    /// Stop many queued or running games with one queue event. Returns how many were stopped.
    pub fn cancel_analysis_batch(&self, ids: &[GameId]) -> usize {
        self.queue.cancel_batch(ids)
    }

    /// Stop the running game and clear the queue. Returns how many games were stopped.
    pub fn cancel_all_analysis(&self) -> usize {
        self.queue.cancel_all()
    }

    /// Hold the queue: no new game starts and the engine searches no new position.
    pub fn pause_analysis(&self) {
        match self.settings.get().queue_on_pause {
            QueueOnPause::Stop => self.queue.set_paused(true),
            QueueOnPause::Finish => self.queue.pause_after_running(),
        }
    }

    pub fn resume_analysis(&self) {
        self.queue.set_paused(false);
    }

    /// What the queue holds right now (also pushed as the `analysis-queue` event on every change).
    pub fn analysis_queue(&self) -> QueueSnapshot {
        self.queue.snapshot()
    }

    /// Tell the continuous open-game deepener which game (if any) is currently open in Review.
    pub fn set_review_game(&self, id: Option<String>) {
        self.continuous.set_open_game(id);
    }

    /// Current status of continuous open-game deepening.
    pub fn continuous_status(&self) -> crate::continuous::ContinuousStatus {
        self.continuous.status()
    }

    /// Analyse one branch position through the app's shared engine, with scores from the side to move.
    pub async fn analyse_position(&self, fen: &str, depth: u16) -> Result<PositionEval, AppError> {
        let analyser = self
            .position
            .as_ref()
            .ok_or_else(|| AppError::Engine("position analysis is not available".to_string()))?;
        Ok(analyser.analyse_position(fen, depth).await?)
    }

    /// What the coach says about one position the reader has on the Analysis board, from searches
    /// it already has. Reads nothing and asks no one.
    pub fn position_talk(
        &self,
        eval: &PositionEval,
        before: Option<&PositionEval>,
        uci: Option<&str>,
        language: CoachLanguage,
    ) -> Vec<PositionReply> {
        let tried = before
            .zip(uci)
            .map(|(before, uci)| TriedMove { before, uci });
        position_talk(eval, tried, self.settings.get().coach_voice_in(language))
    }

    pub fn stop_infinite(&self, id: u32) {
        self.live_search.send_if_modified(|active| {
            if active.as_deref() != Some(&id) {
                return false;
            }
            *active = None;
            true
        });
    }

    /// Keep long-running searches off the shared pool so they cannot starve grading.
    /// A None update acknowledges registration, even if engine startup is slow.
    pub async fn analyse_infinite(
        &self,
        id: u32,
        fen: &str,
        publish: impl Fn(Option<PositionEval>) -> bool,
    ) -> Result<(), AppError> {
        let path = self.engine.chosen().ok_or_else(|| {
            AppError::Engine("Choose a local engine in Settings first.".to_string())
        })?;
        let search = async {
            if !publish(None) {
                return Ok(());
            }
            let path = crate::engine_path::checked_launch(path, self.data_dir()).await?;
            let engine = Engine::start(EngineConfig {
                path,
                threads: resolve_threads(self.settings.get().engine_threads, max_threads()),
                hash_mb: self.hash_mb,
                options: Vec::new(),
            })
            .await?;
            engine
                .analyse_infinite(fen, |ev| publish(Some(ev)))
                .await
                .map_err(AppError::from)
        };
        self.run_live_search(id, search).await
    }

    pub(super) async fn run_live_search(
        &self,
        id: u32,
        search: impl Future<Output = Result<(), AppError>>,
    ) -> Result<(), AppError> {
        // Register before the first await. A reloaded webview can reuse an id, so
        // only this allocation may clear the slot when this future unwinds.
        let token = Arc::new(id);
        self.live_search.send_replace(Some(token.clone()));
        let mut active = self.live_search.subscribe();
        let owns_slot = |slot: &Option<Arc<u32>>| {
            slot.as_ref()
                .is_some_and(|owner| Arc::ptr_eq(owner, &token))
        };
        let result = tokio::select! {
            biased;
            _ = active.wait_for(|current| !owns_slot(current)) => Ok(()),
            result = search => result,
        };
        self.live_search.send_if_modified(|slot| {
            if !owns_slot(slot) {
                return false;
            }
            *slot = None;
            true
        });
        result
    }

    /// The move a practice opponent of this strength plays, through the app's shared engine.
    pub async fn choose_opponent_move(
        &self,
        fen: &str,
        limit: SearchLimit,
        strength: Strength,
    ) -> Result<String, AppError> {
        let analyser = self
            .position
            .as_ref()
            .ok_or_else(|| AppError::Engine("position analysis is not available".to_string()))?;
        Ok(analyser.choose_move(fen, limit, strength).await?)
    }

    /// The strength limits the shared engine offers.
    pub async fn strength_ranges(&self) -> Result<StrengthRanges, AppError> {
        let analyser = self
            .position
            .as_ref()
            .ok_or_else(|| AppError::Engine("position analysis is not available".to_string()))?;
        Ok(analyser.strength_ranges().await?)
    }

    /// Exact-depth variant of [`Self::analyse_position`] for depth studies: the requested depth
    /// (1..=40) is kept instead of clamping to the responsive branch bound.
    pub async fn analyse_position_exact(
        &self,
        fen: &str,
        depth: u16,
    ) -> Result<PositionEval, AppError> {
        let analyser = self
            .position
            .as_ref()
            .ok_or_else(|| AppError::Engine("position analysis is not available".to_string()))?;
        Ok(analyser.analyse_position_exact(fen, depth).await?)
    }

    /// Authoritative position-legality check for the board editor: parses the FEN with shakmaty and
    /// explains every reason the setup is not a legal standard-chess position.
    pub fn validate_position(&self, fen: &str) -> PositionValidation {
        let parsed = match Fen::from_ascii(fen.trim().as_bytes()) {
            Ok(parsed) => parsed,
            Err(error) => {
                return PositionValidation {
                    valid: false,
                    errors: vec![error.to_string()],
                };
            }
        };
        match Chess::from_setup(parsed.into_setup(), CastlingMode::Standard) {
            Ok(_) => PositionValidation {
                valid: true,
                errors: Vec::new(),
            },
            Err(error) => {
                let kinds = error.kinds();
                let mut errors = Vec::new();
                let mut push = |kind: PositionErrorKinds, message: &str| {
                    if kinds.contains(kind) {
                        errors.push(message.to_string());
                    }
                };
                push(PositionErrorKinds::EMPTY_BOARD, "The board is empty.");
                push(PositionErrorKinds::MISSING_KING, "Both sides need a king.");
                push(
                    PositionErrorKinds::TOO_MANY_KINGS,
                    "A side has more than one king.",
                );
                push(
                    PositionErrorKinds::PAWNS_ON_BACKRANK,
                    "Pawns cannot stand on the first or last rank.",
                );
                push(
                    PositionErrorKinds::INVALID_CASTLING_RIGHTS,
                    "Castling rights require the king and rook on their original squares.",
                );
                push(
                    PositionErrorKinds::INVALID_EP_SQUARE,
                    "The en-passant square is not valid for this position.",
                );
                push(
                    PositionErrorKinds::OPPOSITE_CHECK,
                    "The side that just moved cannot leave itself in check.",
                );
                push(
                    PositionErrorKinds::IMPOSSIBLE_CHECK,
                    "The check on the king could not have arisen legally.",
                );
                push(
                    PositionErrorKinds::TOO_MUCH_MATERIAL,
                    "The material on the board cannot arise in a legal game.",
                );
                push(
                    PositionErrorKinds::VARIANT,
                    "This position is not legal in standard chess.",
                );
                if errors.is_empty() {
                    errors.push(format!("{error}"));
                }
                PositionValidation {
                    valid: false,
                    errors,
                }
            }
        }
    }

    /// Queue status, or - for a game that is not queued any more - the stored analysis' status.
    pub fn analysis_status(&self, id: &str) -> Option<AnalysisPhase> {
        let state = self.queue.state();
        if let Some(status) = lock(&state).status(id) {
            return Some(status);
        }
        let stored = lock(&self.archive)
            .get_analysis(&GameId(id.to_string()), None)
            .ok()
            .flatten()?;
        let settings = self.settings.get();
        let reached_max = match settings.effective_limit_mode() {
            AnalysisLimitMode::Depth => stored.depth >= settings.ladder_depths().maximum,
            AnalysisLimitMode::Time => {
                let limits = settings.ladder_time_limits();
                let spent = stored.search_ms.unwrap_or(0);
                let max_ceiling = openply_engine::timed::time_ceiling(limits.maximum_ms)
                    .as_millis()
                    .min(u128::from(u64::MAX)) as u64;
                stored.depth >= TIMED_SUFFICIENT_DEPTH.max(limits.min_depth)
                    || (stored.depth >= limits.min_depth && spent >= limits.maximum_ms)
                    || spent >= max_ceiling
            }
        };
        Some(match stored.status {
            openply_core::AnalysisStatus::Complete if reached_max => AnalysisPhase::Complete,
            openply_core::AnalysisStatus::Complete | openply_core::AnalysisStatus::Partial => {
                AnalysisPhase::Partial
            }
        })
    }
}

/// First rung of the pass ladder a game with an analysis stored at depth `stored` (and optional
/// timed budget `stored_search_ms`) still has to run.
fn first_rung(settings: &Settings, stored: Option<u16>, stored_search_ms: Option<u64>) -> usize {
    let Some(stored) = stored else {
        return 0;
    };
    match settings.effective_limit_mode() {
        AnalysisLimitMode::Depth => {
            let depths = settings.ladder_depths();
            [depths.fast, depths.deep, depths.maximum]
                .iter()
                .take_while(|depth| stored >= **depth)
                .count()
        }
        AnalysisLimitMode::Time => {
            let limits = settings.ladder_time_limits();
            if stored >= TIMED_SUFFICIENT_DEPTH.max(limits.min_depth) {
                return 3;
            }
            let spent = stored_search_ms.unwrap_or(0);
            [limits.fast_ms, limits.deep_ms, limits.maximum_ms]
                .iter()
                .take_while(|&&ms| {
                    let ceiling = openply_engine::timed::time_ceiling(ms)
                        .as_millis()
                        .min(u128::from(u64::MAX)) as u64;
                    (stored >= limits.min_depth && spent >= ms) || spent >= ceiling
                })
                .count()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{ScriptedPositions, backend, with_fixture_game};
    use super::*;
    use openply_core::{START_FEN, Score};

    #[tokio::test]
    async fn live_search_owns_the_board_before_launch_validation() {
        let (_dir, backend) = backend();
        let mut first = std::pin::pin!(backend.run_live_search(1, std::future::pending()));
        let mut second = std::pin::pin!(backend.run_live_search(2, std::future::pending()));
        let mut reload = std::pin::pin!(backend.run_live_search(2, std::future::pending()));
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        assert!(first.as_mut().poll(&mut cx).is_pending());
        assert!(second.as_mut().poll(&mut cx).is_pending());
        assert!(reload.as_mut().poll(&mut cx).is_pending());
        first.await.unwrap();
        second.await.unwrap();
        assert_eq!(backend.live_search.borrow().as_deref(), Some(&2));
        backend.stop_infinite(2);
        reload.await.unwrap();
    }

    #[test]
    fn requesting_analysis_for_a_missing_game_is_refused_before_queueing() {
        let (_dir, backend) = backend();
        assert!(matches!(
            backend.request_analysis("chesscom:none", None),
            Err(AppError::GameNotFound(_))
        ));
        assert_eq!(lock(&backend.queue.state()).pending(), 0);
    }

    #[test]
    fn validate_position_accepts_the_start_position() {
        let (_dir, backend) = backend();
        let result = backend.validate_position(START_FEN);
        assert!(result.valid, "{:?}", result.errors);
        assert!(result.errors.is_empty());
    }

    #[test]
    fn validate_position_explains_missing_kings_bad_ep_and_parse_errors() {
        let (_dir, backend) = backend();

        let missing =
            backend.validate_position("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQ1BNR w KQkq - 0 1");
        assert!(!missing.valid);
        assert!(
            missing
                .errors
                .contains(&"Both sides need a king.".to_string()),
            "{:?}",
            missing.errors
        );

        let bad_ep =
            backend.validate_position("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq e3 0 1");
        assert!(!bad_ep.valid);
        assert!(
            bad_ep.errors.iter().any(|e| e.contains("en-passant")),
            "{:?}",
            bad_ep.errors
        );

        let malformed = backend.validate_position("not a fen");
        assert!(!malformed.valid);
        assert_eq!(malformed.errors.len(), 1);
    }

    #[tokio::test]
    async fn analyse_position_returns_the_scripted_engines_side_to_move_lines() {
        let (_dir, backend) = backend();
        let scripted = Arc::new(ScriptedPositions::default());
        let backend = backend.with_position_analyser(scripted.clone());

        let eval = backend.analyse_position(START_FEN, 10).await.unwrap();

        assert_eq!(eval.fen, START_FEN);
        assert_eq!(eval.depth, 10);
        assert_eq!(eval.lines.len(), 3);
        assert!(eval.lines.iter().all(|line| line.score == Score::Cp(20)));
        assert_eq!(
            lock(&scripted.calls).as_slice(),
            &[(START_FEN.to_string(), 10)]
        );
    }

    #[tokio::test]
    async fn position_talk_answers_from_the_searches_it_is_given_in_the_readers_voice() {
        let (_dir, backend) = backend();
        let scripted = Arc::new(ScriptedPositions::default());
        let backend = backend.with_position_analyser(scripted.clone());
        let before = backend.analyse_position(START_FEN, 12).await.unwrap();
        let uci = before.lines[0].uci.clone();

        let talk = backend.position_talk(&before, None, None, CoachLanguage::En);
        assert!(!talk.is_empty());
        let named = talk.iter().filter_map(|r| r.about.as_ref()).next();
        assert_eq!(named.unwrap().uci, uci);
        assert!(
            !talk
                .iter()
                .any(|r| r.question == openply_coach::PositionQuestion::Tried)
        );
        // A second search that is not of the position after the move changes nothing.
        assert_eq!(
            backend.position_talk(&before, Some(&before), Some(&uci), CoachLanguage::En),
            talk
        );
        assert_eq!(
            lock(&scripted.calls).len(),
            1,
            "it runs no search of its own"
        );
    }

    #[tokio::test]
    async fn analyse_position_exact_keeps_the_requested_depth() {
        let (_dir, backend) = backend();
        let scripted = Arc::new(ScriptedPositions::default());
        let backend = backend.with_position_analyser(scripted.clone());

        let eval = backend.analyse_position_exact(START_FEN, 24).await.unwrap();

        assert_eq!(eval.depth, 24);
        assert_eq!(
            lock(&scripted.calls).as_slice(),
            &[(START_FEN.to_string(), 24)]
        );
    }

    #[test]
    fn requesting_analysis_queues_a_real_game_and_cancels() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        assert_eq!(
            backend.request_analysis(id, None).unwrap(),
            RequestOutcome::Queued
        );
        assert_eq!(backend.analysis_status(id), Some(AnalysisPhase::Queued));
        assert!(backend.cancel_analysis(id));
        assert!(!backend.cancel_analysis(id), "already cancelled");
        assert_eq!(backend.analysis_status(id), Some(AnalysisPhase::Cancelled));
    }

    #[test]
    fn prioritising_analysis_only_accepts_a_waiting_game() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        assert!(!backend.prioritise_analysis(id, false, None));
        backend.request_analysis(id, None).unwrap();

        assert!(backend.prioritise_analysis(id, false, None));
        assert_eq!(backend.analysis_queue().queued[0].id, id);
        assert!(!backend.prioritise_analysis("chesscom:missing", false, None));
        assert!(backend.cancel_analysis(id));
        assert!(!backend.prioritise_analysis(id, false, None));
    }

    #[test]
    fn the_settings_decide_what_priority_means_while_paused() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        backend.request_analysis(id, None).unwrap();
        backend.pause_analysis();
        // (setting for opening, setting for Prioritise, pressed?) -> (changed, let through, paused)
        use QueueOnOpen as Open;
        use QueuePrioritisePaused as Ask;
        for (on_open, on_ask, asked, expected) in [
            (Open::Front, Ask::Run, true, (true, true, true)),
            (Open::Front, Ask::Wait, true, (true, false, true)),
            (Open::Front, Ask::Resume, true, (true, false, false)),
            (Open::Front, Ask::Run, false, (true, false, true)),
            (Open::Prioritise, Ask::Run, false, (true, true, true)),
            (Open::Keep, Ask::Run, false, (false, false, true)),
        ] {
            backend.resume_analysis();
            backend.pause_analysis();
            let mut settings = backend.get_settings();
            settings.queue_on_open = on_open;
            settings.queue_prioritise_paused = on_ask;
            backend.set_settings(settings, None).unwrap();
            let changed = backend.prioritise_analysis(id, asked, None);
            let queue = backend.analysis_queue();
            assert_eq!(
                (changed, queue.let_through == [id], queue.paused),
                expected,
                "{on_open:?} {on_ask:?} {asked}"
            );
        }
    }

    #[test]
    fn a_request_without_a_target_uses_the_depth_the_user_chose() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        // The default setting is Deep: a plain request is queued as Deep, not Maximum.
        backend.request_analysis(id, None).unwrap();
        assert_eq!(
            lock(&backend.queue.state()).target_of(id),
            Some(AnalysisDepth::Deep)
        );
        assert!(backend.cancel_analysis(id));

        let mut settings = backend.get_settings();
        settings.analysis_depth = AnalysisDepth::Fast;
        backend.set_settings(settings, None).unwrap();
        backend.request_analysis(id, None).unwrap();
        assert_eq!(
            lock(&backend.queue.state()).target_of(id),
            Some(AnalysisDepth::Fast)
        );
        assert!(backend.cancel_analysis(id));

        // An explicit target (the Deepen button) overrides the setting.
        backend
            .request_analysis(id, Some(AnalysisDepth::Maximum))
            .unwrap();
        assert_eq!(
            lock(&backend.queue.state()).target_of(id),
            Some(AnalysisDepth::Maximum)
        );
    }

    #[test]
    fn a_batch_request_queues_known_games_and_reports_the_unknown() {
        let (_dir, backend, game) = with_fixture_game();
        let ids = vec![
            game.id.as_str().to_string(),
            "chesscom:nope".to_string(),
            game.id.as_str().to_string(),
        ];
        let report = backend.request_analysis_batch(&ids, None).unwrap();
        assert_eq!(
            report,
            BatchReport {
                queued: 1,
                already_queued: 1,
                already_running: 0,
                missing: vec!["chesscom:nope".to_string()],
            }
        );
        let snapshot = backend.analysis_queue();
        assert_eq!(snapshot.queued_count, 1);
        assert_eq!(snapshot.queued[0].target, AnalysisDepth::Deep);
        assert_eq!(
            snapshot.queued[0].positions,
            game.moves.len() + 1,
            "the size of the game rides along for the ETA"
        );
        // The fixture is stored at depth 12 = the fast rung, so a deep request starts at rung 1.
        assert_eq!(snapshot.queued[0].first_rung, 1);
        assert_eq!(backend.cancel_all_analysis(), 1);
        assert_eq!(backend.analysis_queue().queued_count, 0);
    }

    #[test]
    fn pausing_and_resuming_show_in_the_queue_snapshot() {
        let (_dir, backend) = backend();
        assert!(!backend.analysis_queue().paused);
        backend.pause_analysis();
        assert!(backend.analysis_queue().paused);
        backend.resume_analysis();
        assert!(!backend.analysis_queue().paused);
    }

    #[test]
    fn the_first_rung_follows_the_stored_depth() {
        let settings = Settings::default();
        assert_eq!(first_rung(&settings, None, None), 0);
        assert_eq!(first_rung(&settings, Some(8), None), 0);
        assert_eq!(first_rung(&settings, Some(12), None), 1);
        assert_eq!(first_rung(&settings, Some(18), None), 2);
        assert_eq!(first_rung(&settings, Some(24), None), 3);

        let timed = Settings {
            analysis_limit_mode: Some(AnalysisLimitMode::Time),
            ..Settings::default()
        };
        assert_eq!(first_rung(&timed, Some(12), None), 0);
        assert_eq!(first_rung(&timed, Some(12), Some(500)), 1);
        assert_eq!(first_rung(&timed, Some(12), Some(2_000)), 2);
        assert_eq!(first_rung(&timed, Some(12), Some(8_000)), 3);
        assert_eq!(first_rung(&timed, Some(30), None), 3);

        // Ceiling-capped positions below min_depth still satisfy rungs whose ceiling was reached.
        let fast_ceiling = openply_engine::timed::time_ceiling(500).as_millis() as u64;
        let max_ceiling = openply_engine::timed::time_ceiling(8_000).as_millis() as u64;
        assert_eq!(first_rung(&timed, Some(10), Some(8_000)), 0);
        assert_eq!(first_rung(&timed, Some(10), Some(fast_ceiling)), 2);
        assert_eq!(first_rung(&timed, Some(10), Some(max_ceiling)), 3);
    }

    #[test]
    fn ceiling_capped_timed_analysis_below_min_depth_counts_as_complete() {
        let (_dir, backend, game) = with_fixture_game();
        let mut settings = backend.get_settings();
        settings.analysis_limit_mode = Some(AnalysisLimitMode::Time);
        backend.set_settings(settings, None).unwrap();

        let max_ceiling = openply_engine::timed::time_ceiling(8_000).as_millis() as u64;
        {
            let archive = lock(&backend.archive);
            let mut stored = archive.get_analysis(&game.id, None).unwrap().unwrap();
            stored.depth = 10;
            stored.search_ms = Some(max_ceiling);
            stored.status = openply_core::AnalysisStatus::Complete;
            archive.put_analysis(&stored).unwrap();
        }
        assert_eq!(
            backend.analysis_status(game.id.as_str()),
            Some(AnalysisPhase::Complete)
        );
    }

    #[test]
    fn stored_depth_18_is_not_complete_while_the_configured_maximum_is_24() {
        let (_dir, backend, game) = with_fixture_game();
        {
            let archive = lock(&backend.archive);
            let mut stored = archive.get_analysis(&game.id, None).unwrap().unwrap();
            stored.depth = 18;
            stored.status = openply_core::AnalysisStatus::Complete;
            archive.put_analysis(&stored).unwrap();
        }

        assert_eq!(
            backend.analysis_status(game.id.as_str()),
            Some(AnalysisPhase::Partial),
            "the grader's depth-18 completeness is not the configured pass ladder's completeness"
        );

        let mut settings = backend.get_settings();
        settings.engine_depths = Some(crate::settings::EngineDepths {
            fast: 12,
            deep: 18,
            maximum: 18,
        });
        backend.set_settings(settings, None).unwrap();
        assert_eq!(
            backend.analysis_status(game.id.as_str()),
            Some(AnalysisPhase::Complete),
            "a deepest pass skipped as already deep enough is complete"
        );
    }

    #[test]
    fn prioritise_analysis_preserves_asked_and_updates_dynamic_focus_ply() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        backend.request_analysis(id, None).unwrap();
        backend.pause_analysis();

        // `asked: false` with `QueueOnOpen::Keep` does not release or move the waiting game.
        let mut settings = backend.get_settings();
        settings.queue_on_open = QueueOnOpen::Keep;
        backend.set_settings(settings, None).unwrap();
        assert!(!backend.prioritise_analysis(id, false, Some(3)));
        assert!(backend.analysis_queue().let_through.is_empty());

        // Neither does stepping through its moves under the other settings.
        for on_open in [QueueOnOpen::Front, QueueOnOpen::Prioritise] {
            for on_ask in [QueuePrioritisePaused::Run, QueuePrioritisePaused::Resume] {
                let mut settings = backend.get_settings();
                settings.queue_on_open = on_open;
                settings.queue_prioritise_paused = on_ask;
                backend.set_settings(settings, None).unwrap();
                assert!(!backend.prioritise_analysis(id, false, Some(2)));
                assert!(backend.analysis_queue().let_through.is_empty());
                assert!(backend.analysis_queue().paused);
                assert_eq!(backend.queue().pending_focus_for_test(id), Some(2));
            }
        }
        let mut settings = backend.get_settings();
        settings.queue_prioritise_paused = QueuePrioritisePaused::Run;
        backend.set_settings(settings, None).unwrap();

        // `asked: true` with `QueuePrioritisePaused::Run` releases the waiting game and records focus_ply.
        assert!(backend.prioritise_analysis(id, true, Some(3)));
        assert_eq!(backend.analysis_queue().let_through, [id]);
        assert_eq!(backend.queue().pending_focus_for_test(id), Some(3));
    }
}
