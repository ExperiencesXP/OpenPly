//! Native inference for compact chess.com-trained and local-trained plain-label models.
//!
//! The runtime uses only `serde`/`serde_json`: no Python, sklearn, engine or ML library is needed.
//! [`Model::embedded`] retains the chess.com-trained baseline; [`Model::local_embedded`] loads the
//! separate local candidate explicitly. Deterministic Best bypasses learned inference. Model
//! probabilities use the exported class order, with Best prepended only when it is not learned.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

mod local;
pub use local::LocalFeatures;

const MODEL_FORMAT: &str = "openply-hist-gradient-boosting-v1";
const LOGISTIC_MODEL_FORMAT: &str = "openply-logistic-regression-v1";
const EMBEDDED_MODEL: &str = include_str!("../model/chesscom-plain-v1.json");
const LOCAL_EMBEDDED_MODEL: &str = include_str!("../model/chesscom-local-plain-v1.json");
const PREVIOUS_CLASSES: [&str; 11] = [
    "best",
    "excellent",
    "good",
    "inaccuracy",
    "mistake",
    "blunder",
    "miss",
    "great",
    "brilliant",
    "book",
    "forced",
];
const TIME_CLASSES: [&str; 3] = ["bullet", "blitz", "rapid"];
/// Base (pre-rating) feature names of [`Features::vector`], in vector order.
const CHESSCOM_BASE_FEATURES: [&str; 16] = [
    "before_score_cp",
    "after_score_cp",
    "score_loss_cp",
    "abs_before_score_cp",
    "abs_after_score_cp",
    "ep_before",
    "ep_after",
    "ep_loss",
    "ep_core_loss",
    "ep_tail_loss",
    "before_mate",
    "after_mate",
    "before_is_mate",
    "after_is_mate",
    "is_capture",
    "is_check",
];
const RATING_FEATURE: &str = "mover_elo";

/// The full feature order for a base list: base, optional `mover_elo`, then the categorical tail.
fn feature_order(base: &[&str], include_rating: bool) -> Vec<String> {
    let mut names: Vec<String> = base.iter().map(|name| (*name).to_string()).collect();
    if include_rating {
        names.push(RATING_FEATURE.to_string());
    }
    names.extend(PREVIOUS_CLASSES.iter().map(|label| format!("prev_{label}")));
    names.push("prev_unknown".to_string());
    names.extend(TIME_CLASSES.iter().map(|label| format!("time_{label}")));
    names.push("time_unknown".to_string());
    names
}

/// Which raw-input type a model's declared feature order corresponds to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum FeatureSet {
    /// Generic model: usable only through [`Model::predict_vector`].
    #[default]
    Other,
    /// [`Features`] order.
    Chesscom,
    /// [`LocalFeatures`] order.
    Local,
}

fn feature_set(names: &[String]) -> FeatureSet {
    for include_rating in [true, false] {
        if names == feature_order(&CHESSCOM_BASE_FEATURES, include_rating).as_slice() {
            return FeatureSet::Chesscom;
        }
        if names == feature_order(&local::LOCAL_BASE_FEATURES, include_rating).as_slice() {
            return FeatureSet::Local;
        }
    }
    FeatureSet::Other
}

/// Inference-available inputs for one mainline move.
///
/// Centipawn and mate scores are white-relative, exactly as in the source table; `mover_is_white`
/// performs the orientation. For a non-best move, the `best_*` fields describe the engine's choice.
/// `previous_class` is available because mainline review classifies the preceding move first.
/// Unknown/missing numeric values take learned missing-value branches; unknown categories map to
/// explicit unknown indicators. No game id, ply identity, move text, FEN encoding or depth is used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Features {
    pub played_is_best: bool,
    pub mover_is_white: bool,
    pub eval_cp_white: Option<i32>,
    pub mate_white: Option<i32>,
    pub best_eval_cp_white: Option<i32>,
    pub best_mate_white: Option<i32>,
    pub mover_elo: Option<u16>,
    pub is_capture: bool,
    pub is_check: bool,
    pub previous_class: Option<String>,
    pub time_class: Option<String>,
}

