//! End-to-end golden case: `spec/grading/short-game.json`.
//!
//! A real miniature (the Scholar's Mate trap) with hand-built multi-PV evaluations, graded through
//! the whole public surface: classes, expected points, per-move accuracy, the game accuracies, the
//! performance estimates, phases, clocks and the blunder cause. Shared with OpenSkak, so it pins
//! the grading contract rather than any implementation detail.

use openply_analysis::book::OpeningBook;
use openply_analysis::grade::{MoveFacts, classify};
use openply_analysis::grade_game;
use openply_analysis::{GradeOptions, RULES_VERSION, clock};
use openply_core::{
    AccuracyMethod, AnalysisStatus, BlunderCause, Game, GameAnalysis, GameEvals, GradingContext,
    MoveClass, Pressure,
};
use serde::Deserialize;

const FIXTURE: &str = include_str!("../../../spec/grading/short-game.json");

#[derive(Debug, Deserialize)]
struct Fixture {
    rules_version: String,
    game: Game,
    evals: GameEvals,
    context: GradingContext,
    options: Options,
    expected: Expected,
}

#[derive(Debug, Deserialize)]
struct Options {
    accuracy_method: AccuracyMethod,
    turning_points: bool,
}

#[derive(Debug, Deserialize)]
struct Expected {
    status: String,
    depth: u16,
    phase_starts: [Option<u16>; 2],
    book_plies: u16,
    plies: Vec<ExpectedPly>,
    think_ms: Vec<Option<u64>>,
    pressure_first_ply: Pressure,
    blunder: ExpectedBlunder,
    accuracy_lichess: Accuracy,
    accuracy_tolerance: f64,
    ratings: Ratings,
}

#[derive(Debug, Deserialize)]
struct ExpectedPly {
    ply: u16,
    san: String,
    #[serde(rename = "class")]
    class: String,
    overridden_band: Option<String>,
    ep_before: f64,
    ep_after: f64,
}

#[derive(Debug, Deserialize)]
struct ExpectedBlunder {
    ply: u16,
    blunder_cause: Option<BlunderCause>,
    turning_point: bool,
}

#[derive(Debug, Deserialize)]
struct Accuracy {
    white: f64,
    black: f64,
}

#[derive(Debug, Deserialize)]
struct Ratings {
    white: u16,
    black: u16,
}

fn fixture() -> Fixture {
    serde_json::from_str(FIXTURE).expect("spec/grading/short-game.json parses")
}

fn graded(fixture: &Fixture) -> GameAnalysis {
    let options = GradeOptions {
        accuracy_method: fixture.options.accuracy_method,
        turning_points: fixture.options.turning_points,
        ..GradeOptions::default()
    };
    grade_game(
        &fixture.game,
        &fixture.evals,
        &fixture.context,
        &options,
        1_766_000_000_000,
    )
    .expect("the golden game grades")
}

#[test]
fn fixture_is_the_current_rules_version() {
    assert_eq!(fixture().rules_version, RULES_VERSION);
}

#[test]
fn fixture_game_and_evals_line_up() {
    let fixture = fixture();
    assert_eq!(
        fixture.evals.positions.len(),
        fixture.game.moves.len() + 1,
        "one evaluation per position"
    );
    assert_eq!(fixture.expected.plies.len(), fixture.game.moves.len());
    assert_eq!(fixture.expected.think_ms.len(), fixture.game.moves.len());
}

#[test]
fn grading_status_and_depth_match_the_fixture() {
    let fixture = fixture();
    let analysis = graded(&fixture);
    assert_eq!(fixture.expected.status, "complete");
    assert_eq!(analysis.status, AnalysisStatus::Complete);
    assert_eq!(analysis.depth, fixture.expected.depth);
    assert_eq!(analysis.phase_starts, fixture.expected.phase_starts);
    assert_eq!(analysis.grading.rules_version, RULES_VERSION);
    assert_eq!(analysis.game_id.as_str(), "pgn:scholars-mate");
    assert_eq!(analysis.created_at, 1_766_000_000_000);
}

