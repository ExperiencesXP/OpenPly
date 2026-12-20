//! Per-move classification (spec 3.1, 3.3). Precedence: Forced -> Book -> Brilliant -> Great ->
//! Miss -> loss bands (Best/Excellent/Good/Inaccuracy/Mistake/Blunder, upper bound inclusive).
//!
//! Every threshold below carries its source. The loss bands are chess.com's published Expected
//! Points table (`https://support.chess.com/en/articles/8572705`, fetched and confirmed by the
//! orchestrator: R3 §1.1 and the research ledger). The special-class rules are chess.com's
//! published *text* (§1.1/§1.2). Miss follows that text strictly (rules `openply-grading-9`): a
//! chance the opponent handed over, or a forced mate, that the move lets slip without new damage of
//! its own. chess.com publishes no maths for these, so each numeric choice is marked as ours.
//!
//! **Boundary convention.** chess.com's table overlaps at every seam. OpenPly uses
//! *upper bound inclusive*: `loss <= 0.02` is Excellent, `0.02 < loss <= 0.05` is Good, and so on.
//! Comparisons carry [`EDGE_EPS`] of slack so that an intended exact edge (0.60 - 0.58 = 0.02000…)
//! lands in the band it reads as, instead of the next one down because of binary rounding.

use openply_core::{GradeBoundary, MoveClass, PositionEval, Score};

pub use crate::tuning::{EpCurve, GradeTuning};

/// Slack used on every band edge, in expected points. One part in a billion is far below anything
/// a player or an engine can express (1e-9 EP = 0.0001 centipawns) and far above f64 subtraction
/// error on values in 0..1.
pub const EDGE_EPS: f64 = 1e-9;

/// Retired with rules `openply-grading-3`: an EP tie made near-best moves `Best` (0.005 EP is about
/// 5 cp near equality), so Excellent almost never appeared. `Best` now needs the engine's choice or
/// an identical score in the same search; kept only so older references still compile.
#[deprecated(note = "Best is the engine's choice or an identical same-search score (grading-3)")]
pub const BEST_TIE_EP: f64 = 0.005;
/// `Excellent` upper bound (chess.com EP table).
pub const EXCELLENT_MAX_EP: f64 = 0.02;
/// `Good` upper bound (chess.com EP table).
pub const GOOD_MAX_EP: f64 = 0.05;
/// `Inaccuracy` upper bound (chess.com EP table).
pub const INACCURACY_MAX_EP: f64 = 0.10;
/// `Mistake` upper bound (chess.com EP table); above it is `Blunder`.
pub const MISTAKE_MAX_EP: f64 = 0.20;

/// Chess.com says "best or nearly best". Allow a verified offer through the
/// Good edge, while a move that gives up a forced mate cannot be near-best.
pub const BRILLIANT_MAX_LOSS_EP: f64 = GOOD_MAX_EP;
/// `Brilliant`: "You should not be completely winning even if you hadn't found the move"
/// (chess.com, R3 §1.1). Ceiling on the best available alternative.
pub const BRILLIANT_MAX_EP_BEFORE: f64 = 0.95;
/// Chess.com's "not in a bad position" floor, about −20 cp on the reference curve.
pub const BRILLIANT_NOT_WORSE_EP: f64 = 0.46;
/// An exchange or minor for a pawn costs two units at any playing strength.
pub const BRILLIANT_SACRIFICE_BASE: u32 = 2;
/// Retained for callers of the old rating bands. Rating still shapes the EP curve.
pub const BRILLIANT_SACRIFICE_STRONG: u32 = BRILLIANT_SACRIFICE_BASE;
/// Legacy name for the ceiling on the best alternative.
pub const BRILLIANT_ALT_WINS_ANYWAY_EP: f64 = BRILLIANT_MAX_EP_BEFORE;
/// Former boundary for the strong-player material penalty.
pub const BRILLIANT_STRONG_RATING: u16 = 2000;

/// `Great`: within this much EP of the best move (spec 3.1).
pub const GREAT_MAX_LOSS_EP: f64 = 0.02;
/// `Great`: "the only good move" — the second-best move must lose at least this much EP
/// (spec 3.1; R3 §9 row 3, "best alternative drops >= 0.10 EP").
pub const GREAT_ONLY_MOVE_GAP_EP: f64 = 0.10;
/// `Great`: above this expected-points value the position counts as already decided when the
/// second-best move is also playable (spec 3.7).
pub const GREAT_MAX_EP: f64 = 0.80;
/// `Great`: the second-best EP above which an already-decided position has a playable alternative.
pub const GREAT_DECIDED_ALTERNATIVE_EP: f64 = 0.50;

/// `Great`: a capture winning at least a queen by static exchange is obvious, not a difficult
/// critical move. Lower gains stay eligible because chess.com's Bxh8 is Great despite SEE +5.
pub const GREAT_OBVIOUS_CAPTURE_MIN: i32 = 9;
/// `Great`: a check evasion with at least this many legal moves is not difficult enough by itself.
pub const GREAT_CHECK_MIN_LEGAL_MOVES: u32 = 4;
/// `Great`: a check evasion winning more than a pawn may still be a critical tactic.
pub const GREAT_CHECK_MAX_CAPTURE_GAIN: i32 = 1;

/// `Miss`: the opponent's previous move must have lost at least this much EP (spec 3.1) for it to
/// count as a chance.
pub const MISS_MIN_OPPONENT_LOSS_EP: f64 = 0.10;
/// `Miss`: the move must lose more than this, i.e. more than an Inaccuracy's worth (exclusive, as
/// the bands are upper-bound inclusive): a small slip after an opponent's error is graded by its
/// loss like any other move (ours).
pub const MISS_MIN_LOSS_EP: f64 = 0.10;
/// `Miss`: the move must give back at least half of the opponent's gift. Keeping most of it is
/// still capitalising, if imperfectly (ours; WintrChess uses 70 %, R3 §4.1).
pub const MISS_GIVE_BACK_MIN: f64 = 0.50;
/// `Miss`: the move may leave the mover at most this much EP (a Good-sized slip) below where they
/// stood before the opponent's error. Beyond that the move did harm of its own, and the loss bands
/// call it what it is, usually a Blunder (ours; replaces WintrChess's 140 % ceiling, which on a
/// large gift let a move that turned an equal game into a lost one count as a Miss).
pub const MISS_OVERSHOOT_MAX_EP: f64 = 0.05;

