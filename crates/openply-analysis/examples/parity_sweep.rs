//! Refit the move classifier against chess.com labels with one command.
//!
//! ```text
//! cargo run -p openply-analysis --release --example parity_sweep -- \
//!     --grid rating_scale_per_100=0.04,0.05,0.06 --grid good_max_ep=0.04,0.05 --top 8
//! ```
//!
//! Two corpora, one knob grid:
//!
//! * **Game corpus** (default): every folder under `spec/parity/` (or `OPENPLY_PARITY_DIR`, or
//!   `--root DIR`) holds `game.json`, `evals.json` and `labels.json`; each game is graded end to end
//!   by `grade_game_with` for every point of the grid and compared ply by ply. This is the owner's
//!   own games, with rating conditioning, Stockfish evaluations and the Great / Miss / Brilliant
//!   special rules in play.
//! * **Label table** (`--obf PATH`, or `OPENPLY_OBF_CSV`): the open-brilly-finder export of chess.com's
//!   own evaluations and labels (github.com/Dash1971/open-brilly-finder, AGPL-3.0; the joined
//!   `moves-with-context.csv.gz`, never committed). Each row is turned into the classifier's
//!   `MoveFacts` and graded by `classify_with`, so the curve, the bands, the mate rules and the Miss
//!   rule are fitted on 77,696 labels; games are split by a hash of the game id so the held-out
//!   agreement is reported next to the training one. Great, Brilliant, Book and Forced need facts the
//!   table lacks (second-best line, sacrifice, opening book) and are excluded from this corpus.
//!
//! Flags: `--grid knob=v1,v2,...` (repeatable; the grid is the cartesian product), `--set knob=v`
//! (a fixed override), `--top N` (rows shown, default 10), `--detail` (confusion matrix and
//! per-class recall of the best setting), `--plies` (every mismatching game ply of the best
//! setting), `--knobs` (list the knob names and defaults). Use `--predictions` with `--set` for
//! one setting and one JSON line per labelled game ply, including agreements.
//! `--brilliant-audit` adds the classifier checks and grade without Brilliant.
//! `--facts` adds the classifier's whole input and the stored engine scores, for rule studies.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use openply_analysis::grade::{self, MoveFacts};
use openply_analysis::{
    GradeOptions, GradeTuning, RULES_VERSION, grade_game_observed, sacrifice, see,
};
use openply_core::{Game, GameEvals, GradingContext, Score};
use serde::Deserialize;
use shakmaty::{CastlingMode, Chess, Position, Square, attacks, fen::Fen, uci::UciMove};

#[derive(Deserialize)]
struct Labels {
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

struct GameCase {
    name: String,
    game: Game,
    evals: GameEvals,
    /// (ply, chess.com label id)
    labels: Vec<(u16, String)>,
}

/// One chess.com-labelled move from the label table, already in the classifier's conventions.
struct TableRow {
    game_hash: u64,
    label: String,
    facts: MoveFactsInput,
}

/// What a table row needs to build `MoveFacts` once a curve is chosen.
struct MoveFactsInput {
    before: Score,
    after: Score,
    engine_best: bool,
    recapture: bool,
    rating: Option<u16>,
    prev_loss_inputs: Option<PrevMove>,
}

/// The opponent's previous move: its best and played scores (the opponent's view), whether it was
/// the engine's move, and the opponent's rating.
type PrevMove = (Score, Score, bool, Option<u16>);

#[derive(Default, Clone)]
struct Tally {
    total: usize,
    agree: usize,
    /// (game, ply, san, expected, got) for every disagreement in the game corpus.
    misses: Vec<(String, u16, String, String, String)>,
    confusion: BTreeMap<(String, String), usize>,
}

impl Tally {
    fn add(&mut self, expected: &str, got: &str) {
        self.total += 1;
        if expected == got {
            self.agree += 1;
        }
        *self
            .confusion
            .entry((expected.to_string(), got.to_string()))
            .or_default() += 1;
    }

    fn rate(&self) -> f64 {
        if self.total == 0 {
            0.0
        } else {
            100.0 * self.agree as f64 / self.total as f64
        }
    }

