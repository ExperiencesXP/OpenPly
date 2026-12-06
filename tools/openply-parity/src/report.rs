use std::collections::BTreeMap;
use std::path::Path;

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::{
    Color, Game, GameEvals, GradingContext, Phase, PlyAnalysis, PositionEval, Score,
};
use serde::Serialize;
use shakmaty::{CastlingMode, Chess, FromSetup, Position, Square, fen::Fen, uci::UciMove};

use crate::io::{game_dirs, read_json, write_atomic, write_json};
use crate::labels::Labels;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ClassRecall {
    pub hits: usize,
    pub total: usize,
    pub percent: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct GameReport {
    pub game: String,
    pub labelled_plies: usize,
    pub agreed: usize,
    /// `None` (JSON `null`) when the game has no labelled plies: 0/0 is not 100% agreement.
    pub agreement_pct: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Report {
    pub games: Vec<GameReport>,
    pub labelled_plies: usize,
    pub agreed: usize,
    /// `None` (JSON `null`) when the corpus has no labelled plies.
    pub agreement_pct: Option<f64>,
    pub confusion: BTreeMap<String, BTreeMap<String, usize>>,
    pub recall: BTreeMap<String, ClassRecall>,
}

pub fn report_corpus(
    root: &Path,
    csv: Option<&Path>,
    json: Option<&Path>,
) -> Result<Report, String> {
    let mut report = Report {
        games: Vec::new(),
        labelled_plies: 0,
        agreed: 0,
        agreement_pct: None,
        confusion: BTreeMap::new(),
        recall: BTreeMap::new(),
    };
    let mut feature_rows = Vec::new();
    for dir in game_dirs(root)? {
        let game: Game = read_json(&dir.join("game.json"))?;
        let evals: GameEvals = read_json(&dir.join("evals.json"))?;
        let labels: Labels = read_json(&dir.join("labels.json"))?;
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
        .map_err(|error| format!("cannot grade {}: {error}", dir.display()))?;
        let facts = board_facts(&game)?;
        let name = dir
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| dir.display().to_string());
        let features = FeatureContext {
            game_name: &name,
            game: &game,
            evals: &evals,
            facts: &facts,
        };
        let mut total = 0;
        let mut agreed = 0;
        for row in &labels.moves {
            // usize: a large label move number must neither overflow (panic in debug) nor wrap
            // onto an unrelated ply (release).
            let base = usize::from(row.number)
                .checked_sub(1)
                .ok_or_else(|| format!("{}: label move numbers start at 1", dir.display()))?
                * 2;
            for (offset, expected) in [(1_usize, &row.white), (2, &row.black)] {
                let Some(expected) = expected else {
                    continue;
                };
                let target_ply = base + offset;
                let Some(graded) = analysis
                    .plies
                    .iter()
                    .find(|ply| usize::from(ply.ply) == target_ply)
                else {
                    continue;
                };
                let got = graded.class.id().to_string();
                total += 1;
                agreed += usize::from(got == *expected);
                *report
                    .confusion
                    .entry(expected.clone())
                    .or_default()
                    .entry(got)
                    .or_default() += 1;
                feature_rows.push(feature_row(&features, graded, expected)?);
            }
        }
        report.labelled_plies += total;
        report.agreed += agreed;
        report.games.push(GameReport {
            game: name.clone(),
            labelled_plies: total,
            agreed,
            agreement_pct: percentage(agreed, total),
        });
    }
    report.agreement_pct = percentage(report.agreed, report.labelled_plies);
    for (expected, row) in &report.confusion {
        let total = row.values().sum();
        let hits = row.get(expected).copied().unwrap_or(0);
        report.recall.insert(
            expected.clone(),
            ClassRecall {
                hits,
                total,
                // A confusion row exists only once a label was counted, so total >= 1.
                percent: percentage(hits, total).unwrap_or(0.0),
            },
        );
    }
    if let Some(path) = csv {
        write_csv(path, &feature_rows)?;
    }
    if let Some(path) = json {
        write_json(path, &report)?;
    }
    Ok(report)
}

pub fn render_report(report: &Report) -> String {
    let mut out = String::new();
    for game in &report.games {
        out.push_str(&format!(
            "== {} ==\nGame agreement: {}/{} = {}\n",
            game.game,
            game.agreed,
            game.labelled_plies,
            render_percentage(game.agreement_pct)
        ));
    }
    out.push_str("\nConfusion matrix (chess.com -> openply):\n");
    for (expected, row) in &report.confusion {
        for (got, count) in row {
            out.push_str(&format!("  {expected:<10} -> {got:<10} {count}\n"));
        }
    }
    out.push_str("Per-class recall:\n");
    for (class, recall) in &report.recall {
        out.push_str(&format!(
            "  {class:<10} {}/{} = {:.1}%\n",
            recall.hits, recall.total, recall.percent
        ));
    }
    out.push_str(&format!(
        "Overall agreement: {}/{} = {}\n",
        report.agreed,
        report.labelled_plies,
        render_percentage(report.agreement_pct)
    ));
    out
}

/// Percent agreement, or `None` when nothing was labelled (0/0 is undefined, not 100%).
fn percentage(hits: usize, total: usize) -> Option<f64> {
    (total > 0).then(|| 100.0 * hits as f64 / total as f64)
}

fn render_percentage(percent: Option<f64>) -> String {
    percent.map_or_else(|| "n/a".to_string(), |percent| format!("{percent:.1}%"))
}

#[derive(Debug)]
struct BoardFact {
    capture: bool,
    recapture: bool,
    check: bool,
    legal_moves: u32,
}

struct FeatureContext<'a> {
    game_name: &'a str,
    game: &'a Game,
    evals: &'a GameEvals,
    facts: &'a [BoardFact],
}