/// Forced mates and scores beyond the Lichess ceiling (+-1000 cp) all map to the same expected
/// points, so EP alone cannot see a move that allows mate from -14 or throws a forced mate away.
/// Lichess handles exactly these cases with explicit mate rules (`MateAdvice`,
/// `lila/modules/tree/src/main/Advice.scala`, fetched 2026-11-24); OpenPly ports them below.
///
/// Retired with rules `openply-grading-6` (the lost-position rows follow chess.com's labels); from
/// a position that was not lost every created mate is a Blunder (`mate_blunder_above_cp`).
pub const MATE_CREATED_ALWAYS_BLUNDER_WITHIN: u32 = 3;
/// Lichess `MateCreated`: a longer mate created from below this (mover's cp) is an Inaccuracy.
pub const MATE_CREATED_INACCURACY_BELOW_CP: i32 = -999;
/// Lichess `MateCreated`: …and from below this a Mistake; otherwise a Blunder.
pub const MATE_CREATED_MISTAKE_BELOW_CP: i32 = -700;
/// Lichess `MateLost`: a forced mate given up while still above this (mover's cp) is an Inaccuracy.
pub const MATE_LOST_INACCURACY_ABOVE_CP: i32 = 999;
/// Lichess `MateLost`: …above this a Mistake; below it a Blunder. OpenPly grades a thrown-away mate
/// by the loss bands, and calls it a Miss when the mover is not left worse than equal.
pub const MATE_LOST_MISTAKE_ABOVE_CP: i32 = 700;
/// Beyond the ceiling EP cannot tell scores apart, so a non-engine move only ties for `Best` when
/// the raw engine score drops by at most this many centipawns (ours).
pub const SATURATED_TIE_CP: i64 = 25;

/// How a move changed a forced-mate evaluation, mover's view (before = best play, after = played).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MateChange {
    /// No forced mate changed hands.
    None,
    /// The mover was not being mated with best play, and after the move is mated in `mate_in`.
    /// `before_cp` is the evaluation before, when it was a centipawn score.
    Created {
        mate_in: u32,
        before_cp: Option<i32>,
    },
    /// The mover had a forced mate and the move gives it up; `after_cp` is what is left.
    Lost { after_cp: i32 },
    /// Still a forced mate for the mover, but `by` moves slower than the best line.
    Delayed { by: u32 },
    /// Still mated, but `by` moves sooner than with the toughest defence, ending in `mate_in`.
    Shortened { by: u32, mate_in: u32 },
}

/// Classify the forced-mate transition of one move. Both scores are the mover's view.
pub fn mate_change(before: Score, after: Score) -> MateChange {
    match (before, after) {
        // Mated after the move without having been mated before (Lichess `MateCreated`, and its
        // `MateLost` into a mate against you, which is the same catastrophe).
        (before, Score::Mate(after))
            if after <= 0 && !matches!(before, Score::Mate(m) if m <= 0) =>
        {
            MateChange::Created {
                mate_in: after.unsigned_abs().max(1),
                before_cp: match before {
                    Score::Cp(cp) => Some(cp),
                    Score::Mate(_) => None,
                },
            }
        }
        (Score::Mate(before), Score::Cp(after_cp)) if before > 0 => MateChange::Lost { after_cp },
        // The mating line counts down by one per move; one move of slack absorbs depth noise and
        // the mating move itself (its terminal successor is synthesized as mate in one).
        (Score::Mate(before), Score::Mate(after)) if before > 0 && after > before => {
            MateChange::Delayed {
                by: after.abs_diff(before),
            }
        }
        (Score::Mate(before), Score::Mate(after))
            if before <= 0 && after <= 0 && after.abs() < before.abs() =>
        {
            MateChange::Shortened {
                by: before.abs_diff(after),
                mate_in: after.unsigned_abs(),
            }
        }
        _ => MateChange::None,
    }
}

/// A strict ordering of engine scores that keeps the resolution EP loses: mates rank beyond every
/// centipawn score, a faster mate above a slower one, a longer defence above a shorter one.
pub fn score_rank(score: Score) -> i64 {
    const MATE_RANK: i64 = 1_000_000;
    match score {
        Score::Cp(cp) => i64::from(cp),
        Score::Mate(m) if m > 0 => MATE_RANK - i64::from(m),
        Score::Mate(m) => -MATE_RANK - i64::from(m),
    }
}

/// Whether EP's tie for `Best` must be refused: at least one score is a mate or beyond the
/// ceiling (where EP saturates) and the raw score drops by more than [`SATURATED_TIE_CP`].
pub fn tie_refused(before: Score, after: Score) -> bool {
    tie_refused_with(before, after, &GradeTuning::default())
}

/// [`tie_refused`] with explicit saturation point and slack.
pub fn tie_refused_with(before: Score, after: Score, tuning: &GradeTuning) -> bool {
    let saturated = |score: Score| match score {
        Score::Mate(_) => true,
        Score::Cp(cp) => f64::from(cp).abs() >= tuning.tie_from_cp,
    };
    (saturated(before) || saturated(after))
        && (score_rank(before) - score_rank(after)) as f64 > tuning.saturated_tie_cp
}

/// Class of a move that walks into a forced mate from a centipawn score. From a position that was
/// not lost it is a `Blunder`: the move created the mate, it did not merely miss something (rules
/// `openply-grading-9`; chess.com labels these Blunder too: the open-brilly-finder table that once
/// suggested Miss has the two labels exchanged, see `spec/grading/README.md`). From a lost one (`openply-grading-6`, fitted on chess.com's own labels,
/// `docs/review-spec.md` section 3.7) a mate in `mate_short_moves` or fewer is a `Mistake`, a
/// longer one an `Inaccuracy`, and from deep in the lost zone only a `Good`. A mate the mover had
/// and walks into the other side's is a `Blunder`.
fn mate_created_class(mate_in: u32, before_cp: Option<i32>, t: &GradeTuning) -> MoveClass {
    let Some(cp) = before_cp else {
        return MoveClass::Blunder;
    };
    let cp = f64::from(cp) * t.curve.engine_cp_scale;
    if cp >= t.mate_blunder_above_cp {
        MoveClass::Blunder
    } else if f64::from(mate_in) <= t.mate_short_moves {
        MoveClass::Mistake
    } else if cp < t.mate_good_below_cp {
        MoveClass::Good
    } else {
        MoveClass::Inaccuracy
    }
}

/// Outcome-band edges in expected points, mover's view. chess.com's "losing / equal / winning"
/// cut-offs are unpublished and rating-dependent (R3 §1.1: "The engine evaluation required to
/// determine a winning, equal, or losing position varies according to the player's rating"); these
/// fixed values are OpenPly's documented stand-in.
pub const LOSING_BELOW_EP: f64 = 0.35;
/// Outcome-band edge: above this the position counts as winning.
pub const WINNING_ABOVE_EP: f64 = 0.65;

/// Everything the classifier needs about one move, precomputed by `grade_game`.
#[derive(Debug, Clone, PartialEq)]
pub struct MoveFacts {
    pub legal_moves: u32,
    /// The mover was in check before the played move. Routine evasions are Best; a critical
    /// defence with few options, a tactic or a decided-game save may still be Great.
    pub in_check: bool,
    pub in_book: bool,
    /// The engine's first choice, or a move its own search scores identically (rules grading-3).
    pub is_engine_best: bool,
    /// The played move is literally the engine's first choice (the mate rules never penalise it:
    /// a disagreement there is the engine's horizon, not the player's error).
    pub engine_choice: bool,
    /// The forced-mate transition, mover's view.
    pub mate_change: MateChange,
    /// EP shows no loss but the raw engine score does (see [`tie_refused`]): not `Best`.
    pub tie_refused: bool,
    /// Mover's expected points before (with best play) and after the played move.
    pub ep_before: f64,
    pub ep_after: f64,
    /// Expected points after the second-best engine move, if multi-PV gave one.
    pub ep_second_best: Option<f64>,
    /// Net pawn units offered now by a legal exchange, after the move's own gains.
    pub sacrificed_material: u32,
    /// Declined decoy without a further maneuver. This vetoes Great only.
    pub refuted_sacrifice: bool,
    /// The move captures on the square the opponent just captured on (a recapture). chess.com
    /// calls essentially none of these Great (6 of 3,027 engine-best recaptures in its own labels).
    pub recapture: bool,
    /// Net pawn units won by the played capture under static exchange evaluation. A free piece is
    /// an obvious Best move, not a Great move; non-captures and equal trades score zero.
    pub capture_gain: i32,
    /// The offered piece draws a sole defender away. This never waives the evaluation gates.
    pub decoy: bool,
    /// EP the opponent lost with their previous move (0 if none / first move).
    pub opponent_prev_loss: f64,
    /// A forced mate or decisive win was available and not played.
    pub missed_forced_win: bool,
    /// Mover's rating, for rating-dependent generosity.
    pub rating: Option<u16>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Classification {
    pub class: MoveClass,
    pub overridden_band: Option<MoveClass>,
}

/// Where a position sits in the three-way outcome scale used by the special rules.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum OutcomeBand {
    Losing,
    Equal,
    Winning,
}

