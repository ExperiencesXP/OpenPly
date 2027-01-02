//! Library queries, game metadata, PGN editing, exports, bookmarks, journal, studies,
//! training results and review progress commands on [`Backend`].

use openply_coach::{CoachLanguage, coach_notes_with_voice};
use openply_core::archive::{
    AnalysisStudy, DecisionEntry, GameQuery, GameSummary, OwnerSide, ReviewBookmark,
    ReviewProgress, ReviewStatus, TrainingBaseline, TrainingResult, TrainingSection,
    TrainingTotals, mark_pgn_local_only,
};
use openply_core::{Color, Game, GameId, Opening, Platform, Player, Speed};
use serde::Serialize;

use super::{Backend, lock, refuse_local_only};
use crate::error::AppError;

/// One row of the game list the UI shows (`AppSource.listLibrary`). The first block is what the
/// command has always returned; the second carries the facts the library screen needs, so it no
/// longer has to follow every visible row with `get_game` + `get_analysis` (UI README, "Backend
/// gaps"). Every added field is optional in `appTypes.ts#LibraryRow`, so old and new agree.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GameListItem {
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub platform: Platform,
    pub result: String,
    pub speed: Option<String>,
    pub started_at: Option<i64>,
    /// Accuracy of the archive owner's side (white's when the colour is unknown), default method.
    pub accuracy: Option<f64>,
    pub analysed: bool,
    pub white: Player,
    pub black: Player,
    pub user_color: Option<Color>,
    pub owner_side: OwnerSide,
    /// The time control exactly as the source wrote it (`"180+2"`, `"1/86400"`), never re-formatted.
    pub time_control_raw: String,
    pub opening: Option<Opening>,
    /// Where a practice/play-out game was started from, when it came from another game.
    pub origin: Option<openply_core::GameOrigin>,
    pub favourite: bool,
    /// Depth of the best stored analysis; `None` when the game has none.
    pub analysis_depth: Option<u16>,
    /// Guaranteed time budget per position (ms) of the best stored analysis in Time mode.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub analysis_search_ms: Option<u64>,
    /// Plies played (moves, not move pairs).
    pub ply_count: u16,
    /// User's review progress state, distinct from engine analysis coverage.
    pub review_status: ReviewStatus,
    pub review_examined_count: u32,
    pub review_total_count: u32,
}

impl GameListItem {
    /// `analysed` and `analysis_depth` both come from the analysis left join the list query already
    /// makes, so listing a page costs one query instead of one per row.
    pub fn from_summary(summary: &GameSummary) -> GameListItem {
        let opening = summary
            .opening
            .as_ref()
            .map(|opening| opening.name.clone())
            .unwrap_or_else(|| "Game".to_string());
        let subtitle = match &summary.origin {
            Some(origin) if origin.ply > 0 => format!(
                "Ply {} from {} \u{b7} {}",
                origin.ply,
                origin.label,
                summary.result.as_pgn()
            ),
            Some(origin) => format!(
                "Start position of {} \u{b7} {}",
                origin.label,
                summary.result.as_pgn()
            ),
            None => format!("{opening} \u{b7} {}", summary.result.as_pgn()),
        };
        GameListItem {
            id: summary.id.as_str().to_string(),
            title: format!("{} vs {}", summary.white.name, summary.black.name),
            subtitle,
            platform: summary.platform,
            result: summary.result.as_pgn().to_string(),
            speed: speed_wire(summary.speed),
            started_at: summary.started_at,
            accuracy: summary.accuracy,
            analysed: summary.analysis_depth.is_some(),
            white: summary.white.clone(),
            black: summary.black.clone(),
            user_color: summary.user_color,
            owner_side: summary.owner_side,
            time_control_raw: summary.time_control_raw.clone(),
            opening: summary.opening.clone(),
            origin: summary.origin.clone(),
            favourite: summary.favourite,
            analysis_depth: summary.analysis_depth,
            analysis_search_ms: summary.analysis_search_ms,
            ply_count: summary.ply_count,
            review_status: summary.review_status,
            review_examined_count: summary.review_examined_count,
            review_total_count: summary.review_total_count,
        }
    }
}

/// The text serde writes for a speed (`blitz`, `ultrabullet`, ...), which is what `Speed` in the UI
/// is unioned over.
fn speed_wire(speed: Option<Speed>) -> Option<String> {
    let value = serde_json::to_value(speed?).ok()?;
    value.as_str().map(str::to_string)
}

#[derive(Debug, Serialize)]
pub struct EditablePgn {
    pub(super) pgn: String,
    original_pgn: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct PgnEditOutcome {
    /// The game has no current analysis until it is analysed again.
    pub(super) analysis_invalidated: bool,
    original_pgn: Option<String>,
    /// Only clocks, ratings or the time control changed, so the stored engine evaluations still
    /// held and the game was regraded on the spot: the review is current, no engine run needed.
    analysis_regraded: bool,
    /// Plies at the start of the game whose positions the edit left unchanged. When the analysis
    /// was invalidated, their evaluations are kept and the next run searches only the rest.
    preserved_plies: u16,
}

impl Backend {
    // ---- games -------------------------------------------------------------------------------

    pub fn list_games(&self, query: Option<GameQuery>) -> Result<Vec<GameListItem>, AppError> {
        let query = query.unwrap_or_default();
        let archive = lock(&self.archive);
        let summaries = archive.list_games(&query)?;
        Ok(summaries.iter().map(GameListItem::from_summary).collect())
    }

    pub(super) fn refuse_local_only(
        &self,
        game_id: Option<&str>,
        fen: &str,
    ) -> Result<(), AppError> {
        refuse_local_only(&lock(&self.archive), game_id, fen)
    }

