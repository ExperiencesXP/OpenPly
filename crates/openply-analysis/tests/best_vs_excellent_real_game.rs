//! Regression: a real chess.com game (names removed) where a loose expected-points tie once graded
//! too many moves `Best`. chess.com's definition is "Best: the engine's top choice; Excellent:
//! almost as good" (review-spec §3.1). A move the engine did not pick is `Best` only when it ties on
//! raw scores: identical in the same search, at least as good in the search after it, or within
//! 10 cp in both (rules grading-16), or when it gives checkmate (grading-20).

use openply_analysis::{GradeOptions, GradeTuning, RULES_VERSION, grade_game, ties_for_best};
use openply_core::{Game, GameAnalysis, GameEvals, GradingContext, MoveClass, PlyAnalysis, Score};
use serde::Deserialize;

const FIXTURE: &str = include_str!("../../../spec/grading/real-near-best.json");

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    game: Game,
    evals: GameEvals,
}

fn graded() -> (GameAnalysis, GameEvals) {
    let fixture: Fixture = serde_json::from_str(FIXTURE).expect("fixture parses");
    let case = fixture.cases.into_iter().next().expect("one case");
    let context = GradingContext {
        white_rating: case.game.white.rating,
        black_rating: case.game.black.rating,
        rules_version: RULES_VERSION.to_string(),
    };
    let analysis = grade_game(
        &case.game,
        &case.evals,
        &context,
        &GradeOptions::default(),
        0,
    )
    .expect("grades");
    (analysis, case.evals)
}

fn ply(analysis: &GameAnalysis, ply: u16) -> &PlyAnalysis {
    analysis.plies.iter().find(|p| p.ply == ply).expect("ply")
}

#[test]
fn a_near_tie_needs_both_searches() {
    let (analysis, evals) = graded();
    // Ply 27, white Bxe6: second line, 1 cp behind in the ranking search.
    let p = ply(&analysis, 27);
    assert_ne!(p.best_uci.as_deref(), Some(p.uci.as_str()));
    assert_eq!(p.class, MoveClass::Best, "{p:?}");
    let root = &evals.positions[26];
    let Some(Score::Cp(best)) = root.best().map(|line| line.score) else {
        panic!("centipawn position");
    };
    let tuning = GradeTuning::default();
    let ties = |stored: i32, after: i32| {
        let mut root = root.clone();
        let line = root.lines.iter_mut().find(|line| line.uci == p.uci);
        line.expect("a stored line").score = Score::Cp(best - stored);
        ties_for_best(&root, &p.uci, Score::Cp(best - after), false, &tuning)
    };
    assert!(ties(10, 10));
    assert!(!ties(11, 10) && !ties(10, 11), "either search can refuse");
    assert!(ties(40, 0), "as good as the first line once searched");
    assert!(!ties(40, 1));
    // A mate is never a near tie.
    assert!(!ties_for_best(
        root,
        &p.uci,
        Score::Mate(-9),
        false,
        &tuning
    ));
}

#[test]
fn a_move_outside_the_engines_lines_is_never_best() {
    let (analysis, evals) = graded();
    // Ply 36, black Qxc4: not among the two lines Stockfish kept, so it ranked below both.
    let p = ply(&analysis, 36);
    assert_eq!(p.san, "Qxc4");
    let lines = &evals.positions[35].lines;
    assert!(lines.iter().all(|line| line.uci != p.uci));
    assert_eq!(p.class, MoveClass::Excellent, "{p:?}");
}

#[test]
fn every_best_move_is_the_engines_choice_or_ties_with_it() {
    let (analysis, evals) = graded();
    for p in analysis.plies.iter().filter(|p| p.class == MoveClass::Best) {
        let root = &evals.positions[usize::from(p.ply) - 1];
        assert!(
            p.best_uci.as_deref() == Some(p.uci.as_str())
                || ties_for_best(
                    root,
                    &p.uci,
                    p.score_after,
                    p.san.ends_with('#'),
                    &GradeTuning::default()
                ),
            "ply {} {} graded Best without matching the engine's score",
            p.ply,
            p.san
        );
    }
}

#[test]
fn the_game_has_excellent_moves_at_all() {
    let (analysis, _) = graded();
    let excellent = analysis
        .plies
        .iter()
        .filter(|p| p.class == MoveClass::Excellent)
        .count();
    assert!(excellent >= 3, "only {excellent} excellent moves");
}
