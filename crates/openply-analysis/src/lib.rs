//! Deterministic grading (docs/review-spec.md sections 3 and 5). Pure functions over
//! `openply-core` types: no I/O, no engine, no clock. Golden fixtures in `spec/grading/`.
//!
//! FROZEN CONTRACT: the signatures below are what the app, the engine pipeline and the coach
//! call. Internals are free.
//!
//! # What `grade_game` does
//!
//! Walks the game with `shakmaty` so that legality, material and the opening book all come from the
//! same position objects, then grades each ply from the engine's evaluations:
//!
//! 1. **Expected points.** Every position's score is the side-to-move score of its best line (UCI
//!    native). `ep_before` and `ep_after` use Lichess's win-percentage logistic ([`winprob`]) for
//!    display and Lichess accuracy. The stored per-move `ep_loss` instead uses the classifier's
//!    tuned curve and prefers scores from the same root search. The classifier compares
//!    tuned before/after scores directly and knows which move headed that search.
//!    Terminal positions with no engine line get a synthetic score (checkmate, stalemate, dead
//!    material) instead of failing the whole game.
//! 2. **Classification** ([`grade`]) from those facts. Legal exchanges measure the
//!    material offered ([`sacrifice`]) and engine scores establish soundness. A truncated
//!    principal variation can neither erase a declined offer nor inflate it with later losses.
//! 3. **Phases.** The opening ends at the first non-book ply, clamped to plies 8..=20; a game still
//!    in theory at ply 20 leaves the opening at ply 21. The endgame starts at the first later ply
//!    where both sides' combined non-pawn material is at most 13 pawn units — the same threshold
//!    OpenSkak documents as ASSUMED in `src/analytics/excess.ts`, so the two apps agree.
//! 4. **Accuracy** ([`accuracy`]), **game rating** ([`rating`]), **clock** ([`clock`]) and the
//!    **opening book** ([`book`]) all come from the modules of the same name.
//!
//! Motifs are deliberately left empty: they are the coach lane's own detection.

pub mod accuracy;
pub mod book;
pub mod cause;
pub mod chesscom;
pub mod clock;
pub mod error_cause;
pub mod grade;
pub mod material;
pub mod rating;
pub mod recheck;
pub mod sacrifice;
pub mod see;
pub mod tuning;
pub mod winprob;

use std::cmp::Ordering;
use std::collections::BTreeMap;

pub use tuning::{EpCurve, GradeTuning, KnobError};

use openply_core::timecontrol::think_times;
use openply_core::{
    AccuracyMethod, AnalysisStatus, Color, Game, GameAnalysis, GameEvals, GradingContext,
    MoveClass, Opening, PlyAnalysis, PositionEval, Pressure, Score,
};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, FromSetup, Position, Role};

/// Version of the grading rules. Bump on any threshold or rule change.
/// `-2`: explicit forced-mate rules (Lichess `MateAdvice` plus "allowing mate in <= 3 is a
/// Blunder") and no `Best` tie where EP saturates.
/// `-3`: `Best` is the engine's choice or an identical same-search score (no EP tie); a move's
/// class loss comes from the same multi-PV search when the move is among its lines.
/// `-4`: the sacrifice test also counts a piece left en prise after the move by static exchange
/// (decoys and deflections the PV walk cannot see, §3.5), a second-best line that wins anyway
/// blocks Brilliant, and `best_class` records what the engine's own move would have been graded as.
/// `-6`: the classifier's EP curve is its own, flatter and unclamped, with mate scores priced by
/// distance (`tuning`); every threshold is a `GradeTuning` knob a parity sweep can vary.
/// `-7`: Great excludes routine check evasions, queen-winning captures and decided positions with
/// a playable alternative; critical defences and Bxh8-style rook captures remain eligible.
/// `-8`: the stored per-move loss is the same tuned, rating-conditioned classification loss that
/// decides the label; Lichess before/after display values and Lichess accuracy stay separate.
/// `-9`: Miss means a missed chance only (an opponent's gift handed back, or a forced mate let go,
/// with no new damage); a collapse with nothing to miss, and any mate walked into from a position
/// that was not lost, is graded by its loss, usually Blunder.
/// `-10`: the endgame threshold leaves pawns out of the material count (as documented all along),
/// chess.com-style accuracy reads the stored classification loss with Brilliant and Great scored
/// as Best, the static sacrifice signal works for moves played in check, and a checkmated or
/// stalemated position is scored from the board even when an eval source stored a line for it.
/// `-11`: a move can ignore a threat that already existed before it (Coni35's 17...Bg5 leaves
/// the f5 bishop to Rxf5); these pre-existing offers require the engine's literal first choice,
/// while newly created offers keep the near-best tolerance.
/// `-12`: Book grading follows every position in the bundled lines and their continuations.
/// `-13`: a missed opportunity can survive one best-play exchange.
/// `-14`: measure a piece offer by its legal exchange, credit promotions and filter
/// repeated or offset threats. A net exchange qualifies at any rating, including a
/// one-unit deficit on a losing capture. Trust PV1 or allow up to 0.05 EP loss without
/// a mate transition. Require at least 0.46 EP after and exclude decisive alternatives
/// even for deflections (docs/review-spec.md §3.6).
/// `-15`: a verified sacrifice that finds the fastest mate can earn Brilliant
/// when another line from the same search also mates. A Blunder has to cost material and material
/// shed in a lost position is a Mistake; forced mates follow a fixed table; Great can punish a
/// mistake; Miss needs no minimum give-back; Book follows transpositions; the graded loss comes
/// from one search and the rating slope is 0.035 (docs/grading-15-weak-classes.md).
/// `-16`: the EP curve and the conversion to Chess.com's centipawns are measured from its own
/// evaluations and labels (`chesscom`), near-equal engine choices are Best, Book adds positions
/// tournament games often reach and needs the position before the move too, the rating slope is
/// 0.05, a piece shed in a lost position is a Mistake even when the curve prices it at nothing, the
/// mate rules read Chess.com's centipawns, Great needs the engine's move, and the last stored line
/// no longer sets a least loss for the moves outside it (docs/grading-16.md).
/// `-17`: a critical check evasion can be Great. The only legal king move and delivered checkmate
/// cannot. In a lost position the material penalty skips a loss also seen in the best line.
/// A near-best non-capture can earn Brilliant for ignoring a newly created threat.
/// `-18`: moving a hanging piece to its only safe square is never Great, a critical king step out of
/// check can be Great in a won position too, and a lone pawn that falls only after a quiet reply and
/// a quiet answer no longer makes a large loss a Blunder (docs/grading-18.md).
/// `-19`: no move class changes. Chess.com-style accuracy follows real Chess.com accuracies: a
/// logistic win curve and a penalty per move instead of fixed scores per loss band
/// (docs/accuracy-chesscom.md). The version is new because stored accuracies are only recomputed
/// when it changes, and builds of `main` already stored games under `-18`.
/// `-20`: checkmate is Best whichever mate the engine listed first. A piece counts as trapped only
/// when taking it wins material, and an even trade no longer hides the cause of a Blunder behind it.
pub const RULES_VERSION: &str = "openply-grading-20";

/// Plain-English summary of a grading rules version, shown to users when an app update introduces
/// new move classifications so existing archives can be regraded transparently.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GradingReleaseNote {
    pub version: String,
    pub title: String,
    pub highlights: Vec<String>,
}

const GRADING_HISTORY: &[(u32, &str, &str, &[&str])] = &[
    (
        20,
        "openply-grading-20",
        "Every checkmate is a best move",
        &[
            "Giving checkmate is always at least Best, even when the engine had picked another mate in one.",
            "A sacrifice can earn Brilliant when the offered piece was attacked before but well protected. Such a piece was wrongly treated as trapped.",
            "When a Blunder begins with an even trade, the review names what really lost the material afterwards instead of a hung piece.",
        ],
    ),
    (
        19,
        "openply-grading-19",
        "Chess.com-style accuracy closer to Chess.com",
        &[
            "Chess.com-style accuracy now follows the accuracies Chess.com shows for reviewed games. It used to be far too generous, so most numbers drop, weaker games the most.",
            "It is still an approximation, because Chess.com does not publish its formula. Move grades and Lichess accuracy stay the same.",
        ],
    ),
    (
        18,
        "openply-grading-18",
        "Obvious rescues and distant pawns",
        &[
            "Moving an attacked piece to the only square where it is safe no longer earns Great. There was nothing else to do with it.",
            "In a won position, stepping out of check can earn Great when the king had another square and every alternative gives up more than 20 percentage points of expected score.",
            "A bad move that costs a single pawn, and only later in a quiet line, is now a Mistake or a Miss instead of a Blunder.",
        ],
    ),
    (
        17,
        "openply-grading-17",
        "Critical replies and checkmate",
        &[
            "A reply to check can earn Great when another legal king move exists and every alternative gives up more than 20 percentage points of expected score.",
            "Moving the king out of check no longer earns Great when it had only one legal square.",
            "Delivering checkmate no longer earns Great. Finding the move that sets up mate still can.",
        ],
    ),
    (
        16,
        "openply-grading-16",
        "Chess.com's own scale",
        &[
            "Evaluations are converted to the ones Chess.com shows and graded on its curve, so Excellent, Good, Inaccuracy and Mistake change over at the same points.",
            "Giving up a clear advantage costs more. Slips in a position that is already won cost almost nothing.",
            "Best now includes moves the engine rates as good as its first choice, give or take a tenth of a pawn.",
            "From a rating of 1000 up, losing a piece in a lost position is a Mistake however lost it is.",
            "Book covers thousands more positions that tournament games often reach. A move that transposes back into theory is graded on its merits; the next one is Book again.",
        ],
    ),
    (
        15,
        "openply-grading-15",
        "Sharper Mistakes, Misses, Blunders and Greats",
        &[
            "A Blunder now has to cost material or allow mate. A big slip that keeps the material level is a Mistake, and so is giving away a piece in a lost position.",
            "Letting a mate in three or less slip is always a Miss, and more unused chances after an opponent's error count as one.",
            "Great now includes the best reply to an opponent's big mistake. Plain winning captures no longer count, except for beginners.",
            "Book moves are recognised again when a game transposes back into an opening.",
            "Players rated below 2300 are graded more strictly than before.",
            "A sacrifice that finds or ties the fastest forced mate can earn Brilliant even when another move also forces mate.",
        ],
    ),
    (
        14,
        "openply-grading-14",
        "Sharper Brilliant move detection",
        &[
            "Recognizes genuine exchange and piece sacrifices across all ratings, lifting held-out Brilliant F1 from 25% to 82%.",
            "Eliminates false Brilliants on pawn promotions, unrelated loose pawns, repeated threats, and declined decoys.",
            "Checks whether the second-best move already wins decisively instead of rejecting forcing sacrifices that win on their own.",
        ],
    ),
    (
        13,
        "openply-grading-13",
        "Missed follow-ups after exchanges",
        &[
            "Keeps a missed tactical opportunity alive through one engine-confirmed exchange when the original follow-up still applies.",
        ],
    ),
    (
        12,
        "openply-grading-12",
        "Expanded opening theory",
        &["Marks Book moves across the expanded opening book and its playable continuations."],
    ),
    (
        11,
        "openply-grading-11",
        "Ignored-danger Brilliant moves",
        &[
            "Credits active moves that deliberately leave a previously threatened piece en prise when the engine confirms them as top choice.",
        ],
    ),
];

fn parse_grading_number(version: &str) -> Option<u32> {
    version
        .strip_prefix("openply-grading-")?
        .parse::<u32>()
        .ok()
}

/// Plain-English release notes for every grading version newer than `oldest_version` (newest
/// first). Always includes at least the current version's summary when `oldest_version` is unknown
/// or already predates the recorded history.
pub fn grading_notes_since(oldest_version: Option<&str>) -> Vec<GradingReleaseNote> {
    let floor = oldest_version.and_then(parse_grading_number);
    let mut notes: Vec<GradingReleaseNote> = GRADING_HISTORY
        .iter()
        .filter(|(num, ..)| floor.is_none_or(|old| *num > old))
        .map(|(_, version, title, highlights)| GradingReleaseNote {
            version: (*version).to_string(),
            title: (*title).to_string(),
            highlights: highlights.iter().map(|line| (*line).to_string()).collect(),
        })
        .collect();
    if notes.is_empty()
        && let Some((_, version, title, highlights)) = GRADING_HISTORY.first()
    {
        notes.push(GradingReleaseNote {
            version: (*version).to_string(),
            title: (*title).to_string(),
            highlights: highlights.iter().map(|line| (*line).to_string()).collect(),
        });
    }
    notes
}

/// A game counts as `Complete` when every position with an engine line reached at least this
/// depth; the pipeline's progressive passes refine upwards from here.
pub const COMPLETE_DEPTH: u16 = 18;

/// The opening ends no earlier than this ply (move 4) even when the game leaves the book on move
/// one: two developing moves a side is not an opening.
pub const MIN_OPENING_PLIES: u16 = 8;
/// The opening ends no later than this ply: a game still in theory at move 11 has left the opening.
pub const MAX_OPENING_PLIES: u16 = 20;

/// Endgame threshold: combined non-pawn material of both sides (knights 3, bishops 3, rooks 5,
/// queens 9) at or below this many pawn units.
pub const ENDGAME_NON_PAWN_MATERIAL: u32 = 13;

/// A move only counts as a turning point when it crosses an outcome band and swings at least this
/// much expected points.
pub const TURNING_POINT_MIN_SWING_EP: f64 = 0.20;
/// At most this many turning points are marked per game (the largest swings win).
pub const TURNING_POINT_LIMIT: usize = 5;

/// "A decisive win was available": expected points at or above this before the move.
pub const DECISIVE_EP: f64 = 0.90;
/// "…and it was thrown away": expected points below this after the move.
pub const MISSED_WIN_EP_AFTER: f64 = 0.80;

/// Material values in pawn units: the scale the sacrifice test and the endgame threshold use.
pub const PAWN_VALUE: u32 = 1;
pub const KNIGHT_VALUE: u32 = 3;
pub const BISHOP_VALUE: u32 = 3;
pub const ROOK_VALUE: u32 = 5;
pub const QUEEN_VALUE: u32 = 9;