    /// Record screenshot-derived positions the webview is about to hand to Practice or a
    /// repertoire.
    pub fn mark_local_only_positions(&self, fens: &[String]) -> Result<(), AppError> {
        Ok(lock(&self.archive).mark_local_only_positions(fens)?)
    }

    pub fn game_is_local_only(&self, id: &str) -> Result<bool, AppError> {
        Ok(lock(&self.archive).is_local_only_game(id)?)
    }

    pub fn position_is_local_only(
        &self,
        game_id: Option<&str>,
        fen: &str,
    ) -> Result<bool, AppError> {
        Ok(lock(&self.archive).position_is_local_only(game_id, fen)?)
    }

    pub fn count_games(&self, query: GameQuery) -> Result<u64, AppError> {
        Ok(lock(&self.archive).count_games(&query)?)
    }

    pub fn get_game(&self, id: &str) -> Result<Game, AppError> {
        self.game(id)
    }

    pub fn get_editable_pgn(&self, id: &str) -> Result<EditablePgn, AppError> {
        let archive = lock(&self.archive);
        let game = archive
            .get_game(&GameId(id.into()))?
            .ok_or_else(|| AppError::GameNotFound(id.into()))?;
        let local = archive.is_local_only(&game)?;
        Ok(EditablePgn {
            pgn: with_provenance(local, openply_import::pgn::editable_pgn(&game)),
            original_pgn: archive
                .original_pgn(&game.id)?
                .filter(|pgn| !pgn.trim().is_empty())
                .map(|pgn| with_provenance(local, pgn)),
        })
    }

    pub fn save_game_pgn(
        &self,
        id: &str,
        expected_pgn: &str,
        pgn: &str,
    ) -> Result<PgnEditOutcome, AppError> {
        let archive = lock(&self.archive);
        let game = archive
            .get_game(&GameId(id.into()))?
            .ok_or_else(|| AppError::GameNotFound(id.into()))?;
        let local = archive.is_local_only(&game)?;
        let shown = |pgn: &str| with_provenance(local, pgn.to_string());
        if shown(&openply_import::pgn::editable_pgn(&game)) != shown(expected_pgn) {
            return Err(AppError::Invalid(
                "This game changed in the library. Reopen the PGN editor to load the latest version.".into(),
            ));
        }
        let original = archive.original_pgn(&game.id)?.map(|pgn| shown(&pgn));
        if pgn == expected_pgn {
            return Ok(PgnEditOutcome {
                analysis_invalidated: false,
                original_pgn: original.filter(|pgn| !pgn.trim().is_empty()),
                analysis_regraded: false,
                preserved_plies: 0,
            });
        }
        let edited = openply_import::pgn::edit_game_pgn(&game, pgn, crate::now_ms())?;
        // An input edit deletes the analysis rows, including the active profile.
        let profile = archive
            .get_analysis(&game.id, None)
            .ok()
            .flatten()
            .map(|analysis| analysis.profile.id);
        let edit = if game.analysis_inputs_match(&edited) {
            archive.save_game_pgn_with_outcome(&game, &edited)?
        } else {
            let state = self.queue.state();
            let mut state = lock(&state);
            let ids = std::iter::once(game.id.as_str())
                .chain(game.alternate_ids.iter().map(String::as_str));
            if ids
                .clone()
                .any(|id| state.target_of(id).is_some() || state.is_active(id))
            {
                return Err(AppError::Invalid(
                    "Wait for this game's analysis to finish or cancel it before saving these changes.".into(),
                ));
            }
            let edit = archive.save_game_pgn_with_outcome(&game, &edited)?;
            for id in ids {
                state.forget_status(id);
                state.clear_live_evals(id);
            }
            edit
        };
        // Same positions, new clocks or ratings: the stored evals still hold, so grade again now
        // (milliseconds, no engine) instead of sending the user back to the analysis queue.
        let saved = if edit.invalidated && edit.positions_unchanged {
            archive.get_game(&game.id).unwrap_or_else(|error| {
                tracing::warn!(game = %game.id, %error, "could not reload the edited game");
                None
            })
        } else {
            None
        };
        drop(archive);
        self.position_index.notify_changed([game.id.0.clone()]);
        let analysis_regraded = saved.is_some_and(|saved| {
            self.regrade_from_stored_evals(&saved, profile.as_deref())
                .is_some()
        });
        self.continuous.notify_game_changed(game.id.as_str());
        Ok(PgnEditOutcome {
            analysis_invalidated: edit.invalidated && !analysis_regraded,
            original_pgn: original
                .or_else(|| Some(shown(&game.pgn)))
                .filter(|pgn| !pgn.trim().is_empty()),
            analysis_regraded,
            preserved_plies: edit.preserved_plies,
        })
    }

    /// Flip the library star. Any id the game is known under is accepted; a game that is not in the
    /// archive is `GameNotFound` rather than a silent no-op, so the UI can revert the star honestly.
    pub fn set_favourite(&self, id: &str, favourite: bool) -> Result<(), AppError> {
        lock(&self.archive).set_favourite(&GameId(id.to_string()), favourite)?;
        Ok(())
    }

    /// Explicitly mark White, Black, Both, or Neither as the owner for one game (or `None` to
    /// clear the override and return to automatic account matching).
    pub fn set_game_owner_override(
        &self,
        id: &str,
        side: Option<OwnerSide>,
    ) -> Result<OwnerSide, AppError> {
        Ok(lock(&self.archive).set_game_owner_override(&GameId(id.to_string()), side)?)
    }

