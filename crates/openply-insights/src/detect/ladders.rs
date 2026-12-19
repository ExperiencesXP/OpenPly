//! Conversion Ladders: win rates from `+3 / +5 / +8` pawns ahead and save rates from
//! `-3 / -5 / -8` pawns behind, paired with clickable "boards behind these numbers".

use crate::model::*;

/// Pawn thresholds for the ahead and behind ladders.
pub const AHEAD_RUNGS: [i8; 3] = [3, 5, 8];
pub const BEHIND_RUNGS: [i8; 3] = [-3, -5, -8];
const MAX_EXAMPLES_PER_RUNG: usize = 6;

/// Lichess logistic multiplier (`WinPercent.scala`), inverted when `cp_after` is absent.
const WIN_CHANCE_MULTIPLIER: f64 = 0.003_682_08;

/// Convert a ply's evaluation into centipawns from the owner's point of view.
pub fn ply_cp(p: &PlyFacts) -> i32 {
    if let Some(cp) = p.cp_after {
        return cp;
    }
    ep_to_cp(p.ep_after)
}

/// Invert Lichess's expected-points curve (`0..1 -> -1000..+1000 cp`).
pub fn ep_to_cp(ep: f64) -> i32 {
    let clamped = ep.clamp(0.0246, 0.9754);
    let odds = clamped / (1.0 - clamped);
    (odds.ln() / WIN_CHANCE_MULTIPLIER)
        .round()
        .clamp(-1000.0, 1000.0) as i32
}

struct Hit<'a> {
    game: &'a GameFacts,
    outcome: Outcome,
    /// Ply to open in Review: for thrown winning games, the worst drop ply after reaching the
    /// advantage; otherwise the first ply reaching the threshold.
    key_ply: &'a PlyFacts,
    /// Priority score (higher = shown earlier in "boards behind these numbers").
    priority: f64,
}

fn build_rung(games: &[GameFacts], pawns: i8) -> ConversionLadderRung {
    let ahead = pawns > 0;
    let threshold_cp = i32::from(pawns) * 100;
    let mut hits: Vec<Hit<'_>> = Vec::new();
    let (mut wins, mut draws, mut losses) = (0u32, 0u32, 0u32);

    for g in games {
        let (Some(a), Some(outcome)) = (&g.analysis, g.outcome) else {
            continue;
        };
        let reach_idx = a.plies.iter().position(|p| {
            let cp = ply_cp(p);
            if ahead {
                cp >= threshold_cp
            } else {
                cp <= threshold_cp
            }
        });
        let Some(idx) = reach_idx else { continue };

        match outcome {
            Outcome::Win => wins += 1,
            Outcome::Draw => draws += 1,
            Outcome::Loss => losses += 1,
        }

        // For thrown advantages (loss or draw after being ahead), point directly to the biggest
        // drop move on or after reaching the threshold so the user lands on the turning board.
        let key_ply = if ahead && outcome != Outcome::Win {
            a.plies[idx..]
                .iter()
                .max_by(|x, y| x.ep_loss.total_cmp(&y.ep_loss))
                .unwrap_or(&a.plies[idx])
        } else {
            &a.plies[idx]
        };

        let priority = if ahead {
            match outcome {
                Outcome::Loss => 3.0 + key_ply.ep_loss,
                Outcome::Draw => 2.0 + key_ply.ep_loss,
                Outcome::Win => 1.0,
            }
        } else {
            match outcome {
                Outcome::Win => 3.0,
                Outcome::Draw => 2.0,
                Outcome::Loss => 1.0,
            }
        };

        hits.push(Hit {
            game: g,
            outcome,
            key_ply,
            priority,
        });
    }

    hits.sort_by(|a, b| {
        b.priority
            .total_cmp(&a.priority)
            .then(
                b.game
                    .started_at
                    .unwrap_or(i64::MIN)
                    .cmp(&a.game.started_at.unwrap_or(i64::MIN)),
            )
            .then(a.game.id.cmp(&b.game.id))
    });

    let total = wins + draws + losses;
    let denom = f64::from(total.max(1));
    let win_rate = if total > 0 {
        f64::from(wins) / denom
    } else {
        0.0
    };
    let save_rate = if total > 0 {
        f64::from(wins + draws) / denom
    } else {
        0.0
    };
    let score_rate = if total > 0 {
        (f64::from(wins) + 0.5 * f64::from(draws)) / denom
    } else {
        0.0
    };

    let examples = hits
        .into_iter()
        .take(MAX_EXAMPLES_PER_RUNG)
        .map(|h| {
            let eval_pawns = (f64::from(ply_cp(h.key_ply)) / 10.0).round() / 10.0;
            LadderExample {
                game_id: h.game.id.clone(),
                ply: h.key_ply.ply,
                san: h.key_ply.san.clone(),
                outcome: h.outcome,
                eval_pawns,
                fen_after: h.key_ply.fen_after.clone(),
                color: h.game.color,
                started_at: h.game.started_at,
            }
        })
        .collect();

    let label = if pawns > 0 {
        format!("+{pawns} pawns ahead")
    } else {
        format!("{pawns} pawns behind")
    };

    ConversionLadderRung {
        pawns,
        label,
        games: total,
        wins,
        draws,
        losses,
        win_rate,
        save_rate,
        score_rate,
        examples,
    }
}

pub fn compute(games: &[GameFacts]) -> ConversionLadder {
    ConversionLadder {
        ahead: AHEAD_RUNGS
            .into_iter()
            .map(|p| build_rung(games, p))
            .collect(),
        behind: BEHIND_RUNGS
            .into_iter()
            .map(|p| build_rung(games, p))
            .collect(),
    }
}
