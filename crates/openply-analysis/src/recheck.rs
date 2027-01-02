//! Which positions get one more, deeper search because a grade sits on a cutoff.

use openply_core::{GameAnalysis, GameEvals, PositionEval};

/// How much deeper than the run's last pass a boundary re-check searches. Ours: six plies is a
/// clearly deeper look (12 -> 18 is the ladder's own step) at a cost only the few boundary
/// positions pay.
pub const BOUNDARY_RECHECK_EXTRA_DEPTH: u16 = 6;

/// Check both sides of borderline grades. Interactive deeper reviews also
/// verify the largest turning point, adding at most two nonterminal searches.
pub fn recheck_indices(
    analysis: &GameAnalysis,
    evals: &GameEvals,
    depth: u16,
    check_turning_point: bool,
) -> Vec<usize> {
    recheck_indices_where(analysis, evals, check_turning_point, |eval| {
        eval.depth < depth
    })
}

/// Like [`recheck_indices`], selecting positions for which `needs_recheck` returns `true`
/// (used by both depth-limited and time-limited boundary rechecks).
pub fn recheck_indices_where(
    analysis: &GameAnalysis,
    evals: &GameEvals,
    check_turning_point: bool,
    needs_recheck: impl Fn(&PositionEval) -> bool,
) -> Vec<usize> {
    let turning_point = if check_turning_point {
        analysis
            .plies
            .iter()
            .filter(|ply| ply.turning_point)
            .max_by(|a, b| a.ep_loss.total_cmp(&b.ep_loss))
    } else {
        None
    };
    let mut out = std::collections::BTreeSet::new();
    for ply in analysis
        .plies
        .iter()
        .filter(|ply| ply.boundary.is_some())
        .chain(turning_point)
    {
        let ply = usize::from(ply.ply);
        for index in [ply.saturating_sub(1), ply] {
            if let Some(eval) = evals.positions.get(index)
                && !eval.lines.is_empty()
                && needs_recheck(eval)
            {
                out.insert(index);
            }
        }
    }
    out.into_iter().collect()
}