impl Features {
    /// Produce the stable feature order used by the trainer (`vector(false)` omits only Elo).
    pub fn vector(&self, include_rating: bool) -> Vec<f64> {
        let sign = if self.mover_is_white { 1 } else { -1 };
        let (before_cp_source, before_mate_source) = if self.played_is_best {
            (self.eval_cp_white, self.mate_white)
        } else {
            (self.best_eval_cp_white, self.best_mate_white)
        };
        let (before_cp, before_mate, before_is_mate) =
            score(before_cp_source, before_mate_source, sign, true);
        let (after_cp, after_mate, after_is_mate) =
            score(self.eval_cp_white, self.mate_white, sign, false);

        let (
            score_loss,
            abs_before,
            abs_after,
            ep_before,
            ep_after,
            ep_loss,
            ep_core_loss,
            ep_tail_loss,
        ) = if before_cp.is_nan() || after_cp.is_nan() {
            (
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
                f64::NAN,
            )
        } else {
            let before_ep = combined_expected_points(before_cp);
            let after_ep = combined_expected_points(after_cp);
            (
                before_cp - after_cp,
                before_cp.abs(),
                after_cp.abs(),
                before_ep,
                after_ep,
                before_ep - after_ep,
                expected_points(before_cp, 125.0) - expected_points(after_cp, 125.0),
                expected_points(before_cp, 3300.0) - expected_points(after_cp, 3300.0),
            )
        };

        let mut vector = vec![
            before_cp,
            after_cp,
            score_loss,
            abs_before,
            abs_after,
            ep_before,
            ep_after,
            ep_loss,
            ep_core_loss,
            ep_tail_loss,
            before_mate,
            after_mate,
            before_is_mate,
            after_is_mate,
            f64::from(self.is_capture),
            f64::from(self.is_check),
        ];
        if include_rating {
            vector.push(self.mover_elo.map_or(f64::NAN, f64::from));
        }
        let previous = self.previous_class.as_deref().unwrap_or("").to_lowercase();
        for label in PREVIOUS_CLASSES {
            vector.push(f64::from(previous == label));
        }
        vector.push(f64::from(!PREVIOUS_CLASSES.contains(&previous.as_str())));
        let time_class = self.time_class.as_deref().unwrap_or("").to_lowercase();
        for label in TIME_CLASSES {
            vector.push(f64::from(time_class == label));
        }
        vector.push(f64::from(!TIME_CLASSES.contains(&time_class.as_str())));
        vector
    }
}

fn score(cp: Option<i32>, mate: Option<i32>, mover_sign: i32, before: bool) -> (f64, f64, f64) {
    // i64 arithmetic: `i32::MIN` inputs must not overflow (`abs`, sign flip).
    let sign = i64::from(mover_sign);
    if let Some(mate) = mate {
        let signed = sign * i64::from(mate);
        // Mate 0 means the mover has just delivered checkmate: a win for the mover.
        let distance = if mate == 0 {
            1
        } else {
            signed.abs() + i64::from(before)
        };
        let signed_distance = if mate == 0 || signed > 0 {
            distance
        } else {
            -distance
        };
        let score_cp = if signed_distance > 0 { 7000.0 } else { -7000.0 };
        return (score_cp, signed_distance as f64, 1.0);
    }
    cp.map_or((f64::NAN, 0.0, 0.0), |cp| {
        ((sign * i64::from(cp)) as f64, 0.0, 0.0)
    })
}

fn logistic(value: f64) -> f64 {
    if value >= 0.0 {
        1.0 / (1.0 + (-value).exp())
    } else {
        let exponential = value.exp();
        exponential / (1.0 + exponential)
    }
}

fn expected_points(score_cp: f64, scale: f64) -> f64 {
    logistic(score_cp / scale)
}

fn combined_expected_points(score_cp: f64) -> f64 {
    0.85 * expected_points(score_cp, 125.0) + 0.15 * expected_points(score_cp, 3300.0)
}

/// A predicted plain label and probabilities in exported class order, with Best prepended when
/// the learned model does not already contain it.
#[derive(Debug, Clone, PartialEq)]
pub struct Prediction {
    pub label: String,
    pub probabilities: Vec<f64>,
}

#[derive(Debug, Error)]
pub enum ModelError {
    #[error("invalid model JSON: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid model: {0}")]
    Invalid(String),
}

#[derive(Debug, Deserialize)]
struct NodeArray(u8, usize, f64, u8, usize, usize, f64);

#[derive(Debug, Deserialize)]
#[serde(from = "NodeArray")]
struct Node {
    is_leaf: bool,
    feature: usize,
    threshold: f64,
    missing_left: bool,
    left: usize,
    right: usize,
    value: f64,
}

impl From<NodeArray> for Node {
    fn from(node: NodeArray) -> Self {
        Self {
            is_leaf: node.0 != 0,
            feature: node.1,
            threshold: node.2,
            missing_left: node.3 != 0,
            left: node.4,
            right: node.5,
            value: node.6,
        }
    }
}

#[derive(Debug, Deserialize)]
struct Tree {
    nodes: Vec<Node>,
}

