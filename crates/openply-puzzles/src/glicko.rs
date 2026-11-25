use serde::{Deserialize, Serialize};

/// Glicko-2's rating-scale conversion factor.
const SCALE: f64 = 173.7178;
const TAU: f64 = 0.5;
const CONVERGENCE: f64 = 0.000_001;

/// A local Glicko-2 rating. New solvers start at 1500, RD 200, volatility 0.06.
///
/// The update follows Mark Glickman's *Example of the Glicko-2 system* and its public algorithm
/// (https://www.glicko.net/glicko/glicko2.pdf): convert to μ/φ, compute the outcome variance v and
/// improvement Δ, update volatility by the Illinois iteration, then inflate φ and apply the
/// rating update. A puzzle attempt is one rated game against the puzzle's rating and RD.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GlickoRating {
    pub rating: f64,
    pub deviation: f64,
    pub volatility: f64,
}

impl GlickoRating {
    pub fn new(rating: f64, deviation: f64, volatility: f64) -> Self {
        Self {
            rating,
            deviation,
            volatility,
        }
    }

    /// Apply a rating period of `(opponent, score)` games; score is 1, 0.5 or 0.
    pub fn update(&self, games: &[(GlickoRating, f64)]) -> Self {
        if games.is_empty() {
            return *self;
        }
        let mu = (self.rating - 1500.0) / SCALE;
        let phi = self.deviation / SCALE;
        let mut inverse_variance = 0.0;
        let mut improvement = 0.0;
        for (opponent, score) in games {
            let opponent_mu = (opponent.rating - 1500.0) / SCALE;
            let opponent_phi = opponent.deviation / SCALE;
            let impact = g(opponent_phi);
            let expectation = e(mu, opponent_mu, impact);
            inverse_variance += impact * impact * expectation * (1.0 - expectation);
            improvement += impact * (score - expectation);
        }
        let variance = 1.0 / inverse_variance;
        let delta = variance * improvement;
        let volatility = updated_volatility(phi, variance, delta, self.volatility);
        let phi_star = (phi * phi + volatility * volatility).sqrt();
        let updated_phi = 1.0 / (1.0 / (phi_star * phi_star) + 1.0 / variance).sqrt();
        let updated_mu = mu + updated_phi * updated_phi * improvement;
        Self {
            rating: 1500.0 + SCALE * updated_mu,
            deviation: SCALE * updated_phi,
            volatility,
        }
    }
}

impl Default for GlickoRating {
    fn default() -> Self {
        Self::new(1500.0, 200.0, 0.06)
    }
}

fn g(phi: f64) -> f64 {
    1.0 / (1.0 + 3.0 * phi * phi / std::f64::consts::PI.powi(2)).sqrt()
}

fn e(mu: f64, opponent_mu: f64, impact: f64) -> f64 {
    1.0 / (1.0 + (-impact * (mu - opponent_mu)).exp())
}

fn updated_volatility(phi: f64, variance: f64, delta: f64, volatility: f64) -> f64 {
    let a = (volatility * volatility).ln();
    let f = |x: f64| {
        let ex = x.exp();
        ex * (delta * delta - phi * phi - variance - ex)
            / (2.0 * (phi * phi + variance + ex).powi(2))
            - (x - a) / (TAU * TAU)
    };
    let mut lower = a;
    let mut f_lower = f(lower);
    let mut upper = if delta * delta > phi * phi + variance {
        (delta * delta - phi * phi - variance).ln()
    } else {
        let mut k = 1.0;
        while f(a - k * TAU) < 0.0 {
            k += 1.0;
        }
        a - k * TAU
    };
    let mut f_upper = f(upper);
    while (upper - lower).abs() > CONVERGENCE {
        let middle = lower + (lower - upper) * f_lower / (f_upper - f_lower);
        let f_middle = f(middle);
        if f_middle * f_upper <= 0.0 {
            lower = upper;
            f_lower = f_upper;
        } else {
            // Illinois: retain the bracket while damping the unchanged endpoint.
            f_lower /= 2.0;
        }
        upper = middle;
        f_upper = f_middle;
    }
    (lower / 2.0).exp()
}
