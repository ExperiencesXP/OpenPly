//! Synthetic archives for the detector tests. A tiny deterministic generator (no `rand`), so the
//! golden test is stable on every machine.

use openply_core::{BlunderCause, Color, MoveClass, Phase, Platform, Pressure, Speed};

use crate::model::*;

pub const DAY: i64 = 86_400_000;
/// 2026-01-01T00:00:00Z
pub const T0: i64 = 1_767_225_600_000;

/// Linear congruential generator (Numerical Recipes constants).
pub struct Rng(pub u64);

impl Rng {
    pub fn next_f64(&mut self) -> f64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        ((self.0 >> 11) as f64) / ((1u64 << 53) as f64)
    }
    pub fn chance(&mut self, p: f64) -> bool {
        self.next_f64() < p
    }
}

/// A bare game: white, blitz, chess.com, won/lost as asked, no analysis.
pub fn game(id: &str, day: i64, color: Color, outcome: Outcome, opening: &str) -> GameFacts {
    GameFacts {
        id: id.to_string(),
        started_at: Some(T0 + day * DAY),
        speed: Some(Speed::Blitz),
        correspondence: false,
        platform: Platform::ChessCom,
        color,
        outcome: Some(outcome),
        lost_on_time: false,
        user_rating: Some(1500),
        opponent_rating: Some(1500),
        opponent: format!("opp-{id}"),
        eco: Some("B01".to_string()),
        opening_name: Some(opening.to_string()),
        budget_ms: 4500,
        analysis: None,
        principles: Vec::new(),
    }
}

/// Results with an exact win rate: `wins` of `n` won, the rest lost (no draws), evenly mixed.
pub fn results(n: usize, wins: usize) -> Vec<Outcome> {
    (0..n)
        .map(|i| {
            // Bresenham-style spread so wins are not clustered in time.
            if ((i + 1) * wins) / n > (i * wins) / n {
                Outcome::Win
            } else {
                Outcome::Loss
            }
        })
        .collect()
}

pub struct Profile {
    /// Error probability per decision move in each phase.
    pub error: [f64; 3],
    /// Probability that a move is played under low-clock pressure.
    pub low_clock: f64,
    /// Extra error probability under low clock.
    pub low_clock_extra: f64,
    pub accuracy: f64,
}

impl Default for Profile {
    fn default() -> Self {
        Profile {
            error: [0.04, 0.08, 0.08],
            low_clock: 0.1,
            low_clock_extra: 0.0,
            accuracy: 80.0,
        }
    }
}

fn phase_of(i: usize) -> Phase {
    if i < 8 {
        Phase::Opening
    } else if i < 28 {
        Phase::Middlegame
    } else {
        Phase::Endgame
    }
}

/// 40 own moves with errors, clock pressure and think times drawn from `profile`.
pub fn plies(rng: &mut Rng, profile: &Profile, ep_start: f64) -> Vec<PlyFacts> {
    let mut ep = ep_start;
    (0..40)
        .map(|i| {
            let phase = phase_of(i);
            let low = i >= 20 && rng.chance(profile.low_clock);
            let p_err = profile.error[match phase {
                Phase::Opening => 0,
                Phase::Middlegame => 1,
                Phase::Endgame => 2,
            }] + if low { profile.low_clock_extra } else { 0.0 };
            let error = i >= 4 && rng.chance(p_err);
            let (class, loss) = if i < 4 {
                (MoveClass::Book, 0.0)
            } else if error {
                (MoveClass::Blunder, 0.25)
            } else {
                (MoveClass::Good, 0.01)
            };
            let before = ep;
            ep = (ep - loss).clamp(0.02, 0.98);
            PlyFacts {
                ply: (i * 2 + 1) as u16,
                san: "e4".to_string(),
                phase,
                class,
                ep_before: before,
                ep_after: ep,
                ep_loss: loss,
                cp_after: None,
                fen_after: None,
                think_ms: Some(if low { 1500 } else { 4000 }),
                pressure: Some(if low {
                    Pressure::Scramble
                } else {
                    Pressure::Comfortable
                }),
                cause: (class == MoveClass::Blunder).then_some(BlunderCause::HungPiece),
                motifs: Vec::new(),
            }
        })
        .collect()
}

pub fn analysed(mut g: GameFacts, rng: &mut Rng, profile: &Profile) -> GameFacts {
    let plies = plies(rng, profile, 0.5);
    let acc_noise = (rng.next_f64() - 0.5) * 6.0;
    g.analysis = Some(AnalysisFacts {
        depth: 18,
        positions: Vec::new(),
        accuracy: Some(profile.accuracy + acc_noise),
        phase_accuracy: [
            Some(
                profile.accuracy + acc_noise - profile.error[0] * 100.0
                    + (rng.next_f64() - 0.5) * 4.0,
            ),
            Some(
                profile.accuracy + acc_noise - profile.error[1] * 100.0
                    + (rng.next_f64() - 0.5) * 4.0,
            ),
            Some(
                profile.accuracy + acc_noise - profile.error[2] * 100.0
                    + (rng.next_f64() - 0.5) * 4.0,
            ),
        ],
        partial: false,
        plies,
        brilliants: Vec::new(),
        motif_events: Vec::new(),
    });
    g
}

pub fn claim<'a>(report: &'a InsightsReport, id: &str) -> Option<&'a Claim> {
    report.claims.iter().find(|c| c.id == id)
}

pub fn compute_default(games: Vec<GameFacts>) -> InsightsReport {
    crate::compute(
        games,
        &InsightsFilter::default(),
        crate::Meta {
            generated_at: T0 + 400 * DAY,
            archive_total: 0,
            unattributed: 0,
        },
    )
}