/// Parsed compact histogram-gradient-boosting model with its provenance JSON.
#[derive(Debug, Deserialize)]
pub struct Model {
    #[serde(rename = "format")]
    format: String,
    feature_names: Vec<String>,
    classes: Vec<String>,
    #[serde(default)]
    baseline_prediction: Vec<f64>,
    #[serde(default)]
    trees: Vec<Vec<Tree>>,
    #[serde(default)]
    imputer_medians: Vec<f64>,
    #[serde(default)]
    missing_indicator_features: Vec<usize>,
    #[serde(default)]
    scaler_mean: Vec<f64>,
    #[serde(default)]
    scaler_scale: Vec<f64>,
    #[serde(default)]
    intercept: Vec<f64>,
    #[serde(default)]
    coefficients: Vec<Vec<f64>>,
    provenance: Value,
    #[serde(skip)]
    feature_set: FeatureSet,
}

impl Model {
    /// Parse and validate a model, including tree indices and class dimensions.
    pub fn from_json(json: &str) -> Result<Self, ModelError> {
        let mut model: Self = serde_json::from_str(json)?;
        model.validate()?;
        model.feature_set = feature_set(&model.feature_names);
        Ok(model)
    }

    /// Load the selected, embedded chess.com plain-label model.
    pub fn embedded() -> Result<Self, ModelError> {
        Self::from_json(EMBEDDED_MODEL)
    }

    /// Load the separate local-trained candidate without changing the previous embedded model.
    pub fn local_embedded() -> Result<Self, ModelError> {
        Self::from_json(LOCAL_EMBEDDED_MODEL)
    }

    pub fn include_rating(&self) -> bool {
        self.feature_names.iter().any(|name| name == RATING_FEATURE)
    }

    pub fn feature_names(&self) -> &[String] {
        &self.feature_names
    }

    pub fn classes(&self) -> &[String] {
        &self.classes
    }

    pub fn provenance(&self) -> &Value {
        &self.provenance
    }

    /// Predict from raw inputs; deterministic Best bypasses all learned trees.
    ///
    /// Fails when the model's declared feature order is not the [`Features`] order (for example
    /// the local model, which needs [`Model::predict_local`]).
    pub fn predict(&self, features: &Features) -> Result<Prediction, ModelError> {
        self.require(FeatureSet::Chesscom, "Features")?;
        if features.played_is_best {
            return Ok(best_prediction(&self.classes));
        }
        self.predict_vector(&features.vector(self.include_rating()))
    }

    /// Predict from raw local-MultiPV inputs; deterministic Best bypasses learned inference.
    ///
    /// Fails when the model's declared feature order is not the [`LocalFeatures`] order.
    pub fn predict_local(&self, features: &LocalFeatures) -> Result<Prediction, ModelError> {
        self.require(FeatureSet::Local, "LocalFeatures")?;
        if features.played_is_best {
            return Ok(best_prediction(&self.classes));
        }
        self.predict_vector(&features.vector(self.include_rating()))
    }

    fn require(&self, expected: FeatureSet, input: &str) -> Result<(), ModelError> {
        if self.feature_set == expected {
            Ok(())
        } else {
            Err(ModelError::Invalid(format!(
                "model feature order does not match {input}"
            )))
        }
    }

    /// Predict from an already engineered vector in [`Model::feature_names`] order.
    pub fn predict_vector(&self, vector: &[f64]) -> Result<Prediction, ModelError> {
        if vector.len() != self.feature_names.len() {
            return Err(ModelError::Invalid(format!(
                "feature vector has {}, expected {}",
                vector.len(),
                self.feature_names.len()
            )));
        }
        self.predict_inner(vector)
    }

