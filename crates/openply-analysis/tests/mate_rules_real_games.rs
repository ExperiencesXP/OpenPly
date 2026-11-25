//! Regression: two real chess.com games (names removed) whose stored Stockfish evaluations sit
//! beyond the Lichess win-percent ceiling, where every score of +-10 pawns or more and every mate
//! reads as the same expected points. Without explicit mate rules, a move that allows mate in one
//! from -13.99, and a move that throws away a forced mate, both graded as `Best`.

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::{BlunderCause, Game, GameAnalysis, GameEvals, GradingContext, MoveClass};
use serde::Deserialize;

const FIXTURE: &str = include_str!("../../../spec/grading/real-mate-cases.json");

#[derive(Deserialize)]
struct Fixture {
    cases: Vec<Case>,
}

#[derive(Deserialize)]
struct Case {
    name: String,
    game: Game,
    evals: GameEvals,
}

fn graded(name: &str) -> GameAnalysis {
    let fixture: Fixture = serde_json::from_str(FIXTURE).expect("fixture parses");
    let case = fixture
        .cases
        .into_iter()
        .find(|case| case.name == name)
        .expect("case exists");
    let context = GradingContext {
        white_rating: case.game.white.rating,
        black_rating: case.game.black.rating,
        rules_version: RULES_VERSION.to_string(),
    };
    grade_game(
        &case.game,
        &case.evals,
        &context,
        &GradeOptions::default(),
        0,
    )
    .expect("grades")
}

fn class_of(analysis: &GameAnalysis, ply: u16) -> MoveClass {
    analysis
        .plies
        .iter()
        .find(|p| p.ply == ply)
        .map(|p| p.class)
        .expect("ply exists")
}

#[test]
fn allowing_mate_in_one_is_a_blunder_even_from_a_lost_position() {
    let analysis = graded("mate-allowed");
    // Ply 22, black Nxc6: -13.99 before (best g7g6), mate in one against after.
    let ply = analysis.plies.iter().find(|p| p.ply == 22).unwrap();
    assert_eq!(ply.san, "Nxc6");
    assert_eq!(ply.class, MoveClass::Blunder, "{ply:?}");
    assert_eq!(ply.blunder_cause, Some(BlunderCause::Mate));
    // Ply 23, Qf7#: the engine's move and mate. Still Best.
    assert_eq!(class_of(&analysis, 23), MoveClass::Best);
}

#[test]
fn a_move_that_is_not_the_engines_and_loses_score_is_not_best_beyond_the_ceiling() {
    let analysis = graded("mate-allowed");
    // Ply 18, black f6: -10.53 with b8c6, -11.52 after f6. Both clamp to the same EP, but the move
    // is neither the engine's choice nor equal to it.
    assert_eq!(class_of(&analysis, 18), MoveClass::Excellent);
    // Ply 20, black Kf8: -11.24 -> -13.13.
    assert_eq!(class_of(&analysis, 20), MoveClass::Excellent);
}

#[test]
fn throwing_away_a_forced_mate_is_not_best() {
    let analysis = graded("mate-lost");
    // Ply 23, white Bxd5: mate in 10 with Nd5, +19.11 after. Lichess: "Lost forced checkmate
    // sequence", an inaccuracy while still above +9.99.
    let ply = analysis.plies.iter().find(|p| p.ply == 23).unwrap();
    assert_eq!(ply.san, "Bxd5");
    assert_eq!(ply.class, MoveClass::Inaccuracy, "{ply:?}");
    // Ply 29, Nd6+: the engine's move, mate in 13 -> mate in 12. Best.
    assert_eq!(class_of(&analysis, 29), MoveClass::Best);
}

#[test]
fn the_engines_own_move_is_best_even_when_the_next_search_loses_the_mate() {
    let analysis = graded("mate-lost");
    // Ply 21, white exd5: the engine's first choice with mate in 15, but the search from the new
    // position only finds +32.01. That is the engine's horizon, not the player's error.
    let ply = analysis.plies.iter().find(|p| p.ply == 21).unwrap();
    assert_eq!(ply.san, "exd5");
    assert_eq!(ply.best_uci.as_deref(), Some(ply.uci.as_str()));
    assert_eq!(ply.class, MoveClass::Best, "{ply:?}");
}

#[test]
fn walking_into_a_long_mate_from_a_hopeless_position_follows_lichess() {
    let analysis = graded("mate-lost");
    // Ply 24, black Be6: -19.11 -> mated in 11. Lichess grades a created mate from below -9.99
    // as an inaccuracy; only short mates (<= 3) are always blunders.
    assert_eq!(class_of(&analysis, 24), MoveClass::Inaccuracy);
}

#[test]
fn walking_into_mate_in_one_from_mate_in_four_is_an_inaccuracy() {
    #[derive(Deserialize)]
    struct Reference {
        cases: Vec<Case>,
    }
    let reference: Reference = serde_json::from_str(include_str!(
        "../../../spec/grading/chesscom-reference-games.json"
    ))
    .expect("reference parses");
    let case = reference
        .cases
        .into_iter()
        .find(|case| case.name == "missed-brilliant-bxf7")
        .expect("reference case");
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
    // 30... Ke6: the defence shortens mate in four to mate in one. chess.com: Inaccuracy.
    assert_eq!(class_of(&analysis, 60), MoveClass::Inaccuracy);
}

#[test]
fn shortening_a_forced_mate_against_you_is_not_best() {
    let analysis = graded("mate-lost");
    // Ply 30, black Kg6: mated in 12 with Ke7, mated in 7 after Kg6.
    assert_eq!(class_of(&analysis, 30), MoveClass::Good);
}