    fn recall(&self) -> BTreeMap<String, (usize, usize)> {
        let mut per: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for ((expected, got), count) in &self.confusion {
            let entry = per.entry(expected.clone()).or_default();
            entry.1 += count;
            if expected == got {
                entry.0 += count;
            }
        }
        per
    }
}

struct Args {
    root: PathBuf,
    obf: Option<PathBuf>,
    grid: Vec<(String, Vec<f64>)>,
    fixed: Vec<(String, f64)>,
    top: usize,
    detail: bool,
    plies: bool,
    predictions: bool,
    brilliant_audit: bool,
    facts: bool,
    list_knobs: bool,
}

fn parse_args() -> Result<Args, String> {
    let default_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../spec/parity");
    let mut args = Args {
        root: std::env::var_os("OPENPLY_PARITY_DIR")
            .map(PathBuf::from)
            .unwrap_or(default_root),
        obf: std::env::var_os("OPENPLY_OBF_CSV").map(PathBuf::from),
        grid: Vec::new(),
        fixed: Vec::new(),
        top: 10,
        detail: false,
        plies: false,
        predictions: false,
        brilliant_audit: false,
        facts: false,
        list_knobs: false,
    };
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let mut value = |name: &str| it.next().ok_or_else(|| format!("{name} needs a value"));
        match flag.as_str() {
            "--root" => args.root = PathBuf::from(value("--root")?),
            "--obf" => args.obf = Some(PathBuf::from(value("--obf")?)),
            "--top" => {
                args.top = value("--top")?
                    .parse()
                    .map_err(|_| "--top needs a number".to_string())?
            }
            "--detail" => args.detail = true,
            "--plies" => args.plies = true,
            "--predictions" => args.predictions = true,
            "--brilliant-audit" => {
                args.predictions = true;
                args.brilliant_audit = true;
            }
            "--facts" => {
                args.predictions = true;
                args.facts = true;
            }
            "--knobs" => args.list_knobs = true,
            "--grid" => {
                let spec = value("--grid")?;
                let (name, values) = spec
                    .split_once('=')
                    .ok_or_else(|| format!("--grid {spec}: expected knob=v1,v2,..."))?;
                let values = values
                    .split(',')
                    .map(|v| {
                        v.trim()
                            .parse::<f64>()
                            .map_err(|_| format!("--grid {spec}: `{v}` is not a number"))
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                args.grid.push((name.to_string(), values));
            }
            "--set" => {
                let spec = value("--set")?;
                let (name, v) = spec
                    .split_once('=')
                    .ok_or_else(|| format!("--set {spec}: expected knob=value"))?;
                let v = v
                    .trim()
                    .parse::<f64>()
                    .map_err(|_| format!("--set {spec}: not a number"))?;
                args.fixed.push((name.to_string(), v));
            }
            "--help" | "-h" => {
                println!(
                    "{}",
                    include_str!("parity_sweep.rs")
                        .lines()
                        .take(34)
                        .map(|l| l.trim_start_matches("//! ").trim_start_matches("//!"))
                        .collect::<Vec<_>>()
                        .join("\n")
                );
                std::process::exit(0);
            }
            other => return Err(format!("unknown flag {other}")),
        }
    }
    Ok(args)
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T, String> {
    let raw = std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("{}: {e}", path.display()))
}

fn load_games(root: &Path) -> Result<Vec<GameCase>, String> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .map_err(|e| format!("{}: {e}", root.display()))?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.join("labels.json").is_file())
        .collect();
    dirs.sort();
    let mut cases = Vec::new();
    for dir in dirs {
        let labels: Labels = read(&dir.join("labels.json"))?;
        let mut flat = Vec::new();
        for row in &labels.moves {
            for (offset, label) in [(1u16, &row.white), (2u16, &row.black)] {
                if let Some(label) = label {
                    flat.push(((row.number - 1) * 2 + offset, label.clone()));
                }
            }
        }
        cases.push(GameCase {
            name: dir
                .file_name()
                .map_or_else(String::new, |n| n.to_string_lossy().into()),
            game: read(&dir.join("game.json"))?,
            evals: read(&dir.join("evals.json"))?,
            labels: flat,
        });
    }
    Ok(cases)
}

