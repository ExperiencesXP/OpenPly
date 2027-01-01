//! Stored analysis reads, rules-version regrading, stale-game bulk regrading and grading
//! update notices on [`Backend`].

use std::collections::BTreeMap;

use openply_analysis::cause::refresh_blunder_causes;
use openply_analysis::error_cause::{is_explained, refresh_error_causes};
use openply_analysis::{GradeOptions, RULES_VERSION, grade_context, grade_game};
use openply_core::archive::StaleAnalysisRow;
use openply_core::{BlunderCause, Game, GameAnalysis, GameEvals, GameId, Result as CoreResult};
use serde::Serialize;

use super::{Backend, lock};
use crate::error::AppError;

/// The grading rules version whose update notice the user has already seen.
pub const KEY_GRADING_NOTICE_SEEN: &str = "grading.notice_seen_version";

/// The archive measured against the current grading rules (see [`Backend::grading_status`]).
#[derive(Debug, Clone, Serialize)]
pub struct GradingStatus {
    pub current_version: String,
    pub stale_count: usize,
    /// Stale games whose own engine profile has stored evals and can be regraded locally.
    pub regradable_count: usize,
    pub oldest_version: Option<String>,
    pub notes: Vec<openply_analysis::GradingReleaseNote>,
    pub notice_seen: bool,
}

/// What one batch of [`Backend::regrade_stale_games`] did. `class_deltas` maps a move class to the
/// net change in plies carrying it (e.g. `brilliant: +12`).
#[derive(Debug, Clone, Default, Serialize)]
pub struct RegradeReport {
    pub updated: usize,
    /// Current stale games without evals for their own profile (an archive total, not a batch delta).
    pub skipped: usize,
    pub failed: usize,
    /// `(game_id, profile_id)` rows that failed this batch; callers exclude these keys on the next
    /// call so a bad row is never retried within the same update run.
    pub failed_keys: Vec<(String, String)>,
    pub changed_plies: usize,
    pub class_deltas: BTreeMap<String, i64>,
    /// Stale games still regradable after this batch.
    pub remaining: usize,
}

fn class_key(class: openply_core::MoveClass) -> String {
    serde_json::to_value(class)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_else(|| format!("{class:?}").to_lowercase())
}

impl Backend {
    pub fn get_analysis(&self, id: &str) -> Result<GameAnalysis, AppError> {
        self.analysis(id)
    }

    /// The stored analysis, regraded first when it predates the current grading rules. Every
    /// review read (analysis, bundle) goes through here.
    pub(crate) fn analysis(&self, id: &str) -> Result<GameAnalysis, AppError> {
        let stored = {
            let archive = lock(&self.archive);
            archive
                .get_analysis(&GameId(id.to_string()), None)?
                .ok_or_else(|| AppError::NotAnalysed(id.to_string()))?
        };
        let mut analysis = if stored.grading.rules_version == RULES_VERSION {
            stored
        } else {
            self.regrade(id, stored)
        };
        // Same grade, better reason: the finer causes are read from the stored lines, unsaved.
        // The blunder cause comes first, the error cause repeats what it names.
        if analysis.plies.iter().any(|ply| {
            ply.blunder_cause == Some(BlunderCause::Other)
                || (is_explained(ply.class) && ply.error_cause.is_none())
        }) && let Ok(game) = self.game(id)
        {
            refresh_blunder_causes(&game, &mut analysis);
            refresh_error_causes(&game, &mut analysis);
        }
        Ok(analysis)
    }

    /// Re-grade an analysis stored under older rules from its stored evals (no engine run, a few
    /// milliseconds) and keep the result. On any failure the stored analysis is served unchanged:
    /// a review must never stop opening because of a rules upgrade.
    fn regrade(&self, id: &str, stored: GameAnalysis) -> GameAnalysis {
        let Ok(game) = self.game(id) else {
            return stored;
        };
        match self.regrade_from_stored_evals(&game, Some(&stored.profile.id)) {
            Some(regraded) => {
                tracing::info!(
                    game = %id,
                    from = %stored.grading.rules_version,
                    to = RULES_VERSION,
                    "regraded under the current rules"
                );
                regraded
            }
            None => stored,
        }
    }

