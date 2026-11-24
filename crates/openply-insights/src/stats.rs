//! Small, dependency-free statistics shared by every detector. All functions are pure and
//! deterministic. Ported from OpenSkak's `analytics/stats.ts` (Wilson interval, exact binomial,
//! Benjamini-Hochberg) and extended with the t / Welch machinery the continuous detectors need.

/// Two-sided 95% normal quantile.
pub const Z_95: f64 = 1.959_963_984_540_054;

pub fn clamp01(v: f64) -> f64 {
    v.clamp(0.0, 1.0)
}

pub fn mean(values: &[f64]) -> Option<f64> {
    if values.is_empty() {
        None
    } else {
        Some(values.iter().sum::<f64>() / values.len() as f64)
    }
}

/// Sample variance (n - 1 denominator); `None` below two values.
pub fn variance(values: &[f64]) -> Option<f64> {
    if values.len() < 2 {
        return None;
    }
    let m = mean(values)?;
    let ss: f64 = values.iter().map(|v| (v - m) * (v - m)).sum();
    Some(ss / (values.len() as f64 - 1.0))
}

/// Linearly interpolated quantile of an unsorted slice.
pub fn quantile(values: &[f64], q: f64) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return None;
    }
    sorted.sort_by(|a, b| a.total_cmp(b));
    let pos = (sorted.len() as f64 - 1.0) * q.clamp(0.0, 1.0);
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    Some(sorted[lo] + (sorted[hi] - sorted[lo]) * (pos - lo as f64))
}

pub fn median(values: &[f64]) -> Option<f64> {
    quantile(values, 0.5)
}

/// Wilson score interval for a binomial proportion. `successes` may be fractional (a draw
/// counts as half a point); `n` is the effective sample size. `n = 0` gives the uninformative
/// `[0, 1]`.
pub fn wilson(successes: f64, n: f64) -> (f64, f64) {
    if n.is_nan() || n <= 0.0 {
        return (0.0, 1.0);
    }
    let wins = successes.clamp(0.0, n);
    let p = wins / n;
    let z2 = Z_95 * Z_95;
    let denom = 1.0 + z2 / n;
    let center = (p + z2 / (2.0 * n)) / denom;
    let margin = Z_95 * (p * (1.0 - p) / n + z2 / (4.0 * n * n)).sqrt() / denom;
    (clamp01(center - margin), clamp01(center + margin))
}

/// Standard normal CDF (Abramowitz-Stegun 7.1.26 erf, accurate to about 1e-7).
pub fn normal_cdf(z: f64) -> f64 {
    let sign = if z < 0.0 { -1.0 } else { 1.0 };
    let x = z.abs() / std::f64::consts::SQRT_2;
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let poly = ((((1.061_405_429 * t - 1.453_152_027) * t + 1.421_413_741) * t - 0.284_496_736)
        * t
        + 0.254_829_592)
        * t;
    let erf = 1.0 - poly * (-x * x).exp();
    0.5 * (1.0 + sign * erf)
}

/// Two-sided p-value of a standard normal statistic.
pub fn normal_two_sided_p(z: f64) -> f64 {
    clamp01(2.0 * (1.0 - normal_cdf(z.abs())))
}