fn board_facts(game: &Game) -> Result<Vec<BoardFact>, String> {
    let mut position = if game.initial_fen.trim().is_empty() {
        Chess::default()
    } else {
        let fen = Fen::from_ascii(game.initial_fen.as_bytes())
            .map_err(|error| format!("invalid initial FEN: {error}"))?;
        Chess::from_setup(fen.into_setup(), CastlingMode::Standard)
            .map_err(|error| format!("invalid initial position: {error}"))?
    };
    let mut previous_capture: Option<Square> = None;
    let mut facts = Vec::with_capacity(game.moves.len());
    for record in &game.moves {
        let uci = UciMove::from_ascii(record.uci.as_bytes())
            .map_err(|error| format!("ply {} has invalid UCI: {error}", record.ply))?;
        let played = uci
            .to_move(&position)
            .map_err(|error| format!("ply {} is illegal: {error}", record.ply))?;
        let capture = played.is_capture();
        let recapture = capture && previous_capture == Some(played.to());
        let legal_moves = u32::try_from(position.legal_moves().len()).unwrap_or(u32::MAX);
        let after = position
            .clone()
            .play(played)
            .map_err(|error| format!("cannot play ply {}: {error}", record.ply))?;
        facts.push(BoardFact {
            capture,
            recapture,
            check: after.is_check(),
            legal_moves,
        });
        previous_capture = capture.then_some(played.to());
        position = after;
    }
    Ok(facts)
}

fn feature_row(
    context: &FeatureContext<'_>,
    graded: &PlyAnalysis,
    expected: &str,
) -> Result<Vec<String>, String> {
    let index = usize::from(graded.ply)
        .checked_sub(1)
        .ok_or_else(|| "graded ply zero is invalid".to_string())?;
    let record = context
        .game
        .moves
        .get(index)
        .ok_or_else(|| format!("ply {} has no game record", graded.ply))?;
    let before = context
        .evals
        .positions
        .get(index)
        .ok_or_else(|| format!("ply {} has no prior evaluation", graded.ply))?;
    let fact = context
        .facts
        .get(index)
        .ok_or_else(|| format!("ply {} has no board facts", graded.ply))?;
    let (mover_rating, opponent_rating) = match graded.color {
        Color::White => (context.game.white.rating, context.game.black.rating),
        Color::Black => (context.game.black.rating, context.game.white.rating),
    };
    let rank = before
        .lines
        .iter()
        .position(|line| line.uci == graded.uci)
        .map(|rank| rank + 1);
    let engine_best = before.best().is_some_and(|line| line.uci == graded.uci);
    Ok(vec![
        context.game_name.to_string(),
        graded.ply.to_string(),
        match graded.color {
            Color::White => "white".to_string(),
            Color::Black => "black".to_string(),
        },
        optional(mover_rating),
        optional(opponent_rating),
        context.game.time_control.raw.clone(),
        graded.san.clone(),
        graded.uci.clone(),
        expected.to_string(),
        graded.class.id().to_string(),
        score_text(graded.score_before),
        score_text(graded.score_after),
        format!("{:.6}", graded.ep_before),
        format!("{:.6}", graded.ep_after),
        format!("{:.6}", graded.ep_loss),
        graded
            .ep_if_best
            .map(|value| format!("{value:.6}"))
            .unwrap_or_default(),
        engine_best.to_string(),
        rank.map(|rank| rank.to_string())
            .unwrap_or_else(|| "none".to_string()),
        multipv_gap(before),
        fact.capture.to_string(),
        fact.recapture.to_string(),
        fact.check.to_string(),
        graded.sacrificed_material.to_string(),
        fact.legal_moves.to_string(),
        optional(record.clock_ms),
        optional(graded.think_ms),
        match graded.phase {
            Phase::Opening => "opening".to_string(),
            Phase::Middlegame => "middlegame".to_string(),
            Phase::Endgame => "endgame".to_string(),
        },
    ])
}

fn optional<T: ToString>(value: Option<T>) -> String {
    value.map(|value| value.to_string()).unwrap_or_default()
}

fn score_text(score: Score) -> String {
    match score {
        Score::Cp(cp) => format!("cp:{cp}"),
        Score::Mate(moves) => format!("mate:{moves}"),
    }
}

