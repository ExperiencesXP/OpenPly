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

#[derive(Clone, Copy)]
struct Hit<'a> {
    game: &'a GameFacts,
    outcome: Outcome,
    /// Ply to open in Review: for thrown winning games, the worst drop ply after reaching the
    /// advantage; otherwise the first ply reaching the threshold.
    key_ply: &'a PlyFacts,
    /// Priority score (higher = shown earlier in "boards behind these numbers").
    priority: f64,
}

impl Hit<'_> {
    fn cmp_rank(&self, other: &Self) -> std::cmp::Ordering {
        other
            .priority
            .total_cmp(&self.priority)
            .then(
                other
                    .game
                    .started_at
                    .unwrap_or(i64::MIN)
                    .cmp(&self.game.started_at.unwrap_or(i64::MIN)),
            )
            .then(self.game.id.cmp(&other.game.id))
    }
}

struct RungAcc<'a> {
    pawns: i8,
    wins: u32,
    draws: u32,
    losses: u32,
    top: Vec<Hit<'a>>,
}

impl<'a> RungAcc<'a> {
    fn new(pawns: i8) -> Self {
        Self {
            pawns,
            wins: 0,
            draws: 0,
            losses: 0,
            top: Vec::with_capacity(MAX_EXAMPLES_PER_RUNG + 1),
        }
    }

    fn record(&mut self, game: &'a GameFacts, outcome: Outcome, plies: &'a [PlyFacts], idx: usize) {
        match outcome {
            Outcome::Win => self.wins += 1,
            Outcome::Draw => self.draws += 1,
            Outcome::Loss => self.losses += 1,
        }
        let ahead = self.pawns > 0;
        let key_ply = if ahead && outcome != Outcome::Win {
            plies[idx..]
                .iter()
                .max_by(|x, y| x.ep_loss.total_cmp(&y.ep_loss))
                .unwrap_or(&plies[idx])
        } else {
            &plies[idx]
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
        let hit = Hit {
            game,
            outcome,
            key_ply,
            priority,
        };
        // Maintain top `MAX_EXAMPLES_PER_RUNG` in exact stable sort order without allocating a
        // full vector over all games.
        let pos = self
            .top
            .iter()
            .position(|existing| hit.cmp_rank(existing) == std::cmp::Ordering::Less);
        match pos {
            Some(at) => {
                self.top.insert(at, hit);
                if self.top.len() > MAX_EXAMPLES_PER_RUNG {
                    self.top.pop();
                }
            }
            None if self.top.len() < MAX_EXAMPLES_PER_RUNG => self.top.push(hit),
            None => {}
        }
    }

    fn finish(self) -> ConversionLadderRung {
        let total = self.wins + self.draws + self.losses;
        let denom = f64::from(total.max(1));
        let win_rate = if total > 0 {
            f64::from(self.wins) / denom
        } else {
            0.0
        };
        let save_rate = if total > 0 {
            f64::from(self.wins + self.draws) / denom
        } else {
            0.0
        };
        let score_rate = if total > 0 {
            (f64::from(self.wins) + 0.5 * f64::from(self.draws)) / denom
        } else {
            0.0
        };

        let examples = self
            .top
            .into_iter()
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

        let label = if self.pawns > 0 {
            format!("+{} pawns ahead", self.pawns)
        } else {
            format!("{} pawns behind", self.pawns)
        };

        ConversionLadderRung {
            pawns: self.pawns,
            label,
            games: total,
            wins: self.wins,
            draws: self.draws,
            losses: self.losses,
            win_rate,
            save_rate,
            score_rate,
            examples,
        }
    }
}

pub fn compute(games: &[GameFacts]) -> ConversionLadder {
    let mut ahead = AHEAD_RUNGS.map(RungAcc::new);
    let mut behind = BEHIND_RUNGS.map(RungAcc::new);
    let ahead_cp = AHEAD_RUNGS.map(|p| i32::from(p) * 100);
    let behind_cp = BEHIND_RUNGS.map(|p| i32::from(p) * 100);

    for g in games {
        let (Some(a), Some(outcome)) = (&g.analysis, g.outcome) else {
            continue;
        };
        let mut ahead_idx: [Option<usize>; 3] = [None; 3];
        let mut behind_idx: [Option<usize>; 3] = [None; 3];
        let mut remaining = 6u8;
        for (idx, p) in a.plies.iter().enumerate() {
            let cp = ply_cp(p);
            for r in 0..3 {
                if ahead_idx[r].is_none() && cp >= ahead_cp[r] {
                    ahead_idx[r] = Some(idx);
                    remaining -= 1;
                }
                if behind_idx[r].is_none() && cp <= behind_cp[r] {
                    behind_idx[r] = Some(idx);
                    remaining -= 1;
                }
            }
            if remaining == 0 {
                break;
            }
        }
        for r in 0..3 {
            if let Some(idx) = ahead_idx[r] {
                ahead[r].record(g, outcome, &a.plies, idx);
            }
            if let Some(idx) = behind_idx[r] {
                behind[r].record(g, outcome, &a.plies, idx);
            }
        }
    }

    ConversionLadder {
        ahead: ahead.into_iter().map(RungAcc::finish).collect(),
        behind: behind.into_iter().map(RungAcc::finish).collect(),
    }
}