fn ln_gamma(x: f64) -> f64 {
    // Lanczos approximation (g = 7, n = 9).
    const COEF: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        return (std::f64::consts::PI / (std::f64::consts::PI * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = COEF[0];
    let t = x + 7.5;
    for (i, c) in COEF.iter().enumerate().skip(1) {
        a += c / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// Regularised incomplete beta function `I_x(a, b)` (continued fraction, Numerical Recipes).
fn inc_beta(a: f64, b: f64, x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if x >= 1.0 {
        return 1.0;
    }
    let ln_beta = ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b);
    let front = (ln_beta + a * x.ln() + b * (1.0 - x).ln()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * beta_cf(a, b, x) / a
    } else {
        1.0 - front * beta_cf(b, a, 1.0 - x) / b
    }
}

fn beta_cf(a: f64, b: f64, x: f64) -> f64 {
    const TINY: f64 = 1e-300;
    let qab = a + b;
    let qap = a + 1.0;
    let qam = a - 1.0;
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    if d.abs() < TINY {
        d = TINY;
    }
    d = 1.0 / d;
    let mut h = d;
    for m in 1..=300 {
        let m = m as f64;
        let m2 = 2.0 * m;
        let aa = m * (b - m) * x / ((qam + m2) * (a + m2));
        d = 1.0 + aa * d;
        if d.abs() < TINY {
            d = TINY;
        }
        c = 1.0 + aa / c;
        if c.abs() < TINY {
            c = TINY;
        }
        d = 1.0 / d;
        h *= d * c;
        let aa = -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2));
        d = 1.0 + aa * d;
        if d.abs() < TINY {
            d = TINY;
        }
        c = 1.0 + aa / c;
        if c.abs() < TINY {
            c = TINY;
        }
        d = 1.0 / d;
        let del = d * c;
        h *= del;
        if (del - 1.0).abs() < 3e-12 {
            break;
        }
    }
    h
}

/// Two-sided p-value of a Student t statistic with `df` degrees of freedom.
pub fn t_two_sided_p(t: f64, df: f64) -> f64 {
    if !t.is_finite() || df.is_nan() || df <= 0.0 {
        return 1.0;
    }
    clamp01(inc_beta(df / 2.0, 0.5, df / (df + t * t)))
}

/// Two-sided 95% critical value of the t distribution (bisection on [`t_two_sided_p`]).
pub fn t_crit_95(df: f64) -> f64 {
    if df > 200.0 {
        return Z_95;
    }
    let (mut lo, mut hi) = (0.0_f64, 50.0_f64);
    for _ in 0..60 {
        let mid = 0.5 * (lo + hi);
        if t_two_sided_p(mid, df) > 0.05 {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Two-sided binomial p-value against an explicit baseline. Exact (enumerating outcomes no more
/// likely than the observed one) for integer successes and `n <= 2000`; a normal approximation
/// otherwise. `None` for a degenerate baseline or an empty sample.
pub fn binomial_two_sided_p(successes: f64, n: u32, baseline: f64) -> Option<f64> {
    if n == 0 || !baseline.is_finite() || baseline <= 0.0 || baseline >= 1.0 {
        return None;
    }
    let total = n as usize;
    let observed = successes.clamp(0.0, n as f64);
    if observed.fract() != 0.0 || total > 2000 {
        let se = (baseline * (1.0 - baseline) / n as f64).sqrt();
        return Some(normal_two_sided_p((observed / n as f64 - baseline) / se));
    }
    let mut ln_fact = vec![0.0_f64; total + 1];
    for i in 1..=total {
        ln_fact[i] = ln_fact[i - 1] + (i as f64).ln();
    }
    let ln_p = |k: usize| {
        ln_fact[total] - ln_fact[k] - ln_fact[total - k]
            + k as f64 * baseline.ln()
            + (total - k) as f64 * (1.0 - baseline).ln()
    };
    let observed_ln = ln_p(observed as usize);
    let mut tail = 0.0;
    for k in 0..=total {
        let c = ln_p(k);
        if c <= observed_ln + 1e-12 {
            tail += c.exp();
        }
    }
    Some(clamp01(tail))
}

/// Result of [`benjamini_hochberg`].
#[derive(Debug, Clone, PartialEq)]
pub struct Bh {
    /// Adjusted p-values (q-values) in the input order.
    pub adjusted: Vec<f64>,
    pub rejected: Vec<bool>,
}

/// Benjamini-Hochberg step-up procedure: rejects every hypothesis at or below the largest rank
/// `i` with `p_(i) <= i / m * q`, which controls the false discovery rate at `q`.
pub fn benjamini_hochberg(p_values: &[f64], q: f64) -> Bh {
    let m = p_values.len();
    if m == 0 {
        return Bh {
            adjusted: vec![],
            rejected: vec![],
        };
    }
    let mut order: Vec<usize> = (0..m).collect();
    order.sort_by(|&a, &b| p_values[a].total_cmp(&p_values[b]).then(a.cmp(&b)));
    let mut adjusted_sorted = vec![1.0; m];
    let mut running = 1.0_f64;
    for rank in (0..m).rev() {
        let raw = p_values[order[rank]] * m as f64 / (rank as f64 + 1.0);
        running = running.min(raw);
        adjusted_sorted[rank] = running.min(1.0);
    }
    let mut cutoff: Option<usize> = None;
    for (rank, &idx) in order.iter().enumerate() {
        if p_values[idx] <= (rank as f64 + 1.0) / m as f64 * q {
            cutoff = Some(rank);
        }
    }
    let mut adjusted = vec![1.0; m];
    let mut rejected = vec![false; m];
    for (rank, &idx) in order.iter().enumerate() {
        adjusted[idx] = adjusted_sorted[rank];
        rejected[idx] = cutoff.is_some_and(|c| rank <= c);
    }
    Bh { adjusted, rejected }
}

/// Mean, variance and count of one sample.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Sample {
    pub n: f64,
    pub mean: f64,
    /// Sample variance (0 when `n < 2`).
    pub var: f64,
}

impl Sample {
    pub fn of(values: &[f64]) -> Option<Sample> {
        let m = mean(values)?;
        Some(Sample {
            n: values.len() as f64,
            mean: m,
            var: variance(values).unwrap_or(0.0),
        })
    }
}

/// A difference of means with its interval and p-value.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Difference {
    pub effect: f64,
    pub ci_low: f64,
    pub ci_high: f64,
    pub p: f64,
}

/// Compare a segment against the rest (`rest = Some`) or against a fixed baseline (`None`).
/// `deff` is a design effect (>= 1) that deflates the effective sample sizes when the values
/// are moves nested inside games. `binary` selects the pooled-variance proportion test.
pub fn compare(
    seg: Sample,
    rest: Option<Sample>,
    fixed_baseline: f64,
    deff: f64,
    binary: bool,
) -> Option<Difference> {
    let deff = deff.max(1.0);
    let n1 = seg.n / deff;
    if n1 < 2.0 {
        return None;
    }
    let (effect, se, df) = match rest {
        Some(rest) => {
            let n2 = rest.n / deff;
            if n2 < 2.0 {
                return None;
            }
            let effect = seg.mean - rest.mean;
            let se = if binary {
                let pooled = (seg.mean * n1 + rest.mean * n2) / (n1 + n2);
                (pooled * (1.0 - pooled) * (1.0 / n1 + 1.0 / n2)).sqrt()
            } else {
                (seg.var / n1 + rest.var / n2).sqrt()
            };
            let v1 = seg.var / n1;
            let v2 = rest.var / n2;
            let df = if binary || v1 + v2 == 0.0 {
                f64::INFINITY
            } else {
                (v1 + v2).powi(2) / (v1 * v1 / (n1 - 1.0) + v2 * v2 / (n2 - 1.0))
            };
            (effect, se, df)
        }
        None => {
            let effect = seg.mean - fixed_baseline;
            let se = if binary {
                (fixed_baseline * (1.0 - fixed_baseline) / n1).sqrt()
            } else {
                (seg.var / n1).sqrt()
            };
            (effect, se, if binary { f64::INFINITY } else { n1 - 1.0 })
        }
    };
    if se.is_nan() || se <= 0.0 || !se.is_finite() {
        // No variation at all: an exact tie is not a finding, a constant gap is not testable.
        return (effect == 0.0).then_some(Difference {
            effect,
            ci_low: effect,
            ci_high: effect,
            p: 1.0,
        });
    }
    let stat = effect / se;
    let (p, crit) = if df.is_finite() {
        (t_two_sided_p(stat, df), t_crit_95(df))
    } else {
        (normal_two_sided_p(stat), Z_95)
    };
    // The interval uses the unpooled standard error so it stays honest when the rates differ.
    let ci_se = match (rest, binary) {
        (Some(rest), true) => {
            let n2 = rest.n / deff;
            (seg.mean * (1.0 - seg.mean) / n1 + rest.mean * (1.0 - rest.mean) / n2).sqrt()
        }
        (None, true) => (seg.mean * (1.0 - seg.mean) / n1).sqrt(),
        _ => se,
    };
    Some(Difference {
        effect,
        ci_low: effect - crit * ci_se,
        ci_high: effect + crit * ci_se,
        p,
    })
}

/// Ordinary least squares of `y` on `x`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Regression {
    pub slope: f64,
    pub intercept: f64,
    pub slope_se: f64,
    pub p: f64,
    pub n: usize,
}

pub fn linear_regression(xs: &[f64], ys: &[f64]) -> Option<Regression> {
    let n = xs.len();
    if n != ys.len() || n < 3 {
        return None;
    }
    let mx = mean(xs)?;
    let my = mean(ys)?;
    let sxx: f64 = xs.iter().map(|x| (x - mx).powi(2)).sum();
    if sxx == 0.0 {
        return None;
    }
    let sxy: f64 = xs.iter().zip(ys).map(|(x, y)| (x - mx) * (y - my)).sum();
    let slope = sxy / sxx;
    let intercept = my - slope * mx;
    let rss: f64 = xs
        .iter()
        .zip(ys)
        .map(|(x, y)| (y - (intercept + slope * x)).powi(2))
        .sum();
    let df = n as f64 - 2.0;
    let se = (rss / df / sxx).sqrt();
    let p = if se > 0.0 {
        t_two_sided_p(slope / se, df)
    } else if slope == 0.0 {
        1.0
    } else {
        0.0
    };
    Some(Regression {
        slope,
        intercept,
        slope_se: se,
        p,
        n,
    })
}

/// Elo expected-score change per rating point near an even match: `ln(10) / 400 * 0.25`.
pub const ELO_SCORE_PER_POINT: f64 = 0.001_439_1;

/// Rating points equivalent to an expected-score change (linearised around 50%).
pub fn rating_points_for_score(score_delta: f64) -> f64 {
    score_delta / ELO_SCORE_PER_POINT
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64, tol: f64) {
        assert!((a - b).abs() <= tol, "{a} vs {b}");
    }

    #[test]
    fn wilson_matches_known_intervals() {
        let (lo, hi) = wilson(8.0, 10.0);
        close(lo, 0.4902, 1e-3);
        close(hi, 0.9433, 1e-3);
        assert_eq!(wilson(0.0, 0.0), (0.0, 1.0));
        let (lo, hi) = wilson(0.0, 20.0);
        assert_eq!(lo, 0.0);
        assert!(hi > 0.1 && hi < 0.2);
    }

    #[test]
    fn normal_cdf_is_standard() {
        close(normal_cdf(0.0), 0.5, 1e-7);
        close(normal_cdf(1.96), 0.975, 1e-4);
        close(normal_two_sided_p(1.959_964), 0.05, 1e-4);
    }

    #[test]
    fn student_t_matches_tables() {
        // t = 2.086, df = 20 -> two-sided p = 0.05
        close(t_two_sided_p(2.086, 20.0), 0.05, 1e-3);
        close(t_two_sided_p(0.0, 7.0), 1.0, 1e-9);
        close(t_crit_95(10.0), 2.228, 2e-3);
        close(t_crit_95(30.0), 2.042, 2e-3);
    }

    #[test]
    fn exact_binomial_p_values() {
        // 60 heads in 100 fair flips -> two-sided p = 0.0569
        close(binomial_two_sided_p(60.0, 100, 0.5).unwrap(), 0.0569, 1e-3);
        close(binomial_two_sided_p(50.0, 100, 0.5).unwrap(), 1.0, 1e-9);
        assert!(binomial_two_sided_p(3.0, 0, 0.5).is_none());
        assert!(binomial_two_sided_p(3.0, 10, 0.0).is_none());
    }

    #[test]
    fn benjamini_hochberg_controls_the_false_discovery_rate() {
        let ps = [
            0.001, 0.008, 0.039, 0.041, 0.042, 0.06, 0.074, 0.205, 0.212, 0.216,
        ];
        let bh = benjamini_hochberg(&ps, 0.05);
        // Only the two smallest survive (0.008 <= 2/10 * 0.05 = 0.01).
        assert_eq!(bh.rejected.iter().filter(|r| **r).count(), 2);
        assert!(bh.rejected[0] && bh.rejected[1] && !bh.rejected[2]);
        // Adjusted values are monotone in rank and capped at 1.
        assert!(bh.adjusted.iter().all(|a| *a <= 1.0));
        close(bh.adjusted[0], 0.01, 1e-12);
        // Order of the input does not matter.
        let mut shuffled = ps;
        shuffled.reverse();
        let r = benjamini_hochberg(&shuffled, 0.05);
        assert_eq!(r.rejected.iter().filter(|x| **x).count(), 2);
        assert!(benjamini_hochberg(&[], 0.05).rejected.is_empty());
    }

    #[test]
    fn many_tests_of_pure_noise_reject_nothing() {
        // Uniformly spread p-values: classic null case.
        let ps: Vec<f64> = (1..=40).map(|i| i as f64 / 41.0).collect();
        assert!(benjamini_hochberg(&ps, 0.05).rejected.iter().all(|r| !r));
    }

    #[test]
    fn compare_detects_a_real_gap_and_ignores_noise() {
        let seg = Sample {
            n: 40.0,
            mean: 0.35,
            var: 0.2,
        };
        let rest = Sample {
            n: 200.0,
            mean: 0.55,
            var: 0.2,
        };
        let d = compare(seg, Some(rest), 0.0, 1.0, false).unwrap();
        close(d.effect, -0.2, 1e-12);
        assert!(d.p < 0.05, "{}", d.p);
        assert!(d.ci_high < 0.0);

        let flat = compare(
            Sample {
                n: 40.0,
                mean: 0.53,
                var: 0.2,
            },
            Some(rest),
            0.0,
            1.0,
            false,
        )
        .unwrap();
        assert!(flat.p > 0.5);
        assert!(flat.ci_low < 0.0 && flat.ci_high > 0.0);
    }

    #[test]
    fn a_design_effect_makes_the_same_gap_less_significant() {
        let seg = Sample {
            n: 300.0,
            mean: 0.14,
            var: 0.12,
        };
        let rest = Sample {
            n: 1500.0,
            mean: 0.10,
            var: 0.09,
        };
        let plain = compare(seg, Some(rest), 0.0, 1.0, true).unwrap();
        let clustered = compare(seg, Some(rest), 0.0, 4.0, true).unwrap();
        assert!(clustered.p > plain.p);
        assert!(clustered.ci_high - clustered.ci_low > plain.ci_high - plain.ci_low);
    }

    #[test]
    fn regression_finds_the_slope_and_its_significance() {
        let xs: Vec<f64> = (0..40).map(f64::from).collect();
        let ys: Vec<f64> = xs
            .iter()
            .map(|x| 70.0 + 0.2 * x + ((*x as i64 % 5) as f64 - 2.0))
            .collect();
        let r = linear_regression(&xs, &ys).unwrap();
        close(r.slope, 0.2, 0.03);
        assert!(r.p < 0.001);
        let flat: Vec<f64> = xs
            .iter()
            .map(|x| 70.0 + ((*x as i64 % 5) as f64 - 2.0))
            .collect();
        assert!(linear_regression(&xs, &flat).unwrap().p > 0.1);
        assert!(linear_regression(&[1.0, 2.0], &[1.0, 2.0]).is_none());
    }

    #[test]
    fn quantiles_and_rating_conversion() {
        close(median(&[3.0, 1.0, 2.0]).unwrap(), 2.0, 1e-12);
        close(quantile(&[1.0, 2.0, 3.0, 4.0], 0.25).unwrap(), 1.75, 1e-12);
        assert!(median(&[]).is_none());
        // One percentage point of score is roughly seven rating points.
        close(rating_points_for_score(0.01), 6.95, 0.05);
    }
}
