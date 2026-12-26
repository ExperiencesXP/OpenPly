//! Great-vs-Best regression on chess.com-labelled unique good moves (docs/review-spec.md §3.7).
//!
//! The public CSV has no second-best line, so this compact, anonymised fixture stores local
//! depth-18 MultiPV-3 measurements for the deterministic 96-Great/96-Best-control sample. Only the
//! 94 rows whose local best-to-second gap is at least 0.10 EP are present. No engine or external
//! data is needed at test time.

use openply_analysis::RULES_VERSION;
use openply_analysis::grade::{self, MateChange, MoveFacts};
use openply_core::MoveClass;
use serde::Deserialize;

const CORPUS: &str = include_str!("../../../spec/grading/great-only-move-corpus.json");
const MIN_BALANCED_ACCURACY: f64 = 0.77;
const MAX_FALSE_GREAT: usize = 6;
const MIN_BEST_SPECIFICITY_COUNT: usize = 17;

#[derive(Deserialize)]
struct Corpus {
    rules_version: String,
    local_rows: usize,
    rows: Vec<Row>,
}

#[derive(Deserialize)]
struct Row {
    name: String,
    chesscom_class: String,
    legal_moves: u32,
    in_check: bool,
    recapture: bool,
    capture_gain: i32,
    ep_before: f64,
    ep_after: f64,
    ep_second_best: f64,
    engine_choice: bool,
    rating: u16,
}

impl Row {
    fn facts(&self) -> MoveFacts {
        MoveFacts {
            legal_moves: self.legal_moves,
            in_check: self.in_check,
            // Row names end in the played move.
            other_king_reply: false,
            only_king_move: false,
            only_safe_escape: false,
            delivers_mate: false,
            king_move: self
                .name
                .rsplit('-')
                .next()
                .is_some_and(|san| san.starts_with('K')),
            in_book: false,
            is_engine_best: self.engine_choice,
            engine_choice: self.engine_choice,
            mate_change: MateChange::None,
            tie_refused: false,
            ep_before: self.ep_before,
            ep_after: self.ep_after,
            search_loss: None,
            material_lost: None,
            cp_lost: None,
            ep_second_best: Some(self.ep_second_best),
            sacrificed_material: 0,
            refuted_sacrifice: false,
            recapture: self.recapture,
            capture_gain: self.capture_gain,
            decoy: false,
            opponent_prev_loss: 0.0,
            missed_forced_win: false,
            rating: Some(self.rating),
        }
    }

    /// The grading-6 only-move rule, retained here so the test prints the before/after confusion.
    fn legacy_great(&self) -> bool {
        let loss = grade::ep_loss(self.ep_before, self.ep_after);
        let only_good = self.ep_before - self.ep_second_best >= 0.10 - grade::EDGE_EPS;
        let band_change =
            grade::outcome_band(self.ep_after) > grade::outcome_band(self.ep_second_best);
        loss <= 0.02 + grade::EDGE_EPS
            && !self.recapture
            && self.ep_before >= 0.37 - grade::EDGE_EPS
            && (only_good || band_change)
    }
}

#[derive(Default, Debug, PartialEq)]
struct Confusion {
    tp: usize,
    fn_: usize,
    fp: usize,
    tn: usize,
}

impl Confusion {
    fn add(&mut self, expected_great: bool, predicted_great: bool) {
        match (expected_great, predicted_great) {
            (true, true) => self.tp += 1,
            (true, false) => self.fn_ += 1,
            (false, true) => self.fp += 1,
            (false, false) => self.tn += 1,
        }
    }

    fn sensitivity(&self) -> f64 {
        self.tp as f64 / (self.tp + self.fn_) as f64
    }

    fn specificity(&self) -> f64 {
        self.tn as f64 / (self.tn + self.fp) as f64
    }

    fn balanced_accuracy(&self) -> f64 {
        (self.sensitivity() + self.specificity()) / 2.0
    }
}

fn corpus() -> Corpus {
    serde_json::from_str(CORPUS).expect("great-only-move-corpus.json parses")
}

#[test]
fn unique_good_great_rule_beats_the_legacy_confusion_ratchet() {
    let corpus = corpus();
    assert_eq!(corpus.rules_version, RULES_VERSION);
    assert_eq!(corpus.local_rows, 192);
    assert_eq!(corpus.rows.len(), 94);

    let mut before = Confusion::default();
    let mut after = Confusion::default();
    for row in &corpus.rows {
        let expected = row.chesscom_class == "great";
        assert!(expected || row.chesscom_class == "best", "{}", row.name);
        before.add(expected, row.legacy_great());
        after.add(
            expected,
            grade::classify(&row.facts()).class == MoveClass::Great,
        );
    }
    assert_eq!(
        before,
        Confusion {
            tp: 69,
            fn_: 2,
            fp: 11,
            tn: 12,
        },
        "the fixture must reproduce the measured grading-6 baseline"
    );
    println!(
        "unique good moves: before {before:?} (balanced {:.4}), after {after:?} (balanced {:.4})",
        before.balanced_accuracy(),
        after.balanced_accuracy()
    );
    assert!(
        after.fp <= MAX_FALSE_GREAT,
        "Great false positives: {after:?}"
    );
    assert!(
        after.tn >= MIN_BEST_SPECIFICITY_COUNT,
        "Best specificity: {after:?}"
    );
    assert!(
        after.balanced_accuracy() + 1e-9 >= MIN_BALANCED_ACCURACY,
        "balanced accuracy fell below the ratchet: {:.4} < {MIN_BALANCED_ACCURACY:.4}",
        after.balanced_accuracy()
    );
    assert!(
        after.balanced_accuracy() > before.balanced_accuracy(),
        "the new rule must improve balanced accuracy over grading-6"
    );
}
