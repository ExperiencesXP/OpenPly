use openply_ml::{Features, Model};
use serde::Deserialize;

#[derive(Deserialize)]
struct Validation {
    rows: usize,
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    tags: Vec<String>,
    input: Option<Features>,
    vector: Vec<Option<f64>>,
    expected_label: String,
    expected_probabilities: Vec<f64>,
}

#[test]
fn native_predictions_match_python_on_fixed_rows() {
    let fixture: Validation = serde_json::from_str(include_str!("fixtures/native-validation.json"))
        .expect("valid native fixture");
    assert!(fixture.rows >= 100);
    assert_eq!(fixture.rows, fixture.cases.len());
    let model = Model::embedded().expect("embedded model parses");
    let mut max_probability_difference = 0.0_f64;

    for (index, case) in fixture.cases.iter().enumerate() {
        let vector: Vec<f64> = case
            .vector
            .iter()
            .map(|value| value.unwrap_or(f64::NAN))
            .collect();
        let prediction = if let Some(input) = &case.input {
            let native_vector = input.vector(model.include_rating());
            assert_eq!(native_vector.len(), vector.len());
            for (feature, (actual, expected)) in native_vector.iter().zip(&vector).enumerate() {
                if expected.is_nan() {
                    assert!(
                        actual.is_nan(),
                        "case {index} feature {feature} should be NaN"
                    );
                } else {
                    let tolerance = 1e-14 * expected.abs().max(1.0);
                    assert!(
                        (actual - expected).abs() <= tolerance,
                        "case {index} feature {feature}: Rust {actual}, Python {expected}"
                    );
                }
            }
            model.predict(input).expect("chess.com feature order")
        } else {
            model.predict_vector(&vector).expect("vector length")
        };
        assert_eq!(prediction.label, case.expected_label, "case {index}");
        assert_eq!(
            prediction.probabilities.len(),
            case.expected_probabilities.len()
        );
        for (actual, expected) in prediction
            .probabilities
            .iter()
            .zip(&case.expected_probabilities)
        {
            max_probability_difference = max_probability_difference.max((actual - expected).abs());
        }
    }

    for required in ["mate", "missing", "unknown", "tie", "leaf", "best"] {
        assert!(
            fixture
                .cases
                .iter()
                .any(|case| case.tags.iter().any(|tag| tag == required)),
            "fixture has no {required} case"
        );
    }
    assert!(
        max_probability_difference <= 1e-12,
        "max probability difference {max_probability_difference}"
    );
    println!(
        "native validation: {} rows, max probability difference {max_probability_difference:e}",
        fixture.rows
    );
}
