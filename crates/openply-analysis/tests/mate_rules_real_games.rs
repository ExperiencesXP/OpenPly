//! Regression: two real chess.com games (names removed) whose stored Stockfish evaluations sit
//! beyond the Lichess win-percent ceiling, where every score of +-10 pawns or more and every mate
//! reads as the same expected points. Without explicit mate rules, a move that allows mate in one
//! from -13.99, and a move that throws away a forced mate, both graded as `Best`.

use openply_analysis::{
    EpCurve, GradeOptions, GradeTuning, RULES_VERSION, grade_game, grade_game_with,
};
use openply_core::{Game, GameAnalysis, GameEvals, GradingContext, MoveClass, Score};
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
    graded_with(name, &GradeTuning::default())
}

fn graded_with(name: &str, tuning: &GradeTuning) -> GameAnalysis {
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
    grade_game_with(
        &case.game,
        &case.evals,
        &context,
        &GradeOptions::default(),
        tuning,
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
fn allowing_mate_in_one_from_a_lost_position_is_a_mistake_never_good() {
    let analysis = graded("mate-allowed");
    // Ply 22, black Nxc6: -13.99 before (best g7g6), mate in one against after.
    let ply = analysis.plies.iter().find(|p| p.ply == 22).unwrap();
    assert_eq!(ply.san, "Nxc6");
    // chess.com: Mistake for every mate in <= 3 allowed from below -3 (228 of 228 labels). The
    // owner's invariant is that it is never Good or Best.
    assert_eq!(ply.class, MoveClass::Mistake, "{ply:?}");
    assert_eq!(ply.blunder_cause, None);
    // Ply 23, Qf7#: the engine's move and mate. Still Best.
    assert_eq!(class_of(&analysis, 23), MoveClass::Best);
}

#[test]
fn a_move_that_is_not_the_engines_and_loses_score_is_not_best_beyond_the_ceiling() {
    let analysis = graded("mate-allowed");
    // Ply 18, black f6: -10.53 with b8c6, -11.52 after f6. Both clamp to the same EP, but the move
    // is neither the engine's choice nor equal to it: Excellent (the slip is 1 pawn at -10).
    assert_eq!(class_of(&analysis, 18), MoveClass::Excellent);
    // Ply 20, black Kf8: -11.24 -> -13.13: the tail still prices the 1.9 pawn slip, but under the
    // grading-15 Excellent edge (0.03); grading-14 called it Good. Still not Best.
    assert_eq!(class_of(&analysis, 20), MoveClass::Excellent);
}

#[test]
fn bxd5_giving_up_mate_in_ten_is_good_under_grading_14() {
    // Pin the baseline before deciding which parts of the draft refit to keep.
    let baseline = GradeTuning {
        curve: EpCurve {
            scale_cp: 125.0,
            ..EpCurve::default()
        },
        excellent_max_ep: 0.02,
        good_max_ep: 0.05,
        mistake_max_ep: 0.20,
        best_raw_tolerance_cp: -1.0,
        ..GradeTuning::default()
    };
    let analysis = graded_with("mate-lost", &baseline);
    let ply = &analysis.plies[22];
    assert_eq!((ply.ply, ply.san.as_str()), (23, "Bxd5"));
    assert_eq!(ply.best_uci.as_deref(), Some("c3d5")); // Nd5
    assert_eq!(ply.score_before, Score::Mate(10));
    assert_eq!(ply.score_after, Score::Cp(1911));
    assert_eq!(ply.class, MoveClass::Good, "{ply:?}");
}

#[test]
fn throwing_away_a_forced_mate_is_not_best() {
    let analysis = graded("mate-lost");
    // Ply 23, white Bxd5: mate in 10 with Nd5, +19.11 after. Lichess: "Lost forced checkmate
    // sequence". chess.com labels a mate thrown away into +9..+12 a Good (160 of 202); the EP
    // bands decide, and it is never Best. Known grading-15 gap: the refit's 0.03 Excellent edge
    // puts this 0.0225 EP loss in Excellent (grading-14: Good). A thrown-mate floor is open work.
    let ply = analysis.plies.iter().find(|p| p.ply == 23).unwrap();
    assert_eq!(ply.san, "Bxd5");
    assert_eq!(ply.class, MoveClass::Excellent, "{ply:?}");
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
fn walking_into_a_long_mate_from_a_hopeless_position_is_only_good() {
    let analysis = graded("mate-lost");
    // Ply 24, black Be6: -19.11 -> mated in 11. chess.com: Good from below -10 (every one of 340
    // labels of a mate in 4 or more from there); short mates are Mistakes.
    assert_eq!(class_of(&analysis, 24), MoveClass::Good);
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
    // Ply 30, black Kg6: mated in 12 with Ke7, mated in 7 after Kg6. chess.com: Excellent (every
    // shortening except into mate in one is).
    assert_eq!(class_of(&analysis, 30), MoveClass::Excellent);
}