fn multipv_gap(position: &PositionEval) -> String {
    match (
        position.lines.first().map(|line| line.score),
        position.lines.get(1).map(|line| line.score),
    ) {
        (Some(Score::Cp(best)), Some(Score::Cp(second))) => (best - second).to_string(),
        _ => String::new(),
    }
}

fn write_csv(path: &Path, rows: &[Vec<String>]) -> Result<(), String> {
    let mut out = CSV_COLUMNS.join(",");
    out.push('\n');
    for row in rows {
        if row.len() != CSV_COLUMNS.len() {
            return Err(format!(
                "internal feature row has {} columns, expected {}",
                row.len(),
                CSV_COLUMNS.len()
            ));
        }
        out.push_str(
            &row.iter()
                .map(|value| csv_field(value))
                .collect::<Vec<_>>()
                .join(","),
        );
        out.push('\n');
    }
    write_atomic(path, out.as_bytes())
}

fn csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

pub const CSV_COLUMNS: [&str; 27] = [
    "game",
    "ply",
    "color",
    "mover_rating",
    "opponent_rating",
    "time_control",
    "san",
    "uci",
    "chesscom_label",
    "openply_label",
    "score_before",
    "score_after",
    "ep_before",
    "ep_after",
    "ep_loss",
    "ep_if_best",
    "is_engine_best",
    "multipv_rank",
    "multipv_gap_cp",
    "is_capture",
    "is_recapture",
    "is_check",
    "sacrificed_material",
    "legal_move_count",
    "clock_ms",
    "think_ms",
    "phase",
];

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    #[test]
    fn reports_the_committed_example_and_writes_every_feature_row() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/parity");
        let scratch = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("openply-parity-report-{}", std::process::id()));
        std::fs::create_dir_all(&scratch).expect("scratch directory");
        let csv = scratch.join("features.csv");
        let json = scratch.join("report.json");
        let report = report_corpus(&root, Some(&csv), Some(&json)).expect("corpus report");
        assert_eq!(report.labelled_plies, 61);
        assert!(report.agreed <= report.labelled_plies);
        assert_eq!(
            report
                .confusion
                .values()
                .flat_map(|row| row.values())
                .sum::<usize>(),
            61
        );
        assert_eq!(report.games.len(), 1);
        let rendered = render_report(&report);
        assert!(rendered.contains("Overall agreement"));
        assert!(rendered.contains("Confusion matrix"));
        assert!(rendered.contains("Per-class recall"));
        let csv_text = std::fs::read_to_string(csv).expect("feature CSV");
        assert_eq!(csv_text.lines().count(), 62);
        assert_eq!(
            csv_text.lines().next(),
            Some(CSV_COLUMNS.join(",").as_str())
        );
        assert!(csv_text.contains("multipv_rank"));
        let json_text = std::fs::read_to_string(json).expect("JSON report");
        let saved: serde_json::Value =
            serde_json::from_str(&json_text).expect("saved report parses");
        assert_eq!(saved["labelled_plies"], 61);
        let _ = std::fs::remove_dir_all(scratch);
    }

    #[test]
    fn huge_label_move_numbers_neither_panic_nor_wrap_onto_real_plies() {
        let source = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../spec/parity/kjsdiweh");
        let root = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("openply-parity-overflow-{}", std::process::id()));
        let game_dir = root.join("kjsdiweh");
        std::fs::create_dir_all(&game_dir).expect("scratch directory");
        for name in ["game.json", "evals.json"] {
            std::fs::copy(source.join(name), game_dir.join(name)).expect("copy fixture");
        }
        // 32_769 * 2 overflows u16; in release it would wrap to ply 1 or 2.
        let labels = serde_json::json!({
            "source": "chesscom",
            "moves": [{"move": 32_769, "white": "best", "black": "best"},
                      {"move": 65_535, "white": "best", "black": null}]
        });
        std::fs::write(game_dir.join("labels.json"), labels.to_string()).expect("labels");
        let report = report_corpus(&root, None, None).expect("report");
        let _ = std::fs::remove_dir_all(&root);
        assert_eq!(report.labelled_plies, 0, "no real ply was matched");
        assert_eq!(report.agreement_pct, None);
    }

    #[test]
    fn empty_label_sets_are_not_reported_as_full_agreement() {
        assert_eq!(percentage(0, 0), None);
        assert_eq!(percentage(1, 2), Some(50.0));
        let report = Report {
            games: vec![GameReport {
                game: "unlabelled".to_string(),
                labelled_plies: 0,
                agreed: 0,
                agreement_pct: percentage(0, 0),
            }],
            labelled_plies: 0,
            agreed: 0,
            agreement_pct: None,
            confusion: BTreeMap::new(),
            recall: BTreeMap::new(),
        };
        let rendered = render_report(&report);
        assert!(rendered.contains("Game agreement: 0/0 = n/a"), "{rendered}");
        assert!(
            rendered.contains("Overall agreement: 0/0 = n/a"),
            "{rendered}"
        );
        assert!(!rendered.contains("100.0%"));
    }
}
