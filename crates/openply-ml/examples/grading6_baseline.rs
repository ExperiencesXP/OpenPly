//! Score plain local-JSONL rows with the public openply-grading-6 classifier.
//!
//! This is a measurement example, not an app rollout. It reuses `MoveFacts`, `GradeTuning`, mate
//! handling and `classify`; the same-search loss selection mirrors `classification_loss` in
//! `openply-analysis/src/lib.rs`, whose private helper cannot be called directly.

use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;

use openply_analysis::grade::{self, MoveFacts};
use openply_analysis::{GradeTuning, RULES_VERSION};
use openply_core::Score;
use serde::Serialize;
use serde_json::Value;

const PLAIN_CLASSES: [&str; 7] = [
    "best",
    "excellent",
    "good",
    "inaccuracy",
    "mistake",
    "blunder",
    "miss",
];

#[derive(Serialize)]
struct Prediction {
    expected: String,
    prediction: String,
    raw_prediction: String,
}

#[derive(Serialize)]
struct Output {
    schema: String,
    rules_version: String,
    rows: usize,
    raw_out_of_scope: BTreeMap<String, usize>,
    predictions: Vec<Prediction>,
}

fn mover_score(search: &Value, cp_key: &str, mate_key: &str, sign: i32) -> Option<Score> {
    if let Some(mate) = search.get(mate_key).and_then(Value::as_i64) {
        if mate == 0 {
            // Only the board after the move can be mate already, so the mover gave it.
            return Some(Score::Mate(1));
        }
        return Some(Score::Mate(sign * i32::try_from(mate).ok()?));
    }
    search
        .get(cp_key)
        .and_then(Value::as_i64)
        .and_then(|cp| i32::try_from(cp).ok())
        .map(|cp| Score::Cp(sign * cp))
}

/// Port of the public pipeline's documented same-search/last-line classification loss.
fn classification_loss(
    tuning: &GradeTuning,
    rating: Option<u16>,
    best: Score,
    played: Option<Score>,
    after: Score,
    third: Option<Score>,
) -> f64 {
    let ep = |score| tuning.expected_points(score, rating);
    let ep_best = ep(best);
    match played {
        Some(played) => grade::ep_loss(ep_best, ep(played)),
        None => {
            let after_search = grade::ep_loss(ep_best, ep(after));
            let last_line_floor = third.map_or(0.0, |score| grade::ep_loss(ep_best, ep(score)));
            after_search.max(last_line_floor)
        }
    }
}

fn classify_record(record: &Value, tuning: &GradeTuning) -> Result<Prediction, String> {
    let expected = record["chesscom_class"]
        .as_str()
        .ok_or("missing chesscom_class")?
        .to_string();
    let fen = record["fen_before"].as_str().ok_or("missing fen_before")?;
    let sign = match fen.split_whitespace().nth(1) {
        Some("w") => 1,
        Some("b") => -1,
        _ => return Err("fen_before has no valid side to move".to_string()),
    };
    let before = &record["local_before"];
    let uci = record["uci"].as_str().ok_or("missing uci")?;
    let best = mover_score(before, "best_cp_white", "best_mate_white", sign)
        .ok_or("local best score is missing")?;
    let played = before
        .get("played_move")
        .filter(|value| !value.is_null())
        .and_then(|line| mover_score(line, "cp_white", "mate_white", sign));
    let second = mover_score(before, "second_cp_white", "second_mate_white", sign);
    let third = mover_score(before, "third_cp_white", "third_mate_white", sign);
    let engine_choice = before["best_uci"].as_str() == Some(uci);
    let after_value = &record["local_after"];
    let after = mover_score(after_value, "best_cp_white", "best_mate_white", sign)
        .or(if engine_choice { Some(best) } else { played })
        .ok_or("local after score is missing for a non-Best row")?;
    let mate_change = grade::mate_change(best, after);
    let is_engine_best = engine_choice
        || (mate_change == grade::MateChange::None && played.is_some_and(|score| score == best));
    let rating = record["mover_elo"]
        .as_u64()
        .and_then(|value| u16::try_from(value).ok());
    let ep = |score| tuning.expected_points(score, rating);
    let ep_before = ep(best);
    let loss = classification_loss(tuning, rating, best, played, after, third);
    let ep_after = ep_before - loss;
    let forced_win_available =
        matches!(best, Score::Mate(mate) if mate > 0) || ep_before >= tuning.decisive_ep;
    let missed_forced_win =
        forced_win_available && !is_engine_best && ep(after) < tuning.missed_win_ep_after;
    let facts = MoveFacts {
        // Plain rows are already known not to be Forced or Book. Sacrifice/recapture evidence is
        // outside this plain-label baseline; second-best evidence remains available to Great,
        // whose result is projected back to its underlying plain band below.
        legal_moves: 30,
        in_check: false,
        other_king_reply: false,
        only_king_move: false,
        only_safe_escape: false,
        delivers_mate: false,
        king_move: false,
        in_book: false,
        is_engine_best,
        engine_choice,
        mate_change,
        tie_refused: grade::tie_refused_with(best, after, tuning),
        ep_before,
        ep_after,
        search_loss: None,
        material_lost: None,
        cp_lost: None,
        ep_second_best: second.map(ep),
        sacrificed_material: 0,
        refuted_sacrifice: false,
        recapture: false,
        capture_gain: 0,
        decoy: false,
        opponent_prev_loss: 0.0,
        missed_forced_win,
        rating,
    };
    let classification = grade::classify_with(&facts, tuning);
    let raw_prediction = classification.class;
    let prediction = if PLAIN_CLASSES.contains(&raw_prediction.id()) {
        raw_prediction
    } else {
        classification.overridden_band.unwrap_or(raw_prediction)
    };
    if !PLAIN_CLASSES.contains(&prediction.id()) {
        return Err(format!(
            "grading-6 produced out-of-scope {} without a plain overridden band",
            prediction.id()
        ));
    }
    Ok(Prediction {
        expected,
        prediction: prediction.id().to_string(),
        raw_prediction: raw_prediction.id().to_string(),
    })
}

