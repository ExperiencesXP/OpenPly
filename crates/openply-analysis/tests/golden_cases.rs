//! Golden classification corpus: `spec/grading/cases.json`.
//!
//! The corpus is the cross-repo contract with OpenSkak (PLAN §3.4): the same facts must produce the
//! same class in both apps. Each case is a pure function of a `MoveFacts`, so this test needs no
//! engine, no game and no I/O beyond the fixture compiled in at build time.

use openply_analysis::RULES_VERSION;
use openply_analysis::grade::{MoveFacts, classify};
use openply_core::MoveClass;
use serde::Deserialize;

const CORPUS: &str = include_str!("../../../spec/grading/cases.json");

#[derive(Debug, Deserialize)]
struct Corpus {
    rules_version: String,
    boundary_convention: String,
    precedence: String,
    cases: Vec<Case>,
}

#[derive(Debug, Deserialize)]
struct Case {
    name: String,
    rationale: String,
    facts: Facts,
    expected_class: String,
    expected_overridden_band: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct Facts {
    legal_moves: u32,
    #[serde(default)]
    in_check: bool,
    #[serde(default)]
    king_move: bool,
    #[serde(default)]
    other_king_reply: bool,
    #[serde(default)]
    only_king_move: bool,
    #[serde(default)]
    only_safe_escape: bool,
    #[serde(default)]
    delivers_mate: bool,
    in_book: bool,
    is_engine_best: bool,
    /// The engine's literal first choice. Absent means the same as `is_engine_best`.
    #[serde(default)]
    engine_choice: Option<bool>,
    ep_before: f64,
    ep_after: f64,
    ep_second_best: Option<f64>,
    sacrificed_material: u32,
    #[serde(default)]
    opponent_prev_loss: f64,
    #[serde(default)]
    missed_forced_win: bool,
    #[serde(default)]
    recapture: bool,
    #[serde(default)]
    capture_gain: i32,
    rating: Option<u16>,
    /// Net pawn units shed along the refutation; absent when nobody looked.
    #[serde(default)]
    material_lost: Option<u32>,
    /// Centipawns the move cost; absent when unknown.
    #[serde(default)]
    cp_lost: Option<f64>,
}

impl From<Facts> for MoveFacts {
    fn from(facts: Facts) -> MoveFacts {
        MoveFacts {
            legal_moves: facts.legal_moves,
            in_check: facts.in_check,
            king_move: facts.king_move,
            other_king_reply: facts.other_king_reply,
            only_king_move: facts.only_king_move,
            only_safe_escape: facts.only_safe_escape,
            delivers_mate: facts.delivers_mate,
            in_book: facts.in_book,
            is_engine_best: facts.is_engine_best,
            engine_choice: facts.engine_choice.unwrap_or(facts.is_engine_best),
            mate_change: openply_analysis::grade::MateChange::None,
            tie_refused: false,
            ep_before: facts.ep_before,
            ep_after: facts.ep_after,
            search_loss: None,
            material_lost: facts.material_lost,
            cp_lost: facts.cp_lost,
            ep_second_best: facts.ep_second_best,
            sacrificed_material: facts.sacrificed_material,
            refuted_sacrifice: false,
            recapture: facts.recapture,
            capture_gain: facts.capture_gain,
            decoy: false,
            opponent_prev_loss: facts.opponent_prev_loss,
            missed_forced_win: facts.missed_forced_win,
            rating: facts.rating,
        }
    }
}

fn corpus() -> Corpus {
    serde_json::from_str(CORPUS).expect("spec/grading/cases.json parses")
}

#[test]
fn corpus_is_the_current_rules_version() {
    let corpus = corpus();
    assert_eq!(
        corpus.rules_version, RULES_VERSION,
        "the fixture corpus and the code must agree on the rules version"
    );
    assert!(corpus.boundary_convention.contains("upper bound inclusive"));
    assert!(corpus.precedence.starts_with("Forced -> Book"));
}

#[test]
fn corpus_is_large_enough() {
    let corpus = corpus();
    assert!(
        corpus.cases.len() >= 40,
        "the corpus needs at least 40 cases, has {}",
        corpus.cases.len()
    );
}

#[test]
fn corpus_covers_every_class() {
    let corpus = corpus();
    let covered: Vec<MoveClass> = MoveClass::ALL
        .into_iter()
        .filter(|class| {
            corpus
                .cases
                .iter()
                .any(|case| case.expected_class == class.id())
        })
        .collect();
    assert_eq!(
        covered.len(),
        MoveClass::ALL.len(),
        "every class needs at least one case; missing: {:?}",
        MoveClass::ALL
            .into_iter()
            .filter(|class| !covered.contains(class))
            .collect::<Vec<_>>()
    );
}

#[test]
fn every_golden_case_classifies_as_expected() {
    let corpus = corpus();
    let mut failures = Vec::new();
    for case in &corpus.cases {
        let facts: MoveFacts = case.facts.clone().into();
        let actual = classify(&facts);
        if actual.class.id() != case.expected_class {
            failures.push(format!(
                "{}: expected {} but got {} ({})",
                case.name,
                case.expected_class,
                actual.class.id(),
                case.rationale
            ));
            continue;
        }
        let expected_override = case.expected_overridden_band.clone();
        let actual_override = actual.overridden_band.map(|class| class.id().to_string());
        if actual_override != expected_override {
            failures.push(format!(
                "{}: expected overridden_band {:?} but got {:?} ({})",
                case.name, expected_override, actual_override, case.rationale
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "golden cases failed:\n{}",
        failures.join("\n")
    );
}

#[test]
fn bands_get_harsher_as_the_loss_grows() {
    // The corpus must not accidentally let a bigger loss classify softer than a smaller one.
    let corpus = corpus();
    let severity = |class: &str| -> Option<u8> {
        Some(match class {
            "best" => 0,
            "excellent" => 1,
            "good" => 2,
            "inaccuracy" => 3,
            "mistake" => 4,
            "blunder" => 5,
            _ => return None,
        })
    };
    let mut plain: Vec<(f64, u8)> = corpus
        .cases
        .iter()
        .filter(|case| case.expected_overridden_band.is_none())
        .filter(|case| !case.facts.in_book && !case.facts.is_engine_best)
        .filter_map(|case| {
            let loss = case.facts.ep_before - case.facts.ep_after;
            severity(&case.expected_class).map(|rank| (loss, rank))
        })
        .collect();
    plain.sort_by(|left, right| left.0.partial_cmp(&right.0).expect("no NaN"));
    for pair in plain.windows(2) {
        assert!(
            pair[0].1 <= pair[1].1,
            "loss {} classified softer than loss {}",
            pair[0].0,
            pair[1].0
        );
    }
}
