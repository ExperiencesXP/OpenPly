//! Move-by-move parity with chess.com Game Review (docs/review-spec.md §3, spec/parity/README.md).
//!
//! Every folder under `spec/parity/` is one real game: `game.json` (an `openply_core::Game`),
//! `evals.json` (the cached `GameEvals` OpenPly grades from) and `labels.json` (chess.com's label for
//! every move, read off its review). The game is graded and compared ply by ply. The test prints a
//! mismatch table per game, a confusion matrix and per-class recall, and ratchets: agreement over all
//! labelled plies may not fall below `MIN_AGREEMENT`, so a rule change that loses parity fails here.
//! Raise the floor when parity improves.
//!
//! `OPENPLY_PARITY_DIR` points the test at another corpus root with the same layout (a large private
//! set that is not committed); the floor applies only to the committed corpus.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use openply_analysis::{GradeOptions, GradeTuning, RULES_VERSION, grade_game};
use openply_core::{Game, GameEvals, GradingContext};
use serde::Deserialize;

/// Agreement floor over every labelled ply of the committed corpus, in percent. Ratchet.
const MIN_AGREEMENT: f64 = 75.0;

#[derive(Deserialize)]
struct Labels {
    #[serde(default)]
    source: Option<String>,
    moves: Vec<LabelledMove>,
}

#[derive(Deserialize)]
struct LabelledMove {
    #[serde(rename = "move")]
    number: u16,
    #[serde(default)]
    white: Option<String>,
    #[serde(default)]
    black: Option<String>,
}

#[derive(Default)]
struct Tally {
    total: usize,
    agree: usize,
    confusion: BTreeMap<(String, String), usize>,
}

fn committed_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/parity")
}

fn game_dirs(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .unwrap_or_else(|error| panic!("{} is readable: {error}", root.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("labels.json").is_file())
        .collect();
    dirs.sort();
    dirs
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> T {
    let raw = std::fs::read_to_string(path)
        .unwrap_or_else(|error| panic!("{} is readable: {error}", path.display()));
    serde_json::from_str(&raw).unwrap_or_else(|error| panic!("{} parses: {error}", path.display()))
}

fn grade_dir(dir: &Path, tally: &mut Tally) {
    let game: Game = read(&dir.join("game.json"));
    let evals: GameEvals = read(&dir.join("evals.json"));
    let labels: Labels = read(&dir.join("labels.json"));
    let context = GradingContext {
        white_rating: game.white.rating,
        black_rating: game.black.rating,
        rules_version: RULES_VERSION.to_string(),
    };
    let analysis = grade_game(
        &game,
        &evals,
        &context,
        &GradeOptions::default(),
        1_766_000_000_000,
    )
    .unwrap_or_else(|error| panic!("{} grades: {error}", dir.display()));
    let name = dir
        .file_name()
        .map_or_else(String::new, |name| name.to_string_lossy().into());
    println!(
        "== {name} ({}; {} vs {}) ==",
        labels.source.as_deref().unwrap_or("chesscom"),
        game.white.name,
        game.black.name,
    );
    println!(
        "ply  move        chess.com   openply     cls_ep_b cls_ep_a  loss  (classification EP, rating-conditioned; engine scores)"
    );
    let tuning = GradeTuning::default();
    let (before_total, before_agree) = (tally.total, tally.agree);
    for row in &labels.moves {
        for (offset, expected) in [(1u16, &row.white), (2u16, &row.black)] {
            let Some(expected) = expected else { continue };
            let ply = (row.number - 1) * 2 + offset;
            let Some(graded) = analysis.plies.iter().find(|p| p.ply == ply) else {
                continue;
            };
            let got = graded.class.id().to_string();
            tally.total += 1;
            let same = got == *expected;
            if same {
                tally.agree += 1;
            }
            *tally
                .confusion
                .entry((expected.clone(), got.clone()))
                .or_default() += 1;
            let rating = match graded.color {
                openply_core::Color::White => game.white.rating,
                openply_core::Color::Black => game.black.rating,
            };
            let before = tuning.expected_points(graded.score_before, rating);
            let after = tuning.expected_points(graded.score_after, rating);
            println!(
                "{:>3}  {:<10}  {:<10}  {:<10}  {:>8.3} {:>8.3} {:>6.3}  {:?} -> {:?}{}",
                ply,
                graded.san,
                expected,
                got,
                before,
                after,
                (before - after).max(0.0),
                graded.score_before,
                graded.score_after,
                if same { "" } else { "   <-- differs" },
            );
        }
    }
    println!(
        "game agreement: {}/{}",
        tally.agree - before_agree,
        tally.total - before_total
    );
}

fn report(title: &str, tally: &Tally) -> f64 {
    println!("\n{title}: confusion (chess.com -> openply), mismatches only:");
    for ((expected, got), count) in &tally.confusion {
        if expected != got {
            println!("  {expected:<10} -> {got:<10} {count}");
        }
    }
    let mut per_class: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
    for ((expected, got), count) in &tally.confusion {
        let entry = per_class.entry(expected.as_str()).or_default();
        entry.1 += count;
        if expected == got {
            entry.0 += count;
        }
    }
    println!("{title}: recall per chess.com class:");
    for (class, (hit, all)) in per_class {
        println!("  {class:<10} {hit}/{all}");
    }
    let rate = if tally.total == 0 {
        100.0
    } else {
        100.0 * tally.agree as f64 / tally.total as f64
    };
    println!(
        "{title}: agreement {}/{} = {rate:.1}%",
        tally.agree, tally.total
    );
    rate
}

#[test]
fn chesscom_parity_report() {
    let mut committed = Tally::default();
    for dir in game_dirs(&committed_root()) {
        grade_dir(&dir, &mut committed);
    }
    let rate = report("committed corpus", &committed);
    if let Some(extra) = std::env::var_os("OPENPLY_PARITY_DIR") {
        let mut private = Tally::default();
        for dir in game_dirs(Path::new(&extra)) {
            grade_dir(&dir, &mut private);
        }
        report("OPENPLY_PARITY_DIR corpus", &private);
    }
    assert!(committed.total > 0, "spec/parity holds at least one game");
    assert!(
        rate + 1e-9 >= MIN_AGREEMENT,
        "parity fell below the floor: {rate:.1}% < {MIN_AGREEMENT}%"
    );
}