    /// Every saved review position (bookmarks, notes and named branches), newest first.
    pub fn review_bookmarks(&self) -> Result<Vec<ReviewBookmark>, AppError> {
        Ok(lock(&self.archive).review_bookmarks()?)
    }

    /// Replace the saved review positions with the UI's list, in one archive transaction.
    pub fn save_review_bookmarks(&self, items: &[ReviewBookmark]) -> Result<(), AppError> {
        lock(&self.archive).replace_review_bookmarks(items, crate::now_ms())?;
        Ok(())
    }

    /// Return persisted decision-journal entries (optionally filtered to one game), newest first.
    pub fn list_decision_journal(
        &self,
        game_id: Option<&str>,
    ) -> Result<Vec<DecisionEntry>, AppError> {
        Ok(lock(&self.archive).list_decision_entries(game_id)?)
    }

    /// Persist or update a decision-journal entry.
    pub fn save_decision_entry(&self, entry: &DecisionEntry) -> Result<(), AppError> {
        lock(&self.archive).save_decision_entry(entry, crate::now_ms())?;
        Ok(())
    }

    /// Delete a decision-journal entry by id.
    pub fn delete_decision_entry(&self, id: &str) -> Result<(), AppError> {
        lock(&self.archive).delete_decision_entry(id)?;
        Ok(())
    }

    /// Store one finished drill. `false` when its game has been deleted in the meantime.
    pub fn record_training_result(&self, result: &TrainingResult) -> Result<bool, AppError> {
        Ok(lock(&self.archive).record_training_result(result)?)
    }

    /// Carry over the totals the webview kept before results were stored. Only the first counts.
    pub fn import_training_baseline(
        &self,
        section: TrainingSection,
        baseline: &TrainingBaseline,
    ) -> Result<bool, AppError> {
        Ok(lock(&self.archive).import_training_baseline(section, baseline)?)
    }

    pub fn training_totals(&self, section: TrainingSection) -> Result<TrainingTotals, AppError> {
        Ok(lock(&self.archive).training_totals(section)?)
    }

    pub fn analysis_studies(&self) -> Result<Vec<AnalysisStudy>, AppError> {
        Ok(lock(&self.archive).analysis_studies()?)
    }

    pub fn save_analysis_study(&self, study: &AnalysisStudy) -> Result<(), AppError> {
        Ok(lock(&self.archive).save_analysis_study(study, crate::now_ms())?)
    }

    pub fn delete_analysis_study(&self, id: &str) -> Result<(), AppError> {
        Ok(lock(&self.archive).delete_analysis_study(id)?)
    }

    /// Return one game's persisted review session progress.
    pub fn review_progress(&self, game_id: &str) -> Result<Option<ReviewProgress>, AppError> {
        Ok(lock(&self.archive).get_review_progress(game_id)?)
    }

    /// Return all persisted review sessions, newest first.
    pub fn list_review_progress(&self) -> Result<Vec<ReviewProgress>, AppError> {
        Ok(lock(&self.archive).list_review_progress()?)
    }

    /// Persist or update one game's review session progress.
    pub fn save_review_progress(&self, progress: &ReviewProgress) -> Result<(), AppError> {
        lock(&self.archive).save_review_progress(progress, crate::now_ms())?;
        Ok(())
    }

    /// Reset one game's review session progress back to unreviewed.
    pub fn reset_review_progress(&self, game_id: &str) -> Result<(), AppError> {
        lock(&self.archive).delete_review_progress(game_id)?;
        Ok(())
    }

    /// The insights report for the archive owner's games under `filter`.
    pub fn get_insights(
        &self,
        filter: Option<openply_insights::InsightsFilter>,
    ) -> Result<openply_insights::InsightsReport, AppError> {
        self.insights_with_progress(filter, |_, _| {})
    }

    pub fn review_find_position(
        &self,
        fen: &str,
        current_game_id: Option<&str>,
        limit: Option<usize>,
    ) -> Result<crate::review_tools::PositionLookupResult, AppError> {
        crate::review_tools::find_position_with_index(
            &self.archive,
            &self.position_index,
            fen,
            current_game_id,
            limit,
        )
    }

