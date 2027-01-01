//! Count how many serious errors in the committed games have a cause, and which.
//!
//! ```text
//! cargo run -p openply-analysis --example cause_coverage -- FILE...
//! cargo run -p openply-analysis --example cause_coverage -- --list threw_away_win FILE...
//! ```
//!
//! `FILE` is an unpacked `spec/grading/*.json` with `game` and `evals`, alone or in a `cases` array, or a
//! `spec/parity` folder with `game.json` and `evals.json`. `--list`
//! also prints every error with that cause (`all` for every error), to check it by hand.

use std::collections::BTreeMap;
use std::path::Path;

use openply_analysis::error_cause::{is_explained, refresh_error_causes};
use openply_analysis::{GradeOptions, grade_context, grade_game};
use openply_core::{Game, GameEvals};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
#[serde(untagged)]
enum File {
    Cases { cases: Vec<Case> },
    Single(Box<Case>),
}

#[derive(Deserialize)]
struct Case {
    game: Game,
    evals: GameEvals,
}

#[derive(Default)]
struct Row {
    errors: usize,
    before: usize,
    after: usize,
    /// Errors that lose more than 0.20 expected points, and how many of those have no cause.
    large: usize,
    large_other: usize,
}

fn id(value: &impl Serialize) -> String {
    serde_json::to_value(value)
        .ok()
        .and_then(|value| value.as_str().map(str::to_string))
        .unwrap_or_default()
}

fn load(path: &Path) -> Result<Vec<Case>, Box<dyn std::error::Error>> {
    if path.is_dir() {
        return Ok(vec![Case {
            game: serde_json::from_str(&std::fs::read_to_string(path.join("game.json"))?)?,
            evals: serde_json::from_str(&std::fs::read_to_string(path.join("evals.json"))?)?,
        }]);
    }
    let text = std::fs::read_to_string(path)?;
    Ok(match serde_json::from_str(&text)? {
        File::Cases { cases } => cases,
        File::Single(case) => vec![*case],
    })
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let listed = (args.first().map(String::as_str) == Some("--list") && args.len() > 1)
        .then(|| args.drain(..2).nth(1).unwrap_or_default());
    let mut rows: BTreeMap<String, Row> = BTreeMap::new();
    let mut causes: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
    let (mut games, mut differs) = (0_usize, 0_usize);
    let mut spent = std::time::Duration::ZERO;
    for path in &args {
        for Case { game, evals } in load(Path::new(path))? {
            let context = grade_context(&game);
            let Ok(graded) = grade_game(&game, &evals, &context, &GradeOptions::default(), 0)
            else {
                continue;
            };
            games += 1;
            // The same analysis as an older build stored it.
            let mut stored = graded.clone();
            for ply in &mut stored.plies {
                ply.error_cause = None;
            }
            let start = std::time::Instant::now();
            refresh_error_causes(&game, &mut stored);
            spent += start.elapsed();
            for (ply, old) in graded.plies.iter().zip(&stored.plies) {
                if !is_explained(ply.class) {
                    continue;
                }
                differs += usize::from(ply.error_cause != old.error_cause);
                let class = id(&ply.class);
                let named = |cause: String| usize::from(!cause.is_empty() && cause != "other");
                let cause = id(&ply.error_cause);
                let row = rows.entry(class.clone()).or_default();
                row.errors += 1;
                row.before += named(id(&ply.blunder_cause));
                row.after += named(cause.clone());
                if ply.ep_loss > 0.20 {
                    row.large += 1;
                    row.large_other += 1 - named(cause.clone());
                }
                if listed.as_ref().is_some_and(|l| *l == cause || l == "all") {
                    println!(
                        "{class} {cause} {} loss {:.2} {:?}->{:?} best {} | {}",
                        evals.positions[usize::from(ply.ply) - 1].fen,
                        ply.ep_loss,
                        ply.score_before,
                        ply.score_after,
                        ply.best_pv
                            .iter()
                            .take(7)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" "),
                        std::iter::once(&ply.uci)
                            .chain(
                                evals.positions[usize::from(ply.ply)]
                                    .best()
                                    .iter()
                                    .flat_map(|line| &line.pv)
                            )
                            .take(7)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" "),
                    );
                }
                *causes.entry(cause).or_default().entry(class).or_default() += 1;
            }
        }
    }
    println!("{games} games, {spent:?} to explain them all from storage, {differs} differ");
    println!("class      errors  named before  named now  other now  lose >0.20  of these other");
    for (class, row) in &rows {
        println!(
            "{class:<10} {:>6} {:>13} {:>10} {:>10} {:>11} {:>15}",
            row.errors,
            row.before,
            row.after,
            row.errors - row.after,
            row.large,
            row.large_other
        );
    }
    for (cause, classes) in &causes {
        println!("{cause:<26} {classes:?}");
    }
    Ok(())
}
