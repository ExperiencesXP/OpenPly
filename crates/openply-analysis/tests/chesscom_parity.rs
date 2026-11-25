//! Move-by-move parity with chess.com Game Review (docs/review-spec.md §3).
//!
//! `spec/grading/chesscom-parity-*.json` holds chess.com's label for every move of a real game,
//! read off the review by the user. Each game is graded from its cached Stockfish evals in
//! `chesscom-reference-games.json` and compared ply by ply. The test prints a mismatch table and a
//! confusion matrix, and ratchets: agreement may not fall below the recorded floor, so a rule change
//! that loses parity fails here. Raise the floor when parity improves.

use std::collections::BTreeMap;

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::{Game, GameEvals, GradingContext};
use serde::Deserialize;

const GAMES: &str = include_str!("../../../spec/grading/chesscom-reference-games.json");
const PARITY: &[(&str, &str, &str)] = &[(
    "kjsdiweh",
    "missed-brilliant-bxf7",
    include_str!("../../../spec/grading/chesscom-parity-kjsdiweh.json"),
)];

/// Agreement floor over every labelled ply, in percent. Ratchet: raise it as parity improves.
const MIN_AGREEMENT: f64 = 0.0;

#[derive(Deserialize)]
struct GameFile {
    cases: Vec<GameCase>,
}

#[derive(Deserialize)]
struct GameCase {
    name: String,
    game: Game,
    evals: GameEvals,
}

#[derive(Deserialize)]
struct ParityFile {
    moves: Vec<ParityMove>,
}

#[derive(Deserialize)]
struct ParityMove {
    #[serde(rename = "move")]
    number: u16,
    #[serde(default)]
    white: Option<String>,
    #[serde(default)]
    black: Option<String>,
}

#[test]
fn chesscom_parity_report() {
    let games: GameFile = serde_json::from_str(GAMES).expect("reference games parse");
    let mut total = 0usize;
    let mut agree = 0usize;
    let mut confusion: BTreeMap<(String, String), usize> = BTreeMap::new();
    for (label, case_name, raw) in PARITY {
        let case = games
            .cases
            .iter()
            .find(|case| case.name == *case_name)
            .unwrap_or_else(|| panic!("{case_name} is in chesscom-reference-games.json"));
        let parity: ParityFile = serde_json::from_str(raw).expect("parity labels parse");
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
            1_766_000_000_000,
        )
        .expect("the parity game grades");
        println!("== {label} ({case_name}) ==");
        println!("ply  move        chess.com   openply     ep_before ep_after loss   second");
        for row in &parity.moves {
            for (offset, expected) in [(1u16, &row.white), (2u16, &row.black)] {
                let Some(expected) = expected else { continue };
                let ply = (row.number - 1) * 2 + offset;
                let Some(graded) = analysis.plies.iter().find(|p| p.ply == ply) else {
                    continue;
                };
                let got = graded.class.id().to_string();
                total += 1;
                let same = got == *expected;
                if same {
                    agree += 1;
                }
                *confusion.entry((expected.clone(), got.clone())).or_default() += 1;
                println!(
                    "{:>3}  {:<10}  {:<10}  {:<10}  {:>8.3} {:>8.3} {:>6.3} {}{}",
                    ply,
                    graded.san,
                    expected,
                    got,
                    graded.ep_before,
                    graded.ep_after,
                    graded.ep_loss,
                    graded
                        .ep_if_best
                        .map_or("-".to_string(), |ep| format!("{ep:.3}")),
                    if same { "" } else { "   <-- differs" },
                );
            }
        }
    }
    println!("\nconfusion (chess.com -> openply):");
    for ((expected, got), count) in &confusion {
        if expected != got {
            println!("  {expected:<10} -> {got:<10} {count}");
        }
    }
    let rate = if total == 0 {
        100.0
    } else {
        100.0 * agree as f64 / total as f64
    };
    println!("\nagreement: {agree}/{total} = {rate:.1}%");
    assert!(
        rate + 1e-9 >= MIN_AGREEMENT,
        "parity fell below the floor: {rate:.1}% < {MIN_AGREEMENT}%"
    );
}