    pub fn export_annotated_pgn(
        &self,
        options: &crate::review_tools::ExportPgnOptions,
        language: CoachLanguage,
    ) -> Result<crate::review_tools::AnnotatedPgnExport, AppError> {
        let game = self.game(&options.game_id)?;
        let analysis = match self.analysis(&options.game_id) {
            Ok(analysis) => Some(analysis),
            Err(AppError::NotAnalysed(_)) => None,
            Err(error) => return Err(error),
        };
        let voice = self.settings.get().coach_voice_in(language);
        let coach = analysis
            .as_ref()
            .map(|analysis| coach_notes_with_voice(&game, analysis, voice));
        let mut exported = crate::review_tools::render_annotated_pgn(
            &game,
            analysis.as_ref(),
            coach.as_deref(),
            options,
        );
        if lock(&self.archive).is_local_only(&game)? {
            exported.pgn = mark_pgn_local_only(&exported.pgn);
        }
        Ok(exported)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn export_library_pgn(
        &self,
        id: u64,
        ids: &[String],
        options: &crate::library_export::LibraryPgnExportOptions,
        path: &std::path::Path,
        language: CoachLanguage,
        progress: impl FnMut(usize, usize),
    ) -> Result<crate::library_export::LibraryPgnExportResult, AppError> {
        crate::library_export::export_library_pgn(self, id, ids, options, path, language, progress)
    }

    pub fn cancel_library_pgn_export(&self, id: u64) {
        self.library_export.cancel(id);
    }

    // ---- internals ---------------------------------------------------------------------------

    pub(crate) fn game(&self, id: &str) -> Result<Game, AppError> {
        let archive = lock(&self.archive);
        archive
            .get_game(&GameId(id.to_string()))?
            .ok_or_else(|| AppError::GameNotFound(id.to_string()))
    }
}

/// The PGN of a screenshot-derived game says so, also when it was stored without the header.
fn with_provenance(local_only: bool, pgn: String) -> String {
    if local_only && !pgn.trim().is_empty() {
        mark_pgn_local_only(&pgn)
    } else {
        pgn
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::tests::{archive_in, backend, backend_at, with_fixture_game};
    use super::*;
    use crate::testing;
    use openply_core::{BlunderCause, GameAnalysis, MoveClass, START_FEN};

    #[test]
    fn a_clock_or_rating_correction_is_regraded_without_the_engine() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let initial = backend.get_editable_pgn(id).unwrap();
        let before = backend.get_analysis(id).unwrap();

        let mut deeper = testing::analysed_fixture().1;
        deeper.profile.id = "other-profile".into();
        for position in &mut deeper.positions {
            position.depth = 40;
        }
        lock(&backend.archive).put_evals(&deeper).unwrap();

        // Same moves, a corrected rating and clock: the evaluations still hold.
        let corrected = initial
            .pgn
            .replace("1. f3", "1. f3 { [%clk 0:02:58] }")
            .replacen("[Event", "[BlackElo \"2222\"]\n[Event", 1);
        let saved = backend.save_game_pgn(id, &initial.pgn, &corrected).unwrap();
        assert!(saved.analysis_regraded, "{saved:?}");
        assert!(!saved.analysis_invalidated);
        assert_eq!(saved.preserved_plies, 4);
        let after = backend.get_analysis(id).unwrap();
        assert_eq!(after.profile.id, before.profile.id);
        assert_eq!(after.grading.black_rating, Some(2222));
        assert_ne!(after.grading.black_rating, before.grading.black_rating);
        assert_eq!(after.plies.len(), before.plies.len());
    }

    #[test]
    fn the_editable_pgn_of_a_screenshot_game_keeps_its_mark() {
        const MARK: &str = "[OpenPlyLocalOnly \"1\"]";
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        assert!(!backend.get_editable_pgn(id).unwrap().pgn.contains(MARK));
        {
            // A marked copy of the game arrives, but the stored text stays without the header.
            let archive = lock(&backend.archive);
            let marked = Game {
                pgn: mark_pgn_local_only(&game.pgn),
                ..game.clone()
            };
            archive.upsert_game(&marked).unwrap();
            let stored = archive.get_game(&game.id).unwrap().unwrap();
            assert!(!stored.pgn.contains(MARK));
        }

        let shown = backend.get_editable_pgn(id).unwrap();
        assert!(shown.pgn.contains(MARK), "{}", shown.pgn);
        // Deleting the header does not lift the restriction, and editing goes on working.
        let bare = game.pgn.replace("Qh4#", "Qh4# {Checkmate}");
        let saved = backend.save_game_pgn(id, &shown.pgn, &bare).unwrap();
        assert!(saved.original_pgn.unwrap().contains(MARK));
        let again = bare.replace("Checkmate", "Mate");
        backend.save_game_pgn(id, &bare, &again).unwrap();
        let shown = backend.get_editable_pgn(id).unwrap();
        assert!(shown.pgn.contains(MARK) && shown.pgn.contains("Mate"));
        assert!(shown.original_pgn.unwrap().contains(MARK));
    }

    #[test]
    fn a_late_move_correction_reports_the_kept_prefix() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let initial = backend.get_editable_pgn(id).unwrap();
        let corrected = initial.pgn.replace("Qh4# 0-1", "d6 *");
        let saved = backend.save_game_pgn(id, &initial.pgn, &corrected).unwrap();
        assert!(saved.analysis_invalidated);
        assert!(!saved.analysis_regraded);
        assert_eq!(saved.preserved_plies, 3);
        assert!(backend.get_analysis(id).is_err());
        let archive = lock(&backend.archive);
        assert!(!archive.get_retained_evals(&game.id).unwrap().is_empty());
    }

    #[test]
    fn editing_an_archived_pgn_conflicts_with_stale_edits_and_queued_analysis() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let initial = backend.get_editable_pgn(id).unwrap();
        assert_eq!(initial.pgn, game.pgn);
        assert!(initial.original_pgn.is_none());

        let annotated = initial.pgn.replace("Qh4#", "Qh4# {Checkmate}");
        let saved = backend.save_game_pgn(id, &initial.pgn, &annotated).unwrap();
        assert!(!saved.analysis_invalidated);
        assert_eq!(saved.original_pgn.as_deref(), Some(initial.pgn.as_str()));
        assert!(backend.get_analysis(id).is_ok());
        assert!(backend.save_game_pgn(id, &initial.pgn, "1. e4 *").is_err());

        backend.request_analysis(id, None).unwrap();
        assert!(backend.save_game_pgn(id, &annotated, "1. e4 *").is_err());
        assert!(backend.cancel_analysis(id));
        let changed = backend.save_game_pgn(id, &annotated, "1. e4 *").unwrap();
        assert!(changed.analysis_invalidated);
        assert_eq!(
            backend.get_editable_pgn(id).unwrap().original_pgn,
            Some(initial.pgn)
        );
        assert_eq!(backend.get_game(id).unwrap().moves.len(), 1);
        assert!(backend.analysis_status(id).is_none());
    }

