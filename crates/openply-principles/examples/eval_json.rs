//! Reads `{ "game": Game, "analysis": GameAnalysis }` from a JSON file and prints the
//! `GamePrinciples` JSON. Used to regenerate the browser preview's principle fixtures.
//!
//! `cargo run -p openply-principles --example eval_json -- <input.json>`

use openply_core::{Game, GameAnalysis};
use serde::Deserialize;

#[derive(Deserialize)]
struct Input {
    game: Game,
    analysis: GameAnalysis,
}

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: eval_json <input.json>");
        std::process::exit(2);
    };
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| {
        eprintln!("cannot read {path}: {e}");
        std::process::exit(1);
    });
    let input: Input = serde_json::from_str(&text).unwrap_or_else(|e| {
        eprintln!("cannot parse {path}: {e}");
        std::process::exit(1);
    });
    let principles = openply_principles::evaluate(&input.game, &input.analysis);
    println!(
        "{}",
        serde_json::to_string_pretty(&principles).expect("serialise")
    );
}