/// Inspect legal offers even if the classifier ultimately gave them zero credit.
fn offer_audit(case: &GameCase, i: usize) -> Option<serde_json::Value> {
    let position = |index: usize| -> Chess {
        case.evals.positions[index]
            .fen
            .parse::<Fen>()
            .expect("valid frozen FEN")
            .into_position(CastlingMode::Standard)
            .expect("legal position")
    };
    let board = position(i);
    let mv = case.game.moves[i]
        .uci
        .parse::<UciMove>()
        .expect("valid UCI")
        .to_move(&board)
        .expect("legal played move");
    let (candidate, offset) = sacrifice::offer_before_offset(&board, mv)?;
    let direct = candidate.offer.square == mv.to();
    let repeated = !direct
        && i > 0
        && see::exposure(&position(i - 1), board.turn())
            .on(candidate.offer.square)
            .is_some();
    // Does accepting the sacrifice clear a line to the more valuable piece?
    let clearance = match &candidate.idea {
        sacrifice::Idea::Material {
            capture, target, ..
        } => {
            let origin = capture[..2].parse::<Square>().expect("capture origin");
            attacks::between(origin, *target).contains(candidate.offer.from)
        }
        _ => false,
    };
    Some(serde_json::json!({
        "direct": direct, "offset": offset, "clearance": clearance,
        "preexisting": candidate.preexisting, "repeated": repeated, "net": candidate.material,
    }))
}

fn brilliant_audit(
    case: &GameCase,
    i: usize,
    facts: &MoveFacts,
    t: &GradeTuning,
) -> serde_json::Value {
    let checks = grade::brilliant_checks(facts, t)
        .with_root(&case.evals.positions[i], &case.game.moves[i].uci);
    let earlier_rule = facts.legal_moves <= 1
        || facts.in_book
        || (!facts.engine_choice && matches!(facts.mate_change, grade::MateChange::Created { .. }));
    let lines = &case.evals.positions[i].lines;
    let other = lines.get(usize::from(facts.engine_choice));
    let mate = lines
        .first()
        .is_some_and(|line| matches!(line.score, Score::Mate(m) if m > 0));
    // Keep every other rule active, including Great, Miss and the mate overrides.
    let fallback = grade::classify_with(
        &MoveFacts {
            sacrificed_material: 0,
            ..facts.clone()
        },
        t,
    );
    serde_json::json!({
        "rules_version": RULES_VERSION,
        "sacrifice": checks.sacrifice, "alternative_wins": checks.alternative_wins,
        "safe": checks.safe, "near_best": checks.near_best, "precedence": earlier_rule,
        "fallback": fallback.class.id(), "material": facts.sacrificed_material,
        "first": facts.engine_choice, "gain": facts.capture_gain, "decoy": facts.decoy,
        "refuted": facts.refuted_sacrifice, "alternative": other.map(|line| line.score),
        "mate": mate, "tied_best": facts.is_engine_best, "offer": offer_audit(case, i),
        "loss": facts.loss(), "shed": facts.material_lost,
    })
}

/// The classifier's input for one ply and the engine scores it came from, side to move first.
fn facts_row(case: &GameCase, i: usize, f: &MoveFacts) -> serde_json::Value {
    let (root, after) = (&case.evals.positions[i], &case.evals.positions[i + 1]);
    let mate = match f.mate_change {
        grade::MateChange::None => serde_json::json!(null),
        grade::MateChange::Created { mate_in, .. } => serde_json::json!(["created", mate_in, 0]),
        grade::MateChange::Lost { mate_in, .. } => serde_json::json!(["lost", mate_in, 0]),
        grade::MateChange::Delayed { mate_in, by } => serde_json::json!(["delayed", mate_in, by]),
        grade::MateChange::Shortened { by, mate_in } => {
            serde_json::json!(["shortened", mate_in, by])
        }
    };
    serde_json::json!({
        "fen": root.fen, "uci": case.game.moves[i].uci,
        "lines": root.lines.iter().map(|l| (&l.uci, l.score, &l.pv)).collect::<Vec<_>>(),
        "after": after.best().map(|l| (l.score, &l.pv)),
        "legal": f.legal_moves, "check": f.in_check, "king": f.king_move, "book": f.in_book,
        "best": f.is_engine_best, "first": f.engine_choice, "mate_change": mate,
        "ep_before": f.ep_before, "ep_after": f.ep_after, "loss": f.loss(),
        "second": f.ep_second_best, "shed": f.material_lost, "sacrifice": f.sacrificed_material,
        "refuted": f.refuted_sacrifice, "decoy": f.decoy, "recapture": f.recapture,
        "only_safe_escape": f.only_safe_escape,
        "gain": f.capture_gain, "gift": f.opponent_prev_loss,
    })
}

