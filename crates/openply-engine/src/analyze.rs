//! Whole-game analysis in progressive passes. A pass analyses every position of the game
//! (start position plus the position after each ply) and yields a complete `GameEvals`, so the
//! caller can grade and show a full review after the fast pass and refine after each deeper one.
//!
//! Speedups built into every pass without changing grading results:
//! - **Reverse-order search** (endgame -> opening) so position `i + 1` warms the engine's
//!   transposition table right before position `i` is searched.
//! - **Forced-move derivation**: a position with a single legal move has its exact evaluation
//!   determined by its successor (`index + 1`), avoiding an engine search altogether.
//! - **Within-game deduplication**: repeated and transposed positions share a single search.
//! - **Parallel position analysis** ([`analyse_game_parallel`]): when multiple engine workers are
//!   available for one game, unique positions are split into contiguous chunks (longest-work
//!   opening chunks first, searched in reverse within each chunk for TT locality).

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use openply_core::{Backend, EngineProfile, Game, GameEvals, Line, PositionEval, START_FEN, Score};
use tokio::sync::{mpsc, watch};

use crate::EngineError;
use crate::Result;
use crate::board::{self, TerminalOutcome};
use crate::process::{Engine, EngineHandle, SearchLimit};
use crate::timed::{
    eval_is_better_or_equal, merge_search_result, satisfies_limit, satisfies_limit_eval,
};

pub use crate::board::position_cache_key;

#[derive(Debug, Clone, PartialEq)]
pub struct Pass {
    pub limit: SearchLimit,
    pub multipv: u16,
}

/// Default pass ladder: fast (depth 12, multipv 2), standard (depth 18, multipv 3),
/// deep (depth 24, multipv 3). Settings may change depths.
pub fn default_passes() -> Vec<Pass> {
    vec![
        Pass {
            limit: SearchLimit::Depth(12),
            multipv: 2,
        },
        Pass {
            limit: SearchLimit::Depth(18),
            multipv: 3,
        },
        Pass {
            limit: SearchLimit::Depth(24),
            multipv: 3,
        },
    ]
}

/// Search order within a pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PassOrder {
    /// Endgame -> opening (`(0..total).rev()`), maximizing transposition-table reuse.
    #[default]
    Reverse,
    /// Opening -> endgame (`0..total`), deferring forced-move derivation to pass end.
    Forward,
    /// Outward from `focus_ply` by `index.abs_diff(focus_ply)` ascending, breaking ties
    /// toward the lower/forward index, deferring forced-move derivation to pass end.
    FocusFirst { focus_ply: usize },
}

/// Ordering configuration across passes for [`analyse_game_with_config`] and
/// [`analyse_game_parallel_with_config`].
#[derive(Debug, Clone, Default)]
pub struct AnalysisOrderConfig {
    pub first_pass: PassOrder,
    pub subsequent_passes: PassOrder,
    pub focus: Option<watch::Receiver<Option<usize>>>,
}

impl AnalysisOrderConfig {
    fn for_pass(&self, pass_index: usize) -> (PassOrder, Option<&watch::Receiver<Option<usize>>>) {
        if pass_index == 0 {
            (self.first_pass, self.focus.as_ref())
        } else {
            let focus = if self.subsequent_passes == PassOrder::Reverse {
                None
            } else {
                self.focus.as_ref()
            };
            (self.subsequent_passes, focus)
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// Position `index` of `total` finished in pass `pass`.
    Position {
        pass: usize,
        index: usize,
        total: usize,
    },
    /// Position at game index `index` completed evaluation in pass `pass`.
    Eval {
        pass: usize,
        index: usize,
        eval: PositionEval,
    },
    /// A pass completed; the evals are complete at this pass's depth.
    PassDone {
        pass: usize,
        evals: GameEvals,
        /// Original plies searched by this engine in this pass. The full result can also
        /// contain seeds from other profiles, transpositions and derived forced moves.
        searched: Vec<usize>,
    },
}

pub type SearchFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The per-position engine boundary. A shared implementation can hold its process lock only for
/// one search, allowing a bounded branch request to interleave between game positions.
pub trait GameEngine: Send {
    fn new_game<'a>(&'a mut self) -> SearchFuture<'a, Result<()>>;

    fn analyse_one<'a>(
        &'a mut self,
        fen: &'a str,
        limit: SearchLimit,
        multipv: u16,
        cancel: &'a mut watch::Receiver<bool>,
    ) -> SearchFuture<'a, Result<PositionEval>>;
}

impl GameEngine for Engine {
    fn new_game<'a>(&'a mut self) -> SearchFuture<'a, Result<()>> {
        Box::pin(Engine::new_game(self))
    }

    fn analyse_one<'a>(
        &'a mut self,
        fen: &'a str,
        limit: SearchLimit,
        multipv: u16,
        cancel: &'a mut watch::Receiver<bool>,
    ) -> SearchFuture<'a, Result<PositionEval>> {
        let handle = self.handle();
        Box::pin(async move { analyse_one(self, &handle, fen, limit, multipv, cancel).await })
    }
}

struct PositionMeta {
    fen: String,
    cache_key: String,
    legal_moves: usize,
    terminal: Option<TerminalOutcome>,
}

/// Analyse `game` with each pass in order, reusing `seed` evals (e.g. from the sealed live store)
/// for any position already analysed at least as deep. Sends progress on `progress`; stops early
/// with `EngineError::Cancelled` when `cancel` becomes true. Returns the deepest evals.
pub async fn analyse_game(
    engine: &mut Engine,
    profile: &EngineProfile,
    game: &Game,
    passes: &[Pass],
    seed: &[PositionEval],
    progress: mpsc::UnboundedSender<Progress>,
    cancel: watch::Receiver<bool>,
) -> Result<GameEvals> {
    analyse_game_with(engine, profile, game, passes, seed, progress, cancel).await
}

/// [`analyse_game`] over a per-position engine boundary, so a shared engine can release its lock
/// between positions without running two UCI searches at once.
pub async fn analyse_game_with<E: GameEngine>(
    engine: &mut E,
    profile: &EngineProfile,
    game: &Game,
    passes: &[Pass],
    seed: &[PositionEval],
    progress: mpsc::UnboundedSender<Progress>,
    cancel: watch::Receiver<bool>,
) -> Result<GameEvals> {
    analyse_game_with_config(
        engine,
        profile,
        game,
        passes,
        seed,
        progress,
        cancel,
        AnalysisOrderConfig::default(),
    )
    .await
}

/// [`analyse_game_with`] using `order` and optional dynamic `focus` watch across all passes.
#[allow(clippy::too_many_arguments)]
pub async fn analyse_game_with_order<E: GameEngine>(
    engine: &mut E,
    profile: &EngineProfile,
    game: &Game,
    passes: &[Pass],
    seed: &[PositionEval],
    progress: mpsc::UnboundedSender<Progress>,
    cancel: watch::Receiver<bool>,
    order: PassOrder,
    focus: Option<watch::Receiver<Option<usize>>>,
) -> Result<GameEvals> {
    analyse_game_with_config(
        engine,
        profile,
        game,
        passes,
        seed,
        progress,
        cancel,
        AnalysisOrderConfig {
            first_pass: order,
            subsequent_passes: order,
            focus,
        },
    )
    .await
}

/// [`analyse_game_with`] with per-pass [`AnalysisOrderConfig`].
#[allow(clippy::too_many_arguments)]
pub async fn analyse_game_with_config<E: GameEngine>(
    engine: &mut E,
    profile: &EngineProfile,
    game: &Game,
    passes: &[Pass],
    seed: &[PositionEval],
    progress: mpsc::UnboundedSender<Progress>,
    cancel: watch::Receiver<bool>,
    config: AnalysisOrderConfig,
) -> Result<GameEvals> {
    let meta = game_position_meta(game)?;
    let positions: Vec<String> = meta.iter().map(|m| m.fen.clone()).collect();
    let total = meta.len();

    // `ucinewgame` once per game, before the first position of the first pass.
    engine.new_game().await?;

    let mut cancel = cancel;
    let (mut current, mut known) = init_from_seed(&meta, seed);

    for (pass_index, pass) in passes.iter().enumerate() {
        let mut searched = Vec::new();
        let mut completed = 0usize;
        let (pass_order, pass_focus) = config.for_pass(pass_index);

        if pass_order == PassOrder::Reverse && pass_focus.is_none() {
            // Walk backwards (endgame -> opening) so position `i + 1` warms the engine's
            // transposition table immediately before position `i` is searched, and forced moves at
            // `i` derive their exact score from `i + 1` without a search.
            for index in (0..total).rev() {
                if *cancel.borrow() {
                    return Err(EngineError::Cancelled);
                }
                if let Some(outcome) = meta[index].terminal {
                    let eval = terminal_eval(&meta[index].fen, outcome);
                    emit_eval(&progress, pass_index, index, eval.clone());
                    current[index] = Some(eval);
                    emit_position(&progress, pass_index, &mut completed, total);
                    continue;
                }
                if already_deep_enough(pass.limit, current[index].as_ref(), meta[index].legal_moves)
                {
                    emit_position(&progress, pass_index, &mut completed, total);
                    continue;
                }
                if let Some(reused) = reuse_known(&known, &meta[index], pass.limit, pass.multipv) {
                    emit_eval(&progress, pass_index, index, reused.clone());
                    current[index] = Some(reused);
                    emit_position(&progress, pass_index, &mut completed, total);
                    continue;
                }
                if let Some(derived) = derive_forced_eval(game, &meta, &current, index, pass.limit)
                {
                    remember_eval(&mut known, &meta[index].cache_key, &derived);
                    emit_eval(&progress, pass_index, index, derived.clone());
                    current[index] = Some(derived);
                    emit_position(&progress, pass_index, &mut completed, total);
                    continue;
                }

                let eval = search_with_retry(
                    engine,
                    &meta[index].fen,
                    pass.limit,
                    pass.multipv,
                    &mut cancel,
                )
                .await?;
                let eval = merge_search_result(
                    current[index].as_ref(),
                    eval,
                    pass.limit,
                    pass.multipv,
                    meta[index].legal_moves,
                );
                searched.push(index);
                remember_eval(&mut known, &meta[index].cache_key, &eval);
                emit_eval(&progress, pass_index, index, eval.clone());
                current[index] = Some(eval);
                emit_position(&progress, pass_index, &mut completed, total);
            }
        } else {
            let mut remaining: Vec<usize> = Vec::new();
            let mut forced: Vec<usize> = Vec::new();

            for index in 0..total {
                if let Some(outcome) = meta[index].terminal {
                    let eval = terminal_eval(&meta[index].fen, outcome);
                    emit_eval(&progress, pass_index, index, eval.clone());
                    current[index] = Some(eval);
                    emit_position(&progress, pass_index, &mut completed, total);
                    continue;
                }
                if already_deep_enough(pass.limit, current[index].as_ref(), meta[index].legal_moves)
                {
                    emit_position(&progress, pass_index, &mut completed, total);
                    continue;
                }
                if let Some(reused) = reuse_known(&known, &meta[index], pass.limit, pass.multipv) {
                    emit_eval(&progress, pass_index, index, reused.clone());
                    current[index] = Some(reused);
                    emit_position(&progress, pass_index, &mut completed, total);
                    continue;
                }
                if matches!(
                    pass.limit,
                    SearchLimit::Depth(_) | SearchLimit::TimeWithMinDepth { .. }
                ) && index + 1 < total
                    && meta[index].legal_moves == 1
                {
                    forced.push(index);
                    continue;
                }
                remaining.push(index);
            }

            while !remaining.is_empty() {
                if *cancel.borrow() {
                    return Err(EngineError::Cancelled);
                }
                let next_pos = match current_focus_target(pass_order, pass_focus) {
                    Some(focus_ply) => remaining
                        .iter()
                        .enumerate()
                        .min_by_key(|&(_, &idx)| (idx.abs_diff(focus_ply), idx))
                        .map(|(pos, _)| pos)
                        .expect("remaining is non-empty"),
                    None => remaining.len() - 1,
                };
                let index = remaining.remove(next_pos);
                if let Some(reused) = reuse_known(&known, &meta[index], pass.limit, pass.multipv) {
                    emit_eval(&progress, pass_index, index, reused.clone());
                    current[index] = Some(reused);
                    emit_position(&progress, pass_index, &mut completed, total);
                    continue;
                }
                let eval = search_with_retry(
                    engine,
                    &meta[index].fen,
                    pass.limit,
                    pass.multipv,
                    &mut cancel,
                )
                .await?;
                let eval = merge_search_result(
                    current[index].as_ref(),
                    eval,
                    pass.limit,
                    pass.multipv,
                    meta[index].legal_moves,
                );
                searched.push(index);
                remember_eval(&mut known, &meta[index].cache_key, &eval);
                emit_eval(&progress, pass_index, index, eval.clone());
                current[index] = Some(eval);
                emit_position(&progress, pass_index, &mut completed, total);
            }

            // Derive forced moves backwards after non-forced searches finish so focusing on
            // `focus_ply` before `focus_ply + 1` works cleanly without missing forced moves.
            for index in forced.into_iter().rev() {
                if *cancel.borrow() {
                    return Err(EngineError::Cancelled);
                }
                if let Some(derived) = derive_forced_eval(game, &meta, &current, index, pass.limit)
                {
                    remember_eval(&mut known, &meta[index].cache_key, &derived);
                    emit_eval(&progress, pass_index, index, derived.clone());
                    current[index] = Some(derived);
                } else {
                    let eval = search_with_retry(
                        engine,
                        &meta[index].fen,
                        pass.limit,
                        pass.multipv,
                        &mut cancel,
                    )
                    .await?;
                    let eval = merge_search_result(
                        current[index].as_ref(),
                        eval,
                        pass.limit,
                        pass.multipv,
                        meta[index].legal_moves,
                    );
                    searched.push(index);
                    remember_eval(&mut known, &meta[index].cache_key, &eval);
                    emit_eval(&progress, pass_index, index, eval.clone());
                    current[index] = Some(eval);
                }
                emit_position(&progress, pass_index, &mut completed, total);
            }
        }

        let evals = collect_evals(&positions, &current);
        let game_evals = GameEvals {
            game_id: game.id.clone(),
            profile: profile.clone(),
            positions: evals,
        };
        let _ = progress.send(Progress::PassDone {
            pass: pass_index,
            evals: game_evals,
            searched,
        });
    }

    // The deepest evals: whatever the last pass left in place (seeded entries can be deeper than
    // every pass, which is the point of the seed).
    Ok(GameEvals {
        game_id: game.id.clone(),
        profile: profile.clone(),
        positions: collect_evals(&positions, &current),
    })
}

