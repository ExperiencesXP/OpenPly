//! Chess.com reference calibration (docs/review-spec.md §3.1/§3.5).
//!
//! Two jobs:
//!
//! 1. **Labels.** Every case in `spec/grading/chesscom-reference-labels.json` is replayed against
//!    its game in `spec/grading/chesscom-reference-games.json`: OpenPly must produce the class
//!    recorded under `target` for the move played and, where the fixture names the engine's
//!    alternative, a `best_class` of that class on the same ply. A `label_source` other than
//!    `chesscom` (Chessigma, say) records another reviewer's opinion: it is printed and explained,
//!    never imposed — OpenPly targets chess.com, so the case says what OpenPly must do and why the
//!    two differ.
//! 2. **Over-calls.** chess.com's Brilliant and Great are rare (single digits per thousand moves).
//!    The rule is therefore measured, not just spot-checked: every analysable move of the reference
//!    games, the other `spec/grading/*.json` real games and (when `OPENPLY_TEST_ARCHIVE` points at
//!    a *copy* of a real archive) the archive gets graded, the rate per 1000 moves is asserted
//!    against the ceilings below, and every Brilliant found outside the reference cases is printed
//!    with its FEN so a human can judge it.
//!
//! The archive is opt-in because a lane must never read the user's live database: point
//! `OPENPLY_TEST_ARCHIVE` at a scratch copy, never at `%APPDATA%/OpenPly`.

use std::collections::BTreeMap;

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::archive::{Archive, GameQuery};
use openply_core::{Game, GameAnalysis, GameEvals, GradingContext, MoveClass, PlyAnalysis};
use serde::Deserialize;

/// Ceiling for Brilliant per 1000 graded moves over the calibration corpus. chess.com's own rate is
/// in the single digits per 1000 (research/R3 §1.1); the corpus is small and contains deliberately
/// tactical games, so the ceiling sits above the measured value but low enough that a rule which
/// starts calling ordinary piece offers brilliant fails here. Measured values are recorded in
/// `docs/review-spec.md` §3.5.
const MAX_BRILLIANT_PER_1000: f64 = 20.0;
/// Ceiling for Great per 1000 graded moves. Great is the "only good move" class: it appears on a
/// few percent of moves in a real game, never on tens of percent.
const MAX_GREAT_PER_1000: f64 = 120.0;

const GAMES: &str = include_str!("../../../spec/grading/chesscom-reference-games.json");
const LABELS: &str = include_str!("../../../spec/grading/chesscom-reference-labels.json");
const MATE_CASES: &str = include_str!("../../../spec/grading/real-mate-cases.json");
const NEAR_BEST: &str = include_str!("../../../spec/grading/real-near-best.json");
const BRILLIANT_CASES: &str = include_str!("../../../spec/grading/real-brilliant-cases.json");
const SHORT_GAME: &str = include_str!("../../../spec/grading/short-game.json");

#[derive(Debug, Deserialize)]
struct GameFile {
    cases: Vec<GameCase>,
}

#[derive(Debug, Deserialize)]
struct GameCase {
    #[serde(default)]
    name: String,
    game: Game,
    evals: GameEvals,
}

#[derive(Debug, Deserialize)]
struct LabelFile {
    cases: Vec<Label>,
}