    /// Grade `game` from the stored evals for `profile_id` with the current settings and store the
    /// result. `None` (logged) when there are no evals, grading fails, the game or its evals
    /// changed meanwhile, or the result cannot be stored. The archive is free while it grades.
    pub(super) fn regrade_from_stored_evals(
        &self,
        game: &Game,
        profile_id: Option<&str>,
    ) -> Option<GameAnalysis> {
        let (evals, regraded) = self.grade_stored_evals(game, profile_id)?;
        self.store_regrade(game, &evals, &regraded)
            .then_some(regraded)
    }

    fn grade_stored_evals(
        &self,
        game: &Game,
        profile_id: Option<&str>,
    ) -> Option<(GameEvals, GameAnalysis)> {
        let stored = lock(&self.archive).get_evals(&game.id, profile_id);
        let evals = match stored {
            Ok(Some(evals)) => evals,
            Ok(None) => return None,
            Err(error) => {
                tracing::warn!(game = %game.id, %error, "could not read evals to regrade");
                return None;
            }
        };
        let settings = self.settings.get();
        let options = GradeOptions {
            accuracy_method: settings.accuracy_method,
            turning_points: settings.turning_point_layer,
            boundary_margin_ep: settings.boundary_margin_ep(),
        };
        match grade_game(
            game,
            &evals,
            &grade_context(game),
            &options,
            crate::now_ms(),
        ) {
            Ok(regraded) => Some((evals, regraded)),
            Err(error) => {
                tracing::warn!(game = %game.id, %error, "regrading from the stored evals failed");
                None
            }
        }
    }

    /// Store a regrade unless the game or the evals it was graded from changed in the meantime.
    fn store_regrade(&self, game: &Game, evals: &GameEvals, regraded: &GameAnalysis) -> bool {
        let archive = lock(&self.archive);
        let stored = (|| -> CoreResult<bool> {
            let current = archive.get_game(&game.id)?;
            if !current.is_some_and(|current| current.analysis_inputs_match(game))
                || archive
                    .get_evals(&game.id, Some(&evals.profile.id))?
                    .as_ref()
                    != Some(evals)
            {
                return Ok(false);
            }
            archive.put_analysis(regraded)?;
            Ok(true)
        })();
        match stored {
            Ok(true) => true,
            Ok(false) => {
                tracing::info!(game = %game.id, "the game changed while it was regraded");
                false
            }
            Err(error) => {
                tracing::warn!(game = %game.id, %error, "could not store the regraded analysis");
                false
            }
        }
    }

    /// Where the archive stands against the current grading rules: how many analysed games still
    /// carry an older `rules_version`, what changed since, and whether the user has already seen
    /// the notice for this version. New users (nothing stale) never get a notice.
    pub fn grading_status(&self) -> Result<GradingStatus, AppError> {
        let archive = lock(&self.archive);
        let stale = archive.list_stale_analyses(RULES_VERSION)?;
        let oldest = stale
            .iter()
            .map(|row| row.rules_version.as_str())
            .min_by_key(|version| {
                version
                    .rsplit('-')
                    .next()
                    .and_then(|n| n.parse::<u32>().ok())
                    .unwrap_or(0)
            })
            .map(str::to_string);
        let seen = archive
            .get_setting(KEY_GRADING_NOTICE_SEEN)
            .ok()
            .flatten()
            .and_then(|value| value.as_str().map(str::to_string));
        Ok(GradingStatus {
            current_version: RULES_VERSION.to_string(),
            stale_count: stale.len(),
            regradable_count: stale.iter().filter(|row| row.has_evals).count(),
            notes: if stale.is_empty() {
                Vec::new()
            } else {
                openply_analysis::grading_notes_since(oldest.as_deref())
            },
            oldest_version: oldest,
            notice_seen: seen.as_deref() == Some(RULES_VERSION),
        })
    }