/// Analyse `game` across multiple independent engine workers in parallel.
///
/// With a single worker (or no passes), this runs identically to [`analyse_game_with`]. With
/// multiple workers, unique non-forced positions are partitioned into contiguous chunks so each
/// worker searches its chunk backwards (transposition-table reuse) while opening chunks are
/// scheduled first (longest-processing-time-first) to avoid straggler tails.
pub async fn analyse_game_parallel<E: GameEngine + 'static>(
    engines: Vec<E>,
    profile: &EngineProfile,
    game: &Game,
    passes: &[Pass],
    seed: &[PositionEval],
    progress: mpsc::UnboundedSender<Progress>,
    cancel: watch::Receiver<bool>,
) -> Result<GameEvals> {
    analyse_game_parallel_with_config(
        engines,
        profile,
        game,
        passes,
        seed,
        progress,
        cancel,
        AnalysisOrderConfig::default(),
    )
    .await
}

/// [`analyse_game_parallel`] using `order` and optional dynamic `focus` watch across all passes.
#[allow(clippy::too_many_arguments)]
pub async fn analyse_game_parallel_with_order<E: GameEngine + 'static>(
    engines: Vec<E>,
    profile: &EngineProfile,
    game: &Game,
    passes: &[Pass],
    seed: &[PositionEval],
    progress: mpsc::UnboundedSender<Progress>,
    cancel: watch::Receiver<bool>,
    order: PassOrder,
    focus: Option<watch::Receiver<Option<usize>>>,
) -> Result<GameEvals> {
    analyse_game_parallel_with_config(
        engines,
        profile,
        game,
        passes,
        seed,
        progress,
        cancel,
        AnalysisOrderConfig {
            first_pass: order,
            subsequent_passes: order,
            focus,
        },
    )
    .await
}