/// Outcome band for expected points in 0..1 (mover's view).
pub fn outcome_band(ep: f64) -> OutcomeBand {
    outcome_band_with(ep, &GradeTuning::default())
}

/// [`outcome_band`] with explicit edges.
pub fn outcome_band_with(ep: f64, tuning: &GradeTuning) -> OutcomeBand {
    if ep < tuning.losing_below_ep {
        OutcomeBand::Losing
    } else if ep > tuning.winning_above_ep {
        OutcomeBand::Winning
    } else {
        OutcomeBand::Equal
    }
}

/// Expected points lost by a move, floored at zero (the engine can disagree with itself by a
/// centipawn between passes, which must never read as a gain).
pub fn ep_loss(ep_before: f64, ep_after: f64) -> f64 {
    (ep_before - ep_after).max(0.0)
}

/// The pure loss-band class for an EP loss (no special rules). `Best` is reserved for the engine's
/// first choice or a move its own search scores identically (chess.com: "Best: the chess engine's
/// top choice"); any other move is at most `Excellent`, however small its measured loss.
pub fn loss_band(ep_loss: f64, is_engine_best: bool) -> MoveClass {
    loss_band_with(ep_loss, is_engine_best, &GradeTuning::default())
}

/// [`loss_band`] with explicit band edges.
pub fn loss_band_with(ep_loss: f64, is_engine_best: bool, tuning: &GradeTuning) -> MoveClass {
    let loss = ep_loss.max(0.0);
    if is_engine_best {
        MoveClass::Best
    } else if loss <= tuning.excellent_max_ep + EDGE_EPS {
        MoveClass::Excellent
    } else if loss <= tuning.good_max_ep + EDGE_EPS {
        MoveClass::Good
    } else if loss <= tuning.inaccuracy_max_ep + EDGE_EPS {
        MoveClass::Inaccuracy
    } else if loss <= tuning.mistake_max_ep + EDGE_EPS {
        MoveClass::Mistake
    } else {
        MoveClass::Blunder
    }
}

/// Classify one move with the shipped thresholds.
pub fn classify(facts: &MoveFacts) -> Classification {
    classify_with(facts, &GradeTuning::default())
}

/// Classify one move with explicit thresholds (a parity sweep varies them).
pub fn classify_with(facts: &MoveFacts, tuning: &GradeTuning) -> Classification {
    classify_checked(facts, tuning, brilliant_checks(facts, tuning))
}

/// Grade with the raw pre-move search. Expected points alone cannot distinguish
/// two forced mates from two large centipawn scores.
pub fn classify_with_root(
    facts: &MoveFacts,
    tuning: &GradeTuning,
    root: &PositionEval,
    played: &str,
) -> Classification {
    let checks = brilliant_checks(facts, tuning).with_root(root, played);
    classify_checked(facts, tuning, checks)
}

fn classify_checked(
    facts: &MoveFacts,
    tuning: &GradeTuning,
    brilliant: BrilliantChecks,
) -> Classification {
    let loss = ep_loss(facts.ep_before, facts.ep_after);
    let band = loss_band_with(loss, facts.is_engine_best, tuning);
    let overridden = |class: MoveClass| Classification {
        class,
        overridden_band: Some(band),
    };
    // The mate rules produce band classes; when one agrees with the loss band nothing was overridden.
    let mate_rule = |class: MoveClass| Classification {
        class,
        overridden_band: (class != band).then_some(band),
    };

    // Precedence (spec 3.1/3.3): Forced -> Book -> mate created/lost -> Brilliant -> Great -> Miss
    // -> mate delayed/shortened -> loss bands.
    if facts.legal_moves <= 1 {
        return overridden(MoveClass::Forced);
    }
    if facts.in_book {
        return overridden(MoveClass::Book);
    }
    if !facts.engine_choice
        && let MateChange::Created { mate_in, before_cp } = facts.mate_change
    {
        return mate_rule(mate_created_class(mate_in, before_cp, tuning));
    }
    if brilliant.passed() {
        return overridden(MoveClass::Brilliant);
    }
    if is_great(facts, loss, tuning) {
        return overridden(MoveClass::Great);
    }
    if is_miss(facts, loss, tuning) {
        return overridden(MoveClass::Miss);
    }
    if !facts.engine_choice {
        match facts.mate_change {
            // Still mating, just slower: no practical loss, but not the engine's line.
            MateChange::Delayed { .. } => return mate_rule(MoveClass::Excellent),
            // Still being mated, sooner than the toughest defence allowed.
            MateChange::Shortened { by, mate_in } => {
                return mate_rule(if mate_in <= 1 && by >= 2 {
                    // chess.com's Ke6 (mate in 4 -> mate in 1) is an Inaccuracy, not Good; every
                    // other shortening is Excellent in its labels (17 of 17 vs 100 of 110).
                    MoveClass::Inaccuracy
                } else {
                    MoveClass::Excellent
                });
            }
            _ => {}
        }
    }
    if !facts.is_engine_best && facts.tie_refused && band == MoveClass::Best {
        // EP is saturated: no measurable loss, but the raw score fell and it is not the engine's
        // move, so the best it can be is Excellent.
        return Classification {
            class: MoveClass::Excellent,
            overridden_band: None,
        };
    }
    Classification {
        class: band,
        overridden_band: None,
    }
}

/// Default for how close (expected points, either side) a loss must sit to a band cutoff to count as
/// on the boundary; the user can change it (`GradeOptions::boundary_margin_ep`). Ours: depth-to-depth
/// jitter in a quiet middlegame is typically under 1% EP, and 1.5% catches the moves where it can
/// flip the grade without re-searching most of the game.
pub const BOUNDARY_MARGIN_EP: f64 = 0.015;

