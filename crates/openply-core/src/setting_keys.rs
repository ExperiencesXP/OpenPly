//! Names of the stored settings that more than the app reads.

pub const KEY_COACH_ADDRESSING: &str = "coach_addressing";
pub const KEY_COACH_PERSONA: &str = "coach.persona";
pub const KEY_COACH_DETAIL: &str = "coach.detail";
pub const KEY_ACCURACY_METHOD: &str = "accuracy_method";
pub const KEY_TURNING_POINT_LAYER: &str = "turning_point_layer";
pub const KEY_ENGINE_PATH: &str = "engine.path";
pub const KEY_ENGINE_DEPTHS: &str = "engine.depths";
pub const KEY_ANALYSIS_LIMIT_MODE: &str = "analysis.limit_mode";
pub const KEY_ENGINE_TIME_LIMITS: &str = "engine.time_limits";
pub const KEY_ENGINE_THREADS: &str = "engine.threads";
/// How close (percent expected points) a grade must sit to a loss-band cutoff to be re-checked.
pub const KEY_BOUNDARY_MARGIN: &str = "grading.boundary_margin_pct";
