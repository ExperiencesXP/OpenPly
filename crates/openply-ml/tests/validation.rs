//! Untrusted-model validation, input/model contract checks and exact float parsing.

use openply_ml::{Features, LocalFeatures, Model};
use serde_json::{Value, json};

fn features() -> Features {
    Features {
        played_is_best: false,
        mover_is_white: true,
        eval_cp_white: Some(-300),
        mate_white: None,
        best_eval_cp_white: Some(50),
        best_mate_white: None,
        mover_elo: Some(1500),
        is_capture: false,
        is_check: false,
        previous_class: None,
        time_class: Some("blitz".to_string()),
    }
}

fn local_features() -> LocalFeatures {
    LocalFeatures {
        played_is_best: false,
        engine_choice: false,
        mover_is_white: true,
        best_eval_cp_white: Some(50),
        best_mate_white: None,
        played_eval_cp_white: Some(-300),
        played_mate_white: None,
        second_eval_cp_white: None,
        second_mate_white: None,
        third_eval_cp_white: None,
        third_mate_white: None,
        after_eval_cp_white: Some(-300),
        after_mate_white: None,
        played_multipv_rank: None,
        mover_elo: Some(1500),
        is_capture: false,
        is_check: false,
        previous_class: None,
        time_class: Some("blitz".to_string()),
    }
}

fn embedded_json() -> Value {
    serde_json::from_str(include_str!("../model/chesscom-plain-v1.json")).unwrap()
}

fn local_json() -> Value {
    serde_json::from_str(include_str!("../model/chesscom-local-plain-v1.json")).unwrap()
}

fn rejects(model: &Value, expected: &str) {
    let error = Model::from_json(&model.to_string()).expect_err("model must be rejected");
    assert!(error.to_string().contains(expected), "{error}");
}

#[test]
fn cyclic_or_backward_trees_are_rejected_instead_of_hanging() {
    let mut model = embedded_json();
    let root = &mut model["trees"][0][0]["nodes"][0];
    assert_eq!(
        root[0],
        json!(0),
        "the first tree's root is an internal node"
    );
    root[4] = json!(0);
    rejects(&model, "child must follow its parent");

    let mut model = embedded_json();
    model["trees"][0][0]["nodes"][0][5] = json!(1_000_000);
    rejects(&model, "out of bounds");

    let mut model = embedded_json();
    model["trees"][0][0]["nodes"][0][1] = json!(33);
    rejects(&model, "out of bounds");
}

#[test]
fn non_finite_parameters_are_rejected() {
    // JSON has no NaN/inf literal; an out-of-range number must still never load.
    let mut model = embedded_json();
    model["baseline_prediction"][0] = json!(123.456_789);
    let text = model.to_string().replacen("123.456789", "1e999", 1);
    assert!(Model::from_json(&text).is_err());

    // Finite parameters whose sum overflows yield an error, not NaN probabilities.
    let mut model = local_json();
    model["intercept"][0] = json!(1.0e308);
    model["intercept"][1] = json!(1.0e308);
    model["coefficients"][0][0] = json!(1.0e308);
    model["coefficients"][1][0] = json!(1.0e308);
    let model = Model::from_json(&model.to_string()).expect("finite parameters load");
    let mut vector = local_features().vector(model.include_rating());
    vector[0] = 1.0e308;
    assert!(model.predict_vector(&vector).is_err());
}

#[test]
fn input_type_must_match_the_model_feature_order() {
    let chesscom = Model::embedded().unwrap();
    let local = Model::local_embedded().unwrap();
    assert!(chesscom.predict(&features()).is_ok());
    assert!(local.predict_local(&local_features()).is_ok());
    assert!(local.predict(&features()).is_err());
    assert!(chesscom.predict_local(&local_features()).is_err());

    // A reordered feature list is not the native contract either.
    let mut swapped = embedded_json();
    let names = swapped["feature_names"].as_array_mut().unwrap();
    names.swap(0, 1);
    let swapped = Model::from_json(&swapped.to_string()).unwrap();
    assert!(swapped.predict(&features()).is_err());
    assert!(
        swapped.predict_vector(&features().vector(true)).is_ok(),
        "generic vectors remain usable"
    );
}

/// Without serde_json's `float_roundtrip` feature this threshold parses one ULP low, so an exact
/// tie goes right instead of left and native inference diverges from Python/sklearn.
#[test]
fn model_floats_parse_exactly_like_python() {
    let threshold = "0.13349375315712433";
    let exact: f64 = threshold.parse().unwrap();
    let json = format!(
        r#"{{
      "format":"openply-hist-gradient-boosting-v1",
      "feature_names":["x"], "classes":["excellent","good"],
      "baseline_prediction":[0.0,0.0],
      "trees":[[
        {{"nodes":[[0,0,{threshold},0,1,2,0.0],[1,0,0.0,0,0,0,0.25],[1,0,0.0,0,0,0,-0.75]]}},
        {{"nodes":[[1,0,0.0,0,0,0,0.125]]}}
      ]],
      "provenance":{{}}
    }}"#
    );
    let model = Model::from_json(&json).unwrap();
    assert_eq!(model.predict_vector(&[exact]).unwrap().label, "excellent");

    // Every float in the embedded models parses to the correctly rounded value.
    for text in [
        include_str!("../model/chesscom-plain-v1.json"),
        include_str!("../model/chesscom-local-plain-v1.json"),
    ] {
        let (mut checked, mut mismatches) = (0, 0);
        for token in text
            .split(|c: char| !(c.is_ascii_digit() || matches!(c, '-' | '+' | '.' | 'e' | 'E')))
            .filter(|token| token.contains('.'))
        {
            // Prose such as "v1." or "2.4.3" in provenance is not a JSON number.
            let (Ok(expected), Ok(parsed)) =
                (token.parse::<f64>(), serde_json::from_str::<f64>(token))
            else {
                continue;
            };
            checked += 1;
            mismatches += usize::from(parsed.to_bits() != expected.to_bits());
        }
        assert!(checked > 1_000, "only {checked} floats found");
        assert_eq!(mismatches, 0);
    }
}

#[test]
fn extreme_mate_values_do_not_overflow_and_mate_zero_is_a_mover_win() {
    let extreme = Features {
        mover_is_white: false,
        eval_cp_white: Some(i32::MIN),
        mate_white: Some(i32::MIN),
        best_eval_cp_white: Some(i32::MIN),
        best_mate_white: Some(i32::MIN),
        ..features()
    };
    let vector = extreme.vector(true);
    assert_eq!(vector[0], 7000.0);
    assert!(Model::embedded().unwrap().predict(&extreme).is_ok());

    let local_extreme = LocalFeatures {
        mover_is_white: false,
        best_mate_white: Some(i32::MIN),
        played_eval_cp_white: Some(i32::MIN),
        ..local_features()
    };
    assert_eq!(local_extreme.vector(true)[0], 7000.0);

    // After a mating move the opponent is mated: White-POV mate 0, a win for either mover.
    for mover_is_white in [true, false] {
        let mated = LocalFeatures {
            mover_is_white,
            after_eval_cp_white: None,
            after_mate_white: Some(0),
            ..local_features()
        };
        let vector = mated.vector(true);
        assert_eq!(vector[2], 7000.0, "after_score_cp");
        assert_eq!(vector[22], 1.0, "after_mate");
        let csv = Features {
            mover_is_white,
            eval_cp_white: None,
            mate_white: Some(0),
            ..features()
        };
        assert_eq!(csv.vector(true)[1], 7000.0, "after_score_cp");
    }
}
