use openply_ml::{Features, Model};

fn base_features() -> Features {
    Features {
        played_is_best: false,
        mover_is_white: true,
        eval_cp_white: Some(30),
        mate_white: None,
        best_eval_cp_white: Some(50),
        best_mate_white: None,
        mover_elo: Some(2878),
        is_capture: false,
        is_check: true,
        previous_class: Some("excellent".to_string()),
        time_class: Some("bullet".to_string()),
    }
}

#[test]
fn features_match_mover_mate_and_missing_contract() {
    let black = Features {
        mover_is_white: false,
        ..base_features()
    };
    let vector = black.vector(true);
    assert_eq!(vector.len(), 33);
    assert_eq!(vector[0], -50.0);
    assert_eq!(vector[1], -30.0);
    assert_eq!(vector[2], -20.0);
    assert_eq!(vector[16], 2878.0);
    assert_eq!(vector[18], 1.0, "prev_excellent");

    let mate = Features {
        eval_cp_white: None,
        mate_white: Some(-2),
        best_eval_cp_white: None,
        best_mate_white: Some(3),
        ..base_features()
    };
    let vector = mate.vector(true);
    assert_eq!(vector[0], 7000.0);
    assert_eq!(vector[1], -7000.0);
    assert_eq!(vector[2], 14000.0);
    assert_eq!(vector[10], 4.0);
    assert_eq!(vector[11], -2.0);

    let missing = Features {
        eval_cp_white: None,
        mate_white: None,
        best_eval_cp_white: None,
        best_mate_white: None,
        mover_elo: None,
        previous_class: Some("future-label".to_string()),
        time_class: None,
        ..base_features()
    };
    let vector = missing.vector(true);
    assert!(vector[0].is_nan());
    assert!(vector[1].is_nan());
    assert!(vector[7].is_nan());
    assert!(vector[16].is_nan());
    assert_eq!(vector[28], 1.0, "prev_unknown");
    assert_eq!(vector[32], 1.0, "time_unknown");
}

#[test]
fn threshold_ties_missing_branches_and_leaves_match_reference() {
    let json = r#"{
      "format":"openply-hist-gradient-boosting-v1",
      "feature_names":["x"], "classes":["excellent","good"],
      "baseline_prediction":[0.0,0.0],
      "trees":[[
        {"nodes":[[0,0,1.5,1,1,2,0.0],[1,0,0.0,0,0,0,0.25],[1,0,0.0,0,0,0,-0.75]]},
        {"nodes":[[1,0,0.0,0,0,0,0.125]]}
      ]],
      "provenance":{"training_seed":20261125}
    }"#;
    let model = Model::from_json(json).unwrap();
    let tied = model.predict_vector(&[1.5]).unwrap();
    let missing = model.predict_vector(&[f64::NAN]).unwrap();
    let right = model.predict_vector(&[2.0]).unwrap();

    assert_eq!(tied.label, "excellent");
    assert_eq!(tied.probabilities, missing.probabilities);
    assert_eq!(right.label, "good");
    assert_eq!(tied.probabilities.len(), 3);
    assert!(model.predict_vector(&[]).is_err());
}

#[test]
fn deterministic_best_bypasses_missing_scores() {
    let json = r#"{
      "format":"openply-hist-gradient-boosting-v1",
      "feature_names":["x"], "classes":["excellent"],
      "baseline_prediction":[0.0], "trees":[], "provenance":{}
    }"#;
    let model = Model::from_json(json).unwrap();
    // The one-class probe is only for API validation; production has six learned classes.
    let features = Features {
        played_is_best: true,
        eval_cp_white: None,
        mate_white: None,
        best_eval_cp_white: None,
        best_mate_white: None,
        ..base_features()
    };
    // Use a model with the production feature contract for the actual bypass assertion.
    let production = Model::embedded().unwrap();
    let prediction = production.predict(&features).unwrap();
    assert_eq!(prediction.label, "best");
    assert_eq!(prediction.probabilities[0], 1.0);
    assert!(model.predict_vector(&[0.0]).is_ok());
}