fn grade_games(cases: &[GameCase], tuning: &GradeTuning, output: Option<&Args>) -> Tally {
    let mut tally = Tally::default();
    for case in cases {
        let context = GradingContext {
            white_rating: case.game.white.rating,
            black_rating: case.game.black.rating,
            rules_version: RULES_VERSION.to_string(),
        };
        let audit = output.is_some_and(|o| o.brilliant_audit);
        let dump = output.is_some_and(|o| o.facts);
        let mut inputs = Vec::new();
        let Ok(analysis) = grade_game_observed(
            &case.game,
            &case.evals,
            &context,
            &GradeOptions::default(),
            tuning,
            0,
            |facts| {
                if audit || dump {
                    inputs.push(facts.clone());
                }
            },
        ) else {
            eprintln!("{} does not grade", case.name);
            continue;
        };
        for (ply, expected) in &case.labels {
            if let Some(graded) = analysis.plies.iter().find(|p| p.ply == *ply) {
                if output.is_some() {
                    let rating = match graded.color {
                        openply_core::Color::White => context.white_rating,
                        openply_core::Color::Black => context.black_rating,
                    };
                    let mut row = serde_json::json!({
                        "case": case.name, "ply": ply, "rating": rating,
                        "expected": expected, "predicted": graded.class.id(),
                    });
                    if audit {
                        let i = usize::from(*ply) - 1;
                        row["checks"] = brilliant_audit(case, i, &inputs[i], tuning);
                    }
                    if dump {
                        let i = usize::from(*ply) - 1;
                        row["facts"] = facts_row(case, i, &inputs[i]);
                    }
                    println!("{row}");
                }
                tally.add(expected, graded.class.id());
                if expected != graded.class.id() {
                    tally.misses.push((
                        case.name.clone(),
                        *ply,
                        graded.san.clone(),
                        expected.clone(),
                        graded.class.id().to_string(),
                    ));
                }
            }
        }
    }
    tally
}

// ---------------------------------------------------------------- label table

fn split_csv(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut quoted = false;
    for ch in line.trim_end_matches(['\r', '\n']).chars() {
        match ch {
            '"' => quoted = !quoted,
            ',' if !quoted => fields.push(std::mem::take(&mut current)),
            _ => current.push(ch),
        }
    }
    fields.push(current);
    fields
}