    #[test]
    fn list_games_returns_the_ui_list_shape() {
        let (_dir, backend, game) = with_fixture_game();
        let items = backend.list_games(None).unwrap();
        assert_eq!(items.len(), 1);
        let item = &items[0];
        assert_eq!(item.id, game.id.as_str());
        assert_eq!(
            item.title,
            format!("{} vs {}", testing::WHITE, testing::BLACK)
        );
        assert!(
            item.subtitle.contains("Game \u{b7} 0-1"),
            "{}",
            item.subtitle
        );
        assert!(item.analysed);
        assert!(item.accuracy.is_some());
        let json = serde_json::to_value(item).unwrap();
        assert_eq!(json["id"], game.id.as_str());
        assert_eq!(
            json["title"],
            format!("{} vs {}", testing::WHITE, testing::BLACK)
        );
    }

    #[test]
    fn list_games_filters_through_the_archive_query() {
        let (_dir, backend, game) = with_fixture_game();
        let hit = GameQuery {
            player: Some("thibault".to_string()),
            ..GameQuery::default()
        };
        assert_eq!(backend.list_games(Some(hit)).unwrap().len(), 1);
        let miss = GameQuery {
            player: Some("nobody".to_string()),
            ..GameQuery::default()
        };
        assert!(backend.list_games(Some(miss)).unwrap().is_empty());
        assert_eq!(game.white.name, testing::WHITE);
    }

    #[test]
    fn a_missing_game_is_reported_as_not_found() {
        let (_dir, backend) = backend();
        assert!(matches!(
            backend.get_game("chesscom:none"),
            Err(AppError::GameNotFound(_))
        ));
        assert!(matches!(
            backend.get_bundle("chesscom:none"),
            Err(AppError::GameNotFound(_))
        ));
    }

    #[test]
    fn shield_uses_the_owned_mistake_and_the_reviews_coach_note() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        let mut analysis = backend.get_analysis(id).unwrap();
        let ply = &mut analysis.plies[2];
        ply.class = openply_core::MoveClass::Blunder;
        ply.ep_loss = 0.4;
        ply.best_uci = Some("e2e4".into());
        ply.best_pv = vec!["e2e4".into()];
        lock(&backend.archive).put_analysis(&analysis).unwrap();

        let drills = backend.blunder_shield(1, CoachLanguage::En).unwrap();
        assert_eq!(drills.len(), 1);
        assert_eq!(drills[0].game_id, id);
        assert_eq!(drills[0].ply, 3);
        assert_eq!(drills[0].trap, "g2g4");
        assert_eq!(drills[0].safe, "e2e4");
        assert_eq!(drills[0].refutation, ["d8h4"]);
        assert_eq!(drills[0].note, backend.get_bundle(id).unwrap().coach[2]);

        backend
            .set_game_owner_override(id, Some(OwnerSide::Black))
            .unwrap();
        assert!(
            backend
                .blunder_shield(100, CoachLanguage::En)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn training_commands_round_trip_through_tauri_and_survive_a_restart() {
        use crate::ipc;
        use serde_json::{Value, json};
        use tauri::test::{INVOKE_KEY, get_ipc_response, mock_builder, mock_context, noop_assets};

        let (dir, backend) = backend();
        let app = mock_builder()
            .manage(Arc::new(backend))
            .invoke_handler(tauri::generate_handler![
                ipc::woodpecker_sets,
                ipc::create_woodpecker,
                ipc::save_woodpecker,
                ipc::rename_woodpecker,
                ipc::delete_woodpecker,
                ipc::blunder_shield,
            ])
            .build(mock_context(noop_assets()))
            .unwrap();
        let window = tauri::WebviewWindowBuilder::new(&app, "main", Default::default())
            .build()
            .unwrap();
        let local = if cfg!(windows) {
            "http://tauri.localhost"
        } else {
            "tauri://localhost"
        };
        let invoke = |cmd: &str, body: Value| {
            get_ipc_response(
                &window,
                tauri::webview::InvokeRequest {
                    cmd: cmd.into(),
                    callback: tauri::ipc::CallbackFn(0),
                    error: tauri::ipc::CallbackFn(1),
                    url: local.parse().unwrap(),
                    body: body.into(),
                    headers: Default::default(),
                    invoke_key: INVOKE_KEY.into(),
                },
            )
            .map(|body| body.deserialize::<Value>().unwrap())
        };
        assert_eq!(
            invoke("blunder_shield", json!({"limit": 1})).unwrap(),
            json!([])
        );
        let set = invoke("create_woodpecker", json!({"options": {
            "source": "lichess", "size": 25, "themes": [], "min_rating": null, "max_rating": null
        }})).unwrap();
        let progress = json!({"progress": {
            "set_id": set["id"], "cycle": 1, "slot": 0, "elapsed_ms": 4500, "step": 0, "solved": false
        }});
        let saved = invoke("save_woodpecker", progress.clone()).unwrap();
        assert!(invoke("save_woodpecker", progress).is_err());
        assert_eq!(invoke("woodpecker_sets", json!({})).unwrap()[0], saved);
        let reopened = backend_at(&archive_in(dir.path()));
        let resumed = reopened.woodpecker_sets().unwrap().remove(0);
        assert_eq!(resumed.id, set["id"]);
        assert_eq!(resumed.puzzle.id, saved["puzzle"]["id"]);
        assert_eq!(resumed.cycles[0].elapsed_ms, 4500);
        assert_eq!(resumed.cycles[0].completed, 1);
        assert_eq!(resumed.cycles[0].solved, 0);
        let renamed = invoke(
            "rename_woodpecker",
            json!({"id": set["id"], "name": "Daily tactics"}),
        )
        .unwrap();
        assert_eq!(renamed["options"]["name"], "Daily tactics");
        assert!(invoke("rename_woodpecker", json!({"id": set["id"], "name": "  "})).is_err());
        assert_eq!(
            invoke("delete_woodpecker", json!({"id": set["id"]})).unwrap(),
            json!(true)
        );
        assert!(reopened.woodpecker_sets().unwrap().is_empty());
        assert!(reopened.puzzle_counts().unwrap().total > 0);
        drop(window);
        drop(app);
    }

    #[test]
    fn list_games_carries_every_field_the_library_rows_need() {
        let (_dir, backend, game) = with_fixture_game();
        let stored_depth = backend.get_analysis(game.id.as_str()).unwrap().depth;
        let item = backend.list_games(None).unwrap().remove(0);

        assert_eq!(item.white.name, testing::WHITE);
        assert_eq!(item.black.name, testing::BLACK);
        assert_eq!(item.user_color, Some(openply_core::Color::White));
        assert_eq!(
            item.time_control_raw, "180+0",
            "the raw control, not a re-format"
        );
        assert!(!item.favourite);
        assert_eq!(item.ply_count, 4);
        assert!(item.analysed);
        assert_eq!(item.analysis_depth, Some(stored_depth));

        let json = serde_json::to_value(&item).unwrap();
        for key in [
            "white",
            "black",
            "user_color",
            "time_control_raw",
            "opening",
            "favourite",
            "analysis_depth",
            "ply_count",
        ] {
            assert!(json.get(key).is_some(), "missing {key} in {json}");
        }
        assert_eq!(json["user_color"], "w");
        assert_eq!(json["ply_count"], 4);
        assert_eq!(json["favourite"], false);
        assert_eq!(json["speed"], "blitz");
        assert_eq!(json["white"]["name"], testing::WHITE);
        assert_eq!(json["white"]["rating"], 1500);
        assert_eq!(json["white"]["title"], serde_json::Value::Null);
    }

    #[test]
    fn an_opening_and_the_star_reach_the_row() {
        let (_dir, backend) = backend();
        let (mut game, _evals) = testing::analysed_fixture();
        game.opening = Some(openply_core::Opening::new(
            Some("C20".into()),
            "King's Pawn Game".into(),
            Some(2),
        ));
        game.favourite = true;
        backend.store_parsed(vec![Ok(game)]);

        let json = serde_json::to_value(&backend.list_games(None).unwrap()[0]).unwrap();
        assert_eq!(json["opening"]["eco"], "C20");
        assert_eq!(json["opening"]["name"], "King's Pawn Game");
        assert_eq!(json["favourite"], true);
    }

    #[test]
    fn a_game_without_analysis_has_no_depth_and_is_not_analysed() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        backend.store_parsed(vec![Ok(game)]);

        let item = &backend.list_games(None).unwrap()[0];
        assert!(!item.analysed);
        assert_eq!(item.analysis_depth, None);
        assert_eq!(item.accuracy, None);
    }