/// [`analyse_game_parallel`] with per-pass [`AnalysisOrderConfig`].
#[allow(clippy::too_many_arguments)]
pub async fn analyse_game_parallel_with_config<E: GameEngine + 'static>(
    mut engines: Vec<E>,
    profile: &EngineProfile,
    game: &Game,
    passes: &[Pass],
    seed: &[PositionEval],
    progress: mpsc::UnboundedSender<Progress>,
    cancel: watch::Receiver<bool>,
    config: AnalysisOrderConfig,
) -> Result<GameEvals> {
    if engines.is_empty() {
        return Err(EngineError::NotFound(
            "no engine worker available for parallel analysis".to_string(),
        ));
    }
    if engines.len() == 1 || passes.is_empty() {
        return analyse_game_with_config(
            &mut engines[0],
            profile,
            game,
            passes,
            seed,
            progress,
            cancel,
            config,
        )
        .await;
    }

    let meta = game_position_meta(game)?;
    let positions: Vec<String> = meta.iter().map(|m| m.fen.clone()).collect();
    let total = meta.len();

    // Send `ucinewgame` to every worker concurrently. Always drain every start task even when one
    // fails so no worker task stays detached holding an engine or pool lease.
    let mut ready_handles = Vec::with_capacity(engines.len());
    for mut engine in engines {
        ready_handles.push(tokio::spawn(async move {
            let res = engine.new_game().await;
            (engine, res)
        }));
    }
    engines = Vec::with_capacity(ready_handles.len());
    let mut start_error: Option<EngineError> = None;
    for handle in ready_handles {
        match handle.await {
            Ok((engine, Ok(()))) => engines.push(engine),
            Ok((_engine, Err(err))) => {
                start_error.get_or_insert(err);
            }
            Err(_) => {
                start_error.get_or_insert(EngineError::Crashed);
            }
        }
    }
    if let Some(error) = start_error {
        return Err(error);
    }

    let mut cancel = cancel;
    let (mut current, mut known) = init_from_seed(&meta, seed);

    for (pass_index, pass) in passes.iter().enumerate() {
        if *cancel.borrow() {
            return Err(EngineError::Cancelled);
        }

        let (pass_order, pass_focus) = config.for_pass(pass_index);
        let initial_target = current_focus_target(pass_order, pass_focus);
        let completed = Arc::new(AtomicUsize::new(0));
        let mut to_search: Vec<usize> = Vec::new();
        let mut duplicates: Vec<(usize, usize)> = Vec::new();
        let mut forced: Vec<usize> = Vec::new();
        let mut first_scheduled: HashMap<String, usize> = HashMap::new();

        let mut scan_order: Vec<usize> = (0..total).collect();
        if let Some(focus_ply) = initial_target {
            scan_order.sort_unstable_by_key(|&idx| (idx.abs_diff(focus_ply), idx));
        }

        for index in scan_order {
            if let Some(outcome) = meta[index].terminal {
                let eval = terminal_eval(&meta[index].fen, outcome);
                emit_eval(&progress, pass_index, index, eval.clone());
                current[index] = Some(eval);
                emit_position_atomic(&progress, pass_index, &completed, total);
                continue;
            }
            if already_deep_enough(pass.limit, current[index].as_ref(), meta[index].legal_moves) {
                emit_position_atomic(&progress, pass_index, &completed, total);
                continue;
            }
            if let Some(reused) = reuse_known(&known, &meta[index], pass.limit, pass.multipv) {
                emit_eval(&progress, pass_index, index, reused.clone());
                current[index] = Some(reused);
                emit_position_atomic(&progress, pass_index, &completed, total);
                continue;
            }
            if matches!(
                pass.limit,
                SearchLimit::Depth(_) | SearchLimit::TimeWithMinDepth { .. }
            ) && index + 1 < total
                && meta[index].legal_moves == 1
            {
                forced.push(index);
                continue;
            }
            if let Some(&primary) = first_scheduled.get(&meta[index].cache_key) {
                duplicates.push((index, primary));
                continue;
            }
            first_scheduled.insert(meta[index].cache_key.clone(), index);
            to_search.push(index);
        }

        if to_search.len() <= 1 {
            for &index in to_search.iter().rev() {
                if *cancel.borrow() {
                    return Err(EngineError::Cancelled);
                }
                let eval = search_with_retry(
                    &mut engines[0],
                    &meta[index].fen,
                    pass.limit,
                    pass.multipv,
                    &mut cancel,
                )
                .await?;
                let eval = merge_search_result(
                    current[index].as_ref(),
                    eval,
                    pass.limit,
                    pass.multipv,
                    meta[index].legal_moves,
                );
                remember_eval(&mut known, &meta[index].cache_key, &eval);
                emit_eval(&progress, pass_index, index, eval.clone());
                current[index] = Some(eval);
                emit_position_atomic(&progress, pass_index, &completed, total);
            }
        } else {
            to_search.sort_unstable();
            let worker_count = engines.len().min(to_search.len());
            let chunk_size = (to_search.len() / (worker_count * 3)).clamp(1, 8);
            let queue = if pass_order == PassOrder::Reverse && pass_focus.is_none() {
                let chunks: Vec<Vec<usize>> = to_search
                    .chunks(chunk_size)
                    .map(|chunk| chunk.iter().copied().rev().collect())
                    .collect();
                ParallelWork::Chunks(chunks.into_iter().rev().collect())
            } else {
                ParallelWork::Dynamic(to_search.clone())
            };
            let queue = Arc::new(Mutex::new(queue));
            let fens = Arc::new(positions.clone());
            let results: Arc<Mutex<Vec<(usize, PositionEval)>>> =
                Arc::new(Mutex::new(Vec::with_capacity(to_search.len())));

            let (local_cancel_tx, local_cancel_rx) = watch::channel(*cancel.borrow());
            let mut parent_cancel = cancel.clone();
            let bridge_tx = local_cancel_tx.clone();
            let cancel_bridge = tokio::spawn(async move {
                while !*parent_cancel.borrow() {
                    if parent_cancel.changed().await.is_err() {
                        break;
                    }
                }
                let _ = bridge_tx.send(true);
            });

            let mut handles = Vec::with_capacity(worker_count);
            let active_engines: Vec<E> = engines.drain(..worker_count).collect();
            for mut engine in active_engines {
                let queue = Arc::clone(&queue);
                let fens = Arc::clone(&fens);
                let results = Arc::clone(&results);
                let completed = Arc::clone(&completed);
                let progress = progress.clone();
                let worker_focus = pass_focus.cloned();
                let mut worker_cancel = local_cancel_rx.clone();
                let cancel_signal = local_cancel_tx.clone();
                let limit = pass.limit;
                let multipv = pass.multipv;
                handles.push(tokio::spawn(async move {
                    let mut worker_result = Ok(());
                    loop {
                        if *worker_cancel.borrow() {
                            worker_result = Err(EngineError::Cancelled);
                            break;
                        }
                        let next_chunk = {
                            let mut guard = queue.lock().unwrap_or_else(|e| e.into_inner());
                            guard.pop_chunk(chunk_size, pass_order, worker_focus.as_ref())
                        };
                        let Some(chunk) = next_chunk else {
                            break;
                        };
                        for index in chunk {
                            if *worker_cancel.borrow() {
                                worker_result = Err(EngineError::Cancelled);
                                break;
                            }
                            match search_with_retry(
                                &mut engine,
                                &fens[index],
                                limit,
                                multipv,
                                &mut worker_cancel,
                            )
                            .await
                            {
                                Ok(eval) => {
                                    emit_eval(&progress, pass_index, index, eval.clone());
                                    results
                                        .lock()
                                        .unwrap_or_else(|e| e.into_inner())
                                        .push((index, eval));
                                    emit_position_atomic(&progress, pass_index, &completed, total);
                                }
                                Err(error) => {
                                    let _ = cancel_signal.send(true);
                                    worker_result = Err(error);
                                    break;
                                }
                            }
                        }
                        if worker_result.is_err() {
                            break;
                        }
                    }
                    (engine, worker_result)
                }));
            }

            let mut first_error: Option<EngineError> = None;
            let mut returned_engines = Vec::with_capacity(worker_count + engines.len());
            for handle in handles {
                match handle.await {
                    Ok((engine, Ok(()))) => returned_engines.push(engine),
                    Ok((engine, Err(err))) => {
                        returned_engines.push(engine);
                        if first_error.is_none()
                            || matches!(first_error, Some(EngineError::Cancelled))
                                && !matches!(err, EngineError::Cancelled)
                        {
                            first_error = Some(err);
                        }
                    }
                    Err(_) => {
                        if first_error.is_none() {
                            first_error = Some(EngineError::Crashed);
                        }
                    }
                }
            }
            cancel_bridge.abort();
            returned_engines.extend(engines);
            engines = returned_engines;

            if *cancel.borrow() {
                return Err(EngineError::Cancelled);
            }
            if let Some(error) = first_error {
                return Err(error);
            }

            let searched = std::mem::take(&mut *results.lock().unwrap_or_else(|e| e.into_inner()));
            for (index, eval) in searched {
                let eval = merge_search_result(
                    current[index].as_ref(),
                    eval,
                    pass.limit,
                    pass.multipv,
                    meta[index].legal_moves,
                );
                remember_eval(&mut known, &meta[index].cache_key, &eval);
                current[index] = Some(eval);
            }
        }

        for (dup_index, primary_index) in duplicates {
            if let Some(mut eval) = current[primary_index].clone() {
                eval.fen = meta[dup_index].fen.clone();
                emit_eval(&progress, pass_index, dup_index, eval.clone());
                current[dup_index] = Some(eval);
            }
            emit_position_atomic(&progress, pass_index, &completed, total);
        }

        let mut searched = to_search;
        // Derive forced moves backwards so chains of consecutive forced moves resolve cleanly.
        forced.sort_unstable();
        for index in forced.into_iter().rev() {
            if *cancel.borrow() {
                return Err(EngineError::Cancelled);
            }
            if let Some(derived) = derive_forced_eval(game, &meta, &current, index, pass.limit) {
                remember_eval(&mut known, &meta[index].cache_key, &derived);
                emit_eval(&progress, pass_index, index, derived.clone());
                current[index] = Some(derived);
            } else {
                let eval = search_with_retry(
                    &mut engines[0],
                    &meta[index].fen,
                    pass.limit,
                    pass.multipv,
                    &mut cancel,
                )
                .await?;
                let eval = merge_search_result(
                    current[index].as_ref(),
                    eval,
                    pass.limit,
                    pass.multipv,
                    meta[index].legal_moves,
                );
                searched.push(index);
                remember_eval(&mut known, &meta[index].cache_key, &eval);
                emit_eval(&progress, pass_index, index, eval.clone());
                current[index] = Some(eval);
            }
            emit_position_atomic(&progress, pass_index, &completed, total);
        }

        let evals = collect_evals(&positions, &current);
        let game_evals = GameEvals {
            game_id: game.id.clone(),
            profile: profile.clone(),
            positions: evals,
        };
        let _ = progress.send(Progress::PassDone {
            pass: pass_index,
            evals: game_evals,
            searched,
        });
    }

    Ok(GameEvals {
        game_id: game.id.clone(),
        profile: profile.clone(),
        positions: collect_evals(&positions, &current),
    })
}

enum ParallelWork {
    /// Pre-split contiguous chunks stored in reverse pop order (pop from back -> opening chunks first).
    Chunks(Vec<Vec<usize>>),
    /// Remaining indices sorted/drained dynamically on each chunk pop according to `PassOrder` / `focus`.
    Dynamic(Vec<usize>),
}

impl ParallelWork {
    fn pop_chunk(
        &mut self,
        chunk_size: usize,
        order: PassOrder,
        focus: Option<&watch::Receiver<Option<usize>>>,
    ) -> Option<Vec<usize>> {
        match self {
            ParallelWork::Chunks(chunks) => chunks.pop(),
            ParallelWork::Dynamic(remaining) => {
                if remaining.is_empty() {
                    return None;
                }
                if let Some(focus_ply) = current_focus_target(order, focus) {
                    remaining.sort_unstable_by_key(|&idx| (idx.abs_diff(focus_ply), idx));
                    let take = chunk_size.min(remaining.len());
                    Some(remaining.drain(..take).collect())
                } else {
                    remaining.sort_unstable();
                    let start = remaining.len().saturating_sub(chunk_size);
                    let mut chunk: Vec<usize> = remaining.drain(start..).collect();
                    chunk.reverse();
                    Some(chunk)
                }
            }
        }
    }
}

fn current_focus_target(
    order: PassOrder,
    focus: Option<&watch::Receiver<Option<usize>>>,
) -> Option<usize> {
    if let Some(rx) = focus
        && let Some(ply) = *rx.borrow()
    {
        return Some(ply);
    }
    match order {
        PassOrder::Reverse => None,
        PassOrder::Forward => Some(0),
        PassOrder::FocusFirst { focus_ply } => Some(focus_ply),
    }
}

fn emit_eval(
    progress: &mpsc::UnboundedSender<Progress>,
    pass: usize,
    index: usize,
    eval: PositionEval,
) {
    let _ = progress.send(Progress::Eval { pass, index, eval });
}

/// Invert a child position's side-to-move score to the parent position's side-to-move score when
/// stepping back one ply (e.g. across a forced move).
pub fn invert_child_score(child: Score) -> Score {
    match child {
        Score::Cp(cp) => Score::Cp(cp.saturating_neg()),
        Score::Mate(m) if m > 0 => Score::Mate(m.saturating_neg()),
        Score::Mate(m) if m < 0 => Score::Mate(m.saturating_neg().saturating_add(1)),
        Score::Mate(_) => Score::Mate(1),
    }
}

fn derive_forced_eval(
    game: &Game,
    meta: &[PositionMeta],
    current: &[Option<PositionEval>],
    index: usize,
    limit: SearchLimit,
) -> Option<PositionEval> {
    let (target_depth, timed_ms) = match limit {
        SearchLimit::Depth(target_depth) => (target_depth, None),
        SearchLimit::TimeWithMinDepth { ms, min_depth } => (min_depth, (ms > 0).then_some(ms)),
        _ => return None,
    };
    if index + 1 >= meta.len() || meta[index].legal_moves != 1 {
        return None;
    }
    let played_uci = game.moves.get(index)?.uci.clone();
    let child_meta = &meta[index + 1];
    if let Some(outcome) = child_meta.terminal {
        let score = match outcome {
            TerminalOutcome::Checkmate => Score::Mate(1),
            TerminalOutcome::Stalemate => Score::Cp(0),
        };
        let depth = target_depth.max(1);
        return Some(PositionEval {
            fen: meta[index].fen.clone(),
            depth,
            lines: vec![Line {
                uci: played_uci.clone(),
                score,
                pv: vec![played_uci],
                depth,
                nodes: None,
            }],
            source: Some(Backend::Desktop),
            search_ms: timed_ms,
        });
    }
    let child = current[index + 1].as_ref()?;
    if !satisfies_limit(limit, child, child_meta.legal_moves, 1, false) {
        return None;
    }
    let best = child.best()?;
    let score = invert_child_score(best.score);
    let depth = child.depth.saturating_add(1);
    let mut pv = Vec::with_capacity(best.pv.len() + 1);
    pv.push(played_uci.clone());
    pv.extend(best.pv.iter().cloned());
    let search_ms = match (child.search_ms, timed_ms) {
        (Some(c), Some(m)) => Some(c.max(m)),
        (c, m) => c.or(m),
    };
    Some(PositionEval {
        fen: meta[index].fen.clone(),
        depth,
        lines: vec![Line {
            uci: played_uci,
            score,
            pv,
            depth,
            nodes: None,
        }],
        source: child.source.or(Some(Backend::Desktop)),
        search_ms,
    })
}

fn terminal_eval(fen: &str, _outcome: TerminalOutcome) -> PositionEval {
    PositionEval {
        fen: fen.to_string(),
        depth: 0,
        lines: Vec::new(),
        source: Some(Backend::Desktop),
        search_ms: None,
    }
}

fn already_deep_enough(
    limit: SearchLimit,
    existing: Option<&PositionEval>,
    legal_moves: usize,
) -> bool {
    match existing {
        Some(eval) => satisfies_limit(limit, eval, legal_moves, 1, false),
        None => false,
    }
}

fn reuse_known(
    known: &HashMap<String, PositionEval>,
    meta: &PositionMeta,
    limit: SearchLimit,
    multipv: u16,
) -> Option<PositionEval> {
    let existing = known.get(&meta.cache_key)?;
    if !satisfies_limit(limit, existing, meta.legal_moves, multipv, true) {
        return None;
    }
    let mut eval = existing.clone();
    eval.fen = meta.fen.clone();
    Some(eval)
}

