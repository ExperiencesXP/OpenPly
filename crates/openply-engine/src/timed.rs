//! Helpers for time-per-position analysis with a minimum depth (`SearchLimit::TimeWithMinDepth`):
//! safety ceilings, completion predicates, non-downgrading evaluation merges and bounded boundary
//! re-check limits.

use std::time::Duration;

use openply_core::{Line, PositionEval, TIMED_SUFFICIENT_DEPTH};

use crate::process::SearchLimit;

/// Depth at which an `infinite` search has effectively exhausted the tree (Stockfish's `MAX_PLY`
/// is 245, where it sits idle waiting for `stop` on forced mates and trivial endgames).
pub(crate) const EXHAUSTED_DEPTH: u16 = 200;

/// Extra plies added by a depth-mode boundary recheck (mirrors
/// `openply_analysis::recheck::BOUNDARY_RECHECK_EXTRA_DEPTH`).
const RECHECK_EXTRA_DEPTH: u16 = 6;
/// Minimum time budget (ms) for a timed boundary recheck.
const RECHECK_MIN_MS: u64 = 1_000;
/// Hard upper bound (ms) on one timed boundary recheck position so borderline grades stay bounded.
const RECHECK_MAX_MS: u64 = 15_000;
/// Extra minimum-depth bump on timed boundary rechecks, capped so a recheck never stalls.
const RECHECK_MIN_DEPTH_CAP: u16 = 20;

/// Hard safety ceiling for a timed search with a minimum depth. A position that cannot reach its
/// minimum depth before this ceiling still finishes with its best completed result instead of
/// failing the game.
pub fn time_ceiling(ms: u64) -> Duration {
    let scaled = ms.saturating_mul(6).clamp(30_000, 120_000);
    Duration::from_millis(scaled.max(ms.saturating_add(10_000)))
}

/// True when every requested MultiPV slot up to `needed` has a final line at least `min_depth`
/// plies deep.
pub(crate) fn all_lines_at_depth(best: &[Option<Line>], needed: usize, min_depth: u16) -> bool {
    let count = needed.max(1).min(best.len());
    count > 0
        && best
            .iter()
            .take(count)
            .all(|slot| slot.as_ref().is_some_and(|line| line.depth >= min_depth))
}

/// True when `eval` already satisfies `limit` for a position with `legal_moves` legal moves.
///
/// When `check_multipv` is true (cache hits and transposition reuse), `eval` must also carry at
/// least `multipv.min(legal_moves)` lines.
pub fn satisfies_limit(
    limit: SearchLimit,
    eval: &PositionEval,
    legal_moves: usize,
    multipv: u16,
    check_multipv: bool,
) -> bool {
    if legal_moves == 0 {
        return true;
    }
    if eval.lines.is_empty() {
        return false;
    }
    if check_multipv {
        let needed = usize::from(multipv.max(1)).min(legal_moves);
        if eval.lines.len() < needed {
            return false;
        }
    }
    match limit {
        SearchLimit::Depth(target_depth) => eval.depth >= target_depth,
        SearchLimit::TimeWithMinDepth { ms, min_depth } => {
            if eval.depth >= TIMED_SUFFICIENT_DEPTH.max(min_depth) {
                return true;
            }
            let ceiling_ms = time_ceiling(ms).as_millis().min(u128::from(u64::MAX)) as u64;
            if ms == 0 {
                return eval.depth >= min_depth
                    || eval.search_ms.is_some_and(|spent| spent >= ceiling_ms);
            }
            let Some(spent) = eval.search_ms else {
                return false;
            };
            if spent >= ms && eval.depth >= min_depth {
                return true;
            }
            spent >= ceiling_ms
        }
        SearchLimit::MoveTimeMs(_) | SearchLimit::Nodes(_) => false,
    }
}

/// Like [`satisfies_limit`], when `legal_moves` is not known (e.g. from a FEN-only check):
/// non-empty lines are required for non-terminal positions.
pub fn satisfies_limit_eval(limit: SearchLimit, eval: &PositionEval) -> bool {
    if eval.lines.is_empty() {
        return false;
    }
    satisfies_limit(limit, eval, usize::MAX, 1, false)
}

/// Minimum depth advantage (in plies) a narrower incoming evaluation must have before it may
/// replace a wider existing evaluation that already carries more MultiPV lines.
const NARROWER_REPLACE_MIN_DEPTH_GAIN: u16 = 4;

