use openply_core::{Line, PositionEval, Score};
use openply_practice::strength::choose_engine_move;

fn evaluation() -> PositionEval {
    let line = |uci: &str, cp: i32| Line {
        uci: uci.to_string(),
        score: Score::Cp(cp),
        pv: vec![uci.to_string()],
        depth: 20,
        nodes: None,
    };
    PositionEval {
        source: None,
        search_ms: None,
        fen: "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1".to_string(),
        depth: 20,
        lines: vec![line("e2e4", 80), line("d2d4", 0), line("g1f3", -80)],
    }
}

#[test]
fn full_strength_always_uses_the_first_multi_pv_line() {
    for seed in 0..100 {
        let choice = choose_engine_move(&evaluation(), None, seed).unwrap();
        assert_eq!(choice.uci, "e2e4");
        assert_eq!(choice.probabilities[0], 1.0);
    }
}

#[test]
fn rated_play_is_seeded_legal_and_has_normalised_probabilities() {
    let eval = evaluation();
    let a = choose_engine_move(&eval, Some(1_200), 42).unwrap();
    let b = choose_engine_move(&eval, Some(1_200), 42).unwrap();
    assert_eq!(a, b);
    assert!(eval.lines.iter().any(|line| line.uci == a.uci));
    assert_eq!(a.probabilities.len(), 3);
    assert!((a.probabilities.iter().sum::<f64>() - 1.0).abs() < 1e-9);
}

#[test]
fn the_rating_model_makes_more_errors_at_400_than_at_2800() {
    let eval = evaluation();
    let mut beginners_best = 0;
    let mut experts_best = 0;
    let mut beginner_alternatives = 0;
    let samples = 6_000;
    for seed in 0..samples {
        if choose_engine_move(&eval, Some(400), seed).unwrap().uci == "e2e4" {
            beginners_best += 1;
        } else {
            beginner_alternatives += 1;
        }
        if choose_engine_move(&eval, Some(2_800), seed).unwrap().uci == "e2e4" {
            experts_best += 1;
        }
    }
    let beginner_rate = beginners_best as f64 / samples as f64;
    let expert_rate = experts_best as f64 / samples as f64;
    assert!(beginner_rate < 0.60, "beginner best rate {beginner_rate}");
    assert!(
        beginner_alternatives > samples / 4,
        "alternatives must be reachable"
    );
    assert!(expert_rate > 0.85, "expert best rate {expert_rate}");
    assert!(expert_rate > beginner_rate + 0.25);
}