fn remember_eval(known: &mut HashMap<String, PositionEval>, cache_key: &str, eval: &PositionEval) {
    if eval.lines.is_empty() {
        return;
    }
    let replace = match known.get(cache_key) {
        None => true,
        Some(existing) => eval_is_better_or_equal(eval, existing),
    };
    if replace {
        known.insert(cache_key.to_string(), eval.clone());
    }
}

fn init_from_seed(
    meta: &[PositionMeta],
    seed: &[PositionEval],
) -> (Vec<Option<PositionEval>>, HashMap<String, PositionEval>) {
    let mut current: Vec<Option<PositionEval>> = vec![None; meta.len()];
    let mut exact_seeds: HashMap<String, &PositionEval> = HashMap::with_capacity(seed.len());
    let mut known: HashMap<String, PositionEval> = HashMap::with_capacity(seed.len());
    for eval in seed {
        let canonical = canonical_key(&eval.fen);
        let key = board::position_cache_key_from_canonical(&canonical);
        exact_seeds.insert(canonical, eval);
        remember_eval(&mut known, &key, eval);
    }
    for (index, position) in meta.iter().enumerate() {
        if let Some(eval) = exact_seeds.get(&position.fen) {
            current[index] = Some((*eval).clone());
        } else if let Some(eval) = known.get(&position.cache_key) {
            let mut cloned = eval.clone();
            cloned.fen = position.fen.clone();
            current[index] = Some(cloned);
        }
    }
    (current, known)
}

async fn search_with_retry<E: GameEngine>(
    engine: &mut E,
    fen: &str,
    limit: SearchLimit,
    multipv: u16,
    cancel: &mut watch::Receiver<bool>,
) -> Result<PositionEval> {
    // A depth search can occasionally stop making progress in a poisoned engine game state. The
    // per-position timeout has already stopped and drained that search, so clear the state and
    // retry only this position once. Completed positions and seeds stay intact; a second timeout
    // is returned to the caller.
    let mut retried_timeout = false;
    loop {
        let result = engine.analyse_one(fen, limit, multipv, cancel).await;
        match result {
            Err(EngineError::Timeout(_)) if !retried_timeout => {
                engine.new_game().await?;
                retried_timeout = true;
            }
            result => return result,
        }
    }
}

fn emit_position(
    progress: &mpsc::UnboundedSender<Progress>,
    pass: usize,
    completed: &mut usize,
    total: usize,
) {
    let index = *completed;
    *completed += 1;
    let _ = progress.send(Progress::Position { pass, index, total });
}

fn emit_position_atomic(
    progress: &mpsc::UnboundedSender<Progress>,
    pass: usize,
    completed: &AtomicUsize,
    total: usize,
) {
    let index = completed.fetch_add(1, Ordering::Relaxed);
    let _ = progress.send(Progress::Position { pass, index, total });
}

/// Index of the first pass that still has work to do for `positions`, given what `seed` already
/// knows; `passes.len()` when every pass is covered.
///
/// A pass is covered when every position the engine would search is already analysed at least as
/// deep as the pass asks for. A closing position without lines (a checkmate or stalemate carries
/// none) is not counted: it can never be searched deeper. Passes after the first uncovered one are
/// never skipped, because a deeper pass builds on the shallower ones.
pub fn first_missing_pass(positions: &[String], passes: &[Pass], seed: &[PositionEval]) -> usize {
    let mut exact: HashMap<String, &PositionEval> = HashMap::with_capacity(seed.len());
    let mut by_key: HashMap<String, &PositionEval> = HashMap::with_capacity(seed.len());
    for eval in seed {
        let canonical = canonical_key(&eval.fen);
        let key = board::position_cache_key_from_canonical(&canonical);
        exact.insert(canonical, eval);
        by_key
            .entry(key)
            .and_modify(|existing| {
                if eval_is_better_or_equal(eval, existing) {
                    *existing = eval;
                }
            })
            .or_insert(eval);
    }
    let last = positions.len().saturating_sub(1);
    for (pass_index, pass) in passes.iter().enumerate() {
        if !matches!(
            pass.limit,
            SearchLimit::Depth(_) | SearchLimit::TimeWithMinDepth { .. }
        ) {
            return pass_index;
        }
        let covered = positions.iter().enumerate().all(|(index, fen)| {
            let canonical = canonical_key(fen);
            let matched = exact
                .get(&canonical)
                .or_else(|| by_key.get(&board::position_cache_key_from_canonical(&canonical)));
            match matched {
                Some(eval) if satisfies_limit_eval(pass.limit, eval) => true,
                Some(eval) => index == last && eval.lines.is_empty(),
                None => board::parse(&canonical)
                    .ok()
                    .is_some_and(|pos| board::is_terminal(&pos)),
            }
        });
        if !covered {
            return pass_index;
        }
    }
    passes.len()
}

/// Re-search each of `fens` at a fixed `depth`, clearing the engine's hash (`ucinewgame`) before
/// every one, so no transposition-table entry left by the passes can steer the result.
///
/// Used for the handful of positions behind grades that sit on a loss-band boundary: one cold,
/// deeper search per position settles a grade that depth-to-depth jitter could flip, without
/// paying for a deep search on every ply. `on_done` is called after each position.
pub async fn recheck_positions<E: GameEngine>(
    engine: &mut E,
    fens: &[String],
    depth: u16,
    multipv: u16,
    cancel: watch::Receiver<bool>,
    on_done: impl FnMut(usize),
) -> Result<Vec<PositionEval>> {
    recheck_positions_limit(
        engine,
        fens,
        SearchLimit::Depth(depth),
        multipv,
        cancel,
        on_done,
    )
    .await
}

/// Like [`recheck_positions`], with an explicit [`SearchLimit`] (depth or timed).
pub async fn recheck_positions_limit<E: GameEngine>(
    engine: &mut E,
    fens: &[String],
    limit: SearchLimit,
    multipv: u16,
    mut cancel: watch::Receiver<bool>,
    mut on_done: impl FnMut(usize),
) -> Result<Vec<PositionEval>> {
    let mut out = Vec::with_capacity(fens.len());
    for (index, fen) in fens.iter().enumerate() {
        if *cancel.borrow() {
            return Err(EngineError::Cancelled);
        }
        engine.new_game().await?;
        let eval = search_with_retry(engine, fen, limit, multipv, &mut cancel).await?;
        out.push(eval);
        on_done(index);
    }
    Ok(out)
}

/// Run independent cold searches on the game's existing worker budget. Refill the
/// first free slot and restore input order before handing results to the grader.
pub async fn recheck_positions_parallel<E: GameEngine + 'static>(
    engines: Vec<E>,
    fens: &[String],
    depth: u16,
    multipv: u16,
    cancel: watch::Receiver<bool>,
    on_done: impl FnMut(usize),
) -> Result<Vec<PositionEval>> {
    recheck_positions_parallel_limit(
        engines,
        fens,
        SearchLimit::Depth(depth),
        multipv,
        cancel,
        on_done,
    )
    .await
}

/// Like [`recheck_positions_parallel`], with an explicit [`SearchLimit`] (depth or timed).
pub async fn recheck_positions_parallel_limit<E: GameEngine + 'static>(
    mut engines: Vec<E>,
    fens: &[String],
    limit: SearchLimit,
    multipv: u16,
    cancel: watch::Receiver<bool>,
    mut on_done: impl FnMut(usize),
) -> Result<Vec<PositionEval>> {
    if fens.is_empty() {
        return Ok(Vec::new());
    }
    if engines.is_empty() {
        return Err(EngineError::NotFound("no recheck worker".into()));
    }
    if engines.len() == 1 {
        return recheck_positions_limit(&mut engines[0], fens, limit, multipv, cancel, on_done)
            .await;
    }

    let mut pending = fens.iter().enumerate();
    let mut running = tokio::task::JoinSet::new();
    let mut results = Vec::with_capacity(fens.len());
    let mut failure = None;
    loop {
        while failure.is_none() && !engines.is_empty() {
            let Some((index, fen)) = pending.next() else {
                break;
            };
            if *cancel.borrow() {
                failure = Some(EngineError::Cancelled);
                break;
            }
            let mut engine = engines.pop().expect("idle worker");
            let fen = fen.clone();
            let mut cancelled = cancel.clone();
            running.spawn(async move {
                engine.new_game().await?;
                let eval =
                    search_with_retry(&mut engine, &fen, limit, multipv, &mut cancelled).await?;
                Ok((engine, index, eval))
            });
        }
        // Drain in-flight searches even on failure. Dropping a live UCI read
        // could leave a late bestmove for the next borrower of that process.
        match running.join_next().await {
            None => break,
            Some(Ok(Ok((engine, index, eval)))) => {
                engines.push(engine);
                on_done(results.len());
                results.push((index, eval));
            }
            Some(err) => {
                failure.get_or_insert(match err {
                    Ok(Err(error)) => error,
                    _ => EngineError::Crashed,
                });
            }
        }
    }
    if let Some(error) = failure {
        return Err(error);
    }
    results.sort_unstable_by_key(|(index, _)| *index);
    Ok(results.into_iter().map(|(_, eval)| eval).collect())
}

/// FENs of every position of a game: index 0 = start, index i = after ply i.
pub fn game_positions(game: &Game) -> Result<Vec<String>> {
    let initial = if game.initial_fen.trim().is_empty() {
        START_FEN
    } else {
        game.initial_fen.trim()
    };
    let mut position = board::parse(initial).map_err(EngineError::InvalidPosition)?;
    let mut fens = Vec::with_capacity(game.moves.len() + 1);
    fens.push(board::to_fen(&position));
    for record in &game.moves {
        position = board::apply_uci(&position, &record.uci).map_err(|reason| {
            EngineError::InvalidPosition(format!(
                "ply {}: {reason}",
                record.ply.max(fens.len() as u16)
            ))
        })?;
        fens.push(board::to_fen(&position));
    }
    Ok(fens)
}

fn game_position_meta(game: &Game) -> Result<Vec<PositionMeta>> {
    let initial = if game.initial_fen.trim().is_empty() {
        START_FEN
    } else {
        game.initial_fen.trim()
    };
    let mut position = board::parse(initial).map_err(EngineError::InvalidPosition)?;
    let mut out = Vec::with_capacity(game.moves.len() + 1);
    let push_meta = |pos: &shakmaty::Chess, out: &mut Vec<PositionMeta>| {
        let fen = board::to_fen(pos);
        let cache_key = board::position_cache_key_from_canonical(&fen);
        let terminal = board::terminal_outcome(pos);
        let legal_moves = if terminal.is_some() {
            0
        } else {
            board::legal_move_count(pos)
        };
        out.push(PositionMeta {
            fen,
            cache_key,
            legal_moves,
            terminal,
        });
    };
    push_meta(&position, &mut out);
    for record in &game.moves {
        position = board::apply_uci(&position, &record.uci).map_err(|reason| {
            EngineError::InvalidPosition(format!(
                "ply {}: {reason}",
                record.ply.max(out.len() as u16)
            ))
        })?;
        push_meta(&position, &mut out);
    }
    Ok(out)
}