/// Combine a newly computed evaluation with an existing one for the same position without
/// downgrading depth or losing MultiPV lines that an earlier pass already computed (unless the new
/// result is clearly deeper). Preserves the maximum recorded `search_ms` so repeated requests
/// recognise the position as covered.
pub fn merge_eval_preserving_depth(
    existing: Option<&PositionEval>,
    mut incoming: PositionEval,
    needed_lines: usize,
) -> PositionEval {
    let Some(prev) = existing else {
        return incoming;
    };
    let merged_ms = match (prev.search_ms, incoming.search_ms) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    };
    if prev.lines.is_empty() {
        incoming.search_ms = merged_ms;
        return incoming;
    }
    if incoming.lines.is_empty() {
        let mut kept = prev.clone();
        kept.fen = incoming.fen;
        kept.search_ms = merged_ms;
        return kept;
    }
    let prev_wide_enough =
        prev.lines.len() >= needed_lines.max(1) || prev.lines.len() >= incoming.lines.len();
    let loses_lines = prev.lines.len() > incoming.lines.len();
    let clearly_deeper =
        incoming.depth >= prev.depth.saturating_add(NARROWER_REPLACE_MIN_DEPTH_GAIN);
    if (prev.depth > incoming.depth && prev_wide_enough) || (loses_lines && !clearly_deeper) {
        let mut kept = prev.clone();
        kept.fen = incoming.fen;
        kept.search_ms = merged_ms;
        return kept;
    }
    incoming.search_ms = merged_ms;
    incoming
}

/// [`merge_eval_preserving_depth`] for a position just searched to `limit`. Keeping wider lines must
/// not leave the position short of the limit, or every later request would search it again.
pub(crate) fn merge_search_result(
    existing: Option<&PositionEval>,
    mut incoming: PositionEval,
    limit: SearchLimit,
    multipv: u16,
    legal_moves: usize,
) -> PositionEval {
    let needed = usize::from(multipv.max(1)).min(legal_moves.max(1));
    let merged = merge_eval_preserving_depth(existing, incoming.clone(), needed);
    let done = |eval: &PositionEval| satisfies_limit(limit, eval, legal_moves, multipv, false);
    if !done(&merged) && done(&incoming) {
        incoming.search_ms = merged.search_ms;
        return incoming;
    }
    merged
}

/// True when `candidate` is at least as good as `existing` for in-game transposition reuse.
pub(crate) fn eval_is_better_or_equal(candidate: &PositionEval, existing: &PositionEval) -> bool {
    if candidate.depth != existing.depth {
        return candidate.depth > existing.depth;
    }
    let cand_ms = candidate.search_ms.unwrap_or(0);
    let exist_ms = existing.search_ms.unwrap_or(0);
    if cand_ms != exist_ms {
        return cand_ms > exist_ms;
    }
    candidate.lines.len() >= existing.lines.len()
}