    /// Regrade up to `limit` stale games from their own profile's stored evals (newest first) and
    /// report what changed. Call repeatedly until `remaining` is 0; the loop lets the UI draw
    /// progress without an event channel. Games without evals are reported as skipped and excluded
    /// from `remaining`: they need fresh engine analysis, not another local regrade attempt.
    pub fn regrade_stale_games(
        &self,
        limit: usize,
        exclude: &[(String, String)],
    ) -> Result<RegradeReport, AppError> {
        let stale = lock(&self.archive).list_stale_analyses(RULES_VERSION)?;
        let is_excluded = |row: &StaleAnalysisRow| {
            exclude.iter().any(|(game_id, profile_id)| {
                game_id == row.game_id.as_str() && profile_id == &row.profile_id
            })
        };
        let without_evals = stale.iter().filter(|row| !row.has_evals).count();
        let regradable = stale
            .iter()
            .filter(|row| row.has_evals && !is_excluded(row))
            .count();
        let mut report = RegradeReport {
            skipped: without_evals,
            ..RegradeReport::default()
        };
        for row in stale
            .iter()
            .filter(|row| row.has_evals && !is_excluded(row))
            .take(limit.max(1))
        {
            let (game, before) = {
                let archive = lock(&self.archive);
                (
                    archive.get_game(&row.game_id)?,
                    archive.get_analysis(&row.game_id, Some(&row.profile_id))?,
                )
            };
            let Some(game) = game else {
                report.failed += 1;
                report
                    .failed_keys
                    .push((row.game_id.0.clone(), row.profile_id.clone()));
                continue;
            };
            match self.regrade_from_stored_evals(&game, Some(&row.profile_id)) {
                Some(after) => {
                    report.updated += 1;
                    if let Some(before) = before {
                        for (old, new) in before.plies.iter().zip(after.plies.iter()) {
                            let (old, new) = (class_key(old.class), class_key(new.class));
                            if old != new {
                                report.changed_plies += 1;
                                *report.class_deltas.entry(old).or_insert(0) -= 1;
                                *report.class_deltas.entry(new).or_insert(0) += 1;
                            }
                        }
                    }
                }
                None => {
                    report.failed += 1;
                    report
                        .failed_keys
                        .push((row.game_id.0.clone(), row.profile_id.clone()));
                }
            }
        }
        report.class_deltas.retain(|_, delta| *delta != 0);
        // Re-read on every call instead of passing a positional cursor: another process may regrade
        // or delete a row between batches without making us skip an unrelated game.
        report.remaining = regradable.saturating_sub(report.updated + report.failed);
        Ok(report)
    }

