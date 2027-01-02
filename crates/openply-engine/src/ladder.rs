//! The pass ladder (fast, deep, maximum) as the settings name it. Shared by the app and
//! `openply-mcp`.

use serde::{Deserialize, Serialize};

use crate::analyze::{Pass, default_passes};
use crate::process::SearchLimit;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisDepth {
    Fast,
    Deep,
    Maximum,
}

impl AnalysisDepth {
    /// How many rungs of the pass ladder (fast, deep, maximum) a request with this target runs.
    pub fn rungs(self) -> usize {
        match self {
            AnalysisDepth::Fast => 1,
            AnalysisDepth::Deep => 2,
            AnalysisDepth::Maximum => 3,
        }
    }
}

/// Whether game analysis limits each position by fixed depth (default) or by time with a minimum
/// depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum AnalysisLimitMode {
    #[default]
    Depth,
    Time,
}

/// Depth of each pass in the ladder (fast, standard, deep). The engine's own default ladder is
/// 12 / 18 / 24; a setting only overrides the depths, never the pass count or the multi-PV width.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineDepths {
    pub fast: u16,
    pub deep: u16,
    pub maximum: u16,
}

impl Default for EngineDepths {
    fn default() -> EngineDepths {
        EngineDepths {
            fast: 12,
            deep: 18,
            maximum: 24,
        }
    }
}

impl EngineDepths {
    /// The depth the settings' `analysis_depth` selects for a single-shot request.
    pub fn for_analysis_depth(self, depth: AnalysisDepth) -> u16 {
        match depth {
            AnalysisDepth::Fast => self.fast,
            AnalysisDepth::Deep => self.deep,
            AnalysisDepth::Maximum => self.maximum,
        }
    }
}

pub const MIN_TIME_MS: u64 = 100;
pub const MAX_TIME_MS: u64 = 60_000;
pub const MIN_TIME_MIN_DEPTH: u16 = 6;
pub const MAX_TIME_MIN_DEPTH: u16 = 30;
pub const DEFAULT_FAST_MS: u64 = 500;
pub const DEFAULT_DEEP_MS: u64 = 2_000;
pub const DEFAULT_MAXIMUM_MS: u64 = 8_000;
pub const DEFAULT_TIME_MIN_DEPTH: u16 = 12;

/// Time per position (in milliseconds) for each rung of the pass ladder, plus the minimum depth
/// every requested MultiPV line must reach before stopping on time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineTimeLimits {
    pub fast_ms: u64,
    pub deep_ms: u64,
    pub maximum_ms: u64,
    pub min_depth: u16,
}

impl Default for EngineTimeLimits {
    fn default() -> EngineTimeLimits {
        EngineTimeLimits {
            fast_ms: DEFAULT_FAST_MS,
            deep_ms: DEFAULT_DEEP_MS,
            maximum_ms: DEFAULT_MAXIMUM_MS,
            min_depth: DEFAULT_TIME_MIN_DEPTH,
        }
    }
}

impl EngineTimeLimits {
    /// Time budget (ms) selected by `analysis_depth`.
    pub fn for_analysis_depth(self, depth: AnalysisDepth) -> u64 {
        match depth {
            AnalysisDepth::Fast => self.fast_ms,
            AnalysisDepth::Deep => self.deep_ms,
            AnalysisDepth::Maximum => self.maximum_ms,
        }
    }

    /// Validate ranges and non-decreasing rung order.
    pub fn validate(self) -> Result<EngineTimeLimits, String> {
        for (name, ms) in [
            ("fast", self.fast_ms),
            ("deep", self.deep_ms),
            ("maximum", self.maximum_ms),
        ] {
            if !(MIN_TIME_MS..=MAX_TIME_MS).contains(&ms) {
                return Err(format!(
                    "{name} time per position must be between {:.1} s and {:.0} s",
                    MIN_TIME_MS as f64 / 1000.0,
                    MAX_TIME_MS as f64 / 1000.0
                ));
            }
        }
        if self.fast_ms > self.deep_ms || self.deep_ms > self.maximum_ms {
            return Err("time limits must increase from fast to deep to maximum".to_string());
        }
        if !(MIN_TIME_MIN_DEPTH..=MAX_TIME_MIN_DEPTH).contains(&self.min_depth) {
            return Err(format!(
                "minimum depth must be between {MIN_TIME_MIN_DEPTH} and {MAX_TIME_MIN_DEPTH}"
            ));
        }
        Ok(self)
    }

    /// Clamp any out-of-range or out-of-order stored values into a valid configuration.
    pub fn sanitized(self) -> EngineTimeLimits {
        let fast_ms = self.fast_ms.clamp(MIN_TIME_MS, MAX_TIME_MS);
        let deep_ms = self.deep_ms.clamp(fast_ms, MAX_TIME_MS);
        let maximum_ms = self.maximum_ms.clamp(deep_ms, MAX_TIME_MS);
        let min_depth = self.min_depth.clamp(MIN_TIME_MIN_DEPTH, MAX_TIME_MIN_DEPTH);
        EngineTimeLimits {
            fast_ms,
            deep_ms,
            maximum_ms,
            min_depth,
        }
    }
}

/// The ladder up to `target` and no further, at the configured depths.
pub fn ladder(depths: EngineDepths, target: AnalysisDepth) -> Vec<Pass> {
    let mut passes = default_passes();
    for (pass, depth) in passes
        .iter_mut()
        .zip([depths.fast, depths.deep, depths.maximum])
    {
        pass.limit = SearchLimit::Depth(depth);
    }
    passes.truncate(target.rungs());
    passes
}

/// The timed pass ladder up to `target` and no further, at the configured per-position times and
/// minimum depth.
pub fn timed_ladder(limits: EngineTimeLimits, target: AnalysisDepth) -> Vec<Pass> {
    let limits = limits.sanitized();
    let mut passes = default_passes();
    for (pass, ms) in passes
        .iter_mut()
        .zip([limits.fast_ms, limits.deep_ms, limits.maximum_ms])
    {
        pass.limit = SearchLimit::TimeWithMinDepth {
            ms,
            min_depth: limits.min_depth,
        };
    }
    passes.truncate(target.rungs());
    passes
}

/// Build the pass ladder for the selected `mode`, up to `target`.
pub fn ladder_for(
    mode: AnalysisLimitMode,
    depths: EngineDepths,
    time_limits: EngineTimeLimits,
    target: AnalysisDepth,
) -> Vec<Pass> {
    match mode {
        AnalysisLimitMode::Depth => ladder(depths, target),
        AnalysisLimitMode::Time => timed_ladder(time_limits, target),
    }
}
