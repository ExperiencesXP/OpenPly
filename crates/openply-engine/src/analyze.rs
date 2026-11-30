//! Whole-game analysis in progressive passes. A pass analyses every position of the game
//! (start position plus the position after each ply) and yields a complete `GameEvals`, so the
//! caller can grade and show a full review after the fast pass and refine after each deeper one.

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;

use openply_core::{EngineProfile, Game, GameEvals, PositionEval, START_FEN};
use tokio::sync::{mpsc, watch};

use crate::EngineError;
use crate::Result;
use crate::board;
use crate::process::{Engine, EngineHandle, SearchLimit};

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

#[derive(Debug, Clone, PartialEq)]
pub enum Progress {
    /// Position `index` of `total` finished in pass `pass`.
    Position {
        pass: usize,
        index: usize,
        total: usize,
    },
    /// A pass completed; the evals are complete at this pass's depth.
    PassDone { pass: usize, evals: GameEvals },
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
    let positions = game_positions(game)?;
    let total = positions.len();

    // `ucinewgame` once per game, before the first position of the first pass.
    engine.new_game().await?;

    let mut cancel = cancel;

    // Working evals: seeded where the store already knows the position at some depth.
    let mut current: Vec<Option<PositionEval>> = vec![None; total];
    let mut seeds: HashMap<String, &PositionEval> = HashMap::new();
    for eval in seed {
        seeds.insert(canonical_key(&eval.fen), eval);
    }
    for (index, fen) in positions.iter().enumerate() {
        if let Some(eval) = seeds.get(&canonical_key(fen)) {
            current[index] = Some((*eval).clone());
        }
    }

    for (pass_index, pass) in passes.iter().enumerate() {
        for index in 0..total {
            if *cancel.borrow() {
                return Err(EngineError::Cancelled);
            }
            let already_deep_enough = match (pass.limit, current[index].as_ref()) {
                (SearchLimit::Depth(limit), Some(existing)) => existing.depth >= limit,
                _ => false,
            };
            if !already_deep_enough {
                // A depth search can occasionally stop making progress in a poisoned engine game
                // state. The per-position timeout has already stopped and drained that search, so
                // clear the state and retry only this position once. Completed positions and seeds
                // stay intact; a second timeout is returned to the caller.
                let mut retried_timeout = false;
                let eval = loop {
                    let result = engine
                        .analyse_one(&positions[index], pass.limit, pass.multipv, &mut cancel)
                        .await;
                    match result {
                        Err(EngineError::Timeout(_)) if !retried_timeout => {
                            engine.new_game().await?;
                            retried_timeout = true;
                        }
                        result => break result?,
                    }
                };
                current[index] = Some(eval);
            }
            let _ = progress.send(Progress::Position {
                pass: pass_index,
                index,
                total,
            });
        }

        let evals = collect_evals(&positions, &current);
        let game_evals = GameEvals {
            game_id: game.id.clone(),
            profile: profile.clone(),
            positions: evals,
        };
        let _ = progress.send(Progress::PassDone {
            pass: pass_index,
            evals: game_evals.clone(),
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

/// Index of the first pass that still has work to do for `positions`, given what `seed` already
/// knows; `passes.len()` when every pass is covered.
///
/// A pass is covered when every position the engine would search is already analysed at least as
/// deep as the pass asks for. A closing position without lines (a checkmate or stalemate carries
/// none) is not counted: it can never be searched deeper. Passes after the first uncovered one are
/// never skipped, because a deeper pass builds on the shallower ones.
pub fn first_missing_pass(positions: &[String], passes: &[Pass], seed: &[PositionEval]) -> usize {
    let mut known: HashMap<String, &PositionEval> = HashMap::new();
    for eval in seed {
        known.insert(canonical_key(&eval.fen), eval);
    }
    let last = positions.len().saturating_sub(1);
    for (pass_index, pass) in passes.iter().enumerate() {
        let SearchLimit::Depth(limit) = pass.limit else {
            return pass_index;
        };
        let covered =
            positions
                .iter()
                .enumerate()
                .all(|(index, fen)| match known.get(&canonical_key(fen)) {
                    Some(eval) if eval.depth >= limit => true,
                    Some(eval) => index == last && eval.lines.is_empty(),
                    None => false,
                });
        if !covered {
            return pass_index;
        }
    }
    passes.len()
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

/// Analyse one position, honouring cancellation even in the middle of a search.
async fn analyse_one(
    engine: &mut Engine,
    handle: &EngineHandle,
    fen: &str,
    limit: SearchLimit,
    multipv: u16,
    cancel: &mut watch::Receiver<bool>,
) -> Result<PositionEval> {
    let future = engine.analyse(fen, limit, multipv);
    tokio::pin!(future);
    tokio::select! {
        result = &mut future => result,
        _ = cancel.changed() => {
            // Mid-search stop: the engine is told to stop and the search is drained, so the
            // stream stays in sync for the next position.
            handle.stop();
            match future.await {
                Ok(_) => Err(EngineError::Cancelled),
                Err(error) => Err(error),
            }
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
                positions[0].clone(),
                positions[1].clone(),
                positions[1].clone(),
                positions[2].clone(),
            ]
        );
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
            evals: evals.clone(),
        };
        assert_eq!(
            a,
            Progress::PassDone {
                pass: 1,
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
    }
}