    /// `vector.len() == feature_names.len()` and [`Model::validate`] make every index in bounds.
    fn predict_inner(&self, vector: &[f64]) -> Result<Prediction, ModelError> {
        let raw: Vec<f64> = if self.format == LOGISTIC_MODEL_FORMAT {
            let mut transformed: Vec<f64> = vector
                .iter()
                .zip(&self.imputer_medians)
                .map(|(value, median)| if value.is_nan() { *median } else { *value })
                .collect();
            transformed.extend(
                self.missing_indicator_features
                    .iter()
                    .map(|index| if vector[*index].is_nan() { 1.0 } else { 0.0 }),
            );
            let standardized: Vec<f64> = transformed
                .iter()
                .zip(&self.scaler_mean)
                .zip(&self.scaler_scale)
                .map(|((value, mean), scale)| (value - mean) / scale)
                .collect();
            self.intercept
                .iter()
                .zip(&self.coefficients)
                .map(|(intercept, coefficients)| {
                    intercept
                        + standardized
                            .iter()
                            .zip(coefficients)
                            .map(|(value, coefficient)| value * coefficient)
                            .sum::<f64>()
                })
                .collect()
        } else {
            let mut raw = self.baseline_prediction.clone();
            for class_trees in &self.trees {
                for (class_index, tree) in class_trees.iter().enumerate() {
                    // Children always have a higher index than their parent (validated), so
                    // this walk terminates within `tree.nodes.len()` steps.
                    let mut node = &tree.nodes[0];
                    while !node.is_leaf {
                        let value = vector[node.feature];
                        let go_left = if value.is_nan() {
                            node.missing_left
                        } else {
                            value <= node.threshold
                        };
                        node = &tree.nodes[if go_left { node.left } else { node.right }];
                    }
                    raw[class_index] += node.value;
                }
            }
            raw
        };
        if raw.iter().any(|value| !value.is_finite()) {
            return Err(ModelError::Invalid(
                "model produced a non-finite class score".to_string(),
            ));
        }

        let peak = raw.iter().copied().fold(f64::NEG_INFINITY, f64::max);
        let exponentials: Vec<f64> = raw.iter().map(|value| (value - peak).exp()).collect();
        let total: f64 = exponentials.iter().sum();
        let learned_probabilities: Vec<f64> =
            exponentials.iter().map(|value| value / total).collect();
        let mut best_index = 0;
        for index in 1..learned_probabilities.len() {
            if learned_probabilities[index] > learned_probabilities[best_index] {
                best_index = index;
            }
        }
        if self.classes.iter().any(|class| class == "best") {
            return Ok(Prediction {
                label: self.classes[best_index].clone(),
                probabilities: learned_probabilities,
            });
        }
        let mut probabilities = Vec::with_capacity(self.classes.len() + 1);
        probabilities.push(0.0);
        probabilities.extend(learned_probabilities);
        Ok(Prediction {
            label: self.classes[best_index].clone(),
            probabilities,
        })
    }

    fn validate(&self) -> Result<(), ModelError> {
        let invalid = |message: &str| Err(ModelError::Invalid(message.to_string()));
        let all_finite = |values: &[f64]| values.iter().all(|value| value.is_finite());
        if self.format != MODEL_FORMAT && self.format != LOGISTIC_MODEL_FORMAT {
            return Err(ModelError::Invalid(format!(
                "unsupported format {}",
                self.format
            )));
        }
        if self.feature_names.is_empty() || self.classes.is_empty() {
            return invalid("features and classes must not be empty");
        }
        if self.format == LOGISTIC_MODEL_FORMAT {
            let transformed = self.feature_names.len() + self.missing_indicator_features.len();
            if self.imputer_medians.len() != self.feature_names.len()
                || self.scaler_mean.len() != transformed
                || self.scaler_scale.len() != transformed
                || self.intercept.len() != self.classes.len()
                || self.coefficients.len() != self.classes.len()
                || self
                    .missing_indicator_features
                    .iter()
                    .any(|index| *index >= self.feature_names.len())
                || self
                    .scaler_scale
                    .iter()
                    .any(|scale| !scale.is_finite() || *scale <= 0.0)
                || self.coefficients.iter().any(|row| row.len() != transformed)
            {
                return invalid("logistic dimensions or scales are invalid");
            }
            if !all_finite(&self.imputer_medians)
                || !all_finite(&self.scaler_mean)
                || !all_finite(&self.intercept)
                || !self.coefficients.iter().all(|row| all_finite(row))
            {
                return invalid("logistic parameters must be finite");
            }
            return Ok(());
        }
        if self.baseline_prediction.len() != self.classes.len() {
            return invalid("baseline prediction does not match classes");
        }
        if !all_finite(&self.baseline_prediction) {
            return invalid("baseline prediction must be finite");
        }
        for iteration in &self.trees {
            if iteration.len() != self.classes.len() {
                return invalid("tree iteration does not match classes");
            }
            for tree in iteration {
                if tree.nodes.is_empty() {
                    return invalid("empty tree");
                }
                for (index, node) in tree.nodes.iter().enumerate() {
                    if !node.value.is_finite() {
                        return invalid("tree leaf value must be finite");
                    }
                    if node.is_leaf {
                        continue;
                    }
                    if node.feature >= self.feature_names.len()
                        || node.left >= tree.nodes.len()
                        || node.right >= tree.nodes.len()
                    {
                        return invalid("tree node index out of bounds");
                    }
                    // Requiring children after their parent rules out cycles (and matches
                    // sklearn's export), so inference always reaches a leaf.
                    if node.left <= index || node.right <= index {
                        return invalid("tree child must follow its parent");
                    }
                    if !node.threshold.is_finite() {
                        return invalid("tree threshold must be finite");
                    }
                }
            }
        }
        Ok(())
    }
}

fn best_prediction(classes: &[String]) -> Prediction {
    let best_index = classes.iter().position(|class| class == "best");
    let mut probabilities = vec![0.0; classes.len() + usize::from(best_index.is_none())];
    probabilities[best_index.unwrap_or(0)] = 1.0;
    Prediction {
        label: "best".to_string(),
        probabilities,
    }
}
