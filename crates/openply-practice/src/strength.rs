//! Rating-based move choice over the existing Multi-PV 3 engine result.
//!
//! This is a Maia-inspired error model, not a downloaded Maia network
//! (<https://arxiv.org/abs/2006.01855>): alternatives receive a softmax probability from their
//! evaluation loss, with a rating-dependent temperature and a small uniform mistake floor. Lower
//! ratings therefore choose sensible but non-best moves more often. Full strength bypasses the
//! model and always uses Stockfish's first line.

use openply_core::{PositionEval, Score};
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MoveChoice {
    pub uci: String,
    pub probabilities: Vec<f64>,
}

fn centipawns(score: Score) -> f64 {
    match score {
        Score::Cp(cp) => f64::from(cp),
        Score::Mate(mate) if mate > 0 => 100_000.0 - f64::from(mate) * 100.0,
        Score::Mate(mate) => -100_000.0 - f64::from(mate) * 100.0,
    }
}

fn splitmix64(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9e37_79b9_7f4a_7c15);
    let mut z = value;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn fen_hash(fen: &str) -> u64 {
    fen.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
    })
}

pub fn choose_engine_move(
    evaluation: &PositionEval,
    rating: Option<u16>,
    seed: u64,
) -> Option<MoveChoice> {
    let first = evaluation.lines.first()?;
    let Some(rating) = rating else {
        let mut probabilities = vec![0.0; evaluation.lines.len()];
        probabilities[0] = 1.0;
        return Some(MoveChoice {
            uci: first.uci.clone(),
            probabilities,
        });
    };
    let rating = rating.clamp(400, 2_800);
    let temperature = 30.0 + f64::from(2_800 - rating) * 0.20;
    let mistake_floor = 0.02 + 0.33 * (f64::from(2_800 - rating) / 2_400.0).powi(2);
    let best = centipawns(first.score);
    let count = evaluation.lines.len() as f64;
    let mut probabilities: Vec<f64> = evaluation
        .lines
        .iter()
        .map(|line| {
            let gap = (best - centipawns(line.score)).max(0.0);
            (1.0 - mistake_floor) * (-gap / temperature).exp() + mistake_floor / count
        })
        .collect();
    let total = probabilities.iter().sum::<f64>();
    for probability in &mut probabilities {
        *probability /= total;
    }

    let random = splitmix64(seed ^ fen_hash(&evaluation.fen));
    let sample = (random >> 11) as f64 / (1u64 << 53) as f64;
    let mut cumulative = 0.0;
    let mut selected = evaluation.lines.len() - 1;
    for (index, probability) in probabilities.iter().enumerate() {
        cumulative += probability;
        if sample < cumulative {
            selected = index;
            break;
        }
    }
    Some(MoveChoice {
        uci: evaluation.lines[selected].uci.clone(),
        probabilities,
    })
}