/// The grading context a stored analysis carries: both ratings and the rules version.
pub fn grade_context(game: &Game) -> GradingContext {
    GradingContext {
        white_rating: game.white.rating,
        black_rating: game.black.rating,
        rules_version: RULES_VERSION.to_string(),
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct GradeOptions {
    /// Which accuracy is the headline (`GameAnalysis::accuracy`); the other goes to `alt_accuracy`.
    pub accuracy_method: AccuracyMethod,
    /// Mark turning points (spec 3.2 optional layer). Computed always; UI decides visibility.
    pub turning_points: bool,
    /// How close (expected points, either side) a loss-band grade must sit to a cutoff to be marked
    /// as on the boundary (`PlyAnalysis::boundary`). 0 marks nothing.
    pub boundary_margin_ep: f64,
}

impl Default for GradeOptions {
    fn default() -> Self {
        GradeOptions {
            accuracy_method: AccuracyMethod::Lichess,
            turning_points: true,
            boundary_margin_ep: grade::BOUNDARY_MARGIN_EP,
        }
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PartialGradeResult {
    /// 1-based ply -> graded move analysis for every `(i, i + 1)` pair with usable scores.
    pub plies: BTreeMap<u16, PlyAnalysis>,
    /// Opening at the initial position and after every ply (`game.moves.len() + 1`).
    pub openings: Vec<Option<Opening>>,
}

/// Detect the opening at the start position and after each ply of `game` using the bundled book.
pub fn detect_openings(game: &Game) -> Result<Vec<Option<Opening>>, GradeError> {
    let book = book::OpeningBook::bundled();
    let mut position = start_position(game)?;
    let mut openings = Vec::with_capacity(game.moves.len() + 1);
    openings.push(book.at(&fen_of(&position)));
    for (index, record) in game.moves.iter().enumerate() {
        let ply_index = index + 1;
        let illegal = || GradeError::IllegalMove {
            ply: ply_index,
            uci: record.uci.clone(),
        };
        let uci = UciMove::from_ascii(record.uci.as_bytes()).map_err(|_| illegal())?;
        let played = uci.to_move(&position).map_err(|_| illegal())?;
        position = position.play(played).map_err(|_| illegal())?;
        openings.push(book.at(&fen_of(&position)));
    }
    Ok(openings)
}

/// Grade every ply `i` in `0..game.moves.len()` whose before and after positions both yield a
/// score (either an engine/cloud line or a terminal board outcome). Pure and deterministic.
///
/// Over contiguous evaluated runs, this preserves full classification, phase, opening-book,
/// clock, and tactical-carry parity with [`grade_game`]. Across missing gaps (`None` or empty
/// non-terminal evals), prior/later eval history is isolated so cross-gap misses are not
/// misattributed.
pub fn grade_available_plies(
    game: &Game,
    positions: &[Option<PositionEval>],
    context: &GradingContext,
    options: &GradeOptions,
    _now_ms: i64,
) -> Result<PartialGradeResult, GradeError> {
    let want = game.moves.len() + 1;
    if positions.len() != want {
        return Err(GradeError::LengthMismatch {
            got: positions.len(),
            want,
        });
    }

    let tuning = &GradeTuning::default();
    let book = book::OpeningBook::bundled();
    let start = start_position(game)?;
    let mut position = start.clone();
    let mut openings = Vec::with_capacity(want);
    openings.push(book.at(&fen_of(&position)));
    let mut position_in_book = book.grades_as_book(&fen_of(&position));
    let first = side_to_move(&position);
    let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
    let derived_think = think_times(&clocks, first, &game.time_control);
    let clock_analytics = !game.time_control.is_correspondence();
    let empty_eval = PositionEval {
        fen: String::new(),
        depth: 0,
        lines: Vec::new(),
        source: None,
        search_ms: None,
    };

    let mut pending_slots: Vec<Option<PendingPly>> = Vec::with_capacity(game.moves.len());
    let mut after_positions: Vec<Chess> = Vec::with_capacity(game.moves.len());
    let mut after_fens: Vec<String> = Vec::with_capacity(game.moves.len());
    let mut previous_loss = 0.0;
    let mut previous_position = None;
    let mut previous_capture: Option<shakmaty::Square> = None;

    for (index, record) in game.moves.iter().enumerate() {
        let ply = u16::try_from(index + 1).unwrap_or(u16::MAX);
        let ply_index = usize::from(ply);
        let illegal = || GradeError::IllegalMove {
            ply: ply_index,
            uci: record.uci.clone(),
        };
        let uci = UciMove::from_ascii(record.uci.as_bytes()).map_err(|_| illegal())?;
        let played = uci.to_move(&position).map_err(|_| illegal())?;
        let replies = position.legal_moves();
        let legal_moves = u32::try_from(replies.len()).unwrap_or(u32::MAX);
        let in_check = position.is_check();
        let other_king_reply = in_check
            && replies
                .iter()
                .any(|m| m.role() == Role::King && *m != played);
        let recapture = played.is_capture() && previous_capture == Some(played.to());
        let capture_gain = see::capture_gain(&position, played);
        previous_capture = played.is_capture().then(|| played.to());
        let after = position.clone().play(played).map_err(|_| illegal())?;

        let fen_after = fen_of(&after);
        openings.push(book.at(&fen_after));
        let after_in_book = book.grades_as_book(&fen_after);
        let in_book = position_in_book && after_in_book;
        position_in_book = after_in_book;

        let before_eval_opt = positions[index].as_ref();
        let after_eval_opt = positions[index + 1].as_ref();
        let score_before_opt = position_score(&position, before_eval_opt);
        let after_score_opt = position_score(&after, after_eval_opt);

        if let (Some(score_before), Some(after_score)) = (score_before_opt, after_score_opt) {
            let before_eval = before_eval_opt.unwrap_or(&empty_eval);
            let after_eval = after_eval_opt.unwrap_or(&empty_eval);
            let mover = position.turn();
            let score_after = after_score.negate();
            let mover_rating = match mover {
                shakmaty::Color::White => context.white_rating,
                shakmaty::Color::Black => context.black_rating,
            };
            let ep_before = winprob::expected_points(score_before);
            let ep_after = winprob::expected_points(score_after);
            let display_loss = classification_loss(
                before_eval,
                &record.uci,
                &winprob::expected_points,
                ep_before,
                ep_after,
            );
            let curve = |score: Score| tuning.expected_points(score, mover_rating);
            let class_before = curve(score_before);
            let class_after = curve(score_after);
            let loss = graded_loss(
                before_eval,
                &record.uci,
                &curve,
                class_before,
                class_after,
                grade::mate_change(score_before, score_after),
            );

            let best_line = before_eval.best();
            let best_uci = best_line.map(|line| line.uci.clone());
            let best_pv = best_line.map(|line| line.pv.clone()).unwrap_or_default();
            let engine_choice = best_uci.as_deref() == Some(record.uci.as_str());
            let mate_change = grade::mate_change(score_before, score_after);
            let tie_refused = grade::tie_refused_with(score_before, score_after, tuning);
            let is_engine_best = engine_choice
                || (mate_change == grade::MateChange::None
                    && ties_for_best(
                        before_eval,
                        &record.uci,
                        score_after,
                        after.is_checkmate(),
                        tuning,
                    ));
            let ep_second_best = before_eval.lines.get(1).map(|line| curve(line.score));

            let forced_win_available = matches!(best_line.map(|line| line.score), Some(Score::Mate(m)) if m > 0)
                || class_before >= tuning.decisive_ep;
            let missed_forced_win =
                forced_win_available && !is_engine_best && class_after < tuning.missed_win_ep_after;

            let pv = pv_of_played(before_eval, &record.uci, after_eval);
            let (sacrificed_material, refuted_sacrifice, decoy) = sacrifice_facts(
                &position,
                previous_position.as_ref(),
                played,
                &pv,
                engine_choice,
            );

            let mut opportunity = previous_loss;
            if previous_loss < tuning.miss_min_opponent_loss_ep
                && let Some(prev_idx) = index.checked_sub(3)
                && let [Some(error), Some(capture), Some(reply)] = &pending_slots[prev_idx..index]
                && error.class_ep_loss >= tuning.miss_min_opponent_loss_ep
                && !error.in_book
                && capture.engine_choice
                && reply.engine_choice
                && reply.recapture
                && let [first, second, third, ..] = capture.best_pv.as_slice()
                && first == &capture.uci
                && second == &reply.uci
                && Some(third) == best_uci.as_ref()
            {
                opportunity = error.class_ep_loss;
            }

            let best_class = if engine_choice || in_book || legal_moves <= 1 {
                None
            } else {
                counterfactual_class(
                    &position,
                    before_eval,
                    class_before,
                    ep_second_best,
                    previous_position.as_ref(),
                    mover_rating,
                    tuning,
                )
            };

            let mut material_lost = material::shed(&position, &refutation(&record.uci, after_eval));
            if !is_engine_best
                && class_before < tuning.shed_max_ep
                && loss <= tuning.inaccuracy_max_ep.min(tuning.miss_min_loss_ep) + grade::EDGE_EPS
                && let Some(lost) = material_lost
                && f64::from(lost) >= tuning.shed_min_material
                && best_pv.first() == best_uci.as_ref()
                && material::shed(&position, &best_pv).is_some_and(|cost| cost >= lost)
            {
                material_lost = Some(0);
            }

            pending_slots.push(Some(PendingPly {
                ply,
                color: map_color(mover),
                san: record.san.clone(),
                uci: record.uci.clone(),
                score_before,
                score_after,
                ep_before,
                ep_after,
                ep_loss: display_loss,
                class_ep_loss: loss,
                class_ep_before: class_before,
                class_ep_after: class_after,
                legal_moves,
                in_check,
                other_king_reply,
                king_move: played.role() == Role::King,
                only_safe_escape: is_engine_best && see::only_safe_escape(&position, played),
                in_book,
                is_engine_best,
                engine_choice,
                mate_change,
                tie_refused,
                ep_second_best,
                sacrificed_material,
                refuted_sacrifice,
                decoy,
                recapture,
                capture_gain,
                material_lost,
                same_search_score: before_eval
                    .lines
                    .iter()
                    .find(|line| line.uci == record.uci)
                    .map(|line| line.score),
                cp_lost: capped_cp(score_before) - capped_cp(score_after),
                best_class,
                opponent_prev_loss: opportunity,
                missed_forced_win,
                best_uci,
                best_pv,
                ep_if_best: best_line.map(|_| ep_before),
                mate_allowed: best_reply_mates(after_eval),
                think_ms: record
                    .think_ms
                    .or_else(|| derived_think.get(index).copied().flatten()),
                pressure: if clock_analytics {
                    record
                        .clock_ms
                        .map(|clock| clock::pressure(clock, &game.time_control))
                } else {
                    None
                },
            }));
            previous_loss = loss;
        } else {
            pending_slots.push(None);
            previous_loss = 0.0;
        }

        after_fens.push(fen_after);
        after_positions.push(after.clone());
        previous_position = Some(position);
        position = after;
    }

    // Confirm losses strictly within contiguous evaluated runs so sparse gaps do not leak across.
    let mut start_idx = 0;
    while start_idx < pending_slots.len() {
        if pending_slots[start_idx].is_none() {
            start_idx += 1;
            continue;
        }
        let mut end_idx = start_idx + 1;
        while end_idx < pending_slots.len() && pending_slots[end_idx].is_some() {
            end_idx += 1;
        }
        let mut run: Vec<PendingPly> = pending_slots[start_idx..end_idx]
            .iter_mut()
            .filter_map(Option::take)
            .collect();
        confirm_losses(&mut run, context, tuning);
        for (offset, item) in run.into_iter().enumerate() {
            pending_slots[start_idx + offset] = Some(item);
        }
        start_idx = end_idx;
    }

    let total_plies = u16::try_from(game.moves.len()).unwrap_or(u16::MAX);
    let book_plies = book.book_plies(&after_fens);
    let middlegame = middlegame_start(book_plies, total_plies);
    let phase_starts = [middlegame, endgame_start(&after_positions, middlegame)];
    let turning_points = turning_point_plies_iter(pending_slots.iter().flatten());

    let mut plies = BTreeMap::new();
    for (index, slot) in pending_slots.iter().enumerate() {
        let Some(item) = slot else {
            continue;
        };
        let root = positions[index].as_ref().unwrap_or(&empty_eval);
        let after_eval = positions[index + 1].as_ref().unwrap_or(&empty_eval);
        let after = &after_positions[index];
        let before = index
            .checked_sub(1)
            .map_or(&start, |previous| &after_positions[previous]);
        let ply_analysis = build_ply_analysis(
            item,
            root,
            after_eval,
            before,
            after,
            context,
            options,
            tuning,
            phase_starts,
            &turning_points,
            |_| {},
        );
        plies.insert(item.ply, ply_analysis);
    }

    Ok(PartialGradeResult { plies, openings })
}

/// Grade a whole game from its raw evals. `evals.positions.len()` must equal `game.moves.len()+1`.
/// Uses the bundled opening book. Pure and deterministic.
///
/// Contract notes:
/// - A position with no engine line is only tolerated when it is terminal (checkmate, stalemate,
///   or no mating material); its score is then synthesized and the game still grades. Any other
///   position without a line yields [`GradeError::MissingLine`].
/// - A mate-delivering move sees its terminal successor as `Mate(-1)` for the side to move (the
///   mated side), so the usual mover-perspective negation yields "the mover mates".
/// - An empty `initial_fen` means the standard start; an unparsable one is reported as
///   [`GradeError::IllegalMove`] at `ply` 0.
pub fn grade_game(
    game: &Game,
    evals: &GameEvals,
    context: &GradingContext,
    options: &GradeOptions,
    now_ms: i64,
) -> Result<GameAnalysis, GradeError> {
    grade_game_with(
        game,
        evals,
        context,
        options,
        &GradeTuning::default(),
        now_ms,
    )
}

/// [`grade_game`] with explicit classifier thresholds ([`GradeTuning`]). `GradeOptions` is built
/// by struct literal in the app, so the tuning travels as its own argument instead of a new field.
pub fn grade_game_with(
    game: &Game,
    evals: &GameEvals,
    context: &GradingContext,
    options: &GradeOptions,
    tuning: &GradeTuning,
    now_ms: i64,
) -> Result<GameAnalysis, GradeError> {
    grade_game_observed(game, evals, context, options, tuning, now_ms, |_| {})
}

/// Grade with the same pipeline as [`grade_game_with`], observing each played
/// move's classifier input in ply order. Parity audits need the history guards
/// and rating-conditioned values, which the displayed win probabilities omit.
pub fn grade_game_observed(
    game: &Game,
    evals: &GameEvals,
    context: &GradingContext,
    options: &GradeOptions,
    tuning: &GradeTuning,
    now_ms: i64,
    mut observe: impl FnMut(&grade::MoveFacts),
) -> Result<GameAnalysis, GradeError> {
    let want = game.moves.len() + 1;
    if evals.positions.len() != want {
        return Err(GradeError::LengthMismatch {
            got: evals.positions.len(),
            want,
        });
    }

    let book = book::OpeningBook::bundled();
    let start = start_position(game)?;
    let mut position = start.clone();
    let mut position_in_book = book.grades_as_book(&fen_of(&position));
    let first = side_to_move(&position);
    let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
    let derived_think = think_times(&clocks, first, &game.time_control);
    let clock_analytics = !game.time_control.is_correspondence();

    // Every position's score, in the side-to-move's point of view like every engine score.
    let mut scores: Vec<Score> = Vec::with_capacity(want);
    scores.push(
        position_score(&position, evals.positions.first())
            .ok_or(GradeError::MissingLine { ply: 0 })?,
    );

    let mut pending: Vec<PendingPly> = Vec::with_capacity(game.moves.len());
    let mut after_positions: Vec<Chess> = Vec::with_capacity(game.moves.len());
    let mut after_fens: Vec<String> = Vec::with_capacity(game.moves.len());
    let mut previous_loss = 0.0;
    let mut previous_position = None;
    let mut previous_capture: Option<shakmaty::Square> = None;

    for (index, record) in game.moves.iter().enumerate() {
        let ply = u16::try_from(index + 1).unwrap_or(u16::MAX);
        let before_eval = &evals.positions[index];
        let after_eval = &evals.positions[index + 1];
        let mover = position.turn();

        let ply_index = usize::from(ply);
        let illegal = || GradeError::IllegalMove {
            ply: ply_index,
            uci: record.uci.clone(),
        };
        let uci = UciMove::from_ascii(record.uci.as_bytes()).map_err(|_| illegal())?;
        let played = uci.to_move(&position).map_err(|_| illegal())?;
        let replies = position.legal_moves();
        let legal_moves = u32::try_from(replies.len()).unwrap_or(u32::MAX);
        let in_check = position.is_check();
        let other_king_reply = in_check
            && replies
                .iter()
                .any(|m| m.role() == Role::King && *m != played);
        let recapture = played.is_capture() && previous_capture == Some(played.to());
        let capture_gain = see::capture_gain(&position, played);
        previous_capture = played.is_capture().then(|| played.to());
        let after = position.clone().play(played).map_err(|_| illegal())?;

        let after_score = position_score(&after, Some(after_eval))
            .ok_or(GradeError::MissingLine { ply: ply_index })?;
        scores.push(after_score);

        let score_before = scores.get(index).copied().unwrap_or(Score::Cp(0));
        let score_after = after_score.negate();
        let mover_rating = match mover {
            shakmaty::Color::White => context.white_rating,
            shakmaty::Color::Black => context.black_rating,
        };
        // Display EP (Lichess curve): position values and turning-point swings keep this scale.
        let ep_before = winprob::expected_points(score_before);
        let ep_after = winprob::expected_points(score_after);
        let display_loss = classification_loss(
            before_eval,
            &record.uci,
            &winprob::expected_points,
            ep_before,
            ep_after,
        );
        // Classifier inputs and stored loss use the same rating-conditioned EP curve.
        // The latter also uses the played move's same-search score when available.
        let curve = |score: Score| tuning.expected_points(score, mover_rating);
        let class_before = curve(score_before);
        let class_after = curve(score_after);
        let loss = graded_loss(
            before_eval,
            &record.uci,
            &curve,
            class_before,
            class_after,
            grade::mate_change(score_before, score_after),
        );

        let fen_after = fen_of(&after);
        let after_in_book = book.grades_as_book(&fen_after);
        let in_book = position_in_book && after_in_book;
        position_in_book = after_in_book;

        let best_line = before_eval.best();
        let best_uci = best_line.map(|line| line.uci.clone());
        let best_pv = best_line.map(|line| line.pv.clone()).unwrap_or_default();
        let engine_choice = best_uci.as_deref() == Some(record.uci.as_str());
        let mate_change = grade::mate_change(score_before, score_after);
        // Kept for the saturated-tie record; ties are decided on raw scores (`ties_for_best`).
        let tie_refused = grade::tie_refused_with(score_before, score_after, tuning);
        let is_engine_best = engine_choice
            || (mate_change == grade::MateChange::None
                && ties_for_best(
                    before_eval,
                    &record.uci,
                    score_after,
                    after.is_checkmate(),
                    tuning,
                ));
        let ep_second_best = before_eval.lines.get(1).map(|line| curve(line.score));

        let forced_win_available = matches!(best_line.map(|line| line.score), Some(Score::Mate(m)) if m > 0)
            || class_before >= tuning.decisive_ep;
        let missed_forced_win =
            forced_win_available && !is_engine_best && class_after < tuning.missed_win_ep_after;

        let pv = pv_of_played(before_eval, &record.uci, after_eval);
        let (sacrificed_material, refuted_sacrifice, decoy) = sacrifice_facts(
            &position,
            previous_position.as_ref(),
            played,
            &pv,
            engine_choice,
        );

        // A tactic can take two turns to convert. Keep the original gift for one more
        // move only if both sides followed the engine's exchange and the same follow-up
        // is still best. Read the actual loss, never a carried gift, so this cannot chain.
        let mut opportunity = previous_loss;
        if previous_loss < tuning.miss_min_opponent_loss_ep
            && let [.., error, capture, reply] = pending.as_slice()
            && error.class_ep_loss >= tuning.miss_min_opponent_loss_ep
            && !error.in_book
            && capture.engine_choice
            && reply.engine_choice
            && reply.recapture
            && let [first, second, third, ..] = capture.best_pv.as_slice()
            && first == &capture.uci
            && second == &reply.uci
            && Some(third) == best_uci.as_ref()
        {
            opportunity = error.class_ep_loss;
        }

        // What the engine's own move would have been graded as, when it was not played (grading-4).
        let best_class = if engine_choice || in_book || legal_moves <= 1 {
            None
        } else {
            counterfactual_class(
                &position,
                before_eval,
                class_before,
                ep_second_best,
                previous_position.as_ref(),
                mover_rating,
                tuning,
            )
        };

        // In a lost position both lines can shed a piece. Only waive the extra
        // Mistake penalty when the saved best continuation shows at least the
        // same loss. Keep the actual cost for Miss and the ordinary loss bands.
        let mut material_lost = material::shed(&position, &refutation(&record.uci, after_eval));
        if !is_engine_best
            && class_before < tuning.shed_max_ep
            && loss <= tuning.inaccuracy_max_ep.min(tuning.miss_min_loss_ep) + grade::EDGE_EPS
            && let Some(lost) = material_lost
            && f64::from(lost) >= tuning.shed_min_material
            && best_pv.first() == best_uci.as_ref()
            && material::shed(&position, &best_pv).is_some_and(|cost| cost >= lost)
        {
            material_lost = Some(0);
        }

        pending.push(PendingPly {
            ply,
            color: map_color(mover),
            san: record.san.clone(),
            uci: record.uci.clone(),
            score_before,
            score_after,
            ep_before,
            ep_after,
            ep_loss: display_loss,
            class_ep_loss: loss,
            class_ep_before: class_before,
            class_ep_after: class_after,
            legal_moves,
            in_check,
            other_king_reply,
            king_move: played.role() == Role::King,
            only_safe_escape: is_engine_best && see::only_safe_escape(&position, played),
            in_book,
            is_engine_best,
            engine_choice,
            mate_change,
            tie_refused,
            ep_second_best,
            sacrificed_material,
            refuted_sacrifice,
            decoy,
            recapture,
            capture_gain,
            material_lost,
            same_search_score: before_eval
                .lines
                .iter()
                .find(|line| line.uci == record.uci)
                .map(|line| line.score),
            cp_lost: capped_cp(score_before) - capped_cp(score_after),
            best_class,
            opponent_prev_loss: opportunity,
            missed_forced_win,
            best_uci,
            best_pv,
            ep_if_best: best_line.map(|_| ep_before),
            mate_allowed: best_reply_mates(after_eval),
            think_ms: record
                .think_ms
                .or_else(|| derived_think.get(index).copied().flatten()),
            pressure: if clock_analytics {
                record
                    .clock_ms
                    .map(|clock| clock::pressure(clock, &game.time_control))
            } else {
                None
            },
        });

        previous_loss = loss;
        after_fens.push(fen_after);
        after_positions.push(after.clone());
        previous_position = Some(position);
        position = after;
    }

    confirm_losses(&mut pending, context, tuning);

    let total_plies = u16::try_from(pending.len()).unwrap_or(u16::MAX);
    let book_plies = book.book_plies(&after_fens);
    let middlegame = middlegame_start(book_plies, total_plies);
    let phase_starts = [middlegame, endgame_start(&after_positions, middlegame)];
    let turning_points = turning_point_plies(&pending);

    let mut plies = Vec::with_capacity(pending.len());
    for (index, ((item, root), after)) in pending
        .iter()
        .zip(&evals.positions)
        .zip(&after_positions)
        .enumerate()
    {
        let before = index
            .checked_sub(1)
            .map_or(&start, |previous| &after_positions[previous]);
        plies.push(build_ply_analysis(
            item,
            root,
            &evals.positions[index + 1],
            before,
            after,
            context,
            options,
            tuning,
            phase_starts,
            &turning_points,
            &mut observe,
        ));
    }

    // White-POV win percentages, one per position, for the Lichess volatility windows.
    let first_is_white = first == Color::White;
    let white_pov: Vec<f64> = scores
        .iter()
        .enumerate()
        .map(|(index, score)| {
            let white_to_move = (index % 2 == 0) == first_is_white;
            let win = winprob::win_percent(*score);
            if white_to_move { win } else { 100.0 - win }
        })
        .collect();

    let headline = options.accuracy_method;
    let alternative = match headline {
        AccuracyMethod::Lichess => AccuracyMethod::ChessComStyle,
        AccuracyMethod::ChessComStyle => AccuracyMethod::Lichess,
    };
    let accuracy = accuracy::accuracy_report(&plies, &white_pov, phase_starts, headline);
    let alt_accuracy = accuracy::accuracy_report(&plies, &white_pov, phase_starts, alternative);
    let (depth, status) = depth_and_status(evals);
    let search_ms = openply_core::evals_search_ms(&evals.positions);
    let ratings = rating::estimate_game_ratings(&plies, context.white_rating, context.black_rating);

    Ok(GameAnalysis {
        game_id: game.id.clone(),
        profile: evals.profile.clone(),
        grading: context.clone(),
        status,
        depth,
        search_ms,
        plies,
        accuracy,
        alt_accuracy,
        ratings,
        phase_starts,
        created_at: now_ms,
    })
}

#[allow(clippy::too_many_arguments)]
fn build_ply_analysis(
    item: &PendingPly,
    root: &PositionEval,
    after_eval: &PositionEval,
    before: &Chess,
    after: &Chess,
    context: &GradingContext,
    options: &GradeOptions,
    tuning: &GradeTuning,
    phase_starts: [Option<u16>; 2],
    turning_points: &[u16],
    mut observe: impl FnMut(&grade::MoveFacts),
) -> PlyAnalysis {
    // A lone pawn falling later in a quiet continuation is weak evidence that the move dropped
    // material. Keep the full window for bigger losses. As a loss without material it also gets
    // the wider Miss allowance (`miss_overshoot_max_ep`).
    let material_lost = if item.material_lost == Some(PAWN_VALUE)
        && item.class_ep_loss > tuning.mistake_max_ep + grade::EDGE_EPS
        && item.mate_change == grade::MateChange::None
        && let Some(reply) = after_eval.best()
        && reply.pv.first() == Some(&reply.uci)
        && material::quiet_reply_and_answer(after, &reply.pv)
    {
        Some(0)
    } else {
        item.material_lost
    };
    let facts = grade::MoveFacts {
        legal_moves: item.legal_moves,
        in_check: item.in_check,
        king_move: item.king_move,
        other_king_reply: item.other_king_reply,
        only_king_move: item.in_check && item.king_move && !item.other_king_reply,
        only_safe_escape: item.only_safe_escape,
        delivers_mate: after.is_checkmate(),
        in_book: item.in_book,
        is_engine_best: item.is_engine_best,
        engine_choice: item.engine_choice,
        mate_change: item.mate_change,
        tie_refused: item.tie_refused,
        ep_before: item.class_ep_before,
        ep_after: item.class_ep_after,
        ep_second_best: item.ep_second_best,
        sacrificed_material: item.sacrificed_material,
        refuted_sacrifice: item.refuted_sacrifice,
        recapture: item.recapture,
        capture_gain: item.capture_gain,
        decoy: item.decoy,
        opponent_prev_loss: item.opponent_prev_loss,
        missed_forced_win: item.missed_forced_win,
        search_loss: Some(item.class_ep_loss),
        material_lost,
        cp_lost: Some(item.cp_lost),
        rating: match item.color {
            Color::White => context.white_rating,
            Color::Black => context.black_rating,
        },
    };
    observe(&facts);
    let classification = grade::classify_with_root(&facts, tuning, root, &item.uci);
    let boundary =
        grade::boundary_with(&facts, &classification, tuning, options.boundary_margin_ep);
    let phase = accuracy::phase_of_ply(item.ply, phase_starts);
    let (blunder_cause, error_cause) = if error_cause::is_explained(classification.class) {
        let reply = after_eval.best();
        let line = cause::refutation(
            &item.uci,
            reply.map(|line| line.uci.as_str()),
            reply.map_or(&[], |line| line.pv.as_slice()),
        );
        let blunder_cause = (classification.class == MoveClass::Blunder)
            .then(|| cause::blunder_cause(before, &line, phase, item.mate_allowed));
        let error_cause = error_cause::error_cause(&error_cause::ErrorFacts {
            class: classification.class,
            before,
            played: &line,
            best: &error_cause::best_line(item.best_uci.as_deref(), &item.best_pv),
            phase,
            score_before: item.score_before,
            score_after: item.score_after,
            blunder_cause,
        });
        (blunder_cause, error_cause)
    } else {
        (None, None)
    };
    PlyAnalysis {
        ply: item.ply,
        color: item.color,
        san: item.san.clone(),
        uci: item.uci.clone(),
        phase,
        score_before: item.score_before,
        score_after: item.score_after,
        ep_before: item.ep_before,
        ep_after: item.ep_after,
        ep_loss: item.class_ep_loss,
        class: classification.class,
        overridden_band: classification.overridden_band,
        turning_point: turning_points.contains(&item.ply),
        best_uci: item.best_uci.clone(),
        best_pv: item.best_pv.clone(),
        ep_if_best: item.ep_if_best,
        think_ms: item.think_ms,
        pressure: item.pressure,
        motifs: Vec::new(),
        blunder_cause,
        error_cause,
        sacrificed_material: item.sacrificed_material,
        best_class: item.best_class,
        boundary,
        move_accuracy: accuracy::lichess_move_accuracy(
            winprob::win_percent(item.score_before),
            winprob::win_percent(item.score_after),
        ),
    }
}

/// Everything `grade_game` needs about one ply before it can classify it.
struct PendingPly {
    ply: u16,
    color: Color,
    san: String,
    uci: String,
    score_before: Score,
    score_after: Score,
    ep_before: f64,
    ep_after: f64,
    ep_loss: f64,
    /// The tuned, rating-conditioned loss that decides the class and is stored on `PlyAnalysis`.
    class_ep_loss: f64,
    /// Classification EP (the tuned curve), what `grade::classify` reads.
    class_ep_before: f64,
    class_ep_after: f64,
    legal_moves: u32,
    in_check: bool,
    king_move: bool,
    only_safe_escape: bool,
    other_king_reply: bool,
    in_book: bool,
    is_engine_best: bool,
    engine_choice: bool,
    mate_change: grade::MateChange,
    tie_refused: bool,
    ep_second_best: Option<f64>,
    sacrificed_material: u32,
    refuted_sacrifice: bool,
    decoy: bool,
    recapture: bool,
    capture_gain: i32,
    material_lost: Option<u32>,
    /// The played move's score in the search that ranked the moves, when it was among its lines.
    same_search_score: Option<Score>,
    /// Centipawns the move cost, see [`grade::MoveFacts::cp_lost`].
    cp_lost: f64,
    best_class: Option<MoveClass>,
    opponent_prev_loss: f64,
    missed_forced_win: bool,
    best_uci: Option<String>,
    best_pv: Vec<String>,
    ep_if_best: Option<f64>,
    mate_allowed: bool,
    think_ms: Option<u64>,
    pressure: Option<Pressure>,
}

/// The start position of the game (or the standard start when `initial_fen` is empty).
fn start_position(game: &Game) -> Result<Chess, GradeError> {
    if game.initial_fen.trim().is_empty() {
        return Ok(Chess::default());
    }
    let unparsable = || GradeError::IllegalMove {
        ply: 0,
        uci: game.initial_fen.clone(),
    };
    let fen = Fen::from_ascii(game.initial_fen.as_bytes()).map_err(|_| unparsable())?;
    Chess::from_setup(fen.into_setup(), CastlingMode::Standard).map_err(|_| unparsable())
}

/// Side to move, in the domain model's colour type.
fn side_to_move(position: &Chess) -> Color {
    map_color(position.turn())
}

fn map_color(color: shakmaty::Color) -> Color {
    if color.is_white() {
        Color::White
    } else {
        Color::Black
    }
}

/// FEN with the en passant square only where an en passant capture is legal, matching the opening
/// book's key convention.
fn fen_of(position: &Chess) -> String {
    Fen::from_position(position, EnPassantMode::Legal).to_string()
}

/// Stored EP loss for a given curve (rules `openply-grading-3`).
///
/// - Played move among the engine's lines: best line minus its line, both from the **same search**.
///   Comparing against a fresh search of the position after the move mixes two searches; that one is
///   a ply deeper, often scores the move equal or better, and the floored loss then read 0.
/// - Played move absent from the lines: the after-move search decides. (Until `-16` the loss of the
///   last stored line was a floor. Chess.com has none: graded on its own evaluations, the floor
///   alone holds the F1 of Good at 79 instead of 95.)
///
/// Lichess accuracy uses its own before/after win percentages.
fn classification_loss(
    before: &PositionEval,
    played: &str,
    curve: &dyn Fn(Score) -> f64,
    ep_before: f64,
    ep_after: f64,
) -> f64 {
    let after_search = grade::ep_loss(ep_before, ep_after);
    let Some(best) = before.lines.first() else {
        return after_search;
    };
    let ep_best = curve(best.score);
    before
        .lines
        .iter()
        .find(|line| line.uci == played)
        .map_or(after_search, |line| {
            grade::ep_loss(ep_best, curve(line.score))
        })
}

/// An engine score in centipawns that can be subtracted: forced mates and huge scores count as 1,500.
fn capped_cp(score: Score) -> f64 {
    const CAP: i32 = 1_500;
    f64::from(match score {
        Score::Cp(cp) => cp.clamp(-CAP, CAP),
        Score::Mate(mate) if mate > 0 => CAP,
        Score::Mate(_) => -CAP,
    })
}

/// How much the search before the opponent's move counts for the value of the position it led to.
/// On the development games 0.2 raises Inaccuracy and Mistake and lowers no class; from 0.3 on,
/// Blunder pays for it.
const EARLIER_SEARCH_WEIGHT: f64 = 0.2;

/// Measure each loss again from the neighbouring searches (rules `openply-grading-17`).
///
/// - After the reply: when the opponent answers with the engine's own choice, the position after it
///   is worth what the graded move was worth, and it was searched two plies later. The mean of both
///   measurements scatters less around the band edges than either. Any other reply changes the
///   value itself.
/// - Before the move: the opponent's previous move may be among the lines of the search that ranked
///   it, which then also scored the position the graded move started from.
///
/// A forced mate has its own rules, so there the first measurement stands. So does the opponent's
/// error that a Miss is judged by.
fn confirm_losses(pending: &mut [PendingPly], context: &GradingContext, tuning: &GradeTuning) {
    for index in 0..pending.len() {
        let (earlier, rest) = pending.split_at_mut(index);
        let Some((item, later)) = rest.split_first_mut() else {
            return;
        };
        if item.is_engine_best || item.mate_change != grade::MateChange::None {
            continue;
        }
        let rating = match item.color {
            Color::White => context.white_rating,
            Color::Black => context.black_rating,
        };
        if let Some(reply) = later.first()
            && reply.engine_choice
            && reply.mate_change == grade::MateChange::None
        {
            // The reply's score is the opponent's view of the position after it.
            let score = reply.score_after.negate();
            let loss = grade::ep_loss(item.class_ep_before, tuning.expected_points(score, rating));
            item.class_ep_loss = f64::midpoint(item.class_ep_loss, loss);
            let cp = capped_cp(item.score_before) - capped_cp(score);
            item.cp_lost = f64::midpoint(item.cp_lost, cp);
        }
        if let Some(previous) = earlier.last()
            && previous.mate_change == grade::MateChange::None
            && let Some(score @ Score::Cp(_)) = previous.same_search_score
        {
            let before = tuning.expected_points(score.negate(), rating);
            let shift = EARLIER_SEARCH_WEIGHT * (before - item.class_ep_before);
            item.class_ep_loss = (item.class_ep_loss + shift).max(0.0);
        }
    }
}

/// Beyond this disagreement the later search wins: it saw a refutation the root search did not.
const SEARCH_DISAGREEMENT_EP: f64 = 0.10;

/// The loss a move is graded on, and the one stored with it (rules `openply-grading-15`).
///
/// The search that ranked the moves scored the best and the played one side by side, so its
/// difference is steadier than comparing two searches of two positions
/// ([`classification_loss`]). Two cases still read the position after the move: a forced mate that
/// changed hands, and a later search that found the move more than
/// [`SEARCH_DISAGREEMENT_EP`] worse, so a grade never contradicts a drop the graph shows.
fn graded_loss(
    before: &PositionEval,
    played: &str,
    curve: &dyn Fn(Score) -> f64,
    ep_before: f64,
    ep_after: f64,
    mate_change: grade::MateChange,
) -> f64 {
    let after_search = grade::ep_loss(ep_before, ep_after);
    if matches!(
        mate_change,
        grade::MateChange::Created { .. } | grade::MateChange::Lost { .. }
    ) {
        return after_search;
    }
    let same_search = classification_loss(before, played, curve, ep_before, ep_after);
    if after_search - same_search > SEARCH_DISAGREEMENT_EP {
        after_search
    } else {
        same_search
    }
}

/// The played move followed by the engine's best play in the position it reached.
fn refutation(played: &str, after: &PositionEval) -> Vec<String> {
    let mut line = vec![played.to_string()];
    if let Some(best) = after.best() {
        line.extend(best.pv.iter().cloned());
    }
    line
}

/// The exchange available now prices an offer. The PV may decline it, recover it
/// through a later tactic, or stop in the middle of an unrelated exchange.
fn sacrifice_facts(
    position: &Chess,
    previous: Option<&Chess>,
    mv: shakmaty::Move,
    pv: &[String],
    engine_choice: bool,
) -> (u32, bool, bool) {
    let Some(offered) = sacrifice::offered_by(position, mv) else {
        return (0, false, false);
    };
    let decoy = matches!(offered.idea, sacrifice::Idea::Decoy { .. });
    let declined = sacrifice::decoy_refuted(&offered, pv);
    // A threat created by the opponent's last move can be deliberately ignored.
    // Leaving the same piece loose for successive turns earns no repeat credit.
    let repeated = offered.offer.square != mv.to()
        && previous.is_some_and(|prev| {
            see::exposure(prev, position.turn())
                .on(offered.offer.square)
                .is_some()
        });
    // When the opponent just created the threat, a quiet move can ignore
    // it deliberately even if the two searches disagree on first choice.
    // Without history we still need the engine's first choice.
    let can_ignore = previous.is_some()
        && offered.offer.square != mv.to()
        && !mv.is_capture()
        && !mv.is_promotion();
    let material = if (decoy && declined)
        || repeated
        || (offered.preexisting && !engine_choice && !can_ignore)
    {
        0
    } else {
        offered.material
    };
    (material, decoy && declined, decoy && !declined)
}

/// What the engine's first choice would have been graded as, had it been played (rules
/// `openply-grading-5`).
///
/// No new search is needed: the engine's line already gives the position's best-play score, so the
/// move is best by construction (loss 0, no mate transition), and its sacrifice signals, the second
/// line and the rating all come from the same before-position facts the played move was graded
/// from. Only a Brilliant alternative is reported.
fn counterfactual_class(
    position: &Chess,
    root: &PositionEval,
    ep_before: f64,
    ep_second_best: Option<f64>,
    previous: Option<&Chess>,
    rating: Option<u16>,
    tuning: &GradeTuning,
) -> Option<MoveClass> {
    let line = root.best()?;
    let uci = UciMove::from_ascii(line.uci.as_bytes()).ok()?;
    let mv = uci.to_move(position).ok()?;
    let (sacrificed_material, refuted_sacrifice, decoy) =
        sacrifice_facts(position, previous, mv, &line.pv, true);
    let replies = position.legal_moves();
    let other_king_reply =
        position.is_check() && replies.iter().any(|m| m.role() == Role::King && *m != mv);
    let facts = grade::MoveFacts {
        other_king_reply,
        only_king_move: position.is_check() && mv.role() == Role::King && !other_king_reply,
        only_safe_escape: false, // It only vetoes Great, which is not reported here.
        legal_moves: u32::try_from(replies.len()).unwrap_or(u32::MAX),
        in_check: position.is_check(),
        king_move: mv.role() == Role::King,
        delivers_mate: position.clone().play(mv).ok()?.is_checkmate(),
        in_book: false,
        is_engine_best: true,
        engine_choice: true,
        mate_change: grade::MateChange::None,
        tie_refused: false,
        refuted_sacrifice,
        recapture: false,
        capture_gain: see::capture_gain(position, mv),
        decoy,
        ep_before,
        ep_after: ep_before,
        search_loss: None,
        material_lost: None,
        cp_lost: None,
        ep_second_best,
        sacrificed_material,
        opponent_prev_loss: 0.0, // An engine choice cannot miss a gift.
        missed_forced_win: false,
        rating,
    };
    let class = grade::classify_with_root(&facts, tuning, root, &line.uci).class;
    matches!(class, MoveClass::Brilliant).then_some(class)
}

/// Whether a move the engine did not pick is as good as its choice (rules `openply-grading-16`).
///
/// Two moves a few centipawns apart are the same to an engine: another depth, or another engine,
/// swaps them. So a move ties when the same search scores it identically, when the search of the
/// position after it scores it at least as high as the first line, or when both searches put it
/// within a tenth of a pawn. The last two hold for centipawn scores only; a mate is never a near tie.
///
/// A move that gives checkmate is as good as any first line (rules `openply-grading-20`). A forced
/// mate that only the search after the move found is not a tie: Chess.com calls some of them Excellent.
pub fn ties_for_best(
    before: &PositionEval,
    played: &str,
    score_after: Score,
    gives_checkmate: bool,
    tuning: &GradeTuning,
) -> bool {
    if gives_checkmate || scored_identically(before, played) {
        return true;
    }
    let (Some(Score::Cp(best)), Score::Cp(after)) =
        (before.best().map(|line| line.score), score_after)
    else {
        return false;
    };
    let within = |cp: i32, slack: f64| slack >= 0.0 && f64::from(best) - f64::from(cp) <= slack;
    within(after, tuning.best_raw_tolerance_cp)
        || (within(after, tuning.best_tie_after_cp)
            && before.lines.iter().any(|line| {
                line.uci == played
                    && matches!(line.score, Score::Cp(cp) if within(cp, tuning.best_tie_root_cp))
            }))
}

/// The same search scores the move exactly like the first line (a transposition or an equal
/// alternative).
pub fn scored_identically(before: &PositionEval, played: &str) -> bool {
    let Some(best) = before.lines.first() else {
        return false;
    };
    before
        .lines
        .iter()
        .find(|line| line.uci == played)
        .is_some_and(|line| line.score == best.score)
}

/// Side-to-move score of a position: the board's own verdict when the game is over (checkmate,
/// stalemate), else the engine's best line, else the terminal fallback for dead positions.
///
/// A checkmate or stalemate is never read from its stored line. An engine or an imported eval can
/// record a mated position as `Mate(0)`, and `Mate(0).negate()` is still `Mate(0)`, which would grade
/// the mating move as walking into mate (rules `openply-grading-10`).
fn position_score(position: &Chess, eval: Option<&PositionEval>) -> Option<Score> {
    if position.is_checkmate() || position.is_stalemate() {
        return terminal_score(position);
    }
    match eval.and_then(|eval| eval.best()) {
        Some(line) => Some(line.score),
        None => terminal_score(position),
    }
}

/// Score for a position that has no engine line because the game is over, in the side-to-move's
/// point of view. `Mate(-1)` rather than `Mate(0)` for a checkmate on purpose: `Mate(0).negate()`
/// is still `Mate(0)`, which would read as "the winner is mated" once the POV flips.
fn terminal_score(position: &Chess) -> Option<Score> {
    if position.is_checkmate() {
        Some(Score::Mate(-1))
    } else if position.is_stalemate()
        || position.is_insufficient_material()
        || position.is_game_over()
    {
        Some(Score::Cp(0))
    } else {
        None
    }
}

/// The PV to check for a declined decoy: the line that starts with the played move when multi-PV
/// contains it, else the played move followed by the engine's best continuation in the new position.
fn pv_of_played(before: &PositionEval, played_uci: &str, after: &PositionEval) -> Vec<String> {
    if let Some(line) = before.lines.iter().find(|line| line.uci == played_uci) {
        if !line.pv.is_empty() {
            return line.pv.clone();
        }
        return vec![played_uci.to_string()];
    }
    let mut pv = vec![played_uci.to_string()];
    if let Some(best) = after.best() {
        pv.extend(best.pv.iter().cloned());
    }
    pv
}

fn material_value(role: Role) -> u32 {
    match role {
        Role::Pawn => PAWN_VALUE,
        Role::Knight => KNIGHT_VALUE,
        Role::Bishop => BISHOP_VALUE,
        Role::Rook => ROOK_VALUE,
        Role::Queen => QUEEN_VALUE,
        Role::King => 0,
    }
}

/// Combined non-pawn, non-king material of both sides, in pawn units. Pawns are left out: they
/// are what an endgame is usually about, and counting them (rules up to `openply-grading-9`) kept
/// a rook ending with eight pawns in the middlegame.
fn non_pawn_material(position: &Chess) -> u32 {
    let mut total = 0u32;
    for (_, piece) in position.board().iter() {
        if piece.role != Role::Pawn {
            total = total.saturating_add(material_value(piece.role));
        }
    }
    total
}

/// The opponent's best reply is a mate.
fn best_reply_mates(eval: &PositionEval) -> bool {
    matches!(eval.best().map(|line| line.score), Some(Score::Mate(m)) if m > 0)
}

/// First ply of the middlegame: the first non-book ply, clamped to `MIN..=MAX_OPENING_PLIES`, or
/// one ply after the maximum when the game never leaves the book. `None` when the game ended first.
fn middlegame_start(book_plies: u16, total_plies: u16) -> Option<u16> {
    let candidate = if book_plies >= total_plies {
        MAX_OPENING_PLIES.saturating_add(1)
    } else {
        book_plies
            .saturating_add(1)
            .clamp(MIN_OPENING_PLIES, MAX_OPENING_PLIES)
    };
    (candidate <= total_plies).then_some(candidate)
}

/// First ply of the endgame: combined non-pawn material at or below
/// [`ENDGAME_NON_PAWN_MATERIAL`], searched from the middlegame start onwards.
fn endgame_start(after_positions: &[Chess], middlegame_start: Option<u16>) -> Option<u16> {
    let from = middlegame_start.unwrap_or(MIN_OPENING_PLIES);
    after_positions
        .iter()
        .enumerate()
        .map(|(index, position)| (index as u16 + 1, position))
        .find(|(ply, position)| {
            *ply >= from && non_pawn_material(position) <= ENDGAME_NON_PAWN_MATERIAL
        })
        .map(|(ply, _)| ply)
}

/// Up to [`TURNING_POINT_LIMIT`] plies that cross an outcome band with a swing of at least
/// [`TURNING_POINT_MIN_SWING_EP`], largest swing first.
fn turning_point_plies(pending: &[PendingPly]) -> Vec<u16> {
    turning_point_plies_iter(pending.iter())
}

fn turning_point_plies_iter<'a>(pending: impl Iterator<Item = &'a PendingPly>) -> Vec<u16> {
    let mut candidates: Vec<(u16, f64)> = pending
        .filter(|item| grade::outcome_band(item.ep_before) != grade::outcome_band(item.ep_after))
        .map(|item| (item.ply, item.ep_loss))
        .filter(|(_, swing)| *swing >= TURNING_POINT_MIN_SWING_EP)
        .collect();
    candidates.sort_by(|left, right| {
        right
            .1
            .partial_cmp(&left.1)
            .unwrap_or(Ordering::Equal)
            .then(left.0.cmp(&right.0))
    });
    candidates.truncate(TURNING_POINT_LIMIT);
    candidates.into_iter().map(|(ply, _)| ply).collect()
}

/// Guaranteed depth and completeness: the minimum depth over positions that have an engine line,
/// `Complete` once that minimum reaches [`COMPLETE_DEPTH`].
fn depth_and_status(evals: &GameEvals) -> (u16, AnalysisStatus) {
    let mut depth: Option<u16> = None;
    for eval in &evals.positions {
        if eval.best().is_some() {
            depth = Some(depth.map_or(eval.depth, |current| current.min(eval.depth)));
        }
    }
    match depth {
        Some(depth) if depth >= COMPLETE_DEPTH => (depth, AnalysisStatus::Complete),
        Some(depth) => (depth, AnalysisStatus::Partial),
        None => (0, AnalysisStatus::Partial),
    }
}

#[derive(Debug, thiserror::Error, PartialEq)]
pub enum GradeError {
    #[error("evals cover {got} positions, game needs {want}")]
    LengthMismatch { got: usize, want: usize },
    #[error("position {ply} has no engine line")]
    MissingLine { ply: usize },
    #[error("illegal move {uci} at ply {ply}")]
    IllegalMove { ply: usize, uci: String },
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::{
        Backend, DelayKind, EngineProfile, GameId, GameResult, Line, MoveRecord, Platform, Player,
        Source, SpeedOrigin, TimeControl,
    };

    fn time_control() -> TimeControl {
        TimeControl {
            raw: "180+0".to_string(),
            initial_ms: 180_000,
            increment_ms: 0,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: Vec::new(),
            daily_seconds_per_move: None,
            speed: None,
            speed_origin: SpeedOrigin::Derived,
        }
    }

    fn game(moves: &[(&str, &str)]) -> Game {
        Game {
            id: GameId("pgn:test".to_string()),
            alternate_ids: Vec::new(),
            source: Source::Pgn,
            platform: Platform::Lichess,
            external_id: None,
            url: None,
            white: Player {
                name: "white".to_string(),
                rating: Some(1500),
                title: None,
            },
            black: Player {
                name: "black".to_string(),
                rating: Some(1500),
                title: None,
            },
            user_color: None,
            result: GameResult::Unknown,
            termination: None,
            time_control: time_control(),
            rated: Some(false),
            started_at: None,
            initial_fen: openply_core::START_FEN.to_string(),
            moves: moves
                .iter()
                .enumerate()
                .map(|(index, (san, uci))| MoveRecord {
                    ply: index as u16 + 1,
                    san: (*san).to_string(),
                    uci: (*uci).to_string(),
                    fen_after: String::new(),
                    clock_ms: None,
                    think_ms: None,
                })
                .collect(),
            opening: None,
            origin: None,
            pgn: String::new(),
            tags: Vec::new(),
            favourite: false,
            imported_at: 0,
            updated_at: 0,
        }
    }

    fn profile() -> EngineProfile {
        EngineProfile {
            id: "test".to_string(),
            version: "17.1".to_string(),
            weights_hash: "none".to_string(),
            backend: Backend::Desktop,
            threads: 1,
            hash_mb: 16,
            skill_limit: None,
            ep_curve_version: winprob::EP_CURVE_VERSION.to_string(),
            protocol_version: 2,
        }
    }

    fn line(uci: &str, cp: i32, pv: &[&str], depth: u16) -> Line {
        Line {
            uci: uci.to_string(),
            score: Score::Cp(cp),
            pv: pv.iter().map(|token| (*token).to_string()).collect(),
            depth,
            nodes: None,
        }
    }

    fn evals(game: &Game, positions: Vec<(u16, Vec<Line>)>) -> GameEvals {
        GameEvals {
            game_id: game.id.clone(),
            profile: profile(),
            positions: positions
                .into_iter()
                .map(|(depth, lines)| PositionEval {
                    fen: String::new(),
                    depth,
                    lines,
                    source: None,
                    search_ms: None,
                })
                .collect(),
        }
    }

    #[test]
    fn release_notes_cover_the_current_rules_and_only_newer_versions() {
        assert_eq!(
            GRADING_HISTORY.first().map(|entry| entry.1),
            Some(RULES_VERSION)
        );
        let notes = grading_notes_since(Some("openply-grading-12"));
        let versions = notes
            .iter()
            .map(|note| note.version.as_str())
            .collect::<Vec<_>>();
        assert_eq!(
            versions,
            [
                "openply-grading-20",
                "openply-grading-19",
                "openply-grading-18",
                "openply-grading-17",
                "openply-grading-16",
                "openply-grading-15",
                "openply-grading-14",
                "openply-grading-13"
            ]
        );
        assert!(
            notes
                .iter()
                .all(|note| !note.title.is_empty() && !note.highlights.is_empty())
        );

        let legacy = grading_notes_since(Some("legacy"));
        assert_eq!(legacy.len(), GRADING_HISTORY.len());
        assert_eq!(legacy[0].version, RULES_VERSION);
    }

    fn context() -> GradingContext {
        GradingContext {
            white_rating: Some(1500),
            black_rating: Some(1500),
            rules_version: RULES_VERSION.to_string(),
        }
    }

    fn options() -> GradeOptions {
        GradeOptions::default()
    }

    /// The class of White's `played` in a two-position game, from both grading paths.
    fn class_of(
        fen: &str,
        played: (&str, &str),
        best: (&str, Score),
        after: Option<Score>,
    ) -> MoveClass {
        let scored = |uci: &str, score: Score| Line {
            score,
            ..line(uci, 0, &[uci], 18)
        };
        let mut game = game(&[played]);
        game.initial_fen = fen.to_string();
        let saved = evals(
            &game,
            vec![
                (18, vec![scored(best.0, best.1)]),
                (
                    18,
                    after
                        .map(|score| scored("g8f8", score))
                        .into_iter()
                        .collect(),
                ),
            ],
        );
        let full = grade_game(&game, &saved, &context(), &options(), 0).unwrap();
        let positions: Vec<_> = saved.positions.into_iter().map(Some).collect();
        let partial = grade_available_plies(&game, &positions, &context(), &options(), 0).unwrap();
        assert_eq!(partial.plies[&1], full.plies[0]);
        full.plies[0].class
    }

    #[test]
    fn checkmate_is_best_whichever_mate_the_engine_listed() {
        let fen = "6k1/5ppp/8/8/8/8/8/RR4K1 w - - 0 1";
        let mate = ("Rb8#", "b1b8");
        assert_eq!(
            class_of(fen, mate, ("a1a8", Score::Mate(1)), None),
            MoveClass::Best
        );
        assert_eq!(
            class_of(fen, mate, ("a1a7", Score::Cp(900)), None),
            MoveClass::Best
        );
        // The same score after a move that does not end the game is a slower mate.
        assert_eq!(
            class_of(
                fen,
                ("Ra7", "a1a7"),
                ("a1a8", Score::Mate(1)),
                Some(Score::Mate(-1))
            ),
            MoveClass::Excellent
        );
    }

    /// The same evaluations, once with a knight lost along the reply and once without.
    #[test]
    fn the_reply_line_tells_a_blunder_from_a_mistake() {
        let grade = |san: &str, uci: &str, reply: &[&str]| {
            let mut game = game(&[(san, uci)]);
            game.initial_fen = "3qk3/8/4p3/3p4/8/2N5/8/3QK3 w - - 0 1".to_string();
            let evals = evals(
                &game,
                vec![
                    (
                        18,
                        vec![line("d1d2", 0, &["d1d2"], 18), line(uci, -300, &[uci], 18)],
                    ),
                    (18, vec![line(reply[0], 300, reply, 18)]),
                ],
            );
            let analysis = grade_game(&game, &evals, &context(), &options(), 0).unwrap();
            let ply = &analysis.plies[0];
            assert!(ply.ep_loss > grade::MISTAKE_MAX_EP);
            (ply.class, ply.overridden_band)
        };
        assert_eq!(
            grade("Nxd5", "c3d5", &["e6d5", "e1e2", "e8e7"]),
            (MoveClass::Blunder, None)
        );
        assert_eq!(
            grade("Kf1", "e1f1", &["d8f6", "f1g1", "f6c3", "d1d2", "c3e5"]),
            (MoveClass::Blunder, None),
            "the knight falls two plies later"
        );
        assert_eq!(
            grade("Kf1", "e1f1", &["d8f6", "f1g1", "e8e7"]),
            (MoveClass::Mistake, Some(MoveClass::Blunder))
        );
        // One quiet reply is enough to see that nothing hangs.
        assert_eq!(grade("Kf1", "e1f1", &["d8f6"]).0, MoveClass::Mistake);
    }

    #[test]
    fn a_late_pawn_loss_needs_a_forcing_continuation_for_blunder() {
        let mut game = game(&[("h3", "h2h3")]);
        game.initial_fen = "r7/4k3/8/8/8/8/P6P/6K1 w - - 0 1".into();
        let grade = |pv: &[&str]| {
            let saved = evals(
                &game,
                vec![
                    (18, vec![line("a2a3", 0, &["a2a3"], 18)]),
                    (18, vec![line(pv[0], 300, pv, 18)]),
                ],
            );
            let full = grade_game(&game, &saved, &context(), &options(), 0).unwrap();
            let positions: Vec<_> = saved.positions.into_iter().map(Some).collect();
            let partial =
                grade_available_plies(&game, &positions, &context(), &options(), 0).unwrap();
            assert_eq!(partial.plies[&1], full.plies[0]);
            (full.plies[0].class, full.plies[0].overridden_band)
        };
        assert_eq!(
            grade(&["e7f8", "g1f1", "a8a2", "f1e1"]),
            (MoveClass::Mistake, Some(MoveClass::Blunder))
        );
        let blunder = (MoveClass::Blunder, None);
        assert_eq!(grade(&["a8a2", "g1f1"]), blunder, "immediate capture");
        assert_eq!(
            grade(&["a8g8", "g1f1", "g8g3", "f1e1", "g3h3", "e1d2"]),
            blunder,
            "check first"
        );
    }

    #[test]
    fn a_late_pawn_loss_after_a_gift_is_a_miss() {
        // Black's king move gives something away and h3 gives back a little more than that.
        let mut game = game(&[("Ke7", "d7e7"), ("h3", "h2h3")]);
        game.initial_fen = "r7/3k4/8/8/8/8/P6P/6K1 b - - 0 1".into();
        let class = |pv: &[&str]| {
            let saved = evals(
                &game,
                vec![
                    (18, vec![line("d7d6", 0, &["d7d6"], 18)]),
                    (18, vec![line("a2a3", 200, &["a2a3"], 18)]),
                    (18, vec![line(pv[0], 150, pv, 18)]),
                ],
            );
            let graded = grade_game(&game, &saved, &context(), &options(), 0).unwrap();
            graded.plies[1].class
        };
        assert_eq!(class(&["e7f8", "g1f1", "a8a2", "f1e1"]), MoveClass::Miss);
        assert_eq!(class(&["a8a2", "g1f1"]), MoveClass::Blunder);
    }

    #[test]
    fn lost_position_compares_the_cost_of_the_two_saved_lines() {
        // Both 63.Ke2 and 63.h7 lose the d6 and h6 pawns, in opposite order.
        let mut game = game(&[("Ke2", "f1e2")]);
        game.initial_fen = "8/8/3P2kP/1p3p2/3r4/6P1/2pB4/5K2 w - - 1 63".into();
        let grade = |best: &[&str], reply: i32| {
            let saved = evals(
                &game,
                vec![
                    (14, vec![line("h6h7", -607, best, 14)]),
                    (
                        14,
                        vec![line("d4d6", reply, &["d4d6", "h6h7", "g6h7", "d2c1"], 14)],
                    ),
                ],
            );
            let mut context = context();
            context.white_rating = None;
            let analysis = grade_game(&game, &saved, &context, &options(), 0).unwrap();
            let ply = &analysis.plies[0];
            (ply.class, ply.overridden_band)
        };
        let best = ["h6h7", "g6h7", "f1e2", "h7g6", "d2f4", "d4d6", "f4d2"];
        assert_eq!(grade(&best, 680), (MoveClass::Excellent, None));
        let penalty = (MoveClass::Mistake, Some(MoveClass::Excellent));
        assert_eq!(grade(&best[..5], 680), penalty, "only one pawn lost so far");
        assert_eq!(grade(&best[..1], 680), penalty, "no reply");
        assert_eq!(grade(&[], 680), penalty, "no best continuation");
        // The pawns were lost anyway: the score hardly moves.
        assert_eq!(grade(&best[..5], 640), (MoveClass::Excellent, None));
    }

    #[test]
    fn an_engine_reply_measures_the_loss_a_second_time() {
        // 1.a3 loses 90 cp in the search after it. After 1...e5 the next search says how much is left.
        let grade = |reply: &str, later: i32| {
            let game = game(&[("a3", "a2a3"), ("e5", "e7e5")]);
            let evals = evals(
                &game,
                vec![
                    (18, vec![line("e2e4", 0, &["e2e4"], 18)]),
                    (18, vec![line(reply, 90, &[reply], 18)]),
                    (18, vec![line("e2e4", later, &["e2e4"], 18)]),
                ],
            );
            let analysis = grade_game(&game, &evals, &context(), &options(), 0).unwrap();
            analysis.plies[0].ep_loss
        };
        let first = grade("d7d5", -90);
        assert_eq!(grade("d7d5", 200), first, "another reply changes the value");
        assert!((grade("e7e5", -90) - first).abs() < 1e-12, "both agree");
        assert!((grade("e7e5", 0) - first / 2.0).abs() < 1e-12);
        assert!((grade("e7e5", 200) - first / 2.0).abs() < 1e-12, "no gain");
        assert!(grade("e7e5", -200) > first);
    }

    #[test]
    fn the_search_before_the_opponents_move_corrects_the_starting_value() {
        // White is level after 1.a3 in its own search, but the next one sees Black at +100.
        let grade = |ranked: &str| {
            let game = game(&[("a3", "a2a3"), ("a6", "a7a6")]);
            let evals = evals(
                &game,
                vec![
                    (
                        18,
                        vec![
                            line("e2e4", 20, &["e2e4"], 18),
                            line(ranked, 0, &[ranked], 18),
                        ],
                    ),
                    (18, vec![line("e7e5", 100, &["e7e5"], 18)]),
                    (18, vec![line("e2e4", 0, &["e2e4"], 18)]),
                ],
            );
            let analysis = grade_game(&game, &evals, &context(), &options(), 0).unwrap();
            analysis.plies[1].ep_loss
        };
        let alone = grade("d2d4");
        assert!((grade("a2a3") - 0.8 * alone).abs() < 1e-12);
    }

    #[test]
    fn a_transposition_back_into_the_opening_is_book_again() {
        // 1.Nc3 a6 leaves the main road and 5...Nf6 is the Najdorf after all.
        let sans = [
            "Nc3", "a6", "e4", "d6", "Nf3", "c5", "d4", "cxd4", "Nxd4", "Nf6", "Be2", "e5",
        ];
        let ucis = [
            "b1c3", "a7a6", "e2e4", "d7d6", "g1f3", "c7c5", "d2d4", "c5d4", "f3d4", "g8f6", "f1e2",
            "e7e5",
        ];
        let moves: Vec<_> = sans.into_iter().zip(ucis).collect();
        let game = game(&moves);
        let evals = evals(
            &game,
            ucis.iter()
                .chain(["d4b3"].iter())
                .map(|uci| (18, vec![line(uci, 0, &[uci], 18)]))
                .collect(),
        );
        let analysis = grade_game(&game, &evals, &context(), &options(), 0).unwrap();
        let classes: Vec<_> = analysis.plies.iter().map(|ply| ply.class).collect();
        assert_eq!(classes[0], MoveClass::Book);
        let left = classes.iter().position(|class| *class != MoveClass::Book);
        let left = left.expect("the detour is not theory");
        let back = left
            + classes[left..]
                .iter()
                .position(|c| *c == MoveClass::Book)
                .unwrap();
        assert!(
            classes[back..].iter().all(|c| *c == MoveClass::Book),
            "{classes:?}"
        );
        // The move that lands back in theory is graded on its merits: it was not played from there.
        let mut position = Chess::default();
        let in_book: Vec<bool> = ucis
            .iter()
            .map(|uci| {
                let uci = UciMove::from_ascii(uci.as_bytes()).unwrap();
                position.play_unchecked(uci.to_move(&position).unwrap());
                book::OpeningBook::bundled().grades_as_book(&fen_of(&position))
            })
            .collect();
        assert!(in_book[back - 1] && !in_book[back - 2], "{in_book:?}");
    }

    #[test]
    fn mating_sacrifices_need_two_distinct_raw_mate_lines_and_the_fastest_move() {
        #[derive(serde::Deserialize)]
        struct Fixture {
            rules_version: String,
            cases: Vec<Case>,
        }
        #[derive(serde::Deserialize)]
        struct Case {
            san: String,
            uci: String,
            rating: u16,
            before: PositionEval,
            after: PositionEval,
            expected: String,
            overridden_band: String,
        }
        let fixture: Fixture =
            serde_json::from_str(include_str!("../../../spec/grading/mating-sacrifices.json"))
                .unwrap();
        assert_eq!(fixture.rules_version, RULES_VERSION);
        assert_eq!(fixture.cases.len(), 2);
        for case in fixture.cases {
            let mut g = game(&[(&case.san, &case.uci)]);
            g.initial_fen = case.before.fen.clone();
            let mut ctx = context();
            ctx.black_rating = Some(case.rating);
            let replay = |root: PositionEval| {
                let mut stored = evals(&g, vec![]);
                stored.positions = vec![root, case.after.clone()];
                grade_game(&g, &stored, &ctx, &options(), 0)
                    .unwrap()
                    .plies
                    .remove(0)
            };
            let p = replay(case.before.clone());
            assert_eq!(p.class.id(), case.expected);
            assert_eq!(p.overridden_band.unwrap().id(), case.overridden_band);
            let mut changed = case.before.clone();
            if changed.lines[0].uci == case.uci {
                // 23...Rf1+ is mate in two. A large cp value has the same
                // EP as mate but cannot supply the evidence for this exception.
                changed.lines[1].score = Score::Cp(7000);
                assert_eq!(replay(changed.clone()).class, MoveClass::Best);
                changed.lines[1] = changed.lines[0].clone();
                assert_eq!(replay(changed.clone()).class, MoveClass::Best);
                changed.lines.truncate(1);
                assert_eq!(replay(changed).class, MoveClass::Best);
            } else {
                // 31...Rxf2 ties ...Rxg3+ for mate in two. Both are offers.
                assert_eq!(p.best_class, Some(MoveClass::Brilliant));
                changed.lines[1].score = Score::Mate(3);
                assert_ne!(replay(changed.clone()).class, MoveClass::Brilliant);
                changed.lines[1].score = Score::Cp(7000);
                assert_eq!(replay(changed).best_class, None);
            }
        }
    }

    fn one_move_analysis(
        fen: &str,
        san: &str,
        uci: &str,
        second_uci: &str,
        reply_uci: &str,
    ) -> GameAnalysis {
        let mut game = game(&[(san, uci)]);
        game.initial_fen = fen.to_string();
        let evals = evals(
            &game,
            vec![
                (
                    20,
                    vec![
                        line(uci, 100, &[uci], 20),
                        line(second_uci, -300, &[second_uci], 20),
                    ],
                ),
                (20, vec![line(reply_uci, -100, &[reply_uci], 20)]),
            ],
        );
        grade_game(&game, &evals, &context(), &options(), 0).expect("one-move position grades")
    }

    #[test]
    fn only_a_freshly_ignored_threat_earns_credit() {
        // The same position before Rh3. Either ...b5 just attacked the bishop,
        // or Black could already have played ...bxc4 instead of ...h6.
        for (fen, san, attack, material) in [
            ("k7/1p6/7p/8/2B5/8/8/4K2R b - - 0 1", "b5", "b7b5", 3),
            ("k7/7p/8/1p6/2B5/8/8/4K2R b - - 0 1", "h6", "h7h6", 0),
        ] {
            let mut g = game(&[(san, attack), ("Rh3", "h1h3")]);
            g.initial_fen = fen.into();
            let e = evals(
                &g,
                vec![
                    (20, vec![line(attack, 0, &[attack], 20)]),
                    (20, vec![line("h1h3", 0, &["h1h3", "a8b8"], 20)]),
                    (20, vec![line("a8b8", 0, &["a8b8"], 20)]),
                ],
            );
            let check = |saved: &GameEvals| {
                let analysis = grade_game(&g, saved, &context(), &options(), 0).unwrap();
                let ply = &analysis.plies[1];
                assert_eq!(ply.sacrificed_material, material);
                assert_eq!(ply.class == MoveClass::Brilliant, material > 0);
            };
            check(&e);
            let mut near = e;
            near.positions[1]
                .lines
                .insert(0, line("c4d5", 15, &["c4d5"], 20));
            check(&near);
            near.positions[2].lines[0].score = Score::Cp(300);
            let unsafe_move = grade_game(&g, &near, &context(), &options(), 0).unwrap();
            assert_ne!(unsafe_move.plies[1].class, MoveClass::Brilliant);
        }
    }

    #[test]
    fn a_sound_offer_is_independent_of_where_the_line_stops() {
        let p = start_position(&{
            let mut g = game(&[]);
            g.initial_fen = "6k1/8/3p4/4n3/8/8/8/4R1K1 w - - 0 1".into();
            g
        })
        .unwrap();
        let mv = "e1e5".parse::<UciMove>().unwrap().to_move(&p).unwrap();
        for pv in [vec!["e1e5"], vec!["e1e5", "g8f8"], vec!["e1e5", "d6e5"]] {
            let pv = pv.into_iter().map(String::from).collect::<Vec<_>>();
            assert_eq!(sacrifice_facts(&p, None, mv, &pv, true).0, 2);
        }
    }

    #[test]
    fn wrong_number_of_evaluations_is_a_length_error() {
        let game = game(&[("e4", "e2e4")]);
        let evals = evals(&game, vec![(20, vec![line("e2e4", 20, &["e2e4"], 20)])]);
        let error = grade_game(&game, &evals, &context(), &options(), 0).unwrap_err();
        assert_eq!(error, GradeError::LengthMismatch { got: 1, want: 2 });
    }

    #[test]
    fn an_illegal_move_is_reported_with_its_ply() {
        let game = game(&[("e4", "e2e4"), ("Ke2", "e1e2")]);
        let evals = evals(
            &game,
            vec![
                (20, vec![line("e2e4", 20, &["e2e4"], 20)]),
                (20, vec![line("e7e5", -20, &["e7e5"], 20)]),
                (20, vec![line("b8c6", 20, &["b8c6"], 20)]),
            ],
        );
        let error = grade_game(&game, &evals, &context(), &options(), 0).unwrap_err();
        assert_eq!(
            error,
            GradeError::IllegalMove {
                ply: 2,
                uci: "e1e2".to_string()
            }
        );
    }

    #[test]
    fn a_stored_mate_zero_line_on_the_final_position_does_not_turn_the_mate_into_a_blunder() {
        // Fool's mate. The engine's first choice before 2...Qh4# is another move scored as mate in
        // one, and the mated position carries a `Mate(0)` line as some eval sources store it.
        let game = game(&[
            ("f3", "f2f3"),
            ("e5", "e7e5"),
            ("g4", "g2g4"),
            ("Qh4#", "d8h4"),
        ]);
        let mate_line = |uci: &str, mate: i32| Line {
            uci: uci.to_string(),
            score: Score::Mate(mate),
            pv: vec![uci.to_string()],
            depth: 20,
            nodes: None,
        };
        let graded = |last: Vec<Line>| {
            let evals = evals(
                &game,
                vec![
                    (20, vec![line("e2e4", 30, &["e2e4"], 20)]),
                    (20, vec![line("e7e5", 60, &["e7e5"], 20)]),
                    (20, vec![line("e1f2", -200, &["e1f2"], 20)]),
                    (20, vec![mate_line("h7h6", 1)]),
                    (20, last),
                ],
            );
            grade_game(&game, &evals, &context(), &options(), 0).expect("graded")
        };
        let without = graded(Vec::new());
        let with_mate_zero = graded(vec![mate_line("", 0)]);
        assert_eq!(with_mate_zero.plies[3].score_after, Score::Mate(1));
        assert_eq!(with_mate_zero.plies[3].class, without.plies[3].class);
        assert_ne!(with_mate_zero.plies[3].class, MoveClass::Blunder);
        assert_eq!(with_mate_zero.plies[3].blunder_cause, None);
    }

    #[test]
    fn a_rook_ending_with_pawns_is_an_endgame() {
        // One rook and four pawns a side: 10 pawn units of non-pawn material, under the threshold.
        // Pawns are not counted (rules up to grading-9 counted them and never reached the endgame).
        let moves: Vec<(&str, &str)> = [
            "e1e2", "e8e7", "e2e1", "e7e8", "e1e2", "e8e7", "e2e1", "e7e8", "e1e2", "e8e7",
        ]
        .iter()
        .map(|uci| ("K", *uci))
        .collect();
        let mut game = game(&moves);
        game.initial_fen = "4k3/pppp4/5r2/8/8/5R2/PPPP4/4K3 w - - 0 1".to_string();
        let positions = (0..=moves.len())
            .map(|index| {
                let uci = moves.get(index).map_or("e1e2", |(_, uci)| *uci);
                (20, vec![line(uci, 0, &[uci], 20)])
            })
            .collect();
        let analysis =
            grade_game(&game, &evals(&game, positions), &context(), &options(), 0).expect("graded");
        assert_eq!(analysis.phase_starts, [Some(8), Some(8)]);
        assert_eq!(analysis.plies[9].phase, openply_core::Phase::Endgame);
    }

    #[test]
    fn a_missing_line_is_reported_with_its_ply() {
        let game = game(&[("e4", "e2e4")]);
        let evals = evals(&game, vec![(20, Vec::new()), (20, Vec::new())]);
        let error = grade_game(&game, &evals, &context(), &options(), 0).unwrap_err();
        assert_eq!(error, GradeError::MissingLine { ply: 0 });
    }

    #[test]
    fn a_single_move_grades_end_to_end() {
        let game = game(&[("e4", "e2e4")]);
        let evals = evals(
            &game,
            vec![
                (22, vec![line("e2e4", 30, &["e2e4", "e7e5"], 22)]),
                (22, vec![line("e7e5", -25, &["e7e5", "g1f3"], 22)]),
            ],
        );
        let analysis =
            grade_game(&game, &evals, &context(), &options(), 1_700_000_000_000).expect("graded");
        assert_eq!(analysis.plies.len(), 1);
        let ply = &analysis.plies[0];
        assert_eq!(ply.ply, 1);
        assert_eq!(ply.color, Color::White);
        // 1.e4 is a named book position, so Book outranks the band (spec 3.1 precedence).
        assert_eq!(ply.class, MoveClass::Book);
        assert_eq!(ply.overridden_band, Some(MoveClass::Best));
        assert_eq!(ply.best_uci.as_deref(), Some("e2e4"));
        assert!(ply.move_accuracy > 98.0, "{}", ply.move_accuracy);
        assert_eq!(analysis.status, AnalysisStatus::Complete);
        assert_eq!(analysis.depth, 22);
        assert_eq!(analysis.created_at, 1_700_000_000_000);
        assert_eq!(analysis.grading.rules_version, RULES_VERSION);
        assert!(analysis.plies[0].motifs.is_empty());
        assert!(analysis.ratings.white.is_some());
    }

    #[test]
    fn review_records_the_plain_band_under_the_book_override() {
        #[derive(serde::Deserialize)]
        struct Case {
            rating: u16,
            best_cp: i32,
            candidate_cp: i32,
            expected: MoveClass,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../../spec/grading/plain-bands.json")).unwrap();
        let game = game(&[("d4", "d2d4")]);
        for case in cases {
            let context = GradingContext {
                white_rating: Some(case.rating),
                ..context()
            };
            let evals = evals(
                &game,
                vec![
                    (
                        14,
                        vec![
                            line("e2e4", case.best_cp, &["e2e4"], 14),
                            line("d2d4", case.candidate_cp, &["d2d4"], 14),
                        ],
                    ),
                    (14, vec![line("d7d5", -case.candidate_cp, &["d7d5"], 14)]),
                ],
            );
            let analysis = grade_game(&game, &evals, &context, &options(), 0).unwrap();
            let ply = &analysis.plies[0];
            assert_eq!(ply.class, MoveClass::Book);
            assert_eq!(ply.overridden_band, Some(case.expected), "{ply:?}");
        }
    }

    #[test]
    fn b5_stores_the_same_rating_conditioned_loss_that_decides_its_class() {
        // chesscom:187357701396, ply 10 (5...b5), replayed from its stored depth-18 lines.
        let mut game = game(&[("b5", "b7b5")]);
        game.initial_fen =
            "r1bqkb1r/ppp1pppp/2n2n2/8/2pP4/2N1PN2/PP3PPP/R1BQKB1R b KQkq - 0 5".to_string();
        let evals = evals(
            &game,
            vec![
                (
                    18,
                    vec![
                        line("e7e5", -34, &["e7e5", "d4d5"], 18),
                        line("c8g4", -56, &["c8g4", "f1c4"], 18),
                        line("c8e6", -81, &["c8e6", "f1e2"], 18),
                    ],
                ),
                (
                    18,
                    vec![
                        line("c3b5", 220, &["c3b5", "a7a6", "b5c3"], 18),
                        line("d4d5", 63, &["d4d5", "c6b4"], 18),
                        line("b2b3", -12, &["b2b3", "e7e5"], 18),
                    ],
                ),
            ],
        );
        let context = GradingContext {
            white_rating: Some(669),
            black_rating: Some(674),
            rules_version: RULES_VERSION.to_string(),
        };
        let analysis = grade_game(&game, &evals, &context, &options(), 0).expect("b5 grades");
        let ply = &analysis.plies[0];
        assert_eq!(ply.class, MoveClass::Mistake);
        assert_eq!(ply.score_before, Score::Cp(-34));
        assert_eq!(ply.score_after, Score::Cp(-220));
        // The before/after fields remain the Lichess display curve (0.469 -> 0.308), but the loss
        // beside the label is the classification curve's 0.16725, not that curve's 0.16086. (With
        // the curve and slope of grading-6 to -14 it was 0.09892, an Inaccuracy.)
        assert!((ply.ep_before - 0.468_743_132_675_129).abs() < 1e-12);
        assert!((ply.ep_after - 0.307_878_221_623_184_73).abs() < 1e-12);
        assert!((ply.ep_loss - 0.167_249_462_658_126_74).abs() < 1e-12);
        assert!(ply.ep_loss > grade::INACCURACY_MAX_EP);
        assert!(ply.ep_loss <= grade::MISTAKE_MAX_EP);

        // This is the rating term's effect, not a different band interpretation: without it the
        // same engine scores lose 0.40164 EP, a Blunder (a Miss before grading-9).
        let without_rating = GradeTuning {
            curve: crate::EpCurve {
                rating_scale_per_100: 0.0,
                ..crate::EpCurve::default()
            },
            ..GradeTuning::default()
        };
        let alternate = grade_game_with(&game, &evals, &context, &options(), &without_rating, 0)
            .expect("b5 grades without rating conditioning");
        assert_eq!(alternate.plies[0].class, MoveClass::Blunder);
    }

    #[test]
    fn a_critical_king_move_with_another_legal_escape_can_be_great() {
        let analysis = one_move_analysis(
            "k3r3/8/8/8/8/8/8/4K3 w - - 0 1",
            "Kd1",
            "e1d1",
            "e1f1",
            "a8b7",
        );
        assert_eq!(analysis.plies[0].class, MoveClass::Great);
    }

    #[test]
    fn a_single_king_escape_among_several_blocks_stays_best() {
        // obf-heldout-064 ply 60. Kc8 is the sole king move alongside four blocks.
        let analysis = one_move_analysis(
            "3k4/pp5R/2p2r2/2n2PpB/8/2P1r3/P1P5/2KR4 b - - 9 30",
            "Kc8",
            "d8c8",
            "c5d3",
            "h7h8",
        );
        assert_eq!(analysis.plies[0].class, MoveClass::Best);
    }

    #[test]
    fn a_sole_king_escape_is_best_even_when_it_alone_saves_the_game() {
        // Re1 is legal too and loses the rook, but Kg2 is the king's only square. None of the 228
        // such moves in the public games is labelled Great (docs/grading-17.md).
        let analysis = one_move_analysis(
            "8/7k/8/4R3/8/8/5P1P/3q2K1 w - - 0 1",
            "Kg2",
            "g1g2",
            "e5e1",
            "d1d5",
        );
        assert_eq!(analysis.plies[0].class, MoveClass::Best);
    }

    #[test]
    fn a_king_step_with_a_second_square_and_few_replies_can_be_great() {
        // The same check without the h2 pawn: Kg2 and Kh2 are both legal.
        let analysis = one_move_analysis(
            "8/7k/8/4R3/8/8/5P2/3q2K1 w - - 0 1",
            "Kg2",
            "g1g2",
            "e5e1",
            "d1d5",
        );
        assert_eq!(analysis.plies[0].class, MoveClass::Great);
    }

    /// Grading 17 and the recorded causes read the same second pass over the game: one needs the
    /// position after each move, the other the position before it and the reply. Both must survive
    /// a regrade of an archive written under the old rules.
    #[test]
    fn a_stale_archive_gains_the_new_grades_and_the_blunder_cause_together() {
        use openply_core::BlunderCause;
        use openply_core::archive::Archive;

        const BLUNDER: usize = 5;
        const CRITICAL_REPLY: usize = 10;
        const MATE: usize = 18;
        let moves = [
            ("e4", "e2e4"),
            ("e5", "e7e5"),
            ("d4", "d2d4"),
            ("Nc6", "b8c6"),
            ("d5", "d4d5"),
            ("Nd4", "c6d4"),
            ("c3", "c2c3"),
            ("Nf6", "g8f6"),
            ("cxd4", "c3d4"),
            ("Bb4+", "f8b4"),
            ("Nc3", "b1c3"),
            ("h6", "h7h6"),
            ("d6", "d5d6"),
            ("Nh7", "f6h7"),
            ("Qh5", "d1h5"),
            ("a6", "a7a6"),
            ("Bc4", "f1c4"),
            ("a5", "a6a5"),
            ("Qxf7#", "h5f7"),
        ];
        let game = game(&moves);
        // Every move is the engine's own choice unless replaced below. Scores are side to move.
        let mut positions: Vec<(u16, Vec<Line>)> = moves
            .iter()
            .enumerate()
            .map(|(index, &(_, uci))| {
                let white = match index {
                    0..=5 => 0,
                    6..=9 => 400,
                    _ => 150,
                };
                let cp = if index % 2 == 0 { white } else { -white };
                (20, vec![line(uci, cp, &[uci], 20)])
            })
            .collect();
        positions.push((0, Vec::new()));
        // 3...Nd4 runs into 4. c3 and the knight has no safe square.
        positions[BLUNDER].1 = vec![line("g8f6", 0, &["g8f6"], 20)];
        positions[BLUNDER + 1].1 = vec![line("c2c3", 400, &["c2c3", "g8f6", "c3d4", "f8b4"], 20)];
        // Five legal replies to the check, Ke2 among them, and only one of them is good.
        positions[CRITICAL_REPLY].1 = vec![
            line("b1c3", 150, &["b1c3"], 20),
            line("c1d2", -300, &["c1d2"], 20),
        ];
        positions[MATE].1 = vec![
            Line {
                score: Score::Mate(1),
                ..line("h5f7", 0, &["h5f7"], 20)
            },
            line("c4f7", 100, &["c4f7"], 20),
        ];
        let evals = evals(&game, positions);

        let mut facts = Vec::new();
        let graded = grade_game_observed(
            &game,
            &evals,
            &context(),
            &options(),
            &GradeTuning::default(),
            0,
            |seen| facts.push((seen.other_king_reply, seen.delivers_mate)),
        )
        .expect("graded");
        // Each fact belongs to its own ply.
        let marked = |pick: fn(&(bool, bool)) -> bool| {
            (0..facts.len())
                .filter(|index| pick(&facts[*index]))
                .collect::<Vec<_>>()
        };
        assert_eq!(marked(|fact| fact.0), [CRITICAL_REPLY]);
        assert_eq!(marked(|fact| fact.1), [MATE]);

        let check = |analysis: &GameAnalysis| {
            assert_eq!(analysis.grading.rules_version, RULES_VERSION);
            assert_eq!(analysis.plies[BLUNDER].class, MoveClass::Blunder);
            assert_eq!(analysis.plies[CRITICAL_REPLY].class, MoveClass::Great);
            assert_eq!(analysis.plies[MATE].class, MoveClass::Best);
            let causes: Vec<_> = analysis
                .plies
                .iter()
                .filter_map(|ply| Some((ply.ply, ply.blunder_cause?)))
                .collect();
            assert_eq!(causes, [(6, BlunderCause::TrappedPiece)]);
        };
        check(&graded);

        // What an older build left behind: no Great for the reply and no named cause.
        let mut stale = graded;
        stale.grading.rules_version = "openply-grading-16".to_string();
        stale.plies[CRITICAL_REPLY].class = MoveClass::Best;
        stale.plies[BLUNDER].blunder_cause = Some(BlunderCause::Other);
        let archive = Archive::open_in_memory().unwrap();
        archive.upsert_game(&game).unwrap();
        archive.put_evals_and_analysis(&evals, &stale).unwrap();

        // Reading the cause again changes no grade and does not pass for a regrade.
        let mut read = archive.get_analysis(&game.id, None).unwrap().unwrap();
        assert!(cause::refresh_blunder_causes(&game, &mut read));
        assert_eq!(
            read.plies[BLUNDER].blunder_cause,
            Some(BlunderCause::TrappedPiece)
        );
        assert_eq!(read.plies[CRITICAL_REPLY].class, MoveClass::Best);
        let waiting = archive.list_stale_analyses(RULES_VERSION).unwrap();
        assert_eq!(waiting.len(), 1);
        assert!(waiting[0].has_evals);

        let stored = archive.get_evals(&game.id, None).unwrap().unwrap();
        let regraded = grade_game(&game, &stored, &context(), &options(), 1).expect("regraded");
        archive.put_analysis(&regraded).unwrap();
        let mut kept = archive.get_analysis(&game.id, None).unwrap().unwrap();
        check(&kept);
        assert!(
            !cause::refresh_blunder_causes(&game, &mut kept),
            "the stored cause is already the named one"
        );
        assert!(
            archive
                .list_stale_analyses(RULES_VERSION)
                .unwrap()
                .is_empty()
        );
    }

    /// Reviews stored before the field existed are explained when they are read, once.
    #[test]
    fn stored_errors_of_every_class_are_explained_from_their_lines() {
        use openply_core::{BlunderCause, ErrorCause, MissedChance, PositionalCause};

        let game = game(&[
            ("e4", "e2e4"),
            ("e5", "e7e5"),
            ("Ke2", "e1e2"),
            ("d6", "d7d6"),
            ("Nf3", "g1f3"),
            ("f5", "f7f5"),
            ("a3", "a2a3"),
        ]);
        let lines = [
            (20, "e2e4 e7e5"),
            (-20, "e7e5 g1f3"),
            (20, "g1f3 b8c6 f1c4"),
            (130, "g8f6 b1c3 f8c5"),
            (-130, "b1c3 g8f6 g1f3"),
            (-130, "g8f6 b1c3 c7c6"),
            (-130, "b1c3 f5f4 d2d3"),
        ];
        let mut positions: Vec<(u16, Vec<Line>)> = lines
            .iter()
            .map(|(cp, pv)| {
                let pv: Vec<&str> = pv.split(' ').collect();
                (20, vec![line(pv[0], *cp, &pv, 20)])
            })
            .collect();
        positions.push((20, vec![line("f5e4", 130, &["f5e4"], 20)]));
        let evals = evals(&game, positions);
        let graded = grade_game(&game, &evals, &context(), &options(), 0).expect("graded");
        for ply in &graded.plies {
            assert_eq!(
                ply.error_cause.is_some(),
                error_cause::is_explained(ply.class)
            );
            assert_eq!(ply.blunder_cause.is_some(), ply.class == MoveClass::Blunder);
        }

        let mut old = graded.clone();
        for ply in &mut old.plies {
            ply.class = MoveClass::Best;
            ply.blunder_cause = None;
            ply.error_cause = None;
        }
        old.plies[2].class = MoveClass::Mistake;
        old.plies[4].class = MoveClass::Miss;
        old.plies[4].score_before = Score::Mate(3);
        old.plies[5].class = MoveClass::Blunder;
        old.plies[5].blunder_cause = Some(BlunderCause::LostPawn);
        old.plies[6].class = MoveClass::Mistake;
        // As an older build wrote it: no such field at all.
        let json = serde_json::to_value(&old).unwrap();
        assert!(json["plies"][2].get("error_cause").is_none());
        let mut read: GameAnalysis = serde_json::from_value(json.clone()).unwrap();

        assert!(error_cause::refresh_error_causes(&game, &mut read));
        let causes: Vec<_> = read.plies.iter().map(|ply| ply.error_cause).collect();
        assert_eq!(
            causes,
            [
                None,
                None,
                Some(ErrorCause::Positional(PositionalCause::LostCastling)),
                None,
                Some(ErrorCause::Missed(MissedChance::MissedMate)),
                Some(ErrorCause::Lost(BlunderCause::LostPawn)),
                Some(ErrorCause::Lost(BlunderCause::Other)),
            ]
        );
        for (now, then) in read.plies.iter().zip(&old.plies) {
            assert_eq!((now.class, now.ep_loss), (then.class, then.ep_loss));
            assert_eq!(now.blunder_cause, then.blunder_cause);
        }
        assert!(
            !error_cause::refresh_error_causes(&game, &mut read),
            "an explained analysis is not read again, its `Other` included"
        );

        // A cause only a newer build knows does not make the analysis unreadable.
        let mut newer = json;
        newer["plies"][2]["error_cause"] = "zugzwang".into();
        let mut read: GameAnalysis = serde_json::from_value(newer).unwrap();
        assert_eq!(read.plies[2].error_cause, None);
        assert!(error_cause::refresh_error_causes(&game, &mut read));
    }

    #[test]
    fn an_obvious_free_piece_capture_is_best_not_great() {
        let analysis = one_move_analysis(
            "k7/8/8/3q4/2P5/8/8/4K3 w - - 0 1",
            "cxd5",
            "c4d5",
            "e1d1",
            "a8b7",
        );
        assert_eq!(analysis.plies[0].class, MoveClass::Best);
    }

    #[test]
    fn checkmate_scores_the_winner_as_winning() {
        // Fool's mate: 1.f3 e5 2.g4 Qh4#. Only the last position is terminal.
        let game = game(&[
            ("f3", "f2f3"),
            ("e5", "e7e5"),
            ("g4", "g2g4"),
            ("Qh4#", "d8h4"),
        ]);
        let evals = evals(
            &game,
            vec![
                (20, vec![line("e2e4", 20, &["e2e4"], 20)]),
                (20, vec![line("e7e5", -30, &["e7e5"], 20)]),
                (20, vec![line("g2g4", -400, &["g2g4"], 20)]),
                (20, vec![line("d8h4", 0, &["d8h4"], 20)]),
                (0, Vec::new()),
            ],
        );
        let analysis = grade_game(&game, &evals, &context(), &options(), 0).expect("graded");
        let last = analysis.plies.last().expect("four plies");
        assert_eq!(last.score_after, Score::Mate(1), "the mover mates");
        assert!(last.ep_after > 0.9);
        assert_eq!(last.class, MoveClass::Best);
        // Black never lost expected points, so its accuracy is perfect.
        assert_eq!(analysis.accuracy.black.overall, Some(100.0));
        assert!(analysis.accuracy.white.overall.unwrap() <= 100.0);
    }

    #[test]
    fn a_short_game_is_all_opening() {
        let game = game(&[
            ("e4", "e2e4"),
            ("c5", "c7c5"),
            ("a3", "a2a3"),
            ("h6", "h7h6"),
        ]);
        let evals = evals(
            &game,
            vec![
                (20, vec![line("e2e4", 20, &["e2e4"], 20)]),
                (20, vec![line("c7c5", -20, &["c7c5"], 20)]),
                (20, vec![line("g1f3", 20, &["g1f3"], 20)]),
                (20, vec![line("d7d6", -20, &["d7d6"], 20)]),
                (20, vec![line("g8f6", 20, &["g8f6"], 20)]),
            ],
        );
        let analysis = grade_game(&game, &evals, &context(), &options(), 0).expect("graded");
        // 1.e4 and 1...c5 are book; 2.a3 deviates, and the opening runs to at least ply 8.
        assert_eq!(
            analysis.phase_starts[0], None,
            "a four-ply game is all opening"
        );
        assert!(
            analysis
                .plies
                .iter()
                .all(|ply| ply.phase == openply_core::Phase::Opening)
        );
    }

    #[test]
    fn options_carry_both_accuracies() {
        let game = game(&[("e4", "e2e4")]);
        let evals = evals(
            &game,
            vec![
                (22, vec![line("e2e4", 30, &["e2e4"], 22)]),
                (22, vec![line("e7e5", -25, &["e7e5"], 22)]),
            ],
        );
        let options = GradeOptions {
            accuracy_method: AccuracyMethod::ChessComStyle,
            turning_points: true,
            ..GradeOptions::default()
        };
        let analysis = grade_game(&game, &evals, &context(), &options, 0).expect("graded");
        assert_eq!(analysis.accuracy.method, AccuracyMethod::ChessComStyle);
        assert_eq!(analysis.alt_accuracy.method, AccuracyMethod::Lichess);
        assert!(analysis.accuracy.white.overall.is_some());
    }

    #[test]
    fn an_unparsable_initial_fen_is_reported_at_ply_zero() {
        let mut game = game(&[("e4", "e2e4")]);
        game.initial_fen = "not a fen".to_string();
        let evals = evals(
            &game,
            vec![
                (20, vec![line("e2e4", 20, &["e2e4"], 20)]),
                (20, vec![line("e7e5", -20, &["e7e5"], 20)]),
            ],
        );
        let error = grade_game(&game, &evals, &context(), &options(), 0).unwrap_err();
        assert_eq!(
            error,
            GradeError::IllegalMove {
                ply: 0,
                uci: "not a fen".to_string()
            }
        );
    }

    #[test]
    fn middlegame_start_is_clamped() {
        assert_eq!(middlegame_start(0, 40), Some(8));
        assert_eq!(middlegame_start(3, 40), Some(8));
        assert_eq!(middlegame_start(12, 40), Some(13));
        assert_eq!(middlegame_start(30, 40), Some(20));
        assert_eq!(middlegame_start(40, 40), Some(21));
        assert_eq!(middlegame_start(40, 10), None);
    }

    #[test]
    fn turning_points_need_a_band_crossing_and_a_real_swing() {
        let mut items = Vec::new();
        for (ply, before, after) in [(1u16, 0.6, 0.59), (2, 0.55, 0.30), (3, 0.50, 0.49)] {
            items.push(PendingPly {
                ply,
                color: Color::White,
                san: String::new(),
                uci: String::new(),
                score_before: Score::Cp(0),
                score_after: Score::Cp(0),
                ep_before: before,
                ep_after: after,
                ep_loss: before - after,
                class_ep_loss: before - after,
                class_ep_before: before,
                class_ep_after: after,
                legal_moves: 20,
                in_check: false,
                king_move: false,
                only_safe_escape: false,
                other_king_reply: false,
                in_book: false,
                is_engine_best: false,
                engine_choice: false,
                mate_change: grade::MateChange::None,
                tie_refused: false,
                ep_second_best: None,
                sacrificed_material: 0,
                refuted_sacrifice: false,
                decoy: false,
                recapture: false,
                capture_gain: 0,
                material_lost: None,
                same_search_score: None,
                cp_lost: 0.0,
                best_class: None,
                opponent_prev_loss: 0.0,
                missed_forced_win: false,
                best_uci: None,
                best_pv: Vec::new(),
                ep_if_best: None,
                mate_allowed: false,
                think_ms: None,
                pressure: None,
            });
        }
        assert_eq!(turning_point_plies(&items), vec![2]);
    }

    #[test]
    fn grade_available_plies_matches_grade_game_100_percent_when_all_positions_are_present() {
        let moves = [
            ("e4", "e2e4"),
            ("e5", "e7e5"),
            ("d4", "d2d4"),
            ("Nc6", "b8c6"),
            ("d5", "d4d5"),
            ("Nd4", "c6d4"),
            ("c3", "c2c3"),
            ("Nf6", "g8f6"),
            ("cxd4", "c3d4"),
            ("Bb4+", "f8b4"),
            ("Nc3", "b1c3"),
            ("h6", "h7h6"),
            ("d6", "d5d6"),
            ("Nh7", "f6h7"),
            ("Qh5", "d1h5"),
            ("a6", "a7a6"),
            ("Bc4", "f1c4"),
            ("a5", "a6a5"),
            ("Qxf7#", "h5f7"),
        ];
        let mut g = game(&moves);
        for (idx, mv) in g.moves.iter_mut().enumerate() {
            mv.clock_ms = Some(180_000 - (idx as u64) * 3_000);
        }
        let mut positions: Vec<(u16, Vec<Line>)> = moves
            .iter()
            .enumerate()
            .map(|(index, &(_, uci))| {
                let white = match index {
                    0..=5 => 0,
                    6..=9 => 400,
                    _ => 150,
                };
                let cp = if index % 2 == 0 { white } else { -white };
                (20, vec![line(uci, cp, &[uci], 20)])
            })
            .collect();
        positions.push((0, Vec::new()));
        positions[5].1 = vec![line("g8f6", 0, &["g8f6"], 20)];
        positions[6].1 = vec![line("c2c3", 400, &["c2c3", "g8f6", "c3d4", "f8b4"], 20)];
        positions[10].1 = vec![
            line("b1c3", 150, &["b1c3"], 20),
            line("c1d2", -300, &["c1d2"], 20),
        ];
        positions[18].1 = vec![
            Line {
                score: Score::Mate(1),
                ..line("h5f7", 0, &["h5f7"], 20)
            },
            line("c4f7", 100, &["c4f7"], 20),
        ];

        let full_evals = evals(&g, positions);
        let full = grade_game(&g, &full_evals, &context(), &options(), 42).unwrap();

        let sparse: Vec<Option<PositionEval>> =
            full_evals.positions.iter().cloned().map(Some).collect();
        let partial = grade_available_plies(&g, &sparse, &context(), &options(), 42).unwrap();

        assert_eq!(partial.openings.len(), g.moves.len() + 1);
        assert_eq!(partial.openings, detect_openings(&g).unwrap());
        assert_eq!(partial.plies.len(), full.plies.len());
        for expected in &full.plies {
            let actual = partial
                .plies
                .get(&expected.ply)
                .unwrap_or_else(|| panic!("missing ply {}", expected.ply));
            assert_eq!(actual, expected, "mismatch at ply {}", expected.ply);
        }
    }

    #[test]
    fn grade_available_plies_handles_sparse_holes_and_opening_book_cleanly() {
        let moves = [
            ("e4", "e2e4"),
            ("e5", "e7e5"),
            ("Nf3", "g1f3"),
            ("Nc6", "b8c6"),
            ("Bb5", "f1b5"),
            ("a6", "a7a6"),
        ];
        let g = game(&moves);
        let mut positions: Vec<Option<PositionEval>> = vec![
            Some(PositionEval {
                fen: String::new(),
                depth: 20,
                lines: vec![line("e2e4", 20, &["e2e4"], 20)],
                source: None,
                search_ms: None,
            }),
            Some(PositionEval {
                fen: String::new(),
                depth: 20,
                lines: vec![line("e7e5", -20, &["e7e5"], 20)],
                source: None,
                search_ms: None,
            }),
            // Hole at index 2 (non-terminal empty lines -> skip plies 2 and 3)
            Some(PositionEval {
                fen: String::new(),
                depth: 0,
                lines: Vec::new(),
                source: None,
                search_ms: None,
            }),
            // Hole at index 3 (None -> skip plies 3 and 4)
            None,
            Some(PositionEval {
                fen: String::new(),
                depth: 20,
                lines: vec![line("f1b5", 30, &["f1b5"], 20)],
                source: None,
                search_ms: None,
            }),
            Some(PositionEval {
                fen: String::new(),
                depth: 20,
                lines: vec![line("a7a6", -30, &["a7a6"], 20)],
                source: None,
                search_ms: None,
            }),
            Some(PositionEval {
                fen: String::new(),
                depth: 20,
                lines: vec![line("b5a4", 35, &["b5a4"], 20)],
                source: None,
                search_ms: None,
            }),
        ];

        let partial = grade_available_plies(&g, &positions, &context(), &options(), 0).unwrap();
        let graded_plies: Vec<u16> = partial.plies.keys().copied().collect();
        assert_eq!(graded_plies, vec![1, 5, 6]);
        assert_eq!(partial.plies[&1].class, MoveClass::Book);
        assert_eq!(partial.plies[&5].class, MoveClass::Book);
        assert_eq!(partial.plies[&6].class, MoveClass::Book);
        assert_eq!(
            partial.openings[6].as_ref().map(|o| o.name.as_str()),
            Some("Ruy Lopez: Morphy Defense")
        );

        // Verify cross-gap Miss carry does not fire across a missing prior ply.
        // Ply 1 blunders (+400 cp loss), ply 2 is missing (index 2 = None), ply 3 has a small loss.
        positions[0].as_mut().unwrap().lines = vec![line("d2d4", 400, &["d2d4"], 20)];
        positions[1].as_mut().unwrap().lines = vec![line("e7e5", 0, &["e7e5"], 20)];
        positions[2] = None;
        positions[3] = Some(PositionEval {
            fen: String::new(),
            depth: 20,
            lines: vec![line("b8c6", -20, &["b8c6"], 20)],
            source: None,
            search_ms: None,
        });
        positions[4].as_mut().unwrap().lines = vec![line("f1b5", 150, &["f1b5"], 20)];
        let gap = grade_available_plies(&g, &positions, &context(), &options(), 0).unwrap();
        assert_ne!(gap.plies[&4].class, MoveClass::Miss);
    }

    #[test]
    fn grade_available_plies_grades_terminal_checkmate_and_stalemate_with_none_eval() {
        // Checkmate: Fool's mate 1. f3 e5 2. g4 Qh4#
        let mate_game = game(&[
            ("f3", "f2f3"),
            ("e5", "e7e5"),
            ("g4", "g2g4"),
            ("Qh4#", "d8h4"),
        ]);
        let positions = vec![
            None,
            None,
            None,
            Some(PositionEval {
                fen: String::new(),
                depth: 20,
                lines: vec![line("d8h4", 0, &["d8h4"], 20)],
                source: None,
                search_ms: None,
            }),
            None,
        ];
        let mate_res =
            grade_available_plies(&mate_game, &positions, &context(), &options(), 0).unwrap();
        let graded_plies: Vec<u16> = mate_res.plies.keys().copied().collect();
        assert_eq!(graded_plies, vec![4]);
        assert_eq!(mate_res.plies[&4].score_after, Score::Mate(1));
        assert_eq!(mate_res.plies[&4].class, MoveClass::Best);

        // Stalemate: 1. Qf7 stalemate
        let mut stale_game = game(&[("Qf7", "f1f7")]);
        stale_game.initial_fen = "7k/8/6K1/8/8/8/8/5Q2 w - - 0 1".to_string();
        let stale_positions = vec![
            Some(PositionEval {
                fen: String::new(),
                depth: 20,
                lines: vec![line("f1f7", 0, &["f1f7"], 20)],
                source: None,
                search_ms: None,
            }),
            None,
        ];
        let stale_res =
            grade_available_plies(&stale_game, &stale_positions, &context(), &options(), 0)
                .unwrap();
        assert_eq!(stale_res.plies.len(), 1);
        assert_eq!(stale_res.plies[&1].score_after, Score::Cp(0));
        assert_eq!(stale_res.plies[&1].class, MoveClass::Best);
    }

    #[test]
    fn grade_available_plies_validates_length_and_legality() {
        let g = game(&[("e4", "e2e4")]);
        let err = grade_available_plies(&g, &[None], &context(), &options(), 0).unwrap_err();
        assert_eq!(err, GradeError::LengthMismatch { got: 1, want: 2 });

        let bad = game(&[("e5", "e2e5")]);
        let err =
            grade_available_plies(&bad, &[None, None], &context(), &options(), 0).unwrap_err();
        assert_eq!(
            err,
            GradeError::IllegalMove {
                ply: 1,
                uci: "e2e5".to_string()
            }
        );
    }
}