/// The loss-band cutoff a move sits within `margin` EP of, when its grade came from the
/// loss bands alone. Special rules (Forced, Book, Brilliant, Great, Miss, the mate rules) and the
/// engine's own move are not loss-band grades, so they have no boundary to sit on.
pub fn boundary_with(
    facts: &MoveFacts,
    classification: &Classification,
    t: &GradeTuning,
    margin: f64,
) -> Option<GradeBoundary> {
    if margin <= 0.0 || classification.overridden_band.is_some() || facts.is_engine_best {
        return None;
    }
    if !facts.engine_choice && facts.mate_change != MateChange::None {
        return None;
    }
    if !matches!(
        classification.class,
        MoveClass::Excellent
            | MoveClass::Good
            | MoveClass::Inaccuracy
            | MoveClass::Mistake
            | MoveClass::Blunder
    ) {
        return None;
    }
    let loss = ep_loss(facts.ep_before, facts.ep_after);
    [
        (t.excellent_max_ep, MoveClass::Excellent, MoveClass::Good),
        (t.good_max_ep, MoveClass::Good, MoveClass::Inaccuracy),
        (
            t.inaccuracy_max_ep,
            MoveClass::Inaccuracy,
            MoveClass::Mistake,
        ),
        (t.mistake_max_ep, MoveClass::Mistake, MoveClass::Blunder),
    ]
    .into_iter()
    .filter(|(cutoff, ..)| (loss - cutoff).abs() <= margin + EDGE_EPS)
    .min_by(|a, b| (loss - a.0).abs().total_cmp(&(loss - b.0).abs()))
    .map(|(cutoff, below, above)| GradeBoundary {
        loss,
        cutoff,
        below,
        above,
    })
}

/// Standard net cost. A rook for a minor counts at every rating.
pub fn brilliant_sacrifice_threshold(_rating: Option<u16>) -> u32 {
    BRILLIANT_SACRIFICE_BASE
}

/// Independent requirements for Brilliant, after Forced, Book and mate creation.
/// Several can fail on the same move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BrilliantChecks {
    pub sacrifice: bool,
    pub near_best: bool,
    pub safe: bool,
    pub alternative_wins: bool,
}

impl BrilliantChecks {
    /// Two winning mate lines may represent different ways to finish a
    /// combination. Only the fastest recorded mate (including a tie) qualifies.
    pub fn with_root(mut self, root: &PositionEval, played: &str) -> Self {
        if self.alternative_wins
            && let Some(best) = root.best()
            && matches!(best.score, Score::Mate(m) if m > 0)
        {
            let pair = if played == best.uci {
                root.lines.get(1).is_some_and(|other| {
                    other.uci != played && matches!(other.score, Score::Mate(m) if m > 0)
                })
            } else {
                crate::scored_identically(root, played)
            };
            if pair {
                self.alternative_wins = false;
            }
        }
        self
    }

    pub fn passed(self) -> bool {
        self.sacrifice && self.near_best && self.safe && !self.alternative_wins
    }
}

/// Evaluate every check so an audit can distinguish sole and overlapping failures.
pub fn brilliant_checks(facts: &MoveFacts, t: &GradeTuning) -> BrilliantChecks {
    // R x pawn, B x R, N x B costs just one pawn overall. Require a losing
    // capture on the exchange square as well as a verified piece offer.
    let exchange = facts.sacrificed_material == 1 && facts.capture_gain < 0;
    // A second search can disagree with PV1. Its score must still clear the
    // safety floor, but the root search established that the move was best.
    let loss = ep_loss(facts.ep_before, facts.ep_after);
    let near_best = facts.engine_choice
        || (facts.mate_change == MateChange::None && loss <= t.brilliant_max_loss_ep + EDGE_EPS);
    BrilliantChecks {
        sacrifice: exchange
            || facts.sacrificed_material >= brilliant_sacrifice_threshold(facts.rating),
        near_best,
        safe: not_worse_after(facts.ep_after, t),
        alternative_wins: alternative_wins_anyway(facts, t),
    }
}

/// With the played move removed, the best remaining line is PV2 for the engine choice
/// and PV1 otherwise. Without PV2 we have no evidence the sacrifice was necessary.
/// A full queen of engine advantage is decisive even on the flatter novice EP curve.
fn alternative_wins_anyway(facts: &MoveFacts, t: &GradeTuning) -> bool {
    let alternative = if facts.engine_choice {
        facts.ep_second_best.unwrap_or(facts.ep_before)
    } else {
        facts.ep_before
    };
    let queen = t.expected_points(Score::Cp(900), facts.rating);
    alternative >= t.brilliant_max_ep_before.min(queen) - EDGE_EPS
}

/// The safety floor applies even to the engine's first choice.
fn not_worse_after(ep_after: f64, t: &GradeTuning) -> bool {
    ep_after >= t.brilliant_not_worse_ep - EDGE_EPS
}

/// `Great`: within 0.02 of best **and** either the only good move or a move that lands in a better
/// outcome band than the best alternative.
///
/// chess.com words the second condition as "turning a losing position into an equal one, an equal
/// position into a winning one". The EP *before* the move is already the best-play value, so a move
/// within 0.02 of best can never improve on it; what can differ by a whole band is where the move
/// leaves you compared with the alternative the engine would have played. That is the comparison
/// implemented here, and it needs the second PV line (without one, no band change can be shown).
/// Grading-7 then refuses non-critical cases: routine check evasions, queen-winning captures and
/// decided positions where the second-best move is also playable. See the measured confusion in
/// `docs/review-spec.md` section 3.7.
fn is_great(facts: &MoveFacts, loss: f64, t: &GradeTuning) -> bool {
    loss <= t.great_max_loss_ep + EDGE_EPS
        && !facts.refuted_sacrifice
        && !facts.recapture
        && !obvious_check_evasion(facts, t)
        && f64::from(facts.capture_gain) < t.great_obvious_capture_min
        && facts.ep_before >= t.great_min_ep - EDGE_EPS
        && !(facts.ep_before > t.great_max_ep + EDGE_EPS
            && facts
                .ep_second_best
                .is_some_and(|second| second > t.great_decided_alternative_ep + EDGE_EPS))
        && (is_only_good_move(facts, t) || changes_outcome_band(facts, t))
}

fn obvious_check_evasion(facts: &MoveFacts, t: &GradeTuning) -> bool {
    facts.in_check
        && f64::from(facts.legal_moves) >= t.great_check_min_legal_moves
        && facts.ep_before < t.great_max_ep - EDGE_EPS
        && f64::from(facts.capture_gain) <= t.great_check_max_capture_gain
}

fn is_only_good_move(facts: &MoveFacts, t: &GradeTuning) -> bool {
    facts
        .ep_second_best
        .is_some_and(|second| facts.ep_before - second >= t.great_only_move_gap_ep - EDGE_EPS)
}

fn changes_outcome_band(facts: &MoveFacts, t: &GradeTuning) -> bool {
    facts
        .ep_second_best
        .is_some_and(|second| outcome_band_with(facts.ep_after, t) > outcome_band_with(second, t))
}