/// Resolves when `cancel` becomes `true`, or when its sender is dropped.
///
/// A dropped sender is treated as cancellation so an in-flight engine search cannot outlive the
/// caller that owned its cancel handle. Updates to `false` are ignored.
async fn wait_for_cancel(cancel: &mut watch::Receiver<bool>) {
    loop {
        if *cancel.borrow_and_update() {
            return;
        }
        if cancel.changed().await.is_err() {
            return;
        }
    }
}

fn is_cancelled(cancel: &mut watch::Receiver<bool>) -> bool {
    *cancel.borrow_and_update() || cancel.has_changed().is_err()
}

/// Analyse one position, honouring cancellation even in the middle of a search.
///
/// Only a `true` value or a dropped cancel sender triggers cancellation; changing the watch value
/// to `false` is ignored. After sending `stop`, the drain wait is bounded to
/// [`crate::process::QUIT_GRACE`]: if the engine hangs and never answers with `bestmove`, it is
/// killed and marked poisoned so subsequent calls fail and replace it.
async fn analyse_one(
    engine: &mut Engine,
    handle: &EngineHandle,
    fen: &str,
    limit: SearchLimit,
    multipv: u16,
    cancel: &mut watch::Receiver<bool>,
) -> Result<PositionEval> {
    if is_cancelled(cancel) {
        return Err(EngineError::Cancelled);
    }
    let outcome = {
        let future = engine.analyse(fen, limit, multipv);
        tokio::pin!(future);
        tokio::select! {
            result = &mut future => Some(result),
            () = wait_for_cancel(cancel) => {
                // Mid-search stop: tell the engine to stop and wait briefly for `bestmove` so
                // the stream stays in sync for the next position.
                handle.stop();
                match tokio::time::timeout(crate::process::QUIT_GRACE, &mut future).await {
                    Ok(Ok(_)) => Some(Err(EngineError::Cancelled)),
                    Ok(Err(error)) => Some(Err(error)),
                    Err(_) => None,
                }
            }
        }
    };
    match outcome {
        Some(result) => result,
        None => {
            engine.poison("engine did not answer `stop` after cancellation; it was killed");
            Err(EngineError::Cancelled)
        }
    }
}

fn canonical_key(fen: &str) -> String {
    match board::parse(fen) {
        Ok(position) => board::to_fen(&position),
        Err(_) => fen.trim().to_string(),
    }
}

