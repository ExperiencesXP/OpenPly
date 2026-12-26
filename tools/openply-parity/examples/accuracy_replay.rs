//! Grade stored evaluations and print the accuracy inputs for tools/openply-accuracy/reference.py.
//!
//! One JSON case (`name`, `game`, `evals`) per input line, one result per output line. No engine runs.
use std::io::{BufRead, Write};

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::{Color, Game, GameEvals, GradingContext};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct Case {
    name: String,
    game: Game,
    evals: GameEvals,
}

fn main() {
    let stdin = std::io::stdin().lock();
    let mut out = std::io::BufWriter::new(std::io::stdout().lock());
    for line in stdin.lines() {
        let line = line.expect("read a case");
        let Case { name, game, evals } = serde_json::from_str(&line).expect("a case");
        let context = GradingContext {
            white_rating: game.white.rating,
            black_rating: game.black.rating,
            rules_version: RULES_VERSION.to_owned(),
        };
        let analysis = grade_game(&game, &evals, &context, &GradeOptions::default(), 0)
            .unwrap_or_else(|err| panic!("{name}: {err}"));
        let plies: Vec<_> = analysis
            .plies
            .iter()
            .map(|p| {
                json!({
                    "white": p.color == Color::White, "class": p.class.id(), "phase": p.phase,
                    "loss": p.ep_loss, "before": p.score_before, "after": p.score_after,
                    "best": p.best_uci.as_deref() == Some(p.uci.as_str()),
                    "win_before": p.ep_before, "win_after": p.ep_after,
                })
            })
            .collect();
        let result = json!({
            "name": name, "rules_version": RULES_VERSION, "plies": plies,
            "phase_starts": analysis.phase_starts,
            "lichess": analysis.accuracy, "chesscom": analysis.alt_accuracy,
        });
        writeln!(out, "{result}").expect("write a result");
    }
}
