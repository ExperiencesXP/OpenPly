//! Game Quality Bands: partitions all analysed games into four mutually exclusive bands:
//!
//! 1. `Spotless`: 0 mistakes, 0 misses, 0 blunders.
//! 2. `Clean`: 0 blunders and at most 1 mistake/miss (not spotless).
//! 3. `Thrown by one move`: not won, with a single blunder from an equal-or-better position
//!    (`ep_before >= 0.45`, `ep_loss >= 0.25`) that decided the game.
//! 4. `Had a blunder`: remaining analysed games with blunders or multiple mistakes.

use openply_core::MoveClass;

use crate::model::*;

const MAX_EXAMPLES_PER_BAND: usize = 5;

/// Classify one analysed game into its quality band.
pub fn classify_game(game: &GameFacts, analysis: &AnalysisFacts) -> GameQualityBandId {
    let mut blunders = 0u32;
    let mut mistakes_or_misses = 0u32;
    let mut has_single_throw = false;

    for p in &analysis.plies {
        match p.class {
            MoveClass::Blunder => {
                blunders += 1;
                if p.ep_before >= 0.45 && p.ep_loss >= 0.25 {
                    has_single_throw = true;
                }
            }
            MoveClass::Mistake | MoveClass::Miss => {
                mistakes_or_misses += 1;
            }
            _ => {}
        }
    }

    if blunders == 0 && mistakes_or_misses == 0 {
        return GameQualityBandId::Spotless;
    }
    if blunders == 0 && mistakes_or_misses <= 1 {
        return GameQualityBandId::Clean;
    }
    if blunders == 1
        && has_single_throw
        && matches!(game.outcome, Some(Outcome::Draw | Outcome::Loss))
    {
        return GameQualityBandId::ThrownByOneMove;
    }
    GameQualityBandId::HadBlunder
}

struct BandSpec {
    id: GameQualityBandId,
    label: &'static str,
    description: &'static str,
}

const SPECS: [BandSpec; 4] = [
    BandSpec {
        id: GameQualityBandId::Spotless,
        label: "Spotless",
        description: "0 mistakes, misses or blunders",
    },
    BandSpec {
        id: GameQualityBandId::Clean,
        label: "Clean",
        description: "No blunders and at most 1 mistake",
    },
    BandSpec {
        id: GameQualityBandId::HadBlunder,
        label: "Had a blunder",
        description: "One or more blunders (or multiple mistakes)",
    },
    BandSpec {
        id: GameQualityBandId::ThrownByOneMove,
        label: "Thrown by one move",
        description: "Single decisive blunder turned an equal or winning game",
    },
];

/// Partition all analysed games into the four quality bands in display order.
pub fn compute(games: &[GameFacts]) -> Vec<GameQualityBand> {
    let analysed_total = games.iter().filter(|g| g.analysis.is_some()).count() as u32;
    if analysed_total == 0 {
        return Vec::new();
    }

    let mut buckets: [Vec<&GameFacts>; 4] = Default::default();
    for g in games {
        let Some(a) = &g.analysis else { continue };
        let idx = match classify_game(g, a) {
            GameQualityBandId::Spotless => 0,
            GameQualityBandId::Clean => 1,
            GameQualityBandId::HadBlunder => 2,
            GameQualityBandId::ThrownByOneMove => 3,
        };
        buckets[idx].push(g);
    }

    SPECS
        .iter()
        .enumerate()
        .map(|(i, spec)| {
            let list = &buckets[i];
            let count = list.len() as u32;
            let (mut wins, mut draws, mut losses) = (0u32, 0u32, 0u32);
            for g in list {
                match g.outcome {
                    Some(Outcome::Win) => wins += 1,
                    Some(Outcome::Draw) => draws += 1,
                    Some(Outcome::Loss) => losses += 1,
                    None => {}
                }
            }
            // Games are already ordered newest-first; keep up to 5 representative examples.
            let example_ids = list
                .iter()
                .take(MAX_EXAMPLES_PER_BAND)
                .map(|g| g.id.clone())
                .collect();
            GameQualityBand {
                id: spec.id,
                label: spec.label.to_string(),
                description: spec.description.to_string(),
                games: count,
                share: f64::from(count) / f64::from(analysed_total),
                wins,
                draws,
                losses,
                example_ids,
            }
        })
        .collect()
}
