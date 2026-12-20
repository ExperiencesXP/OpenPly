//! Regression: a real chess.com game (names removed) where moves that were not the engine's
//! choice, and that Stockfish's own multi-PV ranked a little lower, graded `Best`. chess.com's
//! definition is "Best: the engine's top choice; Excellent: almost as good" (review-spec §3.1), so a
//! non-engine move needs an exact root tie or two searches within 8 cp of the top line.

use openply_analysis::{GradeOptions, GradeTuning, RULES_VERSION, grade_game};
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
fn a_move_the_same_search_ranks_second_is_best_only_within_the_tolerance() {
    let (analysis, _) = graded();
    // Ply 4, black Qxd5: Stockfish's second line, 4 cp behind its first: a tie (under the Book label).
    let p = ply(&analysis, 4);
    assert_eq!(p.san, "Qxd5");
    assert_ne!(p.best_uci.as_deref(), Some(p.uci.as_str()));
    assert_eq!(p.class, MoveClass::Book, "{p:?}");
    assert_eq!(p.overridden_band, Some(MoveClass::Best), "{p:?}");
    // Ply 27, white Bxe6: second line, 1 cp behind.
    assert_eq!(ply(&analysis, 27).class, MoveClass::Best);
    // Ply 5, white Nf3: second line, 40 cp behind: Excellent at best.
    let p = ply(&analysis, 5);
    assert_eq!(p.san, "Nf3");
    assert_ne!(p.class, MoveClass::Best, "{p:?}");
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
fn every_best_move_is_the_engines_choice_or_within_the_tolerance() {
    let (analysis, evals) = graded();
    for p in analysis.plies.iter().filter(|p| p.class == MoveClass::Best) {
        if p.best_uci.as_deref() == Some(p.uci.as_str()) {
            continue;
        }
        let lines = &evals.positions[usize::from(p.ply) - 1].lines;
        let best = lines.first().map(|line| line.score);
        let played = lines
            .iter()
            .find(|line| line.uci == p.uci)
            .map(|line| line.score);
        let tolerance = GradeTuning::default().best_raw_tolerance_cp;
        let within = match (best, played) {
            (Some(Score::Cp(best)), Some(Score::Cp(played))) => {
                best == played
                    || matches!(p.score_after, Score::Cp(after)
                    if f64::from(best) - f64::from(played.min(after)) <= tolerance)
            }
            (best, played) => played.is_some() && played == best,
        };
        assert!(
            within,
            "ply {} {} graded Best outside the engine's tolerance",
            p.ply, p.san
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