/// `Miss`: a chance the move fails to take. chess.com's prose: "fail to capitalize on your
/// opponent's mistake ... often resulting in an equal or worse outcome" (R3 §1.2). A Miss is an
/// omission, never a fresh error, so all of these hold (rules `openply-grading-9`):
///
/// - **There was a chance**: the opponent's previous move gave away at least
///   `miss_min_opponent_loss_ep`, or the mover had a forced mate (or, with `miss_on_missed_win`, a
///   decisive advantage).
/// - **The move let it go**: it loses more than `miss_min_loss_ep` (a Mistake-sized loss: exactly
///   0.10 is still an Inaccuracy in the upper-bound-inclusive bands), and, for a gift, gives back at
///   least `miss_give_back_min` of it.
/// - **And did no harm of its own**: for a gift, the mover ends at most `miss_overshoot_max_ep`
///   below where they stood before it; for a mate, the mover is not left losing.
///
/// A move that fails any of these is graded by its loss: collapsing a sound position, hanging a
/// piece or walking into mate is a Blunder, not a Miss. (`openply-grading-6` through `-8` called
/// every collapse into a losing position a Miss, fitted on open-brilly-finder labels that have
/// Miss and Blunder exchanged; with the names corrected, chess.com calls those Blunders too.)
fn is_miss(facts: &MoveFacts, loss: f64, t: &GradeTuning) -> bool {
    if facts.is_engine_best || loss <= t.miss_min_loss_ep + EDGE_EPS {
        return false;
    }
    if matches!(facts.mate_change, MateChange::Created { .. }) {
        return false;
    }
    let not_losing_after = facts.ep_after >= t.losing_below_ep - EDGE_EPS;
    let had_mate = matches!(facts.mate_change, MateChange::Lost { .. });
    let had_win = t.miss_on_missed_win > 0.0 && facts.missed_forced_win;
    if (had_mate || had_win) && not_losing_after {
        return true;
    }
    let gift = facts.opponent_prev_loss;
    if gift < t.miss_min_opponent_loss_ep - EDGE_EPS {
        return false;
    }
    let gave_back_enough = loss >= t.miss_give_back_min * gift - EDGE_EPS;
    let no_harm_of_its_own = loss <= gift + t.miss_overshoot_max_ep + EDGE_EPS;
    gave_back_enough && no_harm_of_its_own
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A neutral, non-special move: nothing hangs, no sacrifice, nothing to give back.
    fn facts(ep_before: f64, ep_after: f64) -> MoveFacts {
        MoveFacts {
            legal_moves: 30,
            in_check: false,
            in_book: false,
            is_engine_best: false,
            engine_choice: false,
            mate_change: MateChange::None,
            tie_refused: false,
            ep_before,
            ep_after,
            ep_second_best: None,
            sacrificed_material: 0,
            refuted_sacrifice: false,
            recapture: false,
            capture_gain: 0,
            decoy: false,
            opponent_prev_loss: 0.0,
            missed_forced_win: false,
            rating: Some(1500),
        }
    }

    #[test]
    fn a_loss_near_a_cutoff_is_on_the_boundary_within_the_margin() {
        let t = GradeTuning::default();
        let on = |before: f64, after: f64, margin: f64| {
            let f = facts(before, after);
            boundary_with(&f, &classify_with(&f, &t), &t, margin)
        };
        // 4.6% loss: Good, 0.4% under the Good/Inaccuracy cutoff.
        let b = on(0.60, 0.554, BOUNDARY_MARGIN_EP).expect("near 5%");
        assert_eq!((b.below, b.above), (MoveClass::Good, MoveClass::Inaccuracy));
        assert!((b.cutoff - 0.05).abs() < 1e-12 && (b.loss - 0.046).abs() < 1e-9);
        // 7.5% loss is 2.5% from both 5% and 10%: outside the default margin, inside a 3% one.
        assert_eq!(on(0.60, 0.525, BOUNDARY_MARGIN_EP), None);
        assert!(on(0.60, 0.525, 0.03).is_some());
        // A margin of zero turns it off.
        assert_eq!(on(0.60, 0.554, 0.0), None);
        // The engine's own move has no loss band to sit on.
        let mut best = facts(0.60, 0.585);
        best.is_engine_best = true;
        best.engine_choice = true;
        assert_eq!(
            boundary_with(&best, &classify_with(&best, &t), &t, BOUNDARY_MARGIN_EP),
            None
        );
    }

    #[test]
    fn bands_are_upper_bound_inclusive() {
        // grading-3: no EP tie. A move that is not the engine's is at most Excellent.
        assert_eq!(loss_band(0.0, false), MoveClass::Excellent);
        assert_eq!(loss_band(0.005, false), MoveClass::Excellent);
        assert_eq!(loss_band(0.0051, false), MoveClass::Excellent);
        assert_eq!(loss_band(0.02, false), MoveClass::Excellent);
        assert_eq!(loss_band(0.021, false), MoveClass::Good);
        assert_eq!(loss_band(0.05, false), MoveClass::Good);
        assert_eq!(loss_band(0.051, false), MoveClass::Inaccuracy);
        assert_eq!(loss_band(0.10, false), MoveClass::Inaccuracy);
        assert_eq!(loss_band(0.101, false), MoveClass::Mistake);
        assert_eq!(loss_band(0.20, false), MoveClass::Mistake);
        assert_eq!(loss_band(0.201, false), MoveClass::Blunder);
        assert_eq!(loss_band(1.0, false), MoveClass::Blunder);
    }

    #[test]
    fn the_engine_move_is_best_whatever_the_loss() {
        assert_eq!(loss_band(0.0, true), MoveClass::Best);
        // A transposition tie the engine scored slightly differently is still the engine's move.
        assert_eq!(loss_band(0.03, true), MoveClass::Best);
    }

    #[test]
    fn decimal_edges_do_not_fall_through() {
        // 0.60 - 0.58 is 0.020000000000000018 in f64; it must still be Excellent.
        let loss = ep_loss(0.60, 0.58);
        assert!(loss > EXCELLENT_MAX_EP);
        assert_eq!(loss_band(loss, false), MoveClass::Excellent);
        let loss = ep_loss(0.55, 0.50);
        assert_eq!(loss_band(loss, false), MoveClass::Good);
        let loss = ep_loss(0.30, 0.10);
        assert_eq!(loss_band(loss, false), MoveClass::Mistake);
    }

    #[test]
    fn negative_loss_is_never_a_gain() {
        assert_eq!(ep_loss(0.4, 0.6), 0.0);
        // A deeper search liking the move better is not a gain, and not a tie with the engine.
        assert_eq!(loss_band(ep_loss(0.4, 0.6), false), MoveClass::Excellent);
        assert_eq!(loss_band(ep_loss(0.4, 0.6), true), MoveClass::Best);
    }

    #[test]
    fn one_legal_move_is_forced() {
        let mut f = facts(0.9, 0.2);
        f.legal_moves = 1;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Forced);
        assert_eq!(c.overridden_band, Some(MoveClass::Blunder));
    }

    #[test]
    fn forced_beats_book() {
        let mut f = facts(0.5, 0.5);
        f.legal_moves = 1;
        f.in_book = true;
        assert_eq!(classify(&f).class, MoveClass::Forced);
    }

    #[test]
    fn book_beats_brilliant_and_the_bands() {
        let mut f = facts(0.6, 0.6);
        f.in_book = true;
        f.sacrificed_material = 3;
        f.is_engine_best = true;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Book);
        assert_eq!(c.overridden_band, Some(MoveClass::Best));

        let mut f = facts(0.9, 0.3);
        f.in_book = true;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Book);
        assert_eq!(c.overridden_band, Some(MoveClass::Blunder));
    }

    #[test]
    fn brilliant_needs_a_two_pawn_sacrifice_for_an_unknown_rating() {
        let mut f = facts(0.6, 0.6);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.sacrificed_material = 2;
        f.rating = None;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Brilliant);
        assert_eq!(c.overridden_band, Some(MoveClass::Best));

        f.sacrificed_material = 1;
        assert_ne!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn an_exchange_counts_on_both_sides_of_the_old_rating_boundary() {
        let mut f = facts(0.6, 0.6);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.sacrificed_material = 2;
        f.rating = Some(1999);
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
        for rating in [2000, 2001, 2600] {
            f.rating = Some(rating);
            assert_eq!(classify(&f).class, MoveClass::Brilliant);
        }
        f.sacrificed_material = 1;
        assert_eq!(classify(&f).class, MoveClass::Best);
        f.capture_gain = -1;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
        f.sacrificed_material = 0;
        assert_eq!(classify(&f).class, MoveClass::Best);
    }

    #[test]
    fn brilliant_is_refused_when_already_completely_winning() {
        let mut f = facts(0.97, 0.96);
        f.sacrificed_material = 3;
        assert_eq!(classify(&f).class, MoveClass::Excellent);
        // A non-first choice cannot use a weak PV2 to hide the winning first line.
        f.ep_second_best = Some(0.50);
        assert_ne!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn only_a_winning_alternative_blocks_a_forcing_sacrifice() {
        let mut f = facts(0.98, 0.98);
        f.engine_choice = true;
        f.is_engine_best = true;
        f.sacrificed_material = 3;
        let t = GradeTuning::default();
        for rating in [None, Some(500), Some(2400)] {
            f.rating = rating;
            f.ep_second_best = None;
            assert_ne!(classify(&f).class, MoveClass::Brilliant);
            for (cp, allowed) in [(899, true), (900, false), (901, false)] {
                f.ep_second_best = Some(t.expected_points(Score::Cp(cp), rating));
                assert_eq!(classify(&f).class == MoveClass::Brilliant, allowed);
            }
            f.decoy = true;
            f.ep_second_best = Some(t.expected_points(Score::Mate(3), rating));
            assert_ne!(classify(&f).class, MoveClass::Brilliant);
            f.ep_second_best = Some(0.50);
            assert_eq!(classify(&f).class, MoveClass::Brilliant);
        }
    }

    #[test]
    fn brilliant_requires_both_a_real_offer_and_a_non_decisive_alternative() {
        let t = GradeTuning::default();
        let winning = t.expected_points(Score::Cp(1100), Some(2400));
        let mut f = facts(winning, winning);
        f.rating = Some(2400);
        f.is_engine_best = true;
        f.engine_choice = true;
        for (material, other_cp, expected) in [
            (0, 500, MoveClass::Best),
            (0, 1100, MoveClass::Best),
            (2, 1100, MoveClass::Best),
            (2, 500, MoveClass::Brilliant),
        ] {
            f.sacrificed_material = material;
            f.ep_second_best = Some(t.expected_points(Score::Cp(other_cp), f.rating));
            let checks = brilliant_checks(&f, &t);
            assert_eq!(checks.sacrifice, material == 2);
            assert_eq!(checks.alternative_wins, other_cp == 1100);
            assert!(checks.near_best && checks.safe);
            let result = classify(&f);
            assert_eq!(result.class, expected);
            assert_eq!(
                result.overridden_band,
                (expected == MoveClass::Brilliant).then_some(MoveClass::Best)
            );
        }
    }

    #[test]
    fn brilliant_is_refused_when_the_move_ends_in_a_bad_position() {
        // chess.com labels no Brilliant below about -20 cp (EP 0.46 on the shipped curve).
        let mut f = facts(0.47, 0.45);
        f.sacrificed_material = 3;
        assert_eq!(classify(&f).class, MoveClass::Excellent);
        f.ep_before = 0.48;
        f.ep_after = 0.46;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn brilliant_is_refused_when_the_second_best_move_wins_anyway() {
        let mut f = facts(0.60, 0.60);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.sacrificed_material = 3;
        f.ep_second_best = Some(0.96);
        assert_eq!(classify(&f).class, MoveClass::Best);
        // A playable alternative can still fall short of a decisive win.
        f.ep_second_best = Some(0.80);
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn brilliant_tolerance_includes_the_good_edge_but_never_a_missed_mate() {
        let mut f = facts(0.60, 0.551);
        f.sacrificed_material = 3;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
        f.ep_after = 0.55;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
        f.ep_after = 0.549;
        assert_eq!(classify(&f).class, MoveClass::Inaccuracy);
        f.ep_after = 0.59;
        f.mate_change = MateChange::Lost { after_cp: 450 };
        assert_ne!(classify(&f).class, MoveClass::Brilliant);
    }

    #[test]
    fn search_disagreement_cannot_override_the_safety_floor() {
        let mut f = facts(0.60, 0.50);
        f.engine_choice = true;
        f.is_engine_best = true;
        f.sacrificed_material = 3;
        assert_eq!(classify(&f).class, MoveClass::Brilliant);
        f.ep_after = 0.45;
        assert_eq!(classify(&f).class, MoveClass::Best);
    }

    #[test]
    fn great_needs_the_only_good_move() {
        let mut f = facts(0.70, 0.70);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.ep_second_best = Some(0.60);
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Great);
        assert_eq!(c.overridden_band, Some(MoveClass::Best));

        // A second best within 0.10 and in the same outcome band keeps it a plain band class.
        let mut f = facts(0.60, 0.60);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.ep_second_best = Some(0.55);
        assert_eq!(classify(&f).class, MoveClass::Best);
    }

    #[test]
    fn great_fires_on_a_band_change_even_with_a_below_ten_percent_gap() {
        // The alternative is 0.09 EP worse but sits in the equal band while the played move wins.
        let mut f = facts(0.70, 0.70);
        f.ep_second_best = Some(0.61);
        assert_eq!(classify(&f).class, MoveClass::Great);
    }

    #[test]
    fn great_needs_a_second_line() {
        let mut f = facts(0.70, 0.70);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.ep_second_best = None;
        assert_eq!(classify(&f).class, MoveClass::Best);
    }

    #[test]
    fn great_can_be_a_band_change_against_the_alternative() {
        // The played move keeps the position equal; the alternative loses it outright.
        let mut f = facts(0.37, 0.36);
        f.ep_second_best = Some(0.30);
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Great);
        assert_eq!(c.overridden_band, Some(MoveClass::Excellent));
    }

    #[test]
    fn great_is_refused_beyond_two_hundredths() {
        let mut f = facts(0.70, 0.67);
        f.ep_second_best = Some(0.50);
        assert_eq!(classify(&f).class, MoveClass::Good);
    }

    #[test]
    fn great_is_refused_in_an_already_decided_position() {
        let mut f = facts(0.81, 0.81);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.ep_second_best = Some(0.60);
        assert_eq!(classify(&f).class, MoveClass::Best);

        // The ceiling is inclusive: a genuinely critical move can still be Great at 0.80.
        f.ep_before = 0.80;
        f.ep_after = 0.80;
        assert_eq!(classify(&f).class, MoveClass::Great);
    }

    #[test]
    fn great_survives_a_high_eval_when_every_alternative_loses() {
        let mut f = facts(0.95, 0.95);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.ep_second_best = Some(0.30);
        assert_eq!(classify(&f).class, MoveClass::Great);
    }

    #[test]
    fn a_critical_check_evasion_with_few_options_can_be_great() {
        let mut f = facts(0.75, 0.75);
        f.is_engine_best = true;
        f.engine_choice = true;
        f.ep_second_best = Some(0.50);
        f.in_check = true;
        f.legal_moves = 3;
        assert_eq!(classify(&f).class, MoveClass::Great);
    }

    #[test]
    fn a_collapse_with_no_chance_to_miss_is_a_blunder() {
        // grading-6..8 called this a Miss (chess.com's labels); nothing was there to miss, so the
        // move is graded by what it threw away.
        let c = classify(&facts(0.80, 0.25));
        assert_eq!(c.class, MoveClass::Blunder);
        assert_eq!(c.overridden_band, None);
        assert_eq!(classify(&facts(0.90, 0.40)).class, MoveClass::Blunder);
        assert_eq!(classify(&facts(0.45, 0.28)).class, MoveClass::Mistake);
    }

    #[test]
    fn miss_is_an_opponent_gift_handed_back() {
        // The opponent's error took White from 0.50 to 0.80; the move gives it all back.
        let mut f = facts(0.80, 0.50);
        f.opponent_prev_loss = 0.30;
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Miss);
        assert_eq!(c.overridden_band, Some(MoveClass::Blunder));
        // Giving back a Mistake-sized gift is a Miss too.
        let mut f = facts(0.62, 0.50);
        f.opponent_prev_loss = 0.12;
        assert_eq!(classify(&f).class, MoveClass::Miss);
        // A small slip after the gift is graded by its loss.
        let mut f = facts(0.80, 0.73);
        f.opponent_prev_loss = 0.30;
        assert_eq!(classify(&f).class, MoveClass::Inaccuracy);
        // Keeping most of a big gift is still capitalising: a Mistake, not a Miss.
        let mut f = facts(0.95, 0.80);
        f.opponent_prev_loss = 0.45;
        assert_eq!(classify(&f).class, MoveClass::Mistake);
    }

    #[test]
    fn a_move_that_gives_back_more_than_the_gift_is_a_blunder() {
        // The opponent's error took White from 0.50 to 0.80, and the move drops to 0.20: worse
        // than before the gift, so the move did harm of its own.
        let mut f = facts(0.80, 0.20);
        f.opponent_prev_loss = 0.30;
        assert_eq!(classify(&f).class, MoveClass::Blunder);
        // Within a Good-sized slip of the pre-gift position is still a Miss.
        f.ep_after = 0.45;
        assert_eq!(classify(&f).class, MoveClass::Miss);
        f.ep_after = 0.44;
        assert_eq!(classify(&f).class, MoveClass::Blunder);
    }

    #[test]
    fn the_engine_move_is_never_a_miss() {
        let mut f = facts(0.80, 0.50);
        f.opponent_prev_loss = 0.30;
        f.is_engine_best = true;
        f.engine_choice = true;
        assert_eq!(classify(&f).class, MoveClass::Best);
    }

    #[test]
    fn a_thrown_away_decisive_advantage_is_a_blunder_unless_asked_otherwise() {
        let mut f = facts(0.92, 0.70);
        f.missed_forced_win = true;
        assert_eq!(classify(&f).class, MoveClass::Blunder);
        let tuning = GradeTuning {
            miss_on_missed_win: 1.0,
            ..GradeTuning::default()
        };
        let c = classify_with(&f, &tuning);
        assert_eq!(c.class, MoveClass::Miss);
        assert_eq!(c.overridden_band, Some(MoveClass::Blunder));
        // Even then, landing in a lost position is a Blunder.
        f.ep_after = 0.20;
        assert_eq!(classify_with(&f, &tuning).class, MoveClass::Blunder);
    }

    #[test]
    fn a_quiet_good_move_has_no_override() {
        let f = facts(0.60, 0.57);
        let c = classify(&f);
        assert_eq!(c.class, MoveClass::Good);
        assert_eq!(c.overridden_band, None);
    }

    fn mate_facts(before: Score, after: Score) -> MoveFacts {
        let tuning = GradeTuning::default();
        let mut f = facts(
            tuning.expected_points(before, None),
            tuning.expected_points(after, None),
        );
        f.mate_change = mate_change(before, after);
        f.tie_refused = tie_refused_with(before, after, &tuning);
        f
    }

    #[test]
    fn mate_transitions_are_named_from_the_movers_view() {
        use Score::{Cp, Mate};
        assert_eq!(
            mate_change(Cp(-1399), Mate(-1)),
            MateChange::Created {
                mate_in: 1,
                before_cp: Some(-1399)
            }
        );
        // Having a mate and walking into one is still a created mate (and the worst kind).
        assert_eq!(
            mate_change(Mate(4), Mate(-2)),
            MateChange::Created {
                mate_in: 2,
                before_cp: None
            }
        );
        assert_eq!(
            mate_change(Mate(10), Cp(1911)),
            MateChange::Lost { after_cp: 1911 }
        );
        assert_eq!(mate_change(Mate(3), Mate(8)), MateChange::Delayed { by: 5 });
        assert_eq!(
            mate_change(Mate(-12), Mate(-7)),
            MateChange::Shortened { by: 5, mate_in: 7 }
        );
        // Following the mating line (one move closer), the mating move itself (terminal mate is
        // synthesized as mate in one), the toughest defence, escaping, and finding a mate.
        assert_eq!(mate_change(Mate(13), Mate(12)), MateChange::None);
        assert_eq!(mate_change(Mate(1), Mate(1)), MateChange::None);
        assert_eq!(mate_change(Mate(-12), Mate(-12)), MateChange::None);
        assert_eq!(mate_change(Mate(-5), Cp(-900)), MateChange::None);
        assert_eq!(mate_change(Cp(400), Mate(6)), MateChange::None);
    }

    #[test]
    fn allowing_a_short_mate_is_a_blunder_or_a_mistake_never_good() {
        use Score::{Cp, Mate};
        // From a position that was not lost it is a Blunder: the move created the mate, it did not
        // miss anything (grading-9; chess.com labels these Miss).
        for before in [Cp(900), Cp(150), Cp(-250)] {
            for mate_in in 1..=3 {
                let c = classify(&mate_facts(before, Mate(-mate_in)));
                assert_eq!(
                    c.class,
                    MoveClass::Blunder,
                    "{before:?} -> mated in {mate_in}"
                );
            }
        }
        // From a lost one a Mistake, however lost (100 % of 228 labels, -300 to -1600 cp).
        for before in [Cp(-301), Cp(-800), Cp(-1399), Cp(-5000)] {
            for mate_in in 1..=3 {
                let c = classify(&mate_facts(before, Mate(-mate_in)));
                assert_eq!(
                    c.class,
                    MoveClass::Mistake,
                    "{before:?} -> mated in {mate_in}"
                );
            }
        }
        // Having a mate and walking into the other side's is still a Blunder.
        assert_eq!(
            classify(&mate_facts(Mate(4), Mate(-2))).class,
            MoveClass::Blunder
        );
    }

    #[test]
    fn a_longer_created_mate_is_softer_the_more_lost_you_were() {
        use Score::{Cp, Mate};
        assert_eq!(
            classify(&mate_facts(Cp(-1001), Mate(-8))).class,
            MoveClass::Good
        );
        assert_eq!(
            classify(&mate_facts(Cp(-1000), Mate(-8))).class,
            MoveClass::Inaccuracy
        );
        assert_eq!(
            classify(&mate_facts(Cp(-400), Mate(-5))).class,
            MoveClass::Inaccuracy
        );
        assert_eq!(
            classify(&mate_facts(Cp(-300), Mate(-8))).class,
            MoveClass::Blunder
        );
        assert_eq!(
            classify(&mate_facts(Cp(50), Mate(-8))).class,
            MoveClass::Blunder
        );
    }

    #[test]
    fn giving_up_a_forced_mate_is_graded_by_what_is_left() {
        use Score::{Cp, Mate};
        // Still clearly winning: the EP bands decide (chess.com: Good for 160 of 202 mates thrown
        // away into +900..+1200). A Mistake-sized loss or more that leaves the mover at least
        // equal missed the mate (grading-9); landing in a lost position is a Blunder.
        for (after, class) in [
            (Cp(1911), MoveClass::Good),
            (Cp(1000), MoveClass::Good),
            (Cp(700), MoveClass::Inaccuracy),
            (Cp(300), MoveClass::Miss),
            (Cp(0), MoveClass::Miss),
            (Cp(-600), MoveClass::Blunder),
        ] {
            assert_eq!(
                classify(&mate_facts(Mate(10), after)).class,
                class,
                "{after:?}"
            );
        }
    }

    #[test]
    fn walking_into_mate_in_one_is_an_inaccuracy_not_good() {
        use Score::Mate;
        // chess.com's Ke6 (mate in 4 -> mate in 1) is an Inaccuracy, not Good. Only a mate in one
        // reached from 3 or more away is: every other shortened defence is Excellent in its labels
        // (3 -> 1: 17 of 17 Inaccuracy; 3 -> 2: 35 of 40 Excellent; 12 -> 7: Excellent).
        assert_eq!(
            classify(&mate_facts(Mate(-4), Mate(-1))).class,
            MoveClass::Inaccuracy
        );
        assert_eq!(
            classify(&mate_facts(Mate(-4), Mate(-2))).class,
            MoveClass::Excellent
        );
        assert_eq!(
            classify(&mate_facts(Mate(-12), Mate(-7))).class,
            MoveClass::Excellent
        );
    }

    #[test]
    fn slower_mates_and_shorter_defences_are_never_best() {
        use Score::Mate;
        assert_eq!(
            classify(&mate_facts(Mate(3), Mate(8))).class,
            MoveClass::Excellent
        );
        assert_eq!(
            classify(&mate_facts(Mate(-12), Mate(-11))).class,
            MoveClass::Excellent
        );
        assert_eq!(
            classify(&mate_facts(Mate(-12), Mate(-7))).class,
            MoveClass::Excellent
        );
        // The best defence and the mating line itself stay Best when they are the engine's move
        // (or score identically), and are Excellent otherwise: no EP tie since grading-3.
        let engine = |mut f: MoveFacts| {
            f.is_engine_best = true;
            f.engine_choice = true;
            f
        };
        assert_eq!(
            classify(&engine(mate_facts(Mate(-12), Mate(-12)))).class,
            MoveClass::Best
        );
        assert_eq!(
            classify(&engine(mate_facts(Mate(13), Mate(12)))).class,
            MoveClass::Best
        );
        assert_eq!(
            classify(&mate_facts(Mate(13), Mate(12))).class,
            MoveClass::Excellent
        );
    }

    #[test]
    fn the_engines_own_move_is_never_penalised_by_the_mate_rules() {
        use Score::{Cp, Mate};
        // The engine chose it; a mate the next search sees is its horizon, not the player's error.
        let mut f = mate_facts(Cp(-1399), Mate(-1));
        f.engine_choice = true;
        f.is_engine_best = true;
        assert_eq!(classify(&f).class, MoveClass::Best);
        let mut f = mate_facts(Mate(10), Cp(1911));
        f.engine_choice = true;
        f.is_engine_best = true;
        assert_eq!(classify(&f).class, MoveClass::Best);
    }

    #[test]
    fn forced_and_book_keep_their_precedence_over_the_mate_rules() {
        use Score::{Cp, Mate};
        let mut f = mate_facts(Cp(-300), Mate(-1));
        f.legal_moves = 1;
        assert_eq!(classify(&f).class, MoveClass::Forced);
        let mut f = mate_facts(Cp(-300), Mate(-1));
        f.in_book = true;
        assert_eq!(classify(&f).class, MoveClass::Book);
    }

    #[test]
    fn the_best_tie_needs_the_raw_score_where_expected_points_saturate() {
        use Score::{Cp, Mate};
        // Inside the curve EP already tells moves apart: no raw check.
        assert!(!tie_refused(Cp(40), Cp(-200)));
        // Beyond the ceiling a 25 cp slip still ties, a bigger one does not.
        assert!(!tie_refused(Cp(1500), Cp(1475)));
        assert!(tie_refused(Cp(1500), Cp(1474)));
        assert!(tie_refused(Cp(-1053), Cp(-1152)));
        // One side beyond the ceiling is enough; gains never refuse.
        assert!(tie_refused(Cp(1100), Cp(990)));
        assert!(!tie_refused(Cp(1313), Cp(1399)));
        assert!(!tie_refused(Cp(900), Mate(5)));
        // Refused ties are Excellent, not Best.
        let c = classify(&mate_facts(Cp(-1053), Cp(-1152)));
        assert_eq!(c.class, MoveClass::Excellent);
        assert_eq!(c.overridden_band, None);
    }

    #[test]
    fn mate_rules_record_an_override_only_when_they_change_the_band() {
        use Score::{Cp, Mate};
        // -0.80 -> mated in one: the band and the mate rule both say Blunder.
        let c = classify(&mate_facts(Cp(-80), Mate(-1)));
        assert_eq!((c.class, c.overridden_band), (MoveClass::Blunder, None));
        // -13.99 -> mated in one: the band only says Good (EP is nearly flat down there); the mate
        // rule says Mistake.
        let c = classify(&mate_facts(Cp(-1399), Mate(-1)));
        assert_eq!(
            (c.class, c.overridden_band),
            (MoveClass::Mistake, Some(MoveClass::Good))
        );
        // Having a mate and walking into one: Blunder, and the band agrees.
        let c = classify(&mate_facts(Mate(4), Mate(-2)));
        assert_eq!((c.class, c.overridden_band), (MoveClass::Blunder, None));
    }

    #[test]
    fn outcome_bands_are_inclusive_at_the_edges() {
        assert_eq!(outcome_band(0.0), OutcomeBand::Losing);
        assert_eq!(outcome_band(0.349), OutcomeBand::Losing);
        assert_eq!(outcome_band(0.35), OutcomeBand::Equal);
        assert_eq!(outcome_band(0.65), OutcomeBand::Equal);
        assert_eq!(outcome_band(0.651), OutcomeBand::Winning);
        assert_eq!(outcome_band(1.0), OutcomeBand::Winning);
    }
}