/// Compute the deeper search limit for a post-pass boundary recheck, respecting both Depth and
/// Time modes with a sensible bound.
pub fn boundary_recheck_limit(last_limit: SearchLimit) -> Option<SearchLimit> {
    match last_limit {
        SearchLimit::Depth(depth) if depth > 0 => Some(SearchLimit::Depth(
            depth.saturating_add(RECHECK_EXTRA_DEPTH),
        )),
        SearchLimit::TimeWithMinDepth { ms, min_depth } => {
            let recheck_ms = ms.saturating_mul(2).clamp(RECHECK_MIN_MS, RECHECK_MAX_MS);
            let recheck_min_depth = min_depth.saturating_add(2).min(RECHECK_MIN_DEPTH_CAP);
            Some(SearchLimit::TimeWithMinDepth {
                ms: recheck_ms,
                min_depth: recheck_min_depth,
            })
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::{Backend, Score};

    fn eval(depth: u16, lines_count: usize, search_ms: Option<u64>) -> PositionEval {
        let lines = (0..lines_count)
            .map(|i| Line {
                uci: format!("e2e{}", 4 - (i % 2)),
                score: Score::Cp(10),
                pv: vec!["e2e4".into()],
                depth,
                nodes: None,
            })
            .collect();
        PositionEval {
            fen: openply_core::START_FEN.into(),
            depth,
            lines,
            source: Some(Backend::Desktop),
            search_ms,
        }
    }

    #[test]
    fn satisfies_limit_respects_time_min_depth_ceiling_and_sufficient_depth() {
        let limit = SearchLimit::TimeWithMinDepth {
            ms: 2_000,
            min_depth: 12,
        };
        // Depth-only eval below sufficient depth is not satisfied in Time mode.
        assert!(!satisfies_limit(limit, &eval(18, 3, None), 20, 3, true));
        // Timed eval below requested ms is not satisfied.
        assert!(!satisfies_limit(
            limit,
            &eval(18, 3, Some(500)),
            20,
            3,
            true
        ));
        // Timed eval meeting both ms and min_depth is satisfied.
        assert!(satisfies_limit(
            limit,
            &eval(15, 3, Some(2_000)),
            20,
            3,
            true
        ));
        // Timed eval below min_depth and below ceiling is not satisfied.
        assert!(!satisfies_limit(
            limit,
            &eval(10, 3, Some(2_000)),
            20,
            3,
            true
        ));
        // Timed eval that already hit the ceiling is recognised as covered.
        let ceiling_ms = time_ceiling(2_000).as_millis() as u64;
        assert!(satisfies_limit(
            limit,
            &eval(10, 3, Some(ceiling_ms)),
            20,
            3,
            true
        ));
        // Cloud or endgame eval already deeper than useful satisfies Time mode even without search_ms.
        assert!(satisfies_limit(limit, &eval(30, 3, None), 20, 3, true));
        assert!(satisfies_limit(limit, &eval(35, 3, Some(500)), 20, 3, true));
        // MultiPV width is still enforced when requested.
        assert!(!satisfies_limit(
            limit,
            &eval(15, 1, Some(2_000)),
            20,
            3,
            true
        ));
        assert!(satisfies_limit(
            limit,
            &eval(15, 1, Some(2_000)),
            1,
            3,
            true
        ));
    }

    #[test]
    fn satisfies_limit_handles_zero_ms_bounded_depth_passes() {
        let bounded_depth = SearchLimit::TimeWithMinDepth {
            ms: 0,
            min_depth: 16,
        };
        assert!(!satisfies_limit(
            bounded_depth,
            &eval(14, 3, None),
            20,
            3,
            true
        ));
        assert!(satisfies_limit(
            bounded_depth,
            &eval(16, 3, None),
            20,
            3,
            true
        ));
        let ceiling_ms = time_ceiling(0).as_millis() as u64;
        assert!(satisfies_limit(
            bounded_depth,
            &eval(14, 3, Some(ceiling_ms)),
            20,
            3,
            true
        ));
        // A regular timed search shorter than the ceiling does not prematurely satisfy a deeper
        // bounded depth pass.
        assert!(!satisfies_limit(
            bounded_depth,
            &eval(14, 3, Some(8_000)),
            20,
            3,
            true
        ));
    }

    #[test]
    fn keeping_wider_lines_never_leaves_a_searched_position_short_of_its_limit() {
        let wide = eval(16, 3, None);
        let depth = SearchLimit::Depth(18);
        let merged = merge_search_result(Some(&wide), eval(18, 2, None), depth, 2, 20);
        assert_eq!((merged.depth, merged.lines.len()), (18, 2));

        let timed = SearchLimit::TimeWithMinDepth {
            ms: 500,
            min_depth: 12,
        };
        let merged = merge_search_result(Some(&wide), eval(18, 2, Some(500)), timed, 2, 20);
        assert_eq!((merged.depth, merged.lines.len()), (16, 3), "still covered");
        assert_eq!(merged.search_ms, Some(500));
    }

    #[test]
    fn merge_eval_preserving_depth_never_downgrades_or_drops_lines_casually() {
        let existing = eval(24, 3, None);
        let shallower_timed = eval(18, 3, Some(500));
        let merged = merge_eval_preserving_depth(Some(&existing), shallower_timed, 3);
        assert_eq!(merged.depth, 24);
        assert_eq!(merged.lines.len(), 3);
        assert_eq!(merged.search_ms, Some(500));

        // Dropping from 3 lines to 2 at equal or marginally higher depth must keep the 3 lines.
        let narrower_equal = eval(24, 2, Some(1_000));
        let kept_equal = merge_eval_preserving_depth(Some(&merged), narrower_equal, 2);
        assert_eq!(kept_equal.lines.len(), 3);
        assert_eq!(kept_equal.depth, 24);
        assert_eq!(kept_equal.search_ms, Some(1_000));

        let narrower_slightly_deeper = eval(26, 2, Some(2_000));
        let kept_slight = merge_eval_preserving_depth(Some(&merged), narrower_slightly_deeper, 2);
        assert_eq!(kept_slight.lines.len(), 3);
        assert_eq!(kept_slight.depth, 24);
        assert_eq!(kept_slight.search_ms, Some(2_000));

        // A clearly deeper result (+4 plies) is allowed to replace, as is an equally wide deeper
        // result.
        let clearly_deeper_narrow = eval(28, 2, Some(4_000));
        let upgraded_narrow = merge_eval_preserving_depth(Some(&merged), clearly_deeper_narrow, 2);
        assert_eq!(upgraded_narrow.depth, 28);
        assert_eq!(upgraded_narrow.lines.len(), 2);

        let deeper_timed = eval(26, 3, Some(8_000));
        let upgraded = merge_eval_preserving_depth(Some(&merged), deeper_timed, 3);
        assert_eq!(upgraded.depth, 26);
        assert_eq!(upgraded.lines.len(), 3);
        assert_eq!(upgraded.search_ms, Some(8_000));
    }

    #[test]
    fn boundary_recheck_limit_bounds_time_mode() {
        assert_eq!(
            boundary_recheck_limit(SearchLimit::Depth(18)),
            Some(SearchLimit::Depth(24))
        );
        assert_eq!(
            boundary_recheck_limit(SearchLimit::TimeWithMinDepth {
                ms: 500,
                min_depth: 12
            }),
            Some(SearchLimit::TimeWithMinDepth {
                ms: 1_000,
                min_depth: 14
            })
        );
        assert_eq!(
            boundary_recheck_limit(SearchLimit::TimeWithMinDepth {
                ms: 8_000,
                min_depth: 12
            }),
            Some(SearchLimit::TimeWithMinDepth {
                ms: 15_000,
                min_depth: 14
            })
        );
    }
}
