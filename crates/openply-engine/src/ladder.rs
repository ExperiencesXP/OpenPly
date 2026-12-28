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