    /// Remember that the user has seen the notice for the current grading rules.
    pub fn dismiss_grading_notice(&self) -> Result<(), AppError> {
        let archive = lock(&self.archive);
        archive.set_setting(KEY_GRADING_NOTICE_SEEN, &serde_json::json!(RULES_VERSION))?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{backend, with_fixture_game};
    use super::*;
    use crate::testing;

    #[test]
    fn a_regrade_is_dropped_when_the_game_or_its_evals_changed_meanwhile() {
        let (_dir, backend, _) = with_fixture_game();
        let id = testing::game().id;
        let game = backend.get_game(id.as_str()).unwrap();
        let (evals, regraded) = backend.grade_stored_evals(&game, None).unwrap();
        assert!(backend.store_regrade(&game, &evals, &regraded));

        let mut deeper = evals.clone();
        deeper.positions[0].depth += 6;
        lock(&backend.archive).put_evals(&deeper).unwrap();
        assert!(!backend.store_regrade(&game, &evals, &regraded));
        lock(&backend.archive).put_evals(&evals).unwrap();
        assert!(backend.store_regrade(&game, &evals, &regraded));

        let shown = backend.get_editable_pgn(id.as_str()).unwrap().pgn;
        backend
            .save_game_pgn(id.as_str(), &shown, "1. e4 *")
            .unwrap();
        assert!(!backend.store_regrade(&game, &evals, &regraded));
        assert!(backend.get_analysis(id.as_str()).is_err());
    }

    #[test]
    fn an_analysis_graded_under_older_rules_is_regraded_from_its_evals_on_read() {
        let (_dir, backend, game) = with_fixture_game();
        // Pretend the stored analysis predates the current grading rules.
        {
            let archive = lock(&backend.archive);
            let mut stale = archive.get_analysis(&game.id, None).unwrap().unwrap();
            stale.grading.rules_version = "openply-grading-1".to_string();
            archive.put_analysis(&stale).unwrap();
        }
        let bundle = backend.get_bundle(game.id.as_str()).unwrap();
        assert_eq!(bundle.analysis.grading.rules_version, RULES_VERSION);
        // Kept, so the next read (and the library) sees the new grades without regrading again.
        let stored = lock(&backend.archive)
            .get_analysis(&game.id, None)
            .unwrap()
            .unwrap();
        assert_eq!(stored.grading.rules_version, RULES_VERSION);
        assert_eq!(stored.plies.len(), bundle.analysis.plies.len());
        assert_eq!(stored.depth, bundle.analysis.depth);
        assert_eq!(stored.status, bundle.analysis.status);
    }

    #[test]
    fn stale_games_are_reported_regraded_in_batches_and_the_notice_is_remembered() {
        let (_dir, backend, game) = with_fixture_game();
        assert_eq!(backend.grading_status().unwrap().stale_count, 0);
        {
            let archive = lock(&backend.archive);
            let mut stale = archive.get_analysis(&game.id, None).unwrap().unwrap();
            stale.grading.rules_version = "openply-grading-13".to_string();
            stale.plies[0].class = openply_core::MoveClass::Brilliant;
            archive.put_analysis(&stale).unwrap();
        }
        let status = backend.grading_status().unwrap();
        assert_eq!(status.stale_count, 1);
        assert_eq!(status.regradable_count, 1);
        assert!(!status.notice_seen);
        assert_eq!(status.oldest_version.as_deref(), Some("openply-grading-13"));
        assert!(!status.notes.is_empty());

        let report = backend.regrade_stale_games(10, &[]).unwrap();
        assert_eq!((report.updated, report.remaining), (1, 0));
        assert_eq!(report.changed_plies, 1);
        assert_eq!(report.class_deltas.get("brilliant"), Some(&-1));
        assert_eq!(backend.grading_status().unwrap().stale_count, 0);

        backend.dismiss_grading_notice().unwrap();
        assert!(backend.grading_status().unwrap().notice_seen);
    }

    #[test]
    fn stale_games_can_be_regraded_in_multiple_batches() {
        let (_dir, backend, game) = with_fixture_game();
        let (mut other_game, mut other_evals) = testing::analysed_fixture();
        other_game.id = GameId("pgn:second-regrade-game".to_string());
        other_game.alternate_ids.clear();
        other_game.external_id = Some("second-regrade-game".to_string());
        other_game.url = None;
        other_game.started_at = game.started_at.map(|started| started + 1);
        other_evals.game_id = other_game.id.clone();
        let mut other = testing::grade(&other_game, &other_evals);
        other.grading.rules_version = "openply-grading-13".to_string();
        {
            let archive = lock(&backend.archive);
            let mut first = archive.get_analysis(&game.id, None).unwrap().unwrap();
            first.grading.rules_version = "openply-grading-13".to_string();
            archive.put_analysis(&first).unwrap();
            archive.upsert_game(&other_game).unwrap();
            archive.put_evals(&other_evals).unwrap();
            archive.put_analysis(&other).unwrap();
        }
        assert_eq!(backend.grading_status().unwrap().stale_count, 2);

        let first = backend.regrade_stale_games(1, &[]).unwrap();
        assert_eq!((first.updated, first.remaining), (1, 1));
        assert_eq!(backend.grading_status().unwrap().stale_count, 1);
        let second = backend.regrade_stale_games(1, &[]).unwrap();
        assert_eq!((second.updated, second.remaining), (1, 0));
        assert_eq!(backend.grading_status().unwrap().stale_count, 0);
    }

    #[test]
    fn a_failed_regrade_is_excluded_by_key_and_never_retried() {
        let (_dir, backend, game) = with_fixture_game();
        let (mut bad_game, mut bad_evals) = testing::analysed_fixture();
        bad_game.id = GameId("pgn:ungradeable-regrade-game".to_string());
        bad_game.alternate_ids.clear();
        bad_game.external_id = Some("ungradeable-regrade-game".to_string());
        bad_game.url = None;
        bad_game.started_at = game.started_at.map(|started| started + 1);
        bad_evals.game_id = bad_game.id.clone();
        let mut bad = testing::grade(&bad_game, &bad_evals);
        bad.grading.rules_version = "openply-grading-13".to_string();
        // `has_evals` is true, but grading cannot succeed with a position-count mismatch.
        bad_evals.positions.pop();
        {
            let archive = lock(&backend.archive);
            let mut first = archive.get_analysis(&game.id, None).unwrap().unwrap();
            first.grading.rules_version = "openply-grading-13".to_string();
            archive.put_analysis(&first).unwrap();
            archive.upsert_game(&bad_game).unwrap();
            archive.put_evals(&bad_evals).unwrap();
            archive.put_analysis(&bad).unwrap();
        }

        let failed = backend.regrade_stale_games(1, &[]).unwrap();
        assert_eq!((failed.updated, failed.failed, failed.remaining), (0, 1, 1));
        assert_eq!(
            failed.failed_keys,
            [(bad_game.id.0.clone(), "stockfish".to_string())]
        );
        let completed = backend.regrade_stale_games(1, &failed.failed_keys).unwrap();
        assert_eq!(
            (completed.updated, completed.failed, completed.remaining),
            (1, 0, 0)
        );
        let not_retried = backend.regrade_stale_games(1, &failed.failed_keys).unwrap();
        assert_eq!(
            (
                not_retried.updated,
                not_retried.failed,
                not_retried.remaining
            ),
            (0, 0, 0)
        );
        assert_eq!(backend.grading_status().unwrap().stale_count, 1);
    }

    #[test]
    fn a_stale_game_without_evals_is_skipped_and_does_not_loop_forever() {
        let (_dir, backend) = backend();
        let (game, evals) = testing::analysed_fixture();
        let mut stale = testing::grade(&game, &evals);
        stale.grading.rules_version = "openply-grading-13".to_string();
        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();
            archive.put_analysis(&stale).unwrap();
        }
        let status = backend.grading_status().unwrap();
        assert_eq!((status.stale_count, status.regradable_count), (1, 0));
        let report = backend.regrade_stale_games(10, &[]).unwrap();
        assert_eq!((report.updated, report.skipped, report.failed), (0, 1, 0));
        assert_eq!(report.remaining, 0);
    }