#[derive(Debug, Deserialize)]
struct Label {
    name: String,
    ply: u16,
    played_san: String,
    #[serde(default)]
    best_san: Option<String>,
    /// Where the quoted labels come from. Default: `chesscom`, the reviewer OpenPly reproduces.
    #[serde(default)]
    label_source: Option<String>,
    #[serde(default)]
    chesscom: Option<Quoted>,
    #[serde(default)]
    chessigma: Option<Quoted>,
    /// What OpenPly must produce. Defaults to the chess.com block for a chess.com case.
    #[serde(default)]
    target: Option<Quoted>,
    #[serde(default)]
    checks: Vec<Check>,
    #[serde(default)]
    why: String,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct Quoted {
    #[serde(default)]
    played_label: Option<String>,
    #[serde(default)]
    best_move_label: Option<String>,
    #[serde(default)]
    note: Option<String>,
}

/// A negative assertion on a ply: what the rule must *not* say.
#[derive(Debug, Deserialize)]
struct Check {
    ply: u16,
    san: String,
    #[serde(default)]
    not: Vec<String>,
    #[serde(default)]
    sacrifice: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct ShortGameFile {
    game: Game,
    evals: GameEvals,
}

/// One graded game of the corpus.
struct Graded {
    source: String,
    game: Game,
    analysis: GameAnalysis,
}

fn context_for(game: &Game) -> GradingContext {
    GradingContext {
        white_rating: game.white.rating,
        black_rating: game.black.rating,
        rules_version: RULES_VERSION.to_string(),
    }
}

fn grade(source: &str, game: Game, evals: GameEvals) -> Graded {
    let analysis = grade_game(
        &game,
        &evals,
        &context_for(&game),
        &GradeOptions::default(),
        1_766_000_000_000,
    )
    .unwrap_or_else(|error| panic!("{source} does not grade: {error}"));
    Graded {
        source: source.to_string(),
        game,
        analysis,
    }
}

/// The reference games, the other real games in `spec/grading` and the graded miniature.
fn corpus() -> Vec<Graded> {
    let mut out = Vec::new();
    for file in [GAMES, MATE_CASES, NEAR_BEST, BRILLIANT_CASES] {
        let parsed: GameFile = serde_json::from_str(file).expect("spec/grading/*.json parses");
        for case in parsed.cases {
            out.push(grade(&case.name, case.game, case.evals));
        }
    }
    let short: ShortGameFile = serde_json::from_str(SHORT_GAME).expect("short-game.json parses");
    out.push(grade("short-game", short.game, short.evals));
    out
}

/// Games of a scratch copy of a real archive, when `OPENPLY_TEST_ARCHIVE` names one.
///
/// Skipped (with a printed reason) when the variable is unset, like the Stockfish-gated tests.
fn archive_corpus() -> Vec<Graded> {
    let Some(path) = std::env::var_os("OPENPLY_TEST_ARCHIVE") else {
        println!(
            "OPENPLY_TEST_ARCHIVE is not set: the archive half of the over-call measurement is \
             skipped"
        );
        return Vec::new();
    };
    let archive = Archive::open(std::path::Path::new(&path)).expect("the scratch archive opens");
    let mut out = Vec::new();
    let games = archive
        .list_games(&GameQuery::default())
        .expect("the archive lists its games");
    for summary in games {
        let Ok(Some(evals)) = archive.get_evals(&summary.id, None) else {
            continue;
        };
        let Ok(Some(game)) = archive.get_game(&summary.id) else {
            continue;
        };
        if evals.positions.len() != game.moves.len() + 1 {
            continue;
        }
        let Ok(analysis) = grade_game(
            &game,
            &evals,
            &context_for(&game),
            &GradeOptions::default(),
            1_766_000_000_000,
        ) else {
            continue;
        };
        out.push(Graded {
            source: summary.id.as_str().to_string(),
            game,
            analysis,
        });
    }
    out
}

fn labels() -> Vec<Label> {
    let parsed: LabelFile = serde_json::from_str(LABELS).expect("labels parse");
    parsed.cases
}

fn reference_games() -> Vec<GameCase> {
    [GAMES, BRILLIANT_CASES]
        .into_iter()
        .flat_map(|file| {
            serde_json::from_str::<GameFile>(file)
                .expect("reference games parse")
                .cases
        })
        .collect()
}

fn ply_at(analysis: &GameAnalysis, ply: u16) -> &PlyAnalysis {
    analysis
        .plies
        .iter()
        .find(|candidate| candidate.ply == ply)
        .unwrap_or_else(|| panic!("ply {ply} is graded"))
}

/// The FEN before a ply, from the game itself (no engine, no analysis).
fn fen_before(game: &Game, index: usize) -> String {
    if index == 0 {
        game.initial_fen.clone()
    } else {
        game.moves
            .get(index - 1)
            .map(|record| record.fen_after.clone())
            .unwrap_or_else(|| game.initial_fen.clone())
    }
}

#[test]
fn a_missed_follow_up_requires_the_original_combination() {
    let case = reference_games()
        .into_iter()
        .find(|case| case.name == "missed-brilliant-bxf7")
        .unwrap();
    let mut evals = case.evals;
    let graded = grade(&case.name, case.game.clone(), evals.clone());
    assert_eq!(ply_at(&graded.analysis, 15).class.id(), "miss");

    // Same scores, but the original line ends after the exchange. There
    // is no longer evidence that the earlier opportunity carried over.
    evals.positions[12].lines[0].pv.truncate(2);
    let graded = grade(&case.name, case.game, evals);
    assert_eq!(ply_at(&graded.analysis, 15).class.id(), "mistake");
}

#[test]
fn every_reference_label_is_reproduced() {
    let cases = reference_games();
    let mut failures = Vec::new();
    for label in labels() {
        let case = cases
            .iter()
            .find(|case| case.name == label.name)
            .unwrap_or_else(|| panic!("label {} has a reference game", label.name));
        let graded = grade(&label.name, case.game.clone(), case.evals.clone());
        let ply = ply_at(&graded.analysis, label.ply);
        assert_eq!(
            ply.san, label.played_san,
            "{}: ply {} is {} in the fixture",
            label.name, label.ply, label.played_san
        );
        let source = label.label_source.as_deref().unwrap_or("chesscom");
        let quoted = match source {
            "chessigma" => label.chessigma.clone(),
            _ => label.chesscom.clone(),
        }
        .unwrap_or_default();
        let target = label
            .target
            .clone()
            .or_else(|| label.chesscom.clone())
            .unwrap_or_default();

        if source != "chesscom" {
            // Another reviewer's opinion: reported, not imposed. OpenPly targets chess.com.
            println!(
                "{} (ply {} {}, quoted from {source}): {} / best {} - OpenPly: {} / best {:?}",
                label.name,
                label.ply,
                label.played_san,
                quoted.played_label.as_deref().unwrap_or("-"),
                quoted.best_move_label.as_deref().unwrap_or("-"),
                ply.class.id(),
                ply.best_class.map(|class| class.id()),
            );
            if let Some(note) = &quoted.note {
                println!("  {note}");
            }
        }

        if let Some(expected) = target.played_label.as_deref() {
            let got = ply.class.id();
            if got != expected {
                failures.push(format!(
                    "{} ply {} ({}): target {expected}, OpenPly says {got}. {}",
                    label.name, label.ply, label.played_san, label.why
                ));
            }
        }
        if let Some(expected) = target.best_move_label.as_deref() {
            let got = ply.best_class.map(|class| class.id()).unwrap_or("best");
            if got != expected {
                let best_san = label.best_san.as_deref().unwrap_or("<none>");
                let best_uci = ply.best_uci.as_deref().unwrap_or("<none>");
                failures.push(format!(
                    "{} ply {} best move {best_san} ({best_uci}): target {expected}, \
                     OpenPly says {got:?}. {}",
                    label.name, label.ply, label.why
                ));
            }
            assert!(
                ply.best_uci.is_some(),
                "{} ply {}: the fixture must carry an engine best move",
                label.name,
                label.ply
            );
        }
        for check in &label.checks {
            let checked = ply_at(&graded.analysis, check.ply);
            assert_eq!(
                checked.san, check.san,
                "{}: ply {} is {} in the fixture",
                label.name, check.ply, check.san
            );
            for banned in &check.not {
                assert_ne!(
                    checked.class.id(),
                    banned,
                    "{} ply {} ({}): must not be {banned}. {}",
                    label.name,
                    check.ply,
                    check.san,
                    label.why
                );
            }
            if let Some(sacrifice) = check.sacrifice {
                assert_eq!(
                    checked.sacrificed_material > 0,
                    sacrifice,
                    "{} ply {} ({}): sacrifice should be {sacrifice} (measured {} pawn units). {}",
                    label.name,
                    check.ply,
                    check.san,
                    checked.sacrificed_material,
                    label.why
                );
            }
        }
    }
    assert!(
        failures.is_empty(),
        "chess.com reference labels not reproduced:\n  {}",
        failures.join("\n  ")
    );
}

/// The recorded external label is Best: 8...Ke7 declines the bishop into an
/// immediate 9.Qxd8+, so the declined-decoy guard keeps OpenPly aligned with Chess.com.
#[test]
fn the_declined_bxf7_alternative_stays_best() {
    let case = reference_games()
        .into_iter()
        .find(|case| case.name == "missed-brilliant-bxf7")
        .expect("the reported case is in the fixture");
    let graded = grade("missed-brilliant-bxf7", case.game, case.evals);
    let ply = ply_at(&graded.analysis, 15);
    assert_eq!(ply.best_uci.as_deref(), Some("c4f7"));
    assert_eq!(ply.best_class, None);
    let quiet = ply_at(&graded.analysis, 19);
    assert_eq!(quiet.san, "e5");
    // chess.com says Excellent, and so does the review: the loss is just under the 0.02 edge, which
    // it marks. (Grading-15 priced it a hair past the edge and called it Good.)
    assert_eq!(quiet.class, MoveClass::Excellent);
    let edge = quiet.boundary.expect("on the Excellent/Good edge");
    assert_eq!(
        (edge.below, edge.above),
        (MoveClass::Excellent, MoveClass::Good)
    );
    assert!(edge.loss <= edge.cutoff && edge.cutoff - edge.loss < 0.005);
}

/// The over-call measurement. Prints the report (run with `--nocapture`) and fails when a class
/// becomes so common that it is no longer a highlight.
#[test]
fn over_call_rate_is_within_the_chesscom_reference_band() {
    let mut graded = corpus();
    graded.extend(archive_corpus());

    let mut counts: BTreeMap<&'static str, u32> = BTreeMap::new();
    let mut total = 0u32;
    let mut brilliants: Vec<String> = Vec::new();
    let mut missed: Vec<String> = Vec::new();
    for item in &graded {
        for (index, ply) in item.analysis.plies.iter().enumerate() {
            total += 1;
            *counts.entry(ply.class.id()).or_default() += 1;
            let fen = fen_before(&item.game, index);
            if ply.class == MoveClass::Brilliant {
                brilliants.push(format!(
                    "{} ply {} {} ({})  {fen}",
                    item.source, ply.ply, ply.san, ply.uci
                ));
            }
            if ply.best_class == Some(MoveClass::Brilliant) && ply.class != MoveClass::Brilliant {
                missed.push(format!(
                    "{} ply {} played {} best {}  {fen}",
                    item.source,
                    ply.ply,
                    ply.san,
                    ply.best_uci.as_deref().unwrap_or("?"),
                ));
            }
        }
    }
    assert!(total > 0, "the calibration corpus is not empty");
    let per_1000 = |class: &str| {
        1000.0 * f64::from(counts.get(class).copied().unwrap_or(0)) / f64::from(total)
    };

    println!(
        "\n=== over-call report ({rules}), {} games, {total} graded moves",
        graded.len(),
        rules = RULES_VERSION
    );
    for class in MoveClass::ALL {
        let n = counts.get(class.id()).copied().unwrap_or(0);
        println!(
            "  {:<10} {n:>4}  {:>6.1} per 1000",
            class.id(),
            1000.0 * f64::from(n) / f64::from(total)
        );
    }
    if !brilliants.is_empty() {
        println!("brilliants found:");
        for line in &brilliants {
            println!("  {line}");
        }
    }
    if !missed.is_empty() {
        println!("missed brilliants (best move would have been brilliant):");
        for line in &missed {
            println!("  {line}");
        }
    }

    let brilliant = per_1000("brilliant");
    assert!(
        brilliant <= MAX_BRILLIANT_PER_1000,
        "brilliant is over-called: {brilliant:.1} per 1000 moves (ceiling {MAX_BRILLIANT_PER_1000})"
    );
    let great = per_1000("great");
    assert!(
        great <= MAX_GREAT_PER_1000,
        "great is over-called: {great:.1} per 1000 moves (ceiling {MAX_GREAT_PER_1000})"
    );
}
