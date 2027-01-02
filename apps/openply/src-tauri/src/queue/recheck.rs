//! Post-pass boundary re-check: cold deeper searches on moves near grading cutoffs.

use std::path::Path;

use openply_analysis::recheck::recheck_indices_where;
use openply_core::{GameEvals, evals_search_ms};
use openply_engine::EngineError;
use openply_engine::process::SearchLimit;
use openply_engine::timed::{
    boundary_recheck_limit, merge_eval_preserving_depth, satisfies_limit_eval,
};
use tokio::sync::{mpsc, watch};

use super::worker::{Context, Run, StoreError, store_pass, stored_depth};
use super::{AnalysisPhase, RecheckRequest, Runner, lock};

/// The boundary re-check after a run's last pass: re-search the positions behind any grade within
/// the boundary margin of a cutoff, deeper and with a cleared hash, then grade and store again.
/// Never fails the job: on an error or a cancel the last pass's stored grades stand. `true` when
/// the game changed meanwhile, which makes those grades obsolete too.
pub(super) async fn recheck_boundaries(
    context: &Context,
    runner: &dyn Runner,
    run: &Run<'_>,
    mut evals: GameEvals,
    engine_path: Option<&Path>,
    cancel: watch::Receiver<bool>,
) -> bool {
    let Some(last_pass) = run.plan_len.checked_sub(1) else {
        return false;
    };
    let Some(last_limit) = run.limit_of(last_pass) else {
        return false;
    };
    let Some(recheck_limit) = boundary_recheck_limit(last_limit) else {
        return false;
    };
    let depth = match recheck_limit {
        SearchLimit::Depth(depth) => depth,
        SearchLimit::TimeWithMinDepth { min_depth, .. } => min_depth,
        _ => 0,
    };
    let recheck_ms = match recheck_limit {
        SearchLimit::TimeWithMinDepth { ms, .. } => Some(ms),
        _ => None,
    };
    let multipv = run.multipv_of(last_pass);
    let read = lock(&context.archive).get_analysis(&run.game.id, None);
    let analysis = match read {
        Ok(Some(analysis)) => analysis,
        Ok(None) => return false,
        Err(error) => {
            tracing::warn!(game = %run.game.id.as_str(), %error, "no boundary re-check: the analysis could not be read");
            return false;
        }
    };
    let indices = recheck_indices_where(&analysis, &evals, run.check_turning_point, |eval| {
        !satisfies_limit_eval(recheck_limit, eval)
    });
    if indices.is_empty() {
        return false;
    }
    let id = run.game.id.as_str().to_string();
    let fens: Vec<String> = indices
        .iter()
        .map(|&index| evals.positions[index].fen.clone())
        .collect();
    tracing::info!(game = %id, positions = fens.len(), ?recheck_limit, "re-checking boundary grades");
    let mut event = run.event(last_pass, AnalysisPhase::Running, depth);
    event.search_ms = recheck_ms;
    event.index = Some(0);
    context.emit(event);

    let (progress_tx, mut progress_rx) = mpsc::unbounded_channel::<usize>();
    let request = RecheckRequest {
        game_id: run.game.id.as_str(),
        fens: &fens,
        max_engines: run.max_engines,
        limit: recheck_limit,
        multipv,
        engine_path,
    };
    let recheck = runner.recheck(request, progress_tx, cancel);
    tokio::pin!(recheck);
    let count = fens.len();
    let report = |done: usize| {
        // Spread the re-check over the game's position count so the UI's percentage reads right.
        let mut event = run.event(last_pass, AnalysisPhase::Running, depth);
        event.search_ms = recheck_ms;
        event.index = Some(((done + 1) * run.total / count).saturating_sub(1));
        context.emit(event);
    };
    let mut drained = false;
    let outcome = loop {
        tokio::select! {
            message = progress_rx.recv(), if !drained => match message {
                Some(done) => report(done),
                None => drained = true,
            },
            result = &mut recheck => break result,
        }
    };
    while let Ok(done) = progress_rx.try_recv() {
        report(done);
    }

    let rechecked = match outcome {
        Ok(rechecked) if rechecked.len() == indices.len() => rechecked,
        Ok(_) => return false,
        Err(EngineError::Cancelled) => {
            tracing::info!(game = %id, "boundary re-check cancelled; the last pass stands");
            return false;
        }
        Err(error) => {
            tracing::warn!(game = %id, %error, "boundary re-check failed; the last pass stands");
            return false;
        }
    };
    for (&index, mut eval) in indices.iter().zip(rechecked) {
        eval.fen = evals.positions[index].fen.clone();
        evals.positions[index] =
            merge_eval_preserving_depth(Some(&evals.positions[index]), eval, usize::from(multipv));
    }
    let profile_key = crate::local_cache::profile_cache_key(&evals.profile);
    context.local_cache.record(
        &context.archive,
        &profile_key,
        &evals.positions,
        indices,
        multipv,
    );
    let stored = stored_depth(&evals);
    let stored_ms = evals_search_ms(&evals.positions);
    match store_pass(context, run.game, run.settings, &evals, stored).await {
        Ok(()) => {
            let mut event = run.event(last_pass, AnalysisPhase::Complete, stored);
            if stored_ms.is_some() {
                event.search_ms = stored_ms;
            }
            context.emit(event);
        }
        Err(StoreError::GameChanged) => return true,
        Err(StoreError::Failed(error)) => {
            tracing::warn!(game = %id, %error, "could not store the boundary re-check");
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::super::tests::{FixedSettings, deep_evals, harness_analysed};
    use super::super::worker::Context;
    use super::*;
    use crate::settings::AnalysisDepth::Maximum;
    use crate::settings::Settings;
    use crate::testing;
    use openply_analysis::recheck::recheck_indices;

    /// The fixture game with no analysis stored: every rung of the ladder is missing.
    #[test]
    fn a_boundary_grade_rechecks_both_sides_of_the_move_unless_already_deep() {
        let game = testing::game();
        let mut evals = deep_evals(&game, 18);
        let mut analysis = testing::grade(&game, &evals);
        let on_edge = openply_core::GradeBoundary {
            loss: 0.046,
            cutoff: 0.05,
            below: openply_core::MoveClass::Good,
            above: openply_core::MoveClass::Inaccuracy,
        };
        for ply in &mut analysis.plies {
            ply.boundary = None;
        }
        analysis.plies[1].boundary = Some(on_edge);
        // Ply 2 reads position 1 (before) and position 2 (after).
        assert_eq!(recheck_indices(&analysis, &evals, 24, false), vec![1, 2]);
        // A cloud eval already past the re-check depth is not searched again.
        evals.positions[1].depth = 27;
        assert_eq!(recheck_indices(&analysis, &evals, 24, false), vec![2]);
        analysis.plies[1].boundary = None;
        assert!(recheck_indices(&analysis, &evals, 24, false).is_empty());
    }

    #[test]
    fn only_the_largest_turning_point_gets_extra_work() {
        let game = testing::game();
        let mut evals = deep_evals(&game, 18);
        let mut analysis = testing::grade(&game, &evals);
        for ply in &mut analysis.plies {
            ply.boundary = None;
            ply.turning_point = false;
        }
        analysis.plies[0].turning_point = true;
        analysis.plies[0].ep_loss = 0.3;
        analysis.plies[1].turning_point = true;
        analysis.plies[1].ep_loss = 0.6;
        assert!(recheck_indices(&analysis, &evals, 24, false).is_empty());
        assert_eq!(recheck_indices(&analysis, &evals, 24, true), vec![1, 2]);
        evals.positions[1].depth = 24;
        evals.positions[2].lines.clear();
        assert!(recheck_indices(&analysis, &evals, 24, true).is_empty());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cancelling_the_recheck_keeps_the_stored_pass_and_cancelled_status() {
        let harness = harness_analysed(Settings::default(), None);
        let id = harness.id();
        let context = Context {
            archive: harness.archive.clone(),
            events: harness.sink.clone(),
            settings: Arc::new(FixedSettings(Settings::default())),
            state: harness.state.clone(),
            engine: harness.engine.clone(),
            local_cache: lock(&harness.state).local_cache.clone(),
            jobs: harness.queue.jobs.downgrade(),
        };
        lock(&harness.state).begin(&id);
        context.mark(&id, AnalysisPhase::Complete);
        assert!(harness.queue.cancel(&id));
        context.finish_after_recheck(&id, 5, Maximum);
        assert_eq!(
            lock(&harness.state).status(&id),
            Some(AnalysisPhase::Cancelled)
        );
        assert_eq!(
            harness.sink.events().last().unwrap().status,
            AnalysisPhase::Cancelled
        );
        assert!(!lock(&harness.state).is_active(&id));
        assert!(
            lock(&harness.archive)
                .get_analysis(&harness.game.id, None)
                .unwrap()
                .is_some()
        );
    }
}