    #[test]
    fn bulk_regrade_uses_the_stale_analysis_profile() {
        let (_dir, backend, game) = with_fixture_game();
        {
            let archive = lock(&backend.archive);
            let mut other_evals = archive.get_evals(&game.id, None).unwrap().unwrap();
            other_evals.profile.id = "other-engine".to_string();
            for position in &mut other_evals.positions {
                position.depth = 1;
            }
            let mut other = testing::grade(&game, &other_evals);
            // The stale analysis wins best-row ordering even though its own evals are shallower.
            other.depth = 99;
            other.grading.rules_version = "openply-grading-13".to_string();
            archive.put_evals(&other_evals).unwrap();
            archive.put_analysis(&other).unwrap();
        }
        let status = backend.grading_status().unwrap();
        assert_eq!((status.stale_count, status.regradable_count), (1, 1));

        let report = backend.regrade_stale_games(10, &[]).unwrap();
        assert_eq!((report.updated, report.remaining), (1, 0));
        let archive = lock(&backend.archive);
        let regraded = archive
            .get_analysis(&game.id, Some("other-engine"))
            .unwrap()
            .unwrap();
        assert_eq!(regraded.profile.id, "other-engine");
        assert_eq!(regraded.grading.rules_version, RULES_VERSION);
        drop(archive);
        assert_eq!(backend.grading_status().unwrap().stale_count, 0);
    }

    #[test]
    fn an_analysis_without_stored_evals_is_returned_as_stored() {
        let (_dir, backend) = backend();
        let (game, evals) = testing::analysed_fixture();
        let mut stale = testing::grade(&game, &evals);
        stale.grading.rules_version = "openply-grading-1".to_string();
        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();
            // No evals stored: nothing to regrade from, so the stored grades are served.
            archive.put_analysis(&stale).unwrap();
        }
        let analysis = backend.get_analysis(game.id.as_str()).unwrap();
        assert_eq!(analysis.grading.rules_version, "openply-grading-1");
    }

    #[test]
    fn a_review_stored_before_error_causes_gains_them_on_read() {
        let (_dir, backend) = backend();
        let (game, evals) = testing::analysed_fixture();
        let mut stored = testing::grade(&game, &evals);
        for ply in &mut stored.plies {
            ply.error_cause = None;
        }
        stored.plies[2].class = openply_core::MoveClass::Mistake;
        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();
            archive.put_analysis(&stored).unwrap();
        }
        let read = backend.get_analysis(game.id.as_str()).unwrap();
        for (now, then) in read.plies.iter().zip(&stored.plies) {
            assert_eq!(now.class, then.class);
            assert_eq!(now.blunder_cause, then.blunder_cause);
            assert_eq!(now.error_cause.is_some(), is_explained(now.class));
        }
        assert!(read.plies[2].error_cause.is_some());
    }

    #[test]
    fn an_unanalysed_game_says_so_instead_of_pretending() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        {
            let archive = lock(&backend.archive);
            archive.upsert_game(&game).unwrap();
        }
        assert!(matches!(
            backend.get_analysis(game.id.as_str()),
            Err(AppError::NotAnalysed(_))
        ));
        assert!(matches!(
            backend.get_bundle(game.id.as_str()),
            Err(AppError::NotAnalysed(_))
        ));
        assert!(backend.get_game(game.id.as_str()).is_ok());
        assert!(!backend.list_games(None).unwrap()[0].analysed);
    }
}