    #[test]
    fn the_star_is_set_and_cleared_through_the_list() {
        let (_dir, backend, game) = with_fixture_game();
        let id = game.id.as_str();
        assert!(!backend.list_games(None).unwrap()[0].favourite);

        backend.set_favourite(id, true).unwrap();
        assert!(backend.list_games(None).unwrap()[0].favourite);
        assert!(
            backend.get_game(id).unwrap().favourite,
            "the stored game carries the flag too"
        );

        // Any id the archive knows resolves to the same game.
        backend
            .set_favourite(game.alternate_ids[0].as_str(), false)
            .unwrap();
        assert!(!backend.list_games(None).unwrap()[0].favourite);
    }

    #[test]
    fn a_reviewed_error_can_be_added_to_training_once() {
        use crate::puzzles::TrainingStatus;
        let (_dir, backend, game) = with_fixture_game();
        // Make the game's first move a mistake whose best line is another legal first move.
        let mut analysis = backend.get_analysis(game.id.as_str()).unwrap();
        assert_eq!(game.initial_fen, START_FEN);
        let index = 0;
        let alternative = if analysis.plies[0].uci == "g1f3" {
            "d2d4"
        } else {
            "g1f3"
        };
        analysis.plies[index].class = MoveClass::Mistake;
        analysis.plies[index].best_pv = vec![alternative.to_string(), "g8f6".to_string()];
        lock(&backend.archive).put_analysis(&analysis).unwrap();
        let error = analysis.plies[index].clone();
        let added = backend
            .add_training_puzzle(game.id.as_str(), error.ply)
            .unwrap();
        assert_eq!(added.status, TrainingStatus::Added);
        assert!(added.solver_moves >= 1);
        let id = added.puzzle_id.clone().unwrap();
        assert!(backend.puzzles.get(&id).unwrap().is_some());

        let again = backend
            .add_training_puzzle(game.id.as_str(), error.ply)
            .unwrap();
        assert_eq!(again.status, TrainingStatus::AlreadyThere);
        assert_eq!(again.puzzle_id, Some(id));

        let good = analysis
            .plies
            .iter()
            .find(|p| matches!(p.class, MoveClass::Best | MoveClass::Book))
            .unwrap();
        assert_eq!(
            backend
                .add_training_puzzle(game.id.as_str(), good.ply)
                .unwrap()
                .status,
            TrainingStatus::NotAnError
        );
        assert!(matches!(
            backend.add_training_puzzle("chesscom:none", 1),
            Err(AppError::GameNotFound(_))
        ));
    }