/// Positions that were never analysed (no pass ran, or a cancelled run left gaps) keep their FEN
/// with no lines rather than disappearing from the array.
fn collect_evals(positions: &[String], current: &[Option<PositionEval>]) -> Vec<PositionEval> {
    current
        .iter()
        .zip(positions.iter())
        .map(|(slot, fen)| {
            slot.clone().unwrap_or_else(|| PositionEval {
                fen: fen.clone(),
                depth: 0,
                lines: Vec::new(),
                source: None,
                search_ms: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::{
        Backend, Color, DelayKind, GameId, GameResult, MoveRecord, Opening, Platform, Player,
        Source, SpeedOrigin, TimeControl,
    };

    fn game_with(moves: &[(&str, &str)], initial_fen: &str) -> Game {
        Game {
            id: GameId("test:game".into()),
            alternate_ids: Vec::new(),
            source: Source::Pgn,
            platform: Platform::Unknown,
            external_id: None,
            url: None,
            white: Player {
                name: "White".into(),
                rating: None,
                title: None,
            },
            black: Player {
                name: "Black".into(),
                rating: None,
                title: None,
            },
            user_color: Some(Color::White),
            result: GameResult::Unknown,
            termination: None,
            time_control: TimeControl {
                raw: "600+0".into(),
                initial_ms: 600_000,
                increment_ms: 0,
                delay_ms: 0,
                delay_kind: DelayKind::None,
                periods: Vec::new(),
                daily_seconds_per_move: None,
                speed: None,
                speed_origin: SpeedOrigin::Derived,
            },
            rated: Some(false),
            started_at: None,
            initial_fen: initial_fen.to_string(),
            moves: moves
                .iter()
                .enumerate()
                .map(|(index, (san, uci))| MoveRecord {
                    ply: index as u16 + 1,
                    san: (*san).to_string(),
                    uci: (*uci).to_string(),
                    fen_after: String::new(),
                    clock_ms: None,
                    think_ms: None,
                })
                .collect(),
            opening: None::<Opening>,
            origin: None,
            pgn: String::new(),
            tags: Vec::new(),
            favourite: false,
            imported_at: 0,
            updated_at: 0,
        }
    }

    fn profile() -> EngineProfile {
        EngineProfile {
            id: "stockfish".into(),
            version: "18".into(),
            weights_hash: "abc".into(),
            backend: Backend::Desktop,
            threads: 1,
            hash_mb: 16,
            skill_limit: None,
            ep_curve_version: "1".into(),
            protocol_version: 1,
        }
    }

    #[test]
    fn default_passes_are_the_documented_ladder() {
        let passes = default_passes();
        assert_eq!(passes.len(), 3);
        assert_eq!(passes[0].limit, SearchLimit::Depth(12));
        assert_eq!(passes[0].multipv, 2);
        assert_eq!(passes[1].limit, SearchLimit::Depth(18));
        assert_eq!(passes[1].multipv, 3);
        assert_eq!(passes[2].limit, SearchLimit::Depth(24));
        assert_eq!(passes[2].multipv, 3);
    }

    #[test]
    fn game_positions_starts_with_the_initial_position() {
        let game = game_with(&[], "");
        let fens = game_positions(&game).unwrap();
        assert_eq!(fens, vec![START_FEN.to_string()]);
    }

    #[test]
    fn game_positions_has_one_entry_per_ply_plus_the_start() {
        let game = game_with(
            &[
                ("e4", "e2e4"),
                ("e5", "e7e5"),
                ("Nf3", "g1f3"),
                ("Nc6", "b8c6"),
            ],
            START_FEN,
        );
        let fens = game_positions(&game).unwrap();
        assert_eq!(fens.len(), game.moves.len() + 1);
        assert_eq!(fens[0], START_FEN);
        assert!(fens[1].starts_with("rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b"));
        assert!(fens[4].starts_with("r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w"));
    }

    #[test]
    fn game_positions_honours_a_custom_initial_fen() {
        let fen = "k7/8/8/8/8/8/8/4K2R w K - 0 1";
        let game = game_with(&[("O-O", "e1g1")], fen);
        let fens = game_positions(&game).unwrap();
        assert_eq!(fens.len(), 2);
        assert_eq!(fens[0], fen);
        assert!(fens[1].starts_with("k7/8/8/8/8/8/8/5RK1"));
    }

    #[test]
    fn game_positions_rejects_an_illegal_move() {
        let game = game_with(&[("e5", "e2e5")], START_FEN);
        match game_positions(&game) {
            Err(EngineError::InvalidPosition(reason)) => assert!(reason.contains("ply 1")),
            other => panic!("expected InvalidPosition, got {other:?}"),
        }
    }

    #[test]
    fn game_positions_rejects_a_bad_initial_fen() {
        let game = game_with(&[], "obviously not a fen");
        assert!(matches!(
            game_positions(&game),
            Err(EngineError::InvalidPosition(_))
        ));
    }

    #[test]
    fn collect_evals_keeps_unanalysed_positions_in_place() {
        let positions = vec!["fen-a".to_string(), "fen-b".to_string()];
        let current = vec![
            Some(PositionEval {
                fen: "fen-a".to_string(),
                depth: 12,
                lines: Vec::new(),
                source: None,
                search_ms: None,
            }),
            None,
        ];
        let evals = collect_evals(&positions, &current);
        assert_eq!(evals.len(), 2);
        assert_eq!(evals[0].depth, 12);
        assert_eq!(evals[1].fen, "fen-b");
        assert_eq!(evals[1].depth, 0);
        assert!(evals[1].lines.is_empty());
    }

    fn eval_at(fen: &str, depth: u16, with_line: bool) -> PositionEval {
        PositionEval {
            fen: fen.to_string(),
            depth,
            lines: if with_line {
                vec![openply_core::Line {
                    uci: "e2e4".into(),
                    score: openply_core::Score::Cp(10),
                    pv: vec!["e2e4".into()],
                    depth,
                    nodes: None,
                }]
            } else {
                Vec::new()
            },
            source: None,
            search_ms: None,
        }
    }

    fn ladder() -> Vec<Pass> {
        default_passes()
    }

    fn three_positions() -> Vec<String> {
        let game = game_with(&[("e4", "e2e4"), ("e5", "e7e5")], START_FEN);
        game_positions(&game).unwrap()
    }

    struct TimeoutOnceEngine {
        calls: Vec<String>,
        new_game_calls: usize,
    }

    impl GameEngine for TimeoutOnceEngine {
        fn new_game<'a>(&'a mut self) -> SearchFuture<'a, Result<()>> {
            self.new_game_calls += 1;
            Box::pin(async { Ok(()) })
        }

        fn analyse_one<'a>(
            &'a mut self,
            fen: &'a str,
            limit: SearchLimit,
            multipv: u16,
            _cancel: &'a mut watch::Receiver<bool>,
        ) -> SearchFuture<'a, Result<PositionEval>> {
            self.calls.push(fen.to_string());
            let call = self.calls.len();
            let depth = match limit {
                SearchLimit::Depth(depth) => depth,
                _ => 0,
            };
            let eval = eval_at(fen, depth, multipv > 0);
            Box::pin(async move {
                if call == 2 {
                    Err(EngineError::Timeout(1))
                } else {
                    Ok(eval)
                }
            })
        }
    }

    #[tokio::test]
    async fn a_boundary_recheck_clears_the_hash_before_every_search() {
        let game = game_with(&[("e4", "e2e4"), ("e5", "e7e5")], START_FEN);
        let fens = game_positions(&game).unwrap()[..2].to_vec();
        let mut engine = TimeoutOnceEngine {
            calls: Vec::new(),
            new_game_calls: 0,
        };
        // Skip the engine's scripted timeout on call 2: it is exercised by the test below.
        engine.calls.push(String::new());
        engine.calls.push(String::new());
        let (_tx, cancel) = watch::channel(false);
        let mut done = Vec::new();
        let evals = recheck_positions(&mut engine, &fens, 24, 3, cancel, |i| done.push(i))
            .await
            .unwrap();
        assert_eq!(engine.new_game_calls, 2, "one ucinewgame per position");
        assert_eq!(
            evals.iter().map(|e| e.depth).collect::<Vec<_>>(),
            vec![24, 24]
        );
        assert_eq!(
            evals.iter().map(|e| e.fen.as_str()).collect::<Vec<_>>(),
            fens.iter().map(String::as_str).collect::<Vec<_>>()
        );
        assert_eq!(done, vec![0, 1]);
    }

    #[tokio::test]
    async fn a_timeout_clears_state_and_retries_only_that_position() {
        let game = game_with(&[("e4", "e2e4"), ("e5", "e7e5")], START_FEN);
        let positions = game_positions(&game).unwrap();
        let passes = [Pass {
            limit: SearchLimit::Depth(18),
            multipv: 3,
        }];
        let mut engine = TimeoutOnceEngine {
            calls: Vec::new(),
            new_game_calls: 0,
        };
        let (progress, _receiver) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let evals = analyse_game_with(
            &mut engine,
            &profile(),
            &game,
            &passes,
            &[],
            progress,
            cancel,
        )
        .await
        .expect("a fresh game state should let the timed-out position finish");
        assert_eq!(evals.positions.len(), 3);
        assert_eq!(engine.new_game_calls, 2);
        assert_eq!(
            engine.calls,
            vec![
                positions[2].clone(),
                positions[1].clone(),
                positions[1].clone(),
                positions[0].clone(),
            ]
        );
    }

    #[test]
    fn invert_child_score_flips_cp_and_adjusts_mate_distance() {
        assert_eq!(invert_child_score(Score::Cp(120)), Score::Cp(-120));
        assert_eq!(invert_child_score(Score::Cp(-45)), Score::Cp(45));
        assert_eq!(invert_child_score(Score::Mate(1)), Score::Mate(-1));
        assert_eq!(invert_child_score(Score::Mate(3)), Score::Mate(-3));
        assert_eq!(invert_child_score(Score::Mate(-1)), Score::Mate(2));
        assert_eq!(invert_child_score(Score::Mate(-2)), Score::Mate(3));
    }

    #[derive(Clone)]
    struct CountingEngine {
        calls: Arc<Mutex<Vec<String>>>,
        new_game_calls: Arc<AtomicUsize>,
        delay_ms: u64,
        score_cp: i32,
    }

    impl CountingEngine {
        fn new(delay_ms: u64, score_cp: i32) -> Self {
            CountingEngine {
                calls: Arc::new(Mutex::new(Vec::new())),
                new_game_calls: Arc::new(AtomicUsize::new(0)),
                delay_ms,
                score_cp,
            }
        }
    }

    impl GameEngine for CountingEngine {
        fn new_game<'a>(&'a mut self) -> SearchFuture<'a, Result<()>> {
            self.new_game_calls.fetch_add(1, Ordering::SeqCst);
            Box::pin(async { Ok(()) })
        }

        fn analyse_one<'a>(
            &'a mut self,
            fen: &'a str,
            limit: SearchLimit,
            multipv: u16,
            cancel: &'a mut watch::Receiver<bool>,
        ) -> SearchFuture<'a, Result<PositionEval>> {
            let fen = fen.to_string();
            let calls = Arc::clone(&self.calls);
            let delay_ms = self.delay_ms;
            let score_cp = self.score_cp;
            let depth = match limit {
                SearchLimit::Depth(d) => d,
                SearchLimit::TimeWithMinDepth { min_depth, .. } => min_depth.saturating_add(4),
                _ => 12,
            };
            Box::pin(async move {
                if delay_ms > 0 {
                    tokio::select! {
                        _ = tokio::time::sleep(std::time::Duration::from_millis(delay_ms)) => {}
                        _ = cancel.changed() => return Err(EngineError::Cancelled),
                    }
                }
                if *cancel.borrow() {
                    return Err(EngineError::Cancelled);
                }
                calls.lock().unwrap().push(fen.clone());
                let legal = board::parse(&fen)
                    .map(|pos| board::legal_move_count(&pos))
                    .unwrap_or(1);
                let count = usize::from(multipv.max(1)).min(legal.max(1));
                let lines = (0..count)
                    .map(|i| Line {
                        uci: format!("m{i}"),
                        score: Score::Cp(score_cp - i as i32 * 10),
                        pv: vec![format!("m{i}")],
                        depth,
                        nodes: None,
                    })
                    .collect();
                Ok(PositionEval {
                    fen,
                    depth,
                    lines,
                    source: Some(Backend::Desktop),
                    search_ms: match limit {
                        SearchLimit::TimeWithMinDepth { ms, .. } => Some(ms),
                        _ => None,
                    },
                })
            })
        }
    }

    #[tokio::test]
    async fn only_actual_searches_are_reported_with_mixed_profile_seeds() {
        let game = game_with(&[("e4", "e2e4"), ("e5", "e7e5")], START_FEN);
        let seed = [eval_at(START_FEN, 30, true)];
        let passes = [Pass {
            limit: SearchLimit::Depth(12),
            multipv: 1,
        }];
        for workers in [1, 2] {
            let (tx, mut rx) = mpsc::unbounded_channel();
            let (_cancel_tx, cancel) = watch::channel(false);
            let engines = (0..workers).map(|_| CountingEngine::new(0, 25)).collect();
            let result =
                analyse_game_parallel(engines, &profile(), &game, &passes, &seed, tx, cancel)
                    .await
                    .unwrap();
            assert_eq!(result.positions[0].depth, 30);
            let mut plies = Vec::new();
            while let Ok(progress) = rx.try_recv() {
                if let Progress::PassDone { searched, .. } = progress {
                    plies.extend(searched);
                }
            }
            plies.sort_unstable();
            assert_eq!(plies, [1, 2]);
        }
    }

    #[tokio::test]
    async fn forced_move_is_derived_without_an_engine_search() {
        // Black is in check from Rh1; White's king on g6 covers g7 and h7, leaving Kg8 as the
        // only legal move.
        let initial = "7k/8/6K1/8/8/8/8/7R b - - 0 1";
        let game = game_with(&[("Kg8", "h8g8")], initial);
        let pos = board::parse(initial).unwrap();
        assert_eq!(board::legal_move_count(&pos), 1);

        let mut engine = CountingEngine::new(0, 250);
        let passes = [Pass {
            limit: SearchLimit::Depth(16),
            multipv: 3,
        }];
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let evals = analyse_game_with(&mut engine, &profile(), &game, &passes, &[], tx, cancel)
            .await
            .unwrap();

        // Only position 1 (after the forced move) was searched; position 0 was derived.
        assert_eq!(engine.calls.lock().unwrap().len(), 1);
        assert_eq!(evals.positions[0].lines.len(), 1);
        assert_eq!(evals.positions[0].lines[0].uci, "h8g8");
        assert_eq!(evals.positions[0].lines[0].score, Score::Cp(-250));
        assert_eq!(evals.positions[0].depth, 17);
    }

    #[tokio::test]
    async fn repeated_positions_in_a_game_are_only_searched_once() {
        // 1. Nf3 Nf6 2. Ng1 Ng8 returns to START_FEN (different move counters, same position key).
        let game = game_with(
            &[
                ("Nf3", "g1f3"),
                ("Nf6", "g8f6"),
                ("Ng1", "f3g1"),
                ("Ng8", "f6g8"),
            ],
            START_FEN,
        );
        let mut engine = CountingEngine::new(0, 25);
        let passes = [Pass {
            limit: SearchLimit::Depth(12),
            multipv: 2,
        }];
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let evals = analyse_game_with(&mut engine, &profile(), &game, &passes, &[], tx, cancel)
            .await
            .unwrap();

        // 5 positions, but ply 0 and ply 4 are the same starting position -> only 4 searches!
        assert_eq!(evals.positions.len(), 5);
        assert_eq!(engine.calls.lock().unwrap().len(), 4);
        assert_eq!(evals.positions[0].fen, START_FEN);
        assert_eq!(
            evals.positions[0].best().unwrap().score,
            evals.positions[4].best().unwrap().score
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn parallel_analysis_splits_positions_across_workers_and_reports_all_positions() {
        let game = game_with(
            &[
                ("e4", "e2e4"),
                ("e5", "e7e5"),
                ("Nf3", "g1f3"),
                ("Nc6", "b8c6"),
                ("Bb5", "f1b5"),
                ("a6", "a7a6"),
                ("Ba4", "b5a4"),
                ("Nf6", "g8f6"),
                ("O-O", "e1g1"),
                ("Be7", "f8e7"),
            ],
            START_FEN,
        );
        let w1 = CountingEngine::new(5, 30);
        let w2 = CountingEngine::new(5, 30);
        let c1 = Arc::clone(&w1.calls);
        let c2 = Arc::clone(&w2.calls);

        let passes = [Pass {
            limit: SearchLimit::Depth(12),
            multipv: 2,
        }];
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let evals =
            analyse_game_parallel(vec![w1, w2], &profile(), &game, &passes, &[], tx, cancel)
                .await
                .unwrap();

        assert_eq!(evals.positions.len(), 11);
        let n1 = c1.lock().unwrap().len();
        let n2 = c2.lock().unwrap().len();
        assert_eq!(n1 + n2, 11);
        assert!(
            n1 > 0 && n2 > 0,
            "both workers should contribute: {n1} vs {n2}"
        );

        let mut pos_events = 0;
        let mut eval_events = 0;
        let mut pass_events = 0;
        while let Ok(msg) = rx.try_recv() {
            match msg {
                Progress::Position { .. } => pos_events += 1,
                Progress::Eval { .. } => eval_events += 1,
                Progress::PassDone { .. } => pass_events += 1,
            }
        }
        assert_eq!(pos_events, 11);
        assert_eq!(eval_events, 11);
        assert_eq!(pass_events, 1);
    }

    #[tokio::test(start_paused = true)]
    async fn cold_rechecks_refill_idle_workers_and_preserve_order() {
        let slow = CountingEngine::new(100, 10);
        let fast = CountingEngine::new(10, 20);
        let fens = three_positions();
        let (_tx, cancel) = watch::channel(false);
        let mut done = Vec::new();
        let results = recheck_positions_parallel(
            vec![fast.clone(), slow.clone()],
            &fens,
            24,
            3,
            cancel,
            |i| done.push(i),
        )
        .await
        .unwrap();
        assert_eq!(done, vec![0, 1, 2]);
        assert_eq!(slow.new_game_calls.load(Ordering::SeqCst), 1);
        assert_eq!(fast.new_game_calls.load(Ordering::SeqCst), 2);
        for (eval, fen) in results.iter().zip(&fens) {
            assert_eq!(&eval.fen, fen);
            assert_eq!(eval.depth, 24);
            assert_eq!(eval.lines.len(), 3);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn cancelling_cold_rechecks_stops_in_flight_work() {
        let engine = CountingEngine::new(100, 10);
        let (tx, cancel) = watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            tx.send(true).unwrap();
        });
        let result = recheck_positions_parallel(
            vec![engine.clone(); 2],
            &three_positions(),
            24,
            3,
            cancel,
            |_| panic!(),
        )
        .await;
        assert!(matches!(result, Err(EngineError::Cancelled)));
        assert_eq!(engine.new_game_calls.load(Ordering::SeqCst), 2);
        assert!(engine.calls.lock().unwrap().is_empty());
    }

    #[test]
    fn with_nothing_stored_the_first_pass_is_missing() {
        assert_eq!(first_missing_pass(&three_positions(), &ladder(), &[]), 0);
    }

    #[test]
    fn a_stored_fast_pass_leaves_the_deeper_passes_missing() {
        let fens = three_positions();
        let seed: Vec<PositionEval> = fens.iter().map(|f| eval_at(f, 12, true)).collect();
        assert_eq!(first_missing_pass(&fens, &ladder(), &seed), 1);
    }

    #[test]
    fn a_stored_deep_pass_leaves_only_the_maximum_pass() {
        let fens = three_positions();
        let seed: Vec<PositionEval> = fens.iter().map(|f| eval_at(f, 18, true)).collect();
        assert_eq!(first_missing_pass(&fens, &ladder(), &seed), 2);
    }

    #[test]
    fn a_fully_deep_game_has_no_missing_pass() {
        let fens = three_positions();
        let seed: Vec<PositionEval> = fens.iter().map(|f| eval_at(f, 24, true)).collect();
        assert_eq!(first_missing_pass(&fens, &ladder(), &seed), 3);
    }

    #[test]
    fn one_shallow_position_keeps_its_pass_missing() {
        let fens = three_positions();
        let mut seed: Vec<PositionEval> = fens.iter().map(|f| eval_at(f, 18, true)).collect();
        seed[1] = eval_at(&fens[1], 12, true);
        assert_eq!(first_missing_pass(&fens, &ladder(), &seed), 1);
    }

    #[test]
    fn a_terminal_last_position_without_lines_does_not_block_a_pass() {
        let fens = three_positions();
        let mut seed: Vec<PositionEval> = fens.iter().map(|f| eval_at(f, 24, true)).collect();
        seed[2] = eval_at(&fens[2], 0, false);
        assert_eq!(first_missing_pass(&fens, &ladder(), &seed), 3);
        // ... but an unanalysed middle position still does.
        let mut gap = seed.clone();
        gap[1] = eval_at(&fens[1], 0, false);
        assert_eq!(first_missing_pass(&fens, &ladder(), &gap), 0);
    }

    #[test]
    fn a_time_limited_pass_is_never_covered() {
        let fens = three_positions();
        let seed: Vec<PositionEval> = fens.iter().map(|f| eval_at(f, 40, true)).collect();
        let passes = vec![Pass {
            limit: SearchLimit::MoveTimeMs(500),
            multipv: 2,
        }];
        assert_eq!(first_missing_pass(&fens, &passes, &seed), 0);
    }

    #[test]
    fn canonical_key_tolerates_junk() {
        assert_eq!(canonical_key(START_FEN), START_FEN);
        assert_eq!(canonical_key("  "), "");
    }

    #[test]
    fn progress_variants_are_comparable() {
        let evals = GameEvals {
            game_id: GameId("g".into()),
            profile: profile(),
            positions: Vec::new(),
        };
        let a = Progress::PassDone {
            pass: 1,
            searched: Vec::new(),
            evals: evals.clone(),
        };
        assert_eq!(
            a,
            Progress::PassDone {
                pass: 1,
                searched: Vec::new(),
                evals: evals.clone()
            }
        );
        assert_ne!(
            a,
            Progress::Position {
                pass: 1,
                index: 0,
                total: 10
            }
        );
        assert_ne!(
            a,
            Progress::Eval {
                pass: 1,
                index: 0,
                eval: eval_at(START_FEN, 12, true),
            }
        );
    }

    fn twenty_move_game() -> Game {
        game_with(
            &[
                ("e4", "e2e4"),
                ("e5", "e7e5"),
                ("Nf3", "g1f3"),
                ("Nc6", "b8c6"),
                ("Bb5", "f1b5"),
                ("a6", "a7a6"),
                ("Ba4", "b5a4"),
                ("Nf6", "g8f6"),
                ("O-O", "e1g1"),
                ("Be7", "f8e7"),
                ("Re1", "f1e1"),
                ("b5", "b7b5"),
                ("Bb3", "a4b3"),
                ("d6", "d7d6"),
                ("c3", "c2c3"),
                ("O-O", "e8g8"),
                ("h3", "h2h3"),
                ("Nb8", "c6b8"),
                ("d4", "d2d4"),
                ("Nbd7", "b8d7"),
            ],
            START_FEN,
        )
    }

    #[tokio::test]
    async fn focus_first_evaluates_indices_nearest_focus_ply_before_zero() {
        let game = twenty_move_game();
        let fens = game_positions(&game).unwrap();
        let mut engine = CountingEngine::new(0, 20);
        let passes = [Pass {
            limit: SearchLimit::Depth(12),
            multipv: 2,
        }];
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);

        analyse_game_with_order(
            &mut engine,
            &profile(),
            &game,
            &passes,
            &[],
            tx,
            cancel,
            PassOrder::FocusFirst { focus_ply: 16 },
            None,
        )
        .await
        .unwrap();

        let calls = engine.calls.lock().unwrap().clone();
        let indices: Vec<usize> = calls
            .iter()
            .map(|fen| fens.iter().position(|f| f == fen).unwrap())
            .collect();
        // Outward from 16, breaking ties toward lower index: 16, 15, 17, 14, 18, 13, 19, 12, 20, 11, 10, ..., 0.
        assert_eq!(indices[0], 16);
        assert_eq!(indices[1], 15);
        assert_eq!(indices[2], 17);
        assert_eq!(indices[3], 14);
        assert_eq!(indices[4], 18);
        assert_eq!(*indices.last().unwrap(), 0);
        let pos_16 = indices.iter().position(|&i| i == 16).unwrap();
        let pos_0 = indices.iter().position(|&i| i == 0).unwrap();
        assert!(pos_16 < pos_0);

        let mut eval_indices = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let Progress::Eval { pass, index, eval } = msg {
                assert_eq!(pass, 0);
                assert_eq!(eval.fen, fens[index]);
                assert_eq!(eval.depth, 12);
                eval_indices.push(index);
            }
        }
        assert_eq!(eval_indices, indices);
    }

    #[tokio::test]
    async fn dynamic_focus_watch_redirects_mid_pass_searches() {
        let game = twenty_move_game();
        let fens = game_positions(&game).unwrap();
        let (focus_tx, focus_rx) = watch::channel(Some(16usize));

        struct RedirectingEngine {
            calls: Vec<String>,
            focus_tx: watch::Sender<Option<usize>>,
        }
        impl GameEngine for RedirectingEngine {
            fn new_game<'a>(&'a mut self) -> SearchFuture<'a, Result<()>> {
                Box::pin(async { Ok(()) })
            }
            fn analyse_one<'a>(
                &'a mut self,
                fen: &'a str,
                limit: SearchLimit,
                _multipv: u16,
                _cancel: &'a mut watch::Receiver<bool>,
            ) -> SearchFuture<'a, Result<PositionEval>> {
                self.calls.push(fen.to_string());
                if self.calls.len() == 2 {
                    let _ = self.focus_tx.send(Some(2));
                }
                let depth = match limit {
                    SearchLimit::Depth(d) => d,
                    _ => 12,
                };
                let fen = fen.to_string();
                Box::pin(async move { Ok(eval_at(&fen, depth, true)) })
            }
        }

        let mut engine = RedirectingEngine {
            calls: Vec::new(),
            focus_tx,
        };
        let passes = [
            Pass {
                limit: SearchLimit::Depth(12),
                multipv: 2,
            },
            Pass {
                limit: SearchLimit::Depth(18),
                multipv: 2,
            },
        ];
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);

        analyse_game_with_config(
            &mut engine,
            &profile(),
            &game,
            &passes,
            &[],
            tx,
            cancel,
            AnalysisOrderConfig {
                first_pass: PassOrder::FocusFirst { focus_ply: 16 },
                subsequent_passes: PassOrder::Reverse,
                focus: Some(focus_rx),
            },
        )
        .await
        .unwrap();

        let indices: Vec<usize> = engine
            .calls
            .iter()
            .map(|fen| fens.iter().position(|f| f == fen).unwrap())
            .collect();
        let total = fens.len();
        let pass0 = &indices[..total];
        let pass1 = &indices[total..];
        // First two positions start near 16 (16, 15); after call 2 redirects focus to 2,
        // the next positions jump immediately to 2, 1, 3, 0, 4, ...
        assert_eq!(&pass0[..6], &[16, 15, 2, 1, 3, 0]);
        // Pass 1 runs in Reverse regardless of the focus watch.
        assert_eq!(pass1, &(0..total).rev().collect::<Vec<_>>());
    }

    #[tokio::test]
    async fn forward_and_focus_first_defer_forced_moves_and_emit_progress_eval() {
        // Ply 0 has 1 legal move (forced Kg8), followed by Black's position 1 (and mate/normal).
        let initial = "7k/8/6K1/8/8/8/8/7R b - - 0 1";
        let game = game_with(&[("Kg8", "h8g8")], initial);
        let fens = game_positions(&game).unwrap();

        for order in [PassOrder::Forward, PassOrder::FocusFirst { focus_ply: 0 }] {
            let mut engine = CountingEngine::new(0, 250);
            let passes = [Pass {
                limit: SearchLimit::Depth(16),
                multipv: 3,
            }];
            let (tx, mut rx) = mpsc::unbounded_channel();
            let (_cancel_tx, cancel) = watch::channel(false);

            let evals = analyse_game_with_order(
                &mut engine,
                &profile(),
                &game,
                &passes,
                &[],
                tx,
                cancel,
                order,
                None,
            )
            .await
            .unwrap();

            // Even though focus was on 0 (the forced move), position 1 was searched first and
            // position 0 was derived cleanly at pass end with 0 extra engine searches!
            assert_eq!(engine.calls.lock().unwrap().as_slice(), &[fens[1].clone()]);
            assert_eq!(evals.positions[0].lines[0].uci, "h8g8");
            assert_eq!(evals.positions[0].lines[0].score, Score::Cp(-250));
            assert_eq!(evals.positions[0].depth, 17);

            let mut emitted: Vec<(usize, PositionEval)> = Vec::new();
            while let Ok(msg) = rx.try_recv() {
                if let Progress::Eval { pass, index, eval } = msg {
                    assert_eq!(pass, 0);
                    emitted.push((index, eval));
                }
            }
            assert_eq!(emitted.len(), 2);
            assert_eq!(emitted[0].0, 1);
            assert_eq!(emitted[1].0, 0);
            assert_eq!(emitted[1].1, evals.positions[0]);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn parallel_focus_first_evaluates_focus_before_far_positions_and_emits_evals() {
        let game = twenty_move_game();
        let fens = game_positions(&game).unwrap();
        let w1 = CountingEngine::new(2, 20);
        let w2 = CountingEngine::new(2, 20);
        let passes = [Pass {
            limit: SearchLimit::Depth(12),
            multipv: 2,
        }];
        let (tx, mut rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);

        let evals = analyse_game_parallel_with_order(
            vec![w1, w2],
            &profile(),
            &game,
            &passes,
            &[],
            tx,
            cancel,
            PassOrder::FocusFirst { focus_ply: 16 },
            None,
        )
        .await
        .unwrap();

        assert_eq!(evals.positions.len(), fens.len());
        let mut eval_order = Vec::new();
        while let Ok(msg) = rx.try_recv() {
            if let Progress::Eval { index, .. } = msg {
                eval_order.push(index);
            }
        }
        assert_eq!(eval_order.len(), fens.len());
        let pos_16 = eval_order.iter().position(|&i| i == 16).unwrap();
        let pos_0 = eval_order.iter().position(|&i| i == 0).unwrap();
        assert!(pos_16 < pos_0, "expected 16 before 0 in {eval_order:?}");
    }

    #[tokio::test(start_paused = true)]
    async fn analyse_one_poisons_hung_engine_after_bounded_cancel_wait() {
        let (mut engine, mut commands, _responses) = crate::process::tests::channel_engine();
        let handle = engine.handle();
        let (cancel_tx, mut cancel_rx) = watch::channel(false);

        let canceller = tokio::spawn(async move {
            // Wait until the search is in flight, then cancel while the engine ignores `stop`.
            while let Some(cmd) = commands.recv().await {
                if cmd.starts_with("go ") {
                    let _ = cancel_tx.send(true);
                    break;
                }
            }
            while commands.recv().await.is_some() {}
        });

        let start = tokio::time::Instant::now();
        let result = analyse_one(
            &mut engine,
            &handle,
            START_FEN,
            SearchLimit::Depth(20),
            1,
            &mut cancel_rx,
        )
        .await;
        assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
        assert!(
            start.elapsed() < std::time::Duration::from_secs(10),
            "cancel waited too long: {:?}",
            start.elapsed()
        );
        assert!(engine.is_poisoned());
        assert!(matches!(
            engine.new_game().await,
            Err(EngineError::Protocol(_))
        ));
        canceller.abort();
    }

    #[tokio::test]
    async fn analyse_one_ignores_false_watch_update_and_cancels_on_dropped_sender() {
        let (mut engine, mut commands, responses) = crate::process::tests::channel_engine();
        let handle = engine.handle();
        let (cancel_tx, mut cancel_rx) = watch::channel(false);

        let script = tokio::spawn(async move {
            while let Some(cmd) = commands.recv().await {
                if cmd.starts_with("go ") {
                    break;
                }
            }
            // Sending `false` must not cancel the running search.
            cancel_tx.send(false).unwrap();
            tokio::task::yield_now().await;
            let crate::uci::EngineMessage::Info(info) =
                crate::uci::parse_line("info depth 10 score cp 15 pv e2e4")
            else {
                unreachable!()
            };
            responses
                .send(crate::uci::EngineMessage::Info(info))
                .unwrap();
            responses
                .send(crate::uci::EngineMessage::BestMove {
                    uci: "e2e4".into(),
                    ponder: None,
                })
                .unwrap();

            // Second search: drop the cancel sender mid-search; must cancel and drain cleanly.
            while let Some(cmd) = commands.recv().await {
                if cmd.starts_with("go ") {
                    break;
                }
            }
            drop(cancel_tx);
            while let Some(cmd) = commands.recv().await {
                if cmd == "stop" {
                    responses
                        .send(crate::uci::EngineMessage::BestMove {
                            uci: "e2e4".into(),
                            ponder: None,
                        })
                        .unwrap();
                    break;
                }
            }
        });

        let eval = analyse_one(
            &mut engine,
            &handle,
            START_FEN,
            SearchLimit::Depth(10),
            1,
            &mut cancel_rx,
        )
        .await
        .expect("sending false must not cancel");
        assert_eq!(eval.depth, 10);

        let cancelled = analyse_one(
            &mut engine,
            &handle,
            START_FEN,
            SearchLimit::Depth(20),
            1,
            &mut cancel_rx,
        )
        .await;
        assert!(
            matches!(cancelled, Err(EngineError::Cancelled)),
            "{cancelled:?}"
        );
        assert!(!engine.is_poisoned());
        script.await.unwrap();
    }

    #[tokio::test]
    async fn parallel_start_failure_drains_other_workers_before_returning() {
        struct LeasedStartWorker {
            active: Arc<AtomicUsize>,
            fail: bool,
            delay: std::time::Duration,
        }
        impl Drop for LeasedStartWorker {
            fn drop(&mut self) {
                self.active.fetch_sub(1, Ordering::SeqCst);
            }
        }
        impl GameEngine for LeasedStartWorker {
            fn new_game<'a>(&'a mut self) -> SearchFuture<'a, Result<()>> {
                let fail = self.fail;
                let delay = self.delay;
                Box::pin(async move {
                    if !delay.is_zero() {
                        tokio::time::sleep(delay).await;
                    }
                    if fail {
                        Err(EngineError::Crashed)
                    } else {
                        Ok(())
                    }
                })
            }

            fn analyse_one<'a>(
                &'a mut self,
                _fen: &'a str,
                _limit: SearchLimit,
                _multipv: u16,
                _cancel: &'a mut watch::Receiver<bool>,
            ) -> SearchFuture<'a, Result<PositionEval>> {
                Box::pin(async { unreachable!("never reached after start failure") })
            }
        }

        let active = Arc::new(AtomicUsize::new(2));
        let workers = vec![
            LeasedStartWorker {
                active: Arc::clone(&active),
                fail: true,
                delay: std::time::Duration::ZERO,
            },
            LeasedStartWorker {
                active: Arc::clone(&active),
                fail: false,
                delay: std::time::Duration::from_millis(40),
            },
        ];

        let game = game_with(&[("e4", "e2e4")], START_FEN);
        let passes = [Pass {
            limit: SearchLimit::Depth(8),
            multipv: 1,
        }];
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);

        let err = analyse_game_parallel(workers, &profile(), &game, &passes, &[], tx, cancel)
            .await
            .unwrap_err();
        assert!(matches!(err, EngineError::Crashed), "{err:?}");
        assert_eq!(
            active.load(Ordering::SeqCst),
            0,
            "sibling worker task stayed detached and held its lease"
        );
    }

    #[tokio::test]
    async fn timed_mode_second_run_does_no_search_and_longer_rung_searches() {
        let game = game_with(&[("e4", "e2e4"), ("e5", "e7e5")], START_FEN);
        let fens = game_positions(&game).unwrap();
        let fast = Pass {
            limit: SearchLimit::TimeWithMinDepth {
                ms: 500,
                min_depth: 12,
            },
            multipv: 2,
        };
        let deep = Pass {
            limit: SearchLimit::TimeWithMinDepth {
                ms: 2_000,
                min_depth: 12,
            },
            multipv: 3,
        };

        // First run at fast (500 ms).
        let mut engine = CountingEngine::new(0, 20);
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let first = analyse_game_with(
            &mut engine,
            &profile(),
            &game,
            std::slice::from_ref(&fast),
            &[],
            tx,
            cancel,
        )
        .await
        .unwrap();
        assert_eq!(engine.calls.lock().unwrap().len(), 3);
        assert!(first.positions.iter().all(|p| p.search_ms == Some(500)));

        // Second run at the same target: `first_missing_pass` reports all covered, and running
        // `analyse_game_with` searches zero positions.
        assert_eq!(
            first_missing_pass(&fens, std::slice::from_ref(&fast), &first.positions),
            1
        );
        let mut second_engine = CountingEngine::new(0, 20);
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        analyse_game_with(
            &mut second_engine,
            &profile(),
            &game,
            std::slice::from_ref(&fast),
            &first.positions,
            tx,
            cancel,
        )
        .await
        .unwrap();
        assert_eq!(second_engine.calls.lock().unwrap().len(), 0);

        // Deepening to a longer rung (2000 ms) skips fast (pass 0) and searches deep (pass 1).
        let ladder = [fast, deep];
        assert_eq!(first_missing_pass(&fens, &ladder, &first.positions), 1);
        let mut deeper_engine = CountingEngine::new(0, 20);
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let deepened = analyse_game_with(
            &mut deeper_engine,
            &profile(),
            &game,
            &ladder[1..],
            &first.positions,
            tx,
            cancel,
        )
        .await
        .unwrap();
        assert_eq!(deeper_engine.calls.lock().unwrap().len(), 3);
        assert!(
            deepened
                .positions
                .iter()
                .all(|p| p.search_ms == Some(2_000))
        );
        assert_eq!(first_missing_pass(&fens, &ladder, &deepened.positions), 2);
    }

    #[tokio::test]
    async fn timed_mode_derives_forced_moves_and_reuses_duplicates_and_deep_seeds() {
        // Position with a forced recapture (only one legal move for White: Kxg1) followed by
        // a normal position.
        let forced_fen = "7k/8/8/8/8/8/4r3/6qK w - - 0 1";
        let game = game_with(&[("Kxg1", "h1g1"), ("Kg7", "h8g7")], forced_fen);
        let pass = Pass {
            limit: SearchLimit::TimeWithMinDepth {
                ms: 1_000,
                min_depth: 12,
            },
            multipv: 2,
        };
        let mut engine = CountingEngine::new(0, 20);
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let evals = analyse_game_with(
            &mut engine,
            &profile(),
            &game,
            std::slice::from_ref(&pass),
            &[],
            tx,
            cancel,
        )
        .await
        .unwrap();
        // Ply 0 (forced Kxa1) must be derived from ply 1, not searched!
        let searched_fens = engine.calls.lock().unwrap().clone();
        assert!(!searched_fens.contains(&forced_fen.to_string()));
        assert_eq!(evals.positions[0].search_ms, Some(1_000));
        assert_eq!(evals.positions[0].depth, evals.positions[1].depth + 1);

        // Mode switch: a depth-24 seed preserved when a shorter timed search returns depth 16,
        // and a depth-35 cloud seed is skipped outright in Time mode.
        let normal_game = game_with(&[("e4", "e2e4")], START_FEN);
        let fens = game_positions(&normal_game).unwrap();
        let mut seed_d24 = eval_at(&fens[1], 24, true);
        seed_d24.lines.push(openply_core::Line {
            uci: "e7e5".into(),
            score: openply_core::Score::Cp(5),
            pv: vec!["e7e5".into()],
            depth: 24,
            nodes: None,
        });
        let seed = vec![
            eval_at(&fens[0], 35, true), // deeper than TIMED_SUFFICIENT_DEPTH -> skipped
            seed_d24, // depth-mode 24 (multipv 2) -> searched, depth 24 preserved
        ];
        let mut engine = CountingEngine::new(0, 20);
        let (tx, _rx) = mpsc::unbounded_channel();
        let (_cancel_tx, cancel) = watch::channel(false);
        let switched = analyse_game_with(
            &mut engine,
            &profile(),
            &normal_game,
            std::slice::from_ref(&pass),
            &seed,
            tx,
            cancel,
        )
        .await
        .unwrap();
        assert_eq!(engine.calls.lock().unwrap().as_slice(), &[fens[1].clone()]);
        assert_eq!(switched.positions[0].depth, 35);
        assert_eq!(switched.positions[1].depth, 24);
        assert_eq!(switched.positions[1].search_ms, Some(1_000));
        // Now both positions satisfy the 1000 ms timed pass.
        assert_eq!(
            first_missing_pass(&fens, std::slice::from_ref(&pass), &switched.positions),
            1
        );
    }
}