#[test]
fn book_depth_matches_the_opening_data() {
    let fixture = fixture();
    let after_fens: Vec<String> = fixture
        .game
        .moves
        .iter()
        .map(|record| record.fen_after.clone())
        .collect();
    let book = OpeningBook::bundled();
    assert_eq!(book.book_plies(&after_fens), fixture.expected.book_plies);
    // The known line includes 2...Nc6 3.Qh5; 3...Nf6 allows mate and leaves the book.
    assert_eq!(book.first_deviation(&after_fens), Some(6));
}

#[test]
fn every_ply_matches_the_golden_expectation() {
    let fixture = fixture();
    let analysis = graded(&fixture);
    let tolerance = fixture.expected.accuracy_tolerance;
    for (ply, expected) in analysis.plies.iter().zip(&fixture.expected.plies) {
        assert_eq!(ply.ply, expected.ply);
        assert_eq!(ply.san, expected.san);
        assert_eq!(
            ply.class.id(),
            expected.class,
            "ply {} ({}): expected {} but got {}",
            ply.ply,
            ply.san,
            expected.class,
            ply.class.id()
        );
        assert_eq!(
            ply.overridden_band.map(|class| class.id()),
            expected.overridden_band.as_deref(),
            "ply {} ({}): overridden band",
            ply.ply,
            ply.san
        );
        assert!(
            (ply.ep_before - expected.ep_before).abs() < tolerance,
            "ply {}: ep_before {} vs {}",
            ply.ply,
            ply.ep_before,
            expected.ep_before
        );
        assert!(
            (ply.ep_after - expected.ep_after).abs() < tolerance,
            "ply {}: ep_after {} vs {}",
            ply.ply,
            ply.ep_after,
            expected.ep_after
        );
        assert!(
            ply.move_accuracy.is_finite() && (0.0..=100.0).contains(&ply.move_accuracy),
            "ply {}: move accuracy {} out of range",
            ply.ply,
            ply.move_accuracy
        );
    }
}

#[test]
fn the_move_that_allows_mate_in_one_is_a_blunder_and_a_turning_point() {
    let fixture = fixture();
    let analysis = graded(&fixture);
    let blunder = analysis
        .plies
        .iter()
        .find(|ply| ply.ply == fixture.expected.blunder.ply)
        .expect("the blunder ply exists");
    // Walking into mate from an equal position is a Blunder, with the mate as its cause (rules
    // grading-9; grading-6..8 followed chess.com's labels and called it a Miss).
    assert_eq!(blunder.class, MoveClass::Blunder);
    assert_eq!(
        blunder.blunder_cause,
        fixture.expected.blunder.blunder_cause
    );
    assert_eq!(
        blunder.turning_point,
        fixture.expected.blunder.turning_point
    );
    assert!(blunder.ep_loss > 0.30, "loss was {}", blunder.ep_loss);
    // Only the blunder is a turning point; the rest of the game is steady.
    assert_eq!(
        analysis
            .plies
            .iter()
            .filter(|ply| ply.turning_point)
            .count(),
        1
    );
}

#[test]
fn clocks_come_from_the_game() {
    let fixture = fixture();
    let analysis = graded(&fixture);
    for (ply, expected) in analysis.plies.iter().zip(&fixture.expected.think_ms) {
        assert_eq!(ply.think_ms, *expected, "ply {}", ply.ply);
    }
    assert_eq!(
        analysis.plies[0].pressure,
        Some(fixture.expected.pressure_first_ply)
    );
    // 600+0: an even-pace budget of 13.5 s and no pressure in a 60 s reference game.
    assert!(!fixture.game.time_control.is_correspondence());
    assert_eq!(
        clock::pressure(560_000, &fixture.game.time_control),
        Pressure::Comfortable
    );
}