    /// Make both of White's moves in the fixture Blunders with different causes.
    fn with_two_causes() -> (tempfile::TempDir, Backend, Game, GameAnalysis) {
        let (dir, backend, game) = with_fixture_game();
        let mut analysis = backend.get_analysis(game.id.as_str()).unwrap();
        for (index, cause, best) in [
            (0, BlunderCause::HungPiece, "e2e4"),
            (2, BlunderCause::AllowedFork, "d2d4"),
        ] {
            let ply = &mut analysis.plies[index];
            ply.class = MoveClass::Blunder;
            ply.blunder_cause = Some(cause);
            ply.best_uci = Some(best.to_string());
            ply.best_pv = vec![best.to_string()];
        }
        lock(&backend.archive).put_analysis(&analysis).unwrap();
        (dir, backend, game, analysis)
    }

    #[test]
    fn cause_training_imports_and_serves_only_the_requested_cause() {
        let (_dir, backend, game, _) = with_two_causes();
        let ids = vec![game.id.as_str().to_string()];
        let training = backend.cause_training("allowed_fork", &ids).unwrap();
        assert_eq!((training.games, training.unavailable), (1, 0));
        let plies: Vec<u16> = training
            .puzzles
            .iter()
            .map(|puzzle| puzzle.origin.as_ref().unwrap().ply)
            .collect();
        assert_eq!(plies, [3]);
        // Imported so an attempt can be recorded, and nothing else came with it.
        assert_eq!(backend.puzzles.counts().unwrap().game, 1);
        backend
            .record_puzzle_attempt(training.puzzles[0].id.clone(), true, "today".into(), false)
            .unwrap();
    }

    #[test]
    fn a_missed_puzzle_returns_after_the_users_days_and_only_a_rated_attempt_moves_the_rating() {
        const DAY: i64 = 86_400_000;
        let (_dir, backend, game, _) = with_two_causes();
        let ids = vec![game.id.as_str().to_string()];
        let training = backend.cause_training("allowed_fork", &ids).unwrap();
        let id = training.puzzles[0].id.clone();
        let mut settings = backend.get_settings();
        settings.missed_puzzle_delay = openply_puzzles::model::MissDelay::new(2, None);
        backend.set_settings(settings.clone(), None).unwrap();
        // A payload that does not know the setting leaves it alone.
        settings.missed_puzzle_delay = None;
        backend.set_settings(settings, None).unwrap();

        let miss = |mode: &str, rated| {
            let before = crate::now_ms();
            let outcome = backend
                .record_puzzle_attempt(id.clone(), false, mode.into(), rated)
                .unwrap();
            let due = outcome.due_at.unwrap();
            assert!((before + 2 * DAY..=crate::now_ms() + 2 * DAY).contains(&due));
            outcome.rating
        };
        let start = backend.puzzle_stats().unwrap().rating;
        assert_eq!(miss("mistakes", false), start);
        assert_eq!(backend.puzzle_stats().unwrap().rating, start);
        let lower = miss("mistakes", true).rating;
        assert!(lower < start.rating);
        assert!(miss("rated", false).rating < lower);
        assert_eq!(backend.puzzle_history(None, None).unwrap().len(), 3);
        assert_eq!(backend.puzzle_history(None, Some(true)).unwrap().len(), 2);
    }

    #[test]
    fn cause_training_follows_reanalysis() {
        let (_dir, backend, game, mut analysis) = with_two_causes();
        let ids = vec![game.id.as_str().to_string()];
        let count = |cause: &str| backend.cause_training(cause, &ids).unwrap().puzzles.len();
        assert_eq!(count("allowed_fork"), 1);
        analysis.plies[2].class = MoveClass::Good;
        analysis.plies[2].blunder_cause = None;
        lock(&backend.archive).put_analysis(&analysis).unwrap();
        // The puzzle stored a moment ago is still there, but is no longer served for this cause.
        assert_eq!(count("allowed_fork"), 0);
        assert_eq!(count("hung_piece"), 1);
        assert_eq!(backend.puzzles.counts().unwrap().game, 2);
    }

    #[test]
    fn cause_training_refuses_unknown_causes_and_reports_missing_data() {
        let (_dir, backend, game, _) = with_two_causes();
        let id = game.id.as_str().to_string();
        for unknown in ["from_the_future", "", "Allowed_Fork"] {
            assert!(matches!(
                backend.cause_training(unknown, std::slice::from_ref(&id)),
                Err(AppError::Invalid(_))
            ));
        }
        assert_eq!(backend.puzzles.counts().unwrap().game, 0);

        let mut unanalysed = game.clone();
        unanalysed.id = GameId("pgn:not-analysed".to_string());
        unanalysed.alternate_ids.clear();
        unanalysed.external_id = Some("not-analysed".to_string());
        lock(&backend.archive).upsert_game(&unanalysed).unwrap();
        let ids = [
            id.clone(),
            "chesscom:none".to_string(),
            unanalysed.id.as_str().to_string(),
            id,
        ];
        let training = backend.cause_training("allowed_fork", &ids).unwrap();
        assert_eq!((training.games, training.unavailable), (3, 2));
        assert_eq!(training.puzzles.len(), 1);

        let empty = backend.cause_training("allowed_fork", &[]).unwrap();
        assert_eq!((empty.games, empty.puzzles.len()), (0, 0));
    }

    #[test]
    fn cause_training_rejects_evaluations_of_another_starting_position() {
        let (_dir, backend, game, _) = with_two_causes();
        let ids = vec![game.id.as_str().to_string()];
        let (_, mut evals) = testing::analysed_fixture();
        evals.positions[0].fen =
            "rnbqkbnr/ppppppp1/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_string();
        lock(&backend.archive).put_evals(&evals).unwrap();
        let training = backend.cause_training("allowed_fork", &ids).unwrap();
        assert!(training.puzzles.is_empty());
    }

    #[test]
    fn starring_a_game_that_is_not_stored_is_reported() {
        let (_dir, backend) = backend();
        assert!(matches!(
            backend.set_favourite("chesscom:none", true),
            Err(AppError::GameNotFound(_))
        ));
    }

