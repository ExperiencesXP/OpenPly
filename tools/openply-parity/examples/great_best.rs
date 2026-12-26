//! Replay alternate Great gates against the same observed facts, without changing saved grades.
use openply_analysis::{
    GradeOptions, GradeTuning, RULES_VERSION,
    grade::{MoveFacts, classify_with_root},
    grade_game_observed,
};
use openply_core::{Game, GameEvals, GradingContext};
use serde::Deserialize;
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Case {
    name: String,
    game: Game,
    evals: GameEvals,
    labels: BTreeMap<usize, String>,
}

// Alter only Great-specific tuning for this ply. All other eligibility checks,
// including recaptures and material gains, still run in the real classifier.
fn candidate(f: &MoveFacts, allow_save: bool, require_conversion: bool) -> GradeTuning {
    let mut t = GradeTuning::default();
    let Some(second) = f.ep_second_best else {
        return t;
    };
    // A check with several legal replies can still have a single saving move.
    // Keep the existing decided-position and forced-reply rules.
    if allow_save
        && f.in_check
        && f.engine_choice
        && f.ep_before < t.great_max_ep - 1e-9
        && f.ep_before - second > t.great_check_save_gap_ep + 1e-9
    {
        t.great_check_min_legal_moves = f64::from(f.legal_moves) + 1.0;
    }
    // A gift alone cannot justify Great if the runner-up also wins comfortably.
    // An independent outcome change or only-good move can still qualify.
    if require_conversion && second > t.great_decided_alternative_ep + 1e-9 {
        t.great_punish_min_gift_ep = 2.0;
    }
    t
}

fn main() {
    let cases: Vec<Case> = serde_json::from_reader(std::io::stdin().lock()).expect("frozen games");
    println!(
        "game,ply,reference,baseline,save,conversion,both,evasion,refined,san,legal_moves,ep_before,ep_second,opponent_loss"
    );
    let tuning = GradeTuning::default();
    for Case {
        name,
        game,
        evals,
        labels,
    } in cases
    {
        let context = GradingContext {
            white_rating: game.white.rating,
            black_rating: game.black.rating,
            rules_version: RULES_VERSION.to_owned(),
        };
        let mut facts = Vec::new();
        let analysis = grade_game_observed(
            &game,
            &evals,
            &context,
            &GradeOptions::default(),
            &tuning,
            1_766_000_000_000,
            |f| facts.push(f.clone()),
        )
        .unwrap();
        assert_eq!(labels.len(), analysis.plies.len());
        for p in &analysis.plies {
            let i = usize::from(p.ply);
            // Switch off every later change for the grading-16 comparisons.
            let mut original = facts[i - 1].clone();
            original.other_king_reply = false;
            original.only_king_move = false;
            original.only_safe_escape = false;
            original.delivers_mate = false;
            let f = &original;
            let classify = |save, conversion| {
                classify_with_root(
                    f,
                    &candidate(f, save, conversion),
                    &evals.positions[i - 1],
                    &p.uci,
                )
                .class
            };
            let baseline = classify(false, false);
            let save = classify(true, false);
            let evasion = if facts[i - 1].other_king_reply {
                save
            } else {
                baseline
            };
            // Grading 18 also lifts the veto on king steps in won positions.
            let decided_king_step = f.in_check
                && f.king_move
                && f.ep_before >= tuning.great_max_ep - openply_analysis::grade::EDGE_EPS;
            if !facts[i - 1].delivers_mate
                && !facts[i - 1].only_king_move
                && !facts[i - 1].only_safe_escape
                && !decided_king_step
            {
                assert_eq!(p.class, evasion);
            }
            println!(
                "{name},{i},{},{},{},{},{},{},{},{},{},{:.5},{},{:.5}",
                labels[&i],
                baseline.id(),
                save.id(),
                classify(false, true).id(),
                classify(true, true).id(),
                evasion.id(),
                p.class.id(),
                p.san,
                f.legal_moves,
                f.ep_before,
                f.ep_second_best
                    .map(|v| format!("{v:.5}"))
                    .unwrap_or_default(),
                f.opponent_prev_loss
            );
        }
    }
}