fn run(input: PathBuf, output: PathBuf) -> Result<(), String> {
    let source = fs::read_to_string(&input)
        .map_err(|error| format!("cannot read {}: {error}", input.display()))?;
    let tuning = GradeTuning::default();
    let mut predictions = Vec::new();
    let mut raw_out_of_scope = BTreeMap::new();
    for (index, line) in source.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        let record: Value = serde_json::from_str(line)
            .map_err(|error| format!("{}:{}: {error}", input.display(), index + 1))?;
        let label = record["chesscom_class"].as_str().unwrap_or("");
        if !PLAIN_CLASSES.contains(&label) {
            continue;
        }
        let prediction = classify_record(&record, &tuning)
            .map_err(|error| format!("{}:{}: {error}", input.display(), index + 1))?;
        if prediction.raw_prediction != prediction.prediction {
            *raw_out_of_scope
                .entry(prediction.raw_prediction.clone())
                .or_insert(0) += 1;
        }
        predictions.push(prediction);
    }
    let result = Output {
        schema: "openply-local-grading6-predictions-v1".to_string(),
        rules_version: RULES_VERSION.to_string(),
        rows: predictions.len(),
        raw_out_of_scope,
        predictions,
    };
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    let mut payload = serde_json::to_vec(&result).map_err(|error| error.to_string())?;
    payload.push(b'\n');
    fs::write(&output, payload)
        .map_err(|error| format!("cannot write {}: {error}", output.display()))?;
    println!("grading-6: {} rows -> {}", result.rows, output.display());
    Ok(())
}

fn main() {
    let arguments: Vec<_> = env::args_os().collect();
    if arguments.len() != 3 {
        eprintln!("usage: grading6_baseline INPUT.jsonl OUTPUT.json");
        std::process::exit(2);
    }
    if let Err(error) = run(PathBuf::from(&arguments[1]), PathBuf::from(&arguments[2])) {
        eprintln!("{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::MoveClass;
    use serde_json::json;

    #[test]
    fn white_pov_scores_only_need_the_mover_sign() {
        let search = json!({"best_cp_white": 70, "best_mate_white": null});
        assert_eq!(
            mover_score(&search, "best_cp_white", "best_mate_white", 1),
            Some(Score::Cp(70))
        );
        assert_eq!(
            mover_score(&search, "best_cp_white", "best_mate_white", -1),
            Some(Score::Cp(-70))
        );
    }

    #[test]
    fn a_mate_on_the_board_belongs_to_the_mover() {
        let search = json!({"best_cp_white": null, "best_mate_white": 0});
        for sign in [1, -1] {
            assert_eq!(
                mover_score(&search, "best_cp_white", "best_mate_white", sign),
                Some(Score::Mate(1))
            );
        }
    }

    #[test]
    fn played_line_uses_same_search_loss_and_absence_uses_last_line_floor() {
        let tuning = GradeTuning::default();
        let best = Score::Cp(100);
        let played = Score::Cp(80);
        let after = Score::Cp(70);
        let third = Score::Cp(20);
        let played_loss =
            classification_loss(&tuning, None, best, Some(played), after, Some(third));
        let absent_loss = classification_loss(&tuning, None, best, None, after, Some(third));
        assert!(played_loss < absent_loss);
        assert!(
            absent_loss
                > grade::ep_loss(
                    tuning.expected_points(best, None),
                    tuning.expected_points(after, None)
                )
        );
    }

    #[test]
    fn public_classifier_is_used_and_great_is_projected_to_its_plain_band() {
        let record = json!({
            "chesscom_class": "best",
            "fen_before": "8/8/8/8/8/8/4K3 w - - 0 1",
            "uci": "e2e4",
            "mover_elo": 2800,
            "local_before": {
                "best_uci": "e2e4", "best_cp_white": 100, "best_mate_white": null,
                "second_cp_white": -200, "second_mate_white": null,
                "third_cp_white": -300, "third_mate_white": null,
                "played_move": {"cp_white": 100, "mate_white": null}
            },
            "local_after": {"best_cp_white": 100, "best_mate_white": null}
        });
        let prediction = classify_record(&record, &GradeTuning::default()).unwrap();
        assert_eq!(prediction.raw_prediction, MoveClass::Great.id());
        assert_eq!(prediction.prediction, MoveClass::Best.id());
    }
}