    #[test]
    fn review_bookmarks_persist_through_the_backend() {
        let (_dir, backend) = backend();
        assert!(backend.review_bookmarks().unwrap().is_empty());
        let item = ReviewBookmark {
            game_id: "lichess:abc".into(),
            ply: 7,
            position: "Ply 7 · Nf3".into(),
            game: "A – B".into(),
            note: "Why not d4?".into(),
            branches: Some(serde_json::json!([])),
        };
        backend
            .save_review_bookmarks(std::slice::from_ref(&item))
            .unwrap();
        assert_eq!(backend.review_bookmarks().unwrap(), vec![item]);
        backend.save_review_bookmarks(&[]).unwrap();
        assert!(backend.review_bookmarks().unwrap().is_empty());
    }

    #[test]
    fn decision_journal_persists_through_the_backend() {
        let (_dir, backend) = backend();
        assert!(backend.list_decision_journal(None).unwrap().is_empty());
        let entry = DecisionEntry {
            id: "lichess:abc:12".into(),
            game_id: "lichess:abc".into(),
            ply: 12,
            fen: openply_core::START_FEN.into(),
            color: "w".into(),
            user_eval: "better".into(),
            candidate_uci: "e2e4".into(),
            candidate_san: "e4".into(),
            confidence: 4,
            reasoning: "Fight for the center.".into(),
            tags: vec!["defense".into()],
            revealed_at: Some(2_000),
            engine_best_uci: Some("d2d4".into()),
            engine_best_san: Some("d4".into()),
            engine_eval_cp: Some(-110),
            engine_eval_label: Some("worse".into()),
            played_uci: Some("e2e4".into()),
            played_san: Some("e4".into()),
            played_class: Some("mistake".into()),
            coach_summary: Some("Missed defensive resource d4.".into()),
            matched_best: Some(false),
            eval_accurate: Some(false),
            missed_defense: true,
            created_at: 1_000,
            updated_at: 2_000,
        };
        backend.save_decision_entry(&entry).unwrap();
        assert_eq!(
            backend.list_decision_journal(None).unwrap(),
            vec![entry.clone()]
        );
        assert_eq!(
            backend.list_decision_journal(Some("lichess:abc")).unwrap(),
            vec![entry]
        );
        backend.delete_decision_entry("lichess:abc:12").unwrap();
        assert!(backend.list_decision_journal(None).unwrap().is_empty());
    }

    #[test]
    fn training_results_persist_through_the_backend_with_the_ui_field_names() {
        let (_dir, backend) = backend();
        // The JSON the webview sends (`ui/src/data/trainingResults.ts`).
        let result: TrainingResult = serde_json::from_value(serde_json::json!({
            "id": "r1", "section": "clock", "drill_id": "curated:clock-scramble-backrank",
            "game_id": null, "ply": null, "solved": null, "score": 80, "elapsed_ms": null,
            "details": { "move": 100, "time": 60 }, "finished_at": 1_000
        }))
        .unwrap();
        let baseline: TrainingBaseline = serde_json::from_value(serde_json::json!({
            "completed": 3, "score_sum": 150, "best_score": 70,
            "details": { "move": 200, "time": 90 }
        }))
        .unwrap();
        assert!(backend.record_training_result(&result).unwrap());
        assert!(
            backend
                .import_training_baseline(TrainingSection::Clock, &baseline)
                .unwrap()
        );
        let totals = backend.training_totals(TrainingSection::Clock).unwrap();
        assert_eq!((totals.completed, totals.undated), (4, 3));
        assert_eq!((totals.score_sum, totals.best_score), (230.0, 80.0));
        assert_eq!(totals.details["move"], 300.0);
    }

    #[test]
    fn review_progress_persists_through_the_backend() {
        let (_dir, backend) = backend();
        assert!(backend.review_progress("lichess:abc").unwrap().is_none());
        let item = ReviewProgress {
            game_id: "lichess:abc".into(),
            status: ReviewStatus::InReview,
            key_moments_total: 4,
            examined_plies: vec![10, 16],
            examined_variations: vec!["10:best".into()],
            examined_explanations: vec![10],
            last_ply: Some(16),
            updated_at: 1_000,
        };
        backend.save_review_progress(&item).unwrap();
        assert_eq!(
            backend.review_progress("lichess:abc").unwrap(),
            Some(item.clone())
        );
        assert_eq!(backend.list_review_progress().unwrap(), vec![item]);
        backend.reset_review_progress("lichess:abc").unwrap();
        assert!(backend.review_progress("lichess:abc").unwrap().is_none());
    }

    #[test]
    fn an_unreadable_analysis_fails_the_annotated_export() {
        let (dir, backend) = backend();
        let (game, evals) = crate::testing::analysed_fixture();
        lock(&backend.archive).upsert_game(&game).unwrap();
        let options = crate::review_tools::ExportPgnOptions {
            game_id: game.id.0.clone(),
            include_grades: true,
            selected_classes: Vec::new(),
            include_evals: true,
            include_clocks: false,
            include_coach_notes: true,
            variations: Vec::new(),
            notes: Vec::new(),
        };
        let export = || backend.export_annotated_pgn(&options, CoachLanguage::En);
        assert!(export().is_ok(), "a game not analysed yet exports plain");

        let analysis = crate::testing::grade(&game, &evals);
        lock(&backend.archive).put_analysis(&analysis).unwrap();
        assert!(export().is_ok());
        crate::testing::damage_records(&archive_in(dir.path()), "analyses");
        assert!(matches!(export(), Err(AppError::Archive(_))));
    }
}