fn fnv(text: &str) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in text.bytes() {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// A chess.com score (mover's view; `mate` > 0 = the mover mates) in the grader's conventions.
/// chess.com evaluates *after* the move, so its mate distances are one move shorter than the
/// grader's `score_before` (the position with the mover to move); `before` adds that move back.
fn table_score(cp: &str, mate: &str, mover_sign: i32, before: bool) -> Option<Score> {
    if !mate.is_empty() {
        let m: i32 = mate.parse().ok()?;
        let signed = mover_sign * m;
        let distance = if m == 0 {
            1
        } else {
            signed.abs() + i32::from(before)
        };
        return Some(Score::Mate(if m == 0 || signed > 0 {
            distance
        } else {
            -distance
        }));
    }
    let cp: f64 = cp.parse().ok()?;
    Some(Score::Cp((cp as i32) * mover_sign))
}

/// The chess.com class a label-table row really carries. open-brilly-finder decodes Game Review's
/// numeric class with a table in the UI's order (9 = miss, 10 = blunder), but chess.com's own
/// labels show the two codes the other way round: the table's "miss" rows walk into mate from
/// equal positions and its "blunder" rows throw away forced mates (spec/grading/README.md,
/// "Miss and Blunder in open-brilly-finder"). Every other class is used as published.
fn chesscom_class(label: &str) -> &str {
    match label {
        "miss" => "blunder",
        "blunder" => "miss",
        other => other,
    }
}

fn load_table(path: &Path) -> Result<Vec<TableRow>, String> {
    let raw = if path.extension().is_some_and(|e| e == "gz") {
        let output = Command::new("gzip")
            .arg("-dc")
            .arg(path)
            .output()
            .map_err(|e| format!("gzip -dc {}: {e} (is gzip on PATH?)", path.display()))?;
        if !output.status.success() {
            return Err(format!("gzip -dc {} failed", path.display()));
        }
        String::from_utf8_lossy(&output.stdout).into_owned()
    } else {
        std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?
    };
    let mut lines = raw.lines();
    let header = split_csv(lines.next().ok_or("empty table")?);
    let col = |name: &str| {
        header
            .iter()
            .position(|h| h == name)
            .ok_or_else(|| format!("column `{name}` missing; use moves-with-context.csv.gz"))
    };
    let (c_game, c_ply, c_uci, c_label) = (
        col("game_id")?,
        col("ply")?,
        col("uci")?,
        col("chesscom_class")?,
    );
    let (c_cp, c_mate, c_best) = (
        col("eval_cp_white")?,
        col("mate_white")?,
        col("played_is_best")?,
    );
    let (c_bcp, c_bmate, c_elo, c_cap) = (
        col("best_eval_cp_white")?,
        col("best_mate_white")?,
        col("mover_elo")?,
        col("is_capture")?,
    );

    let mut rows = Vec::new();
    // previous ply of the same game: (game, ply, uci, was_capture, move) for recapture + opponent loss
    let mut previous: Option<(String, u32, String, bool, PrevMove)> = None;
    for line in lines {
        let f = split_csv(line);
        if f.len() <= c_cap.max(c_elo) {
            continue;
        }
        let ply: u32 = f[c_ply].parse().map_err(|_| "bad ply".to_string())?;
        let sign = if ply % 2 == 1 { 1 } else { -1 };
        let engine_best = f[c_best] == "1";
        let Some(after) = table_score(&f[c_cp], &f[c_mate], sign, false) else {
            continue;
        };
        let before = if engine_best {
            table_score(&f[c_cp], &f[c_mate], sign, true)
        } else {
            table_score(&f[c_bcp], &f[c_bmate], sign, true)
        };
        let Some(before) = before else { continue };
        let capture = f[c_cap] == "1";
        let prev = previous
            .as_ref()
            .filter(|(game, prev_ply, ..)| *game == f[c_game] && *prev_ply + 1 == ply);
        let recapture = capture
            && prev.is_some_and(|(_, _, uci, was_capture, ..)| {
                *was_capture && uci.get(2..4) == f[c_uci].get(2..4)
            });
        let prev_loss_inputs = prev.map(|(.., inputs)| *inputs);
        let rating = f[c_elo].parse().ok();
        rows.push(TableRow {
            game_hash: fnv(&f[c_game]),
            label: chesscom_class(&f[c_label]).to_owned(),
            facts: MoveFactsInput {
                before,
                after,
                engine_best,
                recapture,
                rating,
                prev_loss_inputs,
            },
        });
        previous = Some((
            f[c_game].clone(),
            ply,
            f[c_uci].clone(),
            capture,
            (before, after, engine_best, rating),
        ));
    }
    Ok(rows)
}

/// The label table classes graded here: everything that needs only the two evaluations.
const TABLE_CLASSES: [&str; 7] = [
    "best",
    "excellent",
    "good",
    "inaccuracy",
    "mistake",
    "blunder",
    "miss",
];

fn facts_of(row: &MoveFactsInput, tuning: &GradeTuning) -> MoveFacts {
    let rating = row.rating;
    let ep = |score: Score| tuning.expected_points(score, rating);
    let (ep_before, ep_after) = (ep(row.before), ep(row.after));
    // What the opponent's move cost the opponent, in the opponent's own view and on the opponent's
    // rating curve, as grade_game computes it.
    let opponent_prev_loss = row.prev_loss_inputs.map_or(0.0, |(b, a, best, elo)| {
        if best {
            0.0
        } else {
            let ep = |score: Score| tuning.expected_points(score, elo);
            grade::ep_loss(ep(b), ep(a))
        }
    });
    // As grade_game: a forced mate or a decisive advantage was there and the move let it go.
    let forced_win_available =
        matches!(row.before, Score::Mate(m) if m > 0) || ep_before >= tuning.decisive_ep;
    let missed_forced_win =
        forced_win_available && !row.engine_best && ep_after < tuning.missed_win_ep_after;
    MoveFacts {
        legal_moves: 20,
        in_check: false,
        other_king_reply: false,
        only_king_move: false,
        only_safe_escape: false,
        delivers_mate: false,
        king_move: false,
        in_book: false,
        is_engine_best: row.engine_best,
        engine_choice: row.engine_best,
        mate_change: grade::mate_change(row.before, row.after),
        tie_refused: false,
        ep_before,
        ep_after,
        search_loss: None,
        material_lost: None,
        cp_lost: None,
        ep_second_best: None,
        sacrificed_material: 0,
        refuted_sacrifice: false,
        recapture: row.recapture,
        capture_gain: 0,
        decoy: false,
        opponent_prev_loss,
        missed_forced_win,
        rating,
    }
}

fn grade_table(rows: &[TableRow], tuning: &GradeTuning) -> (Tally, Tally) {
    let (mut train, mut test) = (Tally::default(), Tally::default());
    for row in rows {
        if !TABLE_CLASSES.contains(&row.label.as_str()) {
            continue;
        }
        let class = grade::classify_with(&facts_of(&row.facts, tuning), tuning).class;
        // Great and Brilliant cannot be decided here: an engine-best move graded Best counts for them.
        let got = class.id();
        let tally = if row.game_hash % 5 == 0 {
            &mut test
        } else {
            &mut train
        };
        tally.add(&row.label, got);
    }
    (train, test)
}

// ---------------------------------------------------------------- grid

/// One point of the grid, graded.
struct SweepResult {
    games_rate: f64,
    table_rate: f64,
    point: Vec<(String, f64)>,
    tuning: GradeTuning,
}

fn grid_points(grid: &[(String, Vec<f64>)]) -> Vec<Vec<(String, f64)>> {
    let mut points: Vec<Vec<(String, f64)>> = vec![Vec::new()];
    for (name, values) in grid {
        let mut next = Vec::new();
        for point in &points {
            for value in values {
                let mut extended = point.clone();
                extended.push((name.clone(), *value));
                next.push(extended);
            }
        }
        points = next;
    }
    points
}

fn describe(point: &[(String, f64)]) -> String {
    if point.is_empty() {
        "(shipped defaults)".to_string()
    } else {
        point
            .iter()
            .map(|(name, value)| format!("{name}={value}"))
            .collect::<Vec<_>>()
            .join(" ")
    }
}

fn print_detail(title: &str, tally: &Tally) {
    println!("\n{title}: recall per chess.com class");
    for (class, (hit, all)) in tally.recall() {
        println!(
            "  {class:<10} {hit:>6}/{all:<6} {:>5.1}%",
            100.0 * hit as f64 / all.max(1) as f64
        );
    }
    let mut misses: Vec<_> = tally
        .confusion
        .iter()
        .filter(|((e, g), _)| e != g)
        .collect();
    misses.sort_by(|a, b| b.1.cmp(a.1));
    println!("{title}: biggest confusions (chess.com -> openply)");
    for ((expected, got), count) in misses.into_iter().take(12) {
        println!("  {expected:<10} -> {got:<10} {count}");
    }
}

fn main() {
    let args = match parse_args() {
        Ok(args) => args,
        Err(error) => {
            eprintln!("parity_sweep: {error}");
            std::process::exit(2);
        }
    };
    if args.list_knobs {
        let defaults = GradeTuning::default();
        for name in GradeTuning::KNOBS {
            println!("{name:<28} {}", defaults.get(name).unwrap_or(f64::NAN));
        }
        return;
    }
    let base = {
        let mut tuning = GradeTuning::default();
        for (name, value) in &args.fixed {
            if let Err(error) = tuning.set(name, *value) {
                eprintln!("parity_sweep: {error}");
                std::process::exit(2);
            }
        }
        tuning
    };
    let points = grid_points(&args.grid);

    let games = match load_games(&args.root) {
        Ok(games) => games,
        Err(error) => {
            eprintln!("parity_sweep: {error}");
            std::process::exit(1);
        }
    };
    if args.predictions {
        if !args.grid.is_empty() || args.obf.is_some() {
            eprintln!("--predictions takes one game setting without --grid or --obf");
            std::process::exit(2);
        }
        let tally = grade_games(&games, &base, Some(&args));
        let expected = games.iter().map(|g| g.labels.len()).sum::<usize>();
        if expected == 0 || tally.total != expected {
            eprintln!("graded {} of {expected} labels", tally.total);
            std::process::exit(1);
        }
        return;
    }
    println!("rules {RULES_VERSION}; {} grid point(s)", points.len());
    let table = match &args.obf {
        Some(path) => match load_table(path) {
            Ok(rows) => Some(rows),
            Err(error) => {
                eprintln!("parity_sweep: {error}");
                std::process::exit(1);
            }
        },
        None => None,
    };
    println!(
        "game corpus: {} game(s) under {}{}",
        games.len(),
        args.root.display(),
        table.as_ref().map_or(String::new(), |rows| format!(
            "; label table: {} rows",
            rows.len()
        ))
    );

    let mut results: Vec<SweepResult> = Vec::new();
    for point in &points {
        let mut tuning = base.clone();
        let mut valid = true;
        for (name, value) in point {
            if let Err(error) = tuning.set(name, *value) {
                eprintln!("parity_sweep: {error}");
                valid = false;
            }
        }
        if !valid {
            std::process::exit(2);
        }
        let games_rate = grade_games(&games, &tuning, None).rate();
        let table_rate = table
            .as_ref()
            .map_or(0.0, |rows| grade_table(rows, &tuning).0.rate());
        results.push(SweepResult {
            games_rate,
            table_rate,
            point: point.clone(),
            tuning,
        });
    }
    // Rank by the label-table training rate when there is one, else the game corpus; ties by games.
    let rank = |r: &SweepResult| {
        if table.is_some() {
            r.table_rate * 1000.0 + r.games_rate
        } else {
            r.games_rate
        }
    };
    results.sort_by(|a, b| {
        rank(b)
            .partial_cmp(&rank(a))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    println!(
        "\n{:>8} {:>10} {:>10}   setting",
        "games %", "table tr %", "table te %"
    );
    for result in results.iter().take(args.top) {
        let SweepResult {
            games_rate,
            table_rate,
            point,
            tuning,
        } = result;
        let test = table.as_ref().map_or("-".to_string(), |rows| {
            format!("{:.2}", grade_table(rows, tuning).1.rate())
        });
        let train = if table.is_some() {
            format!("{table_rate:.2}")
        } else {
            "-".to_string()
        };
        println!(
            "{games_rate:>8.1} {train:>10} {test:>10}   {}",
            describe(point)
        );
    }
    let shipped = GradeTuning::default();
    if !points.iter().any(Vec::is_empty) || !args.fixed.is_empty() {
        let games_rate = grade_games(&games, &shipped, None).rate();
        let (train, test) = table.as_ref().map_or((None, None), |rows| {
            let (a, b) = grade_table(rows, &shipped);
            (Some(a.rate()), Some(b.rate()))
        });
        println!(
            "{games_rate:>8.1} {:>10} {:>10}   (shipped defaults, for reference)",
            train.map_or("-".into(), |v| format!("{v:.2}")),
            test.map_or("-".into(), |v| format!("{v:.2}")),
        );
    }
    if args.detail
        && let Some(SweepResult { point, tuning, .. }) = results.first()
    {
        println!(
            "
best setting: {}",
            describe(point)
        );
        let tally = grade_games(&games, tuning, None);
        print_detail("game corpus", &tally);
        if args.plies {
            println!(
                "
game corpus: every disagreement (game ply san: chess.com -> openply)"
            );
            for (game, ply, san, expected, got) in &tally.misses {
                println!("  {game} {ply:>3} {san:<8} {expected:<10} -> {got}");
            }
        }
        if let Some(rows) = &table {
            let (train, test) = grade_table(rows, tuning);
            print_detail("label table (train)", &train);
            print_detail("label table (held out)", &test);
        }
    }
}