#[test]
fn game_accuracy_matches_the_golden_expectation() {
    let fixture = fixture();
    let analysis = graded(&fixture);
    let tolerance = fixture.expected.accuracy_tolerance;
    assert_eq!(analysis.accuracy.method, AccuracyMethod::Lichess);
    let white = analysis.accuracy.white.overall.expect("White accuracy");
    let black = analysis.accuracy.black.overall.expect("Black accuracy");
    assert!(
        (white - fixture.expected.accuracy_lichess.white).abs() < tolerance,
        "White accuracy {white} vs {}",
        fixture.expected.accuracy_lichess.white
    );
    assert!(
        (black - fixture.expected.accuracy_lichess.black).abs() < tolerance,
        "Black accuracy {black} vs {}",
        fixture.expected.accuracy_lichess.black
    );
    assert!(white > black, "the winner was the more accurate player");

    // The alternative method is computed too, and is a different number.
    assert_eq!(analysis.alt_accuracy.method, AccuracyMethod::ChessComStyle);
    let chesscom = analysis
        .alt_accuracy
        .white
        .overall
        .expect("chess.com style");
    assert!((0.0..=100.0).contains(&chesscom));
    assert!((chesscom - white).abs() > 1e-9);
}

#[test]
fn phase_accuracy_is_absent_when_a_phase_has_no_moves() {
    let fixture = fixture();
    let analysis = graded(&fixture);
    // A seven-ply game is entirely opening.
    assert!(analysis.accuracy.white.opening.is_some());
    assert!(analysis.accuracy.white.middlegame.is_none());
    assert!(analysis.accuracy.white.endgame.is_none());
    assert_eq!(analysis.plies[0].phase, openply_core::Phase::Opening);
    assert_eq!(analysis.plies[6].phase, openply_core::Phase::Opening);
}

#[test]
fn performance_estimates_match_the_golden_expectation() {
    let fixture = fixture();
    let analysis = graded(&fixture);
    assert_eq!(
        analysis.ratings.method,
        openply_analysis::rating::RATING_METHOD
    );
    assert_eq!(analysis.ratings.white, Some(fixture.expected.ratings.white));
    assert_eq!(analysis.ratings.black, Some(fixture.expected.ratings.black));
    // The winner's estimate sits above both anchors, the blunderer's far below them.
    assert!(analysis.ratings.white.expect("White") > 1600);
    assert!(analysis.ratings.black.expect("Black") < 1000);
}

#[test]
fn the_fixture_is_reproducible() {
    let fixture = fixture();
    let first = graded(&fixture);
    let second = graded(&fixture);
    assert_eq!(first, second, "grading is pure and deterministic");
}

#[test]
fn every_graded_ply_agrees_with_the_classifier_alone() {
    // The pipeline's facts must reproduce the standalone classifier exactly: a regression net for
    // the integration between `grade_game` and `grade`.
    let fixture = fixture();
    let analysis = graded(&fixture);
    for ply in &analysis.plies {
        let facts = MoveFacts {
            legal_moves: 20,
            in_check: false,
            other_king_reply: false,
            only_king_move: false,
            only_safe_escape: false,
            delivers_mate: false,
            king_move: false,
            in_book: ply.class == MoveClass::Book,
            is_engine_best: ply.class == MoveClass::Best,
            engine_choice: ply.class == MoveClass::Best,
            mate_change: openply_analysis::grade::MateChange::None,
            tie_refused: false,
            ep_before: ply.ep_before,
            ep_after: ply.ep_after,
            search_loss: None,
            material_lost: None,
            cp_lost: None,
            ep_second_best: None,
            sacrificed_material: 0,
            refuted_sacrifice: false,
            recapture: false,
            capture_gain: 0,
            decoy: false,
            opponent_prev_loss: 0.0,
            missed_forced_win: false,
            rating: None,
        };
        assert_eq!(
            classify(&facts).class,
            ply.class,
            "ply {} ({}) disagrees with the classifier",
            ply.ply,
            ply.san
        );
    }
}

#[test]
fn motifs_are_left_to_the_coach_lane() {
    let analysis = graded(&fixture());
    assert!(analysis.plies.iter().all(|ply| ply.motifs.is_empty()));
}
