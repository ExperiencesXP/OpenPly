//! The longer explanation behind a note: the follow-up sentence after "why" and the extra rows in
//! the "More" section. Everything here is read straight off the board and the stored analysis, so
//! it names real pieces and squares and never guesses.

use openply_analysis::see::capture_gain;
use openply_core::{BlunderCause, MoveClass, Phase, Score};
use shakmaty::{Bitboard, Board, Chess, Color, File, Move, Piece, Position, Rank, Role, Square};

use crate::Span;
use crate::actor::Perspective;
use crate::copy::{self, Slots, Varier};
use crate::helpers::{self, piece_name};
use crate::persona::{self, CoachDetail, CoachPersona};
use crate::ply::PlyCtx;

/// A change in winning chances below this many percentage points is not worth a sentence.
const NOTABLE_SWING_PCT: i64 = 5;

/// A think this long, or a clock this low, is worth the Competitor's attention.
const NOTABLE_THINK_MS: u64 = 20_000;
const NOTABLE_CLOCK_MS: u64 = 60_000;

fn text(value: impl Into<String>) -> Span {
    Span::Text { text: value.into() }
}

fn square(sq: Square) -> Span {
    Span::Square {
        text: sq.to_string(),
        square: sq.to_string(),
    }
}

fn pct(ep: f64) -> i64 {
    (ep.clamp(0.0, 1.0) * 100.0).round() as i64
}

/// Where the mover stands, in words a player uses. Read off expected points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    Lost,
    Worse,
    Level,
    Better,
    Winning,
}

/// At or above this expected score the mover is winning (about +3 on the Lichess curve).
const WINNING_EP: f64 = 0.75;
/// At or above this the mover is better (about +1).
const BETTER_EP: f64 = 0.60;
/// Above this and below `BETTER_EP` the game is level.
const LEVEL_EP: f64 = 0.40;
/// Above this and at or below `LEVEL_EP` the mover is worse; at or below it, lost.
const WORSE_EP: f64 = 0.25;

fn standing(ep: f64) -> Standing {
    if ep >= WINNING_EP {
        Standing::Winning
    } else if ep >= BETTER_EP {
        Standing::Better
    } else if ep > LEVEL_EP {
        Standing::Level
    } else if ep > WORSE_EP {
        Standing::Worse
    } else {
        Standing::Lost
    }
}

/// Where a player stands at an expected score, as a clause: "you are winning", "the game is level".
pub(crate) fn standing_text(actor: &crate::actor::Actor, ep: f64) -> String {
    let state = match standing(ep) {
        Standing::Winning => "winning",
        Standing::Better => "better",
        Standing::Level => return "the game is level".to_string(),
        Standing::Worse => "worse",
        Standing::Lost => "losing",
    };
    format!("{} {} {state}", actor.lower, actor.is())
}

/// [`standing_text`] in the past tense.
pub(crate) fn standing_then(actor: &crate::actor::Actor, ep: f64) -> String {
    let now = standing_text(actor, ep);
    if standing(ep) == Standing::Level {
        "the game was level".to_string()
    } else {
        now.replacen(
            &format!(" {} ", actor.is()),
            &format!(" {} ", actor.was()),
            1,
        )
    }
}

/// [`standing_text`], or the forced mate when the score is one.
pub(crate) fn outcome(
    actor: &crate::actor::Actor,
    other: &crate::actor::Actor,
    score: Score,
    ep: f64,
) -> String {
    let mate = |side: &crate::actor::Actor, n: u64| {
        format!("{} {} a forced mate in {n}", side.lower, side.has())
    };
    match (mate_for(score), mate_against(score)) {
        (Some(n), _) if n > 0 => mate(actor, n),
        (_, Some(n)) if n > 0 => mate(other, n),
        _ => standing_text(actor, ep),
    }
}

pub(crate) fn is_level(ep: f64) -> bool {
    standing(ep) == Standing::Level
}

pub(crate) fn is_winning(ep: f64) -> bool {
    standing(ep) == Standing::Winning
}

/// Moves to the mover's own forced mate, when the score is one.
fn mate_for(score: Score) -> Option<u64> {
    match score {
        Score::Mate(moves) if moves > 0 => Some(u64::from(moves.unsigned_abs())),
        _ => None,
    }
}

/// Moves to the opponent's forced mate, when the score is one.
fn mate_against(score: Score) -> Option<u64> {
    match score {
        Score::Mate(moves) if moves < 0 => Some(u64::from(moves.unsigned_abs())),
        _ => None,
    }
}

type Pool = (&'static str, &'static [&'static str], Slots);

/// One more sentence after "why", saying what the move did to the game: a winning position thrown
/// away, a mate allowed, an edge kept. The sentence is picked by how the mover's standing changed,
/// so a mate in one reads as a mate in one, not as two percentages. The exact numbers stay in the
/// "More" rows.
///
/// `why_key` is the pool the why sentence came from, so the two sentences never say the same
/// thing. Empty for book and forced moves, for moves that mate, and when nothing changed enough to
/// be worth a sentence.
pub(crate) fn follow_up(ctx: &PlyCtx, why_key: &str, varier: &mut Varier) -> Vec<Span> {
    if matches!(ctx.class, MoveClass::Book | MoveClass::Forced) || ctx.is_mate {
        return Vec::new();
    }
    let chosen = if ctx.class.retry_eligible() {
        error_stakes(ctx, why_key)
    } else if matches!(ctx.class, MoveClass::Brilliant | MoveClass::Great) {
        good_stakes(ctx)
    } else {
        None
    };
    let Some((key, pool, slots)) = chosen else {
        return Vec::new();
    };
    // A brief coach says what it cost only when it cost a lot.
    if ctx.voice.detail == CoachDetail::Brief
        && !matches!(
            ctx.class,
            MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
        )
    {
        return Vec::new();
    }
    let own = persona::pool(ctx.voice.persona, key);
    let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x4000_0004);
    let Some(rendered) = copy::say_own(varier, key, own, pool, &slots, hash) else {
        return Vec::new();
    };
    let mut spans = vec![text(" ")];
    for span in rendered {
        copy::push(&mut spans, span);
    }
    spans
}

/// What an error cost, in order of what matters most: a mate against the mover, a forced mate the
/// mover let go, then the change of standing.
fn error_stakes(ctx: &PlyCtx, why_key: &str) -> Option<Pool> {
    let before = standing(ctx.ep_before);
    let after = standing(ctx.ep_after);
    let mut slots = ctx.actor_slots();

    // The opponent can now mate.
    let mate_next = ctx.mate_reply.is_some() || mate_against(ctx.score_after) == Some(1);
    let against = if mate_next {
        Some(1)
    } else {
        mate_against(ctx.score_after)
    };
    if let Some(now) = against {
        // Already being mated: only a quicker mate is news.
        if let Some(was) = mate_against(ctx.score_before) {
            if now >= was {
                return None;
            }
            slots.n = was;
            slots.n2 = now;
            return Some(("stakes_mate_sooner", copy::STAKES_MATE_SOONER, slots));
        }
        if now == 1 {
            if why_key == crate::ply::WHY_MATE_IN_ONE_KEY {
                // The why sentence named the mate; say what the position was worth before it.
                return match before {
                    Standing::Winning => Some((
                        "stakes_mate_next_from_winning",
                        copy::STAKES_MATE_NEXT_FROM_WINNING,
                        slots,
                    )),
                    Standing::Better => Some((
                        "stakes_mate_next_from_ahead",
                        copy::STAKES_MATE_NEXT_FROM_AHEAD,
                        slots,
                    )),
                    Standing::Level | Standing::Worse => Some((
                        "stakes_mate_next_from_open",
                        copy::STAKES_MATE_NEXT_FROM_OPEN,
                        slots,
                    )),
                    Standing::Lost => None,
                };
            }
            slots.san2 = ctx.mate_reply.clone();
            return Some(("stakes_mate_next", copy::STAKES_MATE_NEXT, slots));
        }
        slots.n = now;
        return Some(if before >= Standing::Better {
            (
                "stakes_mate_against_from_ahead",
                copy::STAKES_MATE_AGAINST_FROM_AHEAD,
                slots,
            )
        } else {
            ("stakes_mate_against", copy::STAKES_MATE_AGAINST, slots)
        });
    }

    // The mover had a forced mate.
    if let Some(was) = mate_for(ctx.score_before) {
        if let Some(now) = mate_for(ctx.score_after) {
            if now <= was {
                return None;
            }
            slots.n = was;
            slots.n2 = now;
            return Some(("stakes_mate_slower", copy::STAKES_MATE_SLOWER, slots));
        }
        return Some(match after {
            Standing::Winning => (
                "stakes_mate_gone_winning",
                copy::STAKES_MATE_GONE_WINNING,
                slots,
            ),
            Standing::Better => ("stakes_mate_gone_edge", copy::STAKES_MATE_GONE_EDGE, slots),
            _ => (
                "stakes_mate_gone_thrown",
                copy::STAKES_MATE_GONE_THROWN,
                slots,
            ),
        });
    }

    // An ordinary change of standing.
    let drop = pct(ctx.ep_before) - pct(ctx.ep_after);
    let pool: (&'static str, &'static [&'static str]) = match (before, after) {
        _ if after > before => return None,
        // A small swing that happens to cross a line is not worth a sentence.
        _ if drop < NOTABLE_SWING_PCT => return None,
        (Standing::Winning, Standing::Winning) => {
            ("stakes_still_winning", copy::STAKES_STILL_WINNING)
        }
        (Standing::Better, Standing::Better) => ("stakes_smaller_edge", copy::STAKES_SMALLER_EDGE),
        (Standing::Level, Standing::Level) => ("stakes_still_level", copy::STAKES_STILL_LEVEL),
        (Standing::Worse, Standing::Worse) => ("stakes_deeper", copy::STAKES_DEEPER),
        // Telling a player in a lost position that it got more lost helps nobody.
        (Standing::Lost, Standing::Lost) => return None,
        (Standing::Winning, Standing::Better) => ("stakes_win_slips", copy::STAKES_WIN_SLIPS),
        (Standing::Winning | Standing::Better, Standing::Level) => {
            ("stakes_edge_gone", copy::STAKES_EDGE_GONE)
        }
        (Standing::Winning, Standing::Lost) => ("stakes_win_to_loss", copy::STAKES_WIN_TO_LOSS),
        (Standing::Winning | Standing::Better, _) => ("stakes_turned", copy::STAKES_TURNED),
        (Standing::Level, Standing::Worse) => ("stakes_tips", copy::STAKES_TIPS),
        (Standing::Level, _) => ("stakes_level_to_lost", copy::STAKES_LEVEL_TO_LOST),
        (Standing::Worse, _) => ("stakes_worse_to_lost", copy::STAKES_WORSE_TO_LOST),
        (Standing::Lost, _) => return None,
    };
    Some((pool.0, pool.1, slots))
}

/// What a Brilliant or Great move secured.
fn good_stakes(ctx: &PlyCtx) -> Option<Pool> {
    let mut slots = ctx.actor_slots();
    if let Some(moves) = mate_for(ctx.score_after) {
        if moves == 1 {
            return Some(("stakes_good_mate_next", copy::STAKES_GOOD_MATE_NEXT, slots));
        }
        slots.n = moves;
        return Some(("stakes_good_mate", copy::STAKES_GOOD_MATE, slots));
    }
    // A sound sacrifice can show a dip before the engine sees it through; say nothing then.
    if pct(ctx.ep_after) + NOTABLE_SWING_PCT <= pct(ctx.ep_before) {
        return None;
    }
    let pool: (&'static str, &'static [&'static str]) = match standing(ctx.ep_after) {
        Standing::Winning => ("stakes_good_winning", copy::STAKES_GOOD_WINNING),
        Standing::Better => ("stakes_good_edge", copy::STAKES_GOOD_EDGE),
        Standing::Level => ("stakes_good_holds", copy::STAKES_GOOD_HOLDS),
        Standing::Worse | Standing::Lost => ("stakes_good_hangs_on", copy::STAKES_GOOD_HANGS_ON),
    };
    Some((pool.0, pool.1, slots))
}

/// The extra rows for the "More" section, in reading order.
/// `has_time_clause` says the note already talks about the clock, so the clock row is left out.
pub(crate) fn rows(ctx: &PlyCtx, has_time_clause: bool) -> Vec<Vec<Span>> {
    let mut rows = Vec::new();
    rows.push(chances_row(ctx));
    if let Some(change) = PositionChange::played(ctx) {
        rows.extend(
            [
                capture_row(&change),
                check_row(&change),
                attack_idea(&change),
            ]
            .into_iter()
            .flatten(),
        );
    }
    if let Some(row) = activity_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = pawn_structure(ctx.after.board(), ctx.to) {
        rows.push(row);
    }
    if let Some(row) = development_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = king_row(ctx) {
        rows.push(row);
    }
    rows.push(material_row(ctx));
    if let Some(row) = cause_row(ctx) {
        rows.push(row);
    }
    if !has_time_clause && let Some(row) = clock_row(ctx) {
        rows.push(row);
    }
    rows
}

/// The board facts this personality brings up first. All of them are rows the "More" section can
/// show too; a personality only decides which come first and which it leaves alone.
pub(crate) fn facts(ctx: &PlyCtx, persona: CoachPersona) -> Vec<Vec<Span>> {
    let change = PositionChange::played(ctx);
    let change = change.as_ref();
    let error = ctx.class.retry_eligible();
    // Only a retreat can explain an error, and only a better post can explain a good move.
    // A move that gives a pawn or a square away is described in the note itself. For a good move a
    // retreat or a weak pawn would read as criticism, so those rows stay in "More".
    let activity = || activity_row(ctx).filter(|_| error != is_more_active(ctx));
    let structure = || {
        pawn_structure(ctx.after.board(), ctx.to)
            .filter(|_| error || !is_weak_pawn(ctx.after.board(), ctx.to))
    };
    let king = || king_row(ctx).filter(|_| error);
    // Only a move that changes the figures makes them worth repeating.
    let material = || {
        ctx.before
            .board()
            .role_at(ctx.to)
            .map(|_| material_row(ctx))
    };
    let development = || {
        let home = ctx.moved.color.relative_rank(Rank::First);
        development_row(ctx).filter(|_| {
            !error && ctx.from.rank() == home && home_minor(ctx.moved.role, ctx.from.file())
        })
    };
    let clock = || {
        clock_row(ctx).filter(|_| {
            ctx.think_ms.is_some_and(|ms| ms >= NOTABLE_THINK_MS)
                || ctx.clock_ms.is_some_and(|ms| ms < NOTABLE_CLOCK_MS)
        })
    };
    let threat = || crate::ply::threat_row(ctx).filter(|_| error);
    let rows: Vec<Option<Vec<Span>>> = match persona {
        CoachPersona::Classic => vec![activity(), structure(), development(), material()],
        CoachPersona::Mentor => vec![
            threat(),
            king(),
            development(),
            change.and_then(attack_idea),
            activity(),
        ],
        CoachPersona::Tactician => vec![
            threat(),
            change.and_then(check_row),
            change.and_then(attack_idea),
            change.and_then(capture_row),
        ],
        CoachPersona::Strategist => vec![structure(), king(), activity(), development()],
        CoachPersona::Competitor => vec![clock(), error.then(|| chances_row(ctx)), material()],
    };
    rows.into_iter().flatten().collect()
}

/// Rows that start with their own label ("clock: ...") and state a figure, not a reason.
pub(crate) fn is_labelled(row: &[Span]) -> bool {
    matches!(row.first(), Some(Span::Text { text }) if [
        "clock: ",
        "development: ",
        "material",
        "winning chances",
    ]
    .iter()
    .any(|label| text.starts_with(label)))
}

/// The numbers behind a note, for the answer to "Why?".
pub(crate) fn why_rows(ctx: &PlyCtx) -> Vec<Vec<Span>> {
    let mut rows: Vec<Vec<Span>> = cause_row(ctx).into_iter().collect();
    if ctx.class.retry_eligible() {
        rows.extend(crate::ply::threat_row(ctx));
        rows.push(chances_row(ctx));
    }
    rows
}

/// The same board facts are available for the played move and a legal engine alternative.
struct PositionChange<'a> {
    before: &'a Chess,
    after: &'a Chess,
    played: Move,
    moved: Piece,
    from: Square,
    to: Square,
    phase: Phase,
    perspective: &'a Perspective,
    /// Where this ply stands in the rotation of wordings ([`copy::wording`]).
    turn: u64,
}

impl<'a> PositionChange<'a> {
    fn new(
        before: &'a Chess,
        after: &'a Chess,
        played: Move,
        phase: Phase,
        perspective: &'a Perspective,
        turn: u64,
    ) -> Option<Self> {
        let from = played.from()?;
        let moved = before.board().piece_at(from)?;
        let to = if played.is_castle() {
            after.board().king_of(moved.color)?
        } else {
            played.to()
        };
        Some(Self {
            before,
            after,
            played,
            moved,
            from,
            to,
            phase,
            perspective,
            turn,
        })
    }

    fn played(ctx: &'a PlyCtx) -> Option<Self> {
        let played = crate::brilliant::move_in(&ctx.before, &ctx.uci)?;
        Self::new(
            &ctx.before,
            &ctx.after,
            played,
            ctx.phase,
            &ctx.perspective,
            ctx.wording_turn(),
        )
    }
}

pub(crate) mod ideas;

fn castling_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let side = ctx.played.castling_side()?;
    Some(vec![
        text("castling brings the king to "),
        square(ctx.to),
        text(" and the rook to "),
        square(side.rook_to(ctx.moved.color)),
        text("."),
    ])
}

pub(crate) fn answered_attack(ctx: &PlyCtx) -> Option<Vec<Span>> {
    let (san, uci) = ctx.engine_reply.as_ref()?;
    let reply = crate::brilliant::move_in(&ctx.after, uci)?;
    let target = reply.from()?;
    let threat = ctx.after.clone().swap_turn().ok()?;
    if !threat
        .capture_moves()
        .into_iter()
        .any(|mv| mv.from() == Some(ctx.to) && mv.to() == target && capture_gain(&threat, mv) > 0)
    {
        return None;
    }
    let after_reply = ctx.after.clone().play(reply).ok()?;
    let change = PositionChange::new(
        &ctx.after,
        &after_reply,
        reply,
        ctx.phase,
        &ctx.perspective,
        ctx.wording_turn(),
    )?;
    escape_idea(&change)?;
    let defender = ctx.perspective.of(ctx.after.turn());
    Some(vec![
        text(format!("the {} on ", piece_name(ctx.moved.role))),
        square(ctx.to),
        text(format!(" attacks the {} on ", piece_name(reply.role()))),
        square(target),
        text(format!(
            ", but {} can move it out of the attack with ",
            defender.lower
        )),
        Span::Move {
            san: san.clone(),
            uci: uci.clone(),
        },
        text("."),
    ])
}

/// Concrete structural explanation for a non-tactical error: allowing an engine reply that forces a
/// damaging pawn recapture, inflicting self-damaging pawn structure on a capture, or conceding a
/// passed pawn that the engine's best move avoided.
pub(crate) fn structural_error_idea(ctx: &PlyCtx) -> Option<Vec<Span>> {
    let (_, best_uci) = ctx.best.as_ref()?;
    let best_mv = crate::brilliant::move_in(&ctx.before, best_uci)?;
    let after_best = ctx.before.clone().play(best_mv).ok()?;

    if let Some(spans) = allowed_forced_pawn_recapture(ctx, &after_best) {
        return Some(spans);
    }

    let played = PositionChange::played(ctx)?;
    let best_change = PositionChange::new(
        &ctx.before,
        &after_best,
        best_mv,
        ctx.phase,
        &ctx.perspective,
        ctx.wording_turn(),
    )?;
    let us = played.moved.color;

    if played.moved.role == Role::Pawn
        && played.played.is_capture()
        && played.played.promotion().is_none()
        && !has_sound_capture_on(played.after, played.to)
    {
        let own = side_pawn_delta(played.before, played.after, played.played, us);
        if own.has_damage() {
            let best_own = side_pawn_delta(best_change.before, best_change.after, best_mv, us);
            if !same_damage(&own, &best_own) {
                return capture_row(&played);
            }
        }
    }

    if played.moved.role == Role::Pawn
        && played.played.promotion().is_none()
        && !has_sound_capture_on(played.after, played.to)
    {
        let enemy = side_pawn_delta(played.before, played.after, played.played, !us);
        let own = side_pawn_delta(played.before, played.after, played.played, us);
        if !enemy.new_passers.is_empty() && own.new_passers.is_empty() {
            let best_enemy = side_pawn_delta(best_change.before, best_change.after, best_mv, !us);
            if enemy
                .new_passers
                .iter()
                .any(|sq| !best_enemy.new_passers.contains(sq))
            {
                let mut spans = vec![text("moving the pawn to "), square(played.to)];
                let clause = passed_clause(&enemy.new_passers, Some(!us), true, &ctx.perspective);
                copy::push(&mut spans, text(" "));
                for span in clause {
                    copy::push(&mut spans, span);
                }
                copy::push(&mut spans, text("."));
                return Some(spans);
            }
        }
    }

    None
}

fn allowed_forced_pawn_recapture(ctx: &PlyCtx, after_best: &Chess) -> Option<Vec<Span>> {
    let (reply_san, reply_uci) = ctx.engine_reply.as_ref()?;
    let reply = crate::brilliant::move_in(&ctx.after, reply_uci)?;
    let after_reply = ctx.after.clone().play(reply).ok()?;
    let reply_change = PositionChange::new(
        &ctx.after,
        &after_reply,
        reply,
        ctx.phase,
        &ctx.perspective,
        ctx.wording_turn(),
    )?;
    let forced = forced_pawn_recapture(&reply_change)?;
    if !forced.must_recapture || !forced.defender_delta.has_damage() {
        return None;
    }
    if let Some(best_reply) = crate::brilliant::move_in(after_best, reply_uci)
        && let Ok(after_best_reply) = after_best.clone().play(best_reply)
        && let Some(best_reply_change) = PositionChange::new(
            after_best,
            &after_best_reply,
            best_reply,
            ctx.phase,
            &ctx.perspective,
            ctx.wording_turn(),
        )
        && let Some(best_forced) = forced_pawn_recapture(&best_reply_change)
        && same_damage(&forced.defender_delta, &best_forced.defender_delta)
    {
        return None;
    }

    let clauses = forced_recapture_clauses(&forced, false, &ctx.perspective);
    if clauses.is_empty() {
        return None;
    }
    let defender = ctx.perspective.of(forced.defender);
    let mut spans = vec![
        text("this allows "),
        Span::Move {
            san: reply_san.clone(),
            uci: reply_uci.clone(),
        },
        text(format!(", forcing {} to recapture with ", defender.lower)),
    ];
    match &forced.single {
        Some((san, uci)) => copy::push(
            &mut spans,
            Span::Move {
                san: san.clone(),
                uci: uci.clone(),
            },
        ),
        None => copy::push(&mut spans, text("a pawn")),
    }
    copy::push(&mut spans, text(", "));
    push_clauses(&mut spans, clauses);
    copy::push(&mut spans, text("."));
    Some(spans)
}

fn escape_idea(change: &PositionChange<'_>) -> Option<Vec<Span>> {
    if change.played.is_capture() || change.moved.role == Role::King {
        return None;
    }
    let threat = change.before.clone().swap_turn().ok()?;
    let attack = threat
        .capture_moves()
        .into_iter()
        .find(|mv| mv.to() == change.from && capture_gain(&threat, *mv) > 0)?;
    if change
        .after
        .capture_moves()
        .into_iter()
        .any(|mv| mv.to() == change.to && capture_gain(change.after, mv) > 0)
    {
        return None;
    }
    Some(vec![
        text(format!(
            "the {} moves out of the {}’s attack, from ",
            piece_name(change.moved.role),
            piece_name(attack.role())
        )),
        square(change.from),
        text(" to "),
        square(change.to),
        text("."),
    ])
}

fn check_evasion_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    if !ctx.before.is_check() {
        return None;
    }

    let played = ctx.played;
    let piece = piece_name(ctx.moved.role);
    let action = if played.is_capture() {
        "answers the check by capturing on"
    } else if ctx.moved.role == Role::King {
        "steps out of check to"
    } else {
        "blocks the check on"
    };
    Some(vec![
        text(format!("the {piece} {action} ")),
        square(ctx.to),
        text("."),
    ])
}

fn promotion_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let role = ctx.played.promotion()?;
    Some(vec![
        text(format!("the pawn promotes to a {} on ", piece_name(role))),
        square(ctx.to),
        text("."),
    ])
}

fn fianchetto_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let (wing, bishop_file, centre_file) = match ctx.to.file() {
        File::G => ("kingside", File::F, File::E),
        File::B => ("queenside", File::C, File::D),
        _ => return None,
    };
    let us = ctx.moved.color;
    let relative = |file, rank| Square::from_coords(file, us.relative_rank(rank));
    let home = relative(bishop_file, Rank::First);
    let flank = ctx.to.file();
    let entry = relative(flank, Rank::Second);
    let board = ctx.after.board();
    if ctx.played.is_capture() {
        return None;
    }
    if ctx.moved.role == Role::Pawn
        && ctx.from == entry
        && board.piece_at(home) == Some(Role::Bishop.of(us))
    {
        return Some(vec![
            text("the pawn clears "),
            square(entry),
            text(format!(" for a possible {wing} fianchetto.")),
        ]);
    }
    if ctx.moved.role != Role::Bishop
        || ctx.from != home
        || ctx.to != entry
        || ![Rank::Third, Rank::Fourth]
            .iter()
            .any(|&rank| board.piece_at(relative(flank, rank)) == Some(Role::Pawn.of(us)))
    {
        return None;
    }

    let mut why = vec![
        text("the bishop develops to "),
        square(entry),
        text(format!(
            ", completing the {wing} fianchetto on the long diagonal."
        )),
    ];
    let inside = relative(bishop_file, Rank::Third);
    if let Some(piece) = board.role_at(inside) {
        why.extend([
            text(format!(" The {} on ", piece_name(piece))),
            square(inside),
            text(" currently blocks the diagonal."),
        ]);
    } else {
        why.extend([
            text(" Its line reaches "),
            square(relative(centre_file, Rank::Fourth)),
            text("."),
        ]);
    }
    Some(why)
}

fn development_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let home_rank = ctx.moved.color.relative_rank(Rank::First);
    if ctx.phase != Phase::Opening
        || ctx.from.rank() != home_rank
        || ctx.to.rank() == home_rank
        || !home_minor(ctx.moved.role, ctx.from.file())
    {
        return None;
    }

    Some(vec![
        text(format!(
            "this develops the {} from ",
            piece_name(ctx.moved.role)
        )),
        square(ctx.from),
        text(" to "),
        square(ctx.to),
        text("."),
    ])
}

fn center_pawn_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    if ctx.phase != Phase::Opening
        || ctx.moved.role != Role::Pawn
        || ctx.from.file() != ctx.to.file()
        || !matches!(ctx.to, Square::D4 | Square::E4 | Square::D5 | Square::E5)
    {
        return None;
    }

    let neighbor = if ctx.to.file() == File::D {
        File::E
    } else {
        File::D
    };
    let covered = (ctx.after.board().attacks_from(ctx.to) & file_mask(neighbor)).single_square()?;
    Some(vec![
        text("the pawn occupies the centre on "),
        square(ctx.to),
        text(" and covers "),
        square(covered),
        text("."),
    ])
}

fn chances_row(ctx: &PlyCtx) -> Vec<Span> {
    let before = pct(ctx.ep_before);
    let after = pct(ctx.ep_after);
    let mut spans = vec![text(format!(
        "winning chances for {}: {before}% before the move, {after}% after it",
        ctx.mover().lower
    ))];
    if let Some(best) = ctx.ep_if_best
        && ctx.has_better_move()
        && pct(best) > after
    {
        copy::push(
            &mut spans,
            text(format!(" ({}% with the engine's move)", pct(best))),
        );
    }
    copy::push(&mut spans, text("."));
    spans
}

fn capture_row(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let played = ctx.played;
    let taken = played.capture()?;
    let taken_square = if played.is_en_passant() {
        Square::from_coords(ctx.to.file(), ctx.from.rank())
    } else {
        ctx.to
    };
    let mut spans = vec![
        text(format!("the {} on ", piece_name(ctx.moved.role))),
        square(ctx.from),
        text(format!(" takes the {} on ", piece_name(taken))),
        square(taken_square),
    ];
    let gain = capture_gain(ctx.before, played);
    if let Some(forced) = forced_pawn_recapture(ctx) {
        copy::push(
            &mut spans,
            text(match gain {
                0 => ", an even exchange.",
                _ => ".",
            }),
        );
        let finite = !forced.must_recapture;
        let clauses = forced_recapture_clauses(&forced, finite, ctx.perspective);
        if !clauses.is_empty() {
            if forced.must_recapture {
                let defender = ctx.perspective.of(forced.defender);
                copy::push(
                    &mut spans,
                    text(format!(
                        " {} {} to recapture with ",
                        defender.cap,
                        defender.has()
                    )),
                );
                match &forced.single {
                    Some((san, uci)) => copy::push(
                        &mut spans,
                        Span::Move {
                            san: san.clone(),
                            uci: uci.clone(),
                        },
                    ),
                    None => copy::push(&mut spans, text("a pawn")),
                }
                copy::push(&mut spans, text(", "));
            } else {
                copy::push(&mut spans, text(" Recapturing with "));
                match &forced.single {
                    Some((san, uci)) => copy::push(
                        &mut spans,
                        Span::Move {
                            san: san.clone(),
                            uci: uci.clone(),
                        },
                    ),
                    None => copy::push(&mut spans, text("a pawn")),
                }
                copy::push(&mut spans, text(" "));
            }
            push_clauses(&mut spans, clauses);
            copy::push(&mut spans, text("."));
        }
        return Some(spans);
    }

    let clauses = direct_capture_clauses(ctx, gain);
    if clauses.is_empty() {
        copy::push(
            &mut spans,
            text(match gain {
                0 => ", an even exchange.",
                _ => ".",
            }),
        );
    } else {
        copy::push(
            &mut spans,
            text(match gain {
                0 => ", an even exchange, ",
                _ => ", ",
            }),
        );
        push_clauses(&mut spans, clauses);
        copy::push(&mut spans, text("."));
    }
    Some(spans)
}

fn check_row(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    if !ctx.after.is_check() || ctx.after.is_checkmate() {
        return None;
    }
    let replies = ctx.after.legal_moves().len();
    let king = ctx.after.board().king_of(!ctx.moved.color)?;
    let defender = ctx.perspective.of(ctx.after.turn());
    Some(vec![
        text("it gives check to the king on "),
        square(king),
        text(match replies {
            1 => format!(
                ". {} {} only one legal reply.",
                defender.cap,
                defender.has()
            ),
            n => format!(". {} {} {n} legal replies.", defender.cap, defender.has()),
        }),
    ])
}

/// Look for a retreat or an even trade for the minor piece attacked by a pawn push.
fn pawn_kick(ctx: &PositionChange<'_>, target: Square, role: Role) -> Vec<Span> {
    let mut retreats = false;
    let mut trade = None;
    for reply in ctx.after.legal_moves() {
        if reply.from() != Some(target) {
            continue;
        }
        let Ok(next) = ctx.after.clone().play(reply) else {
            continue;
        };
        let recaptures = next.capture_moves();
        let can_recapture = recaptures.iter().any(|mv| mv.to() == reply.to());
        match reply.capture() {
            None if !can_recapture => retreats = true,
            Some(taken)
                if trade.is_none()
                    && matches!(taken, Role::Bishop | Role::Knight)
                    && can_recapture
                    && capture_gain(ctx.after, reply) == 0 =>
            {
                trade = Some((taken, reply));
            }
            _ => {}
        }
    }

    let mut spans = vec![
        text("the pawn on "),
        square(ctx.to),
        text(format!(" kicks the {} on ", piece_name(role))),
        square(target),
        text("."),
    ];
    let side = &ctx.perspective.of(ctx.after.turn()).cap;
    if let Some((taken, reply)) = trade {
        let san = shakmaty::san::SanPlus::from_move(ctx.after.clone(), reply).to_string();
        let choice = if retreats {
            "retreat or trade"
        } else {
            "trade"
        };
        spans.extend([
            text(format!(
                " {side} can {choice} it for the {} on ",
                piece_name(taken)
            )),
            square(reply.to()),
            text(" with "),
            Span::Move {
                san,
                uci: helpers::uci_of(reply),
            },
            text("."),
        ]);
    } else if retreats {
        spans.push(text(format!(
            " {side} can retreat the {}.",
            piece_name(role)
        )));
    }
    spans
}

/// New threats to win pieces with the piece that moved. Test legal captures and the exchange
/// on each target so a pinned attacker or an unsound capture does not produce a threat.
fn attack_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let board = ctx.after.board();
    let opposing_pieces = board.by_color(ctx.after.turn()) & !(board.pawns() | board.kings());
    if ctx.played.is_castle() || (board.attacks_from(ctx.to) & opposing_pieces).is_empty() {
        return None;
    }
    let moved = board.piece_at(ctx.to)?;
    let earlier_attacks = ctx.before.board().attacks_from(ctx.from);
    let threat = ctx.after.clone().swap_turn().ok()?;
    let mut targets: Vec<(Square, Role)> = threat
        .capture_moves()
        .into_iter()
        .filter(|mv| mv.from() == Some(ctx.to))
        .filter_map(|mv| {
            let role = mv.capture()?;
            let target = mv.to();
            let was_attacked = moved.role == ctx.moved.role && earlier_attacks.contains(target);
            (role != Role::Pawn && !was_attacked && capture_gain(&threat, mv) > 0)
                .then_some((target, role))
        })
        .collect();
    if targets.is_empty()
        || ctx.after.is_game_over()
        || ctx
            .after
            .capture_moves()
            .into_iter()
            .any(|mv| mv.to() == ctx.to && capture_gain(ctx.after, mv) >= 0)
    {
        return None;
    }
    if let [(target, role @ (Role::Bishop | Role::Knight))] = targets.as_slice()
        && ctx.moved.role == Role::Pawn
        && moved.role == Role::Pawn
        && ctx.from.file() == ctx.to.file()
    {
        return Some(pawn_kick(ctx, *target, *role));
    }

    targets.sort_by_key(|(sq, role)| (-helpers::value(*role), *sq));
    targets.dedup();
    targets.truncate(3);
    let mut spans = vec![
        text(format!("the {} on ", piece_name(moved.role))),
        square(ctx.to),
        text(" now attacks "),
    ];
    for (index, (sq, role)) in targets.iter().enumerate() {
        if index > 0 {
            spans.push(text(if index + 1 == targets.len() {
                " and "
            } else {
                ", "
            }));
        }
        spans.push(text(format!("the {} on ", piece_name(*role))));
        spans.push(square(*sq));
    }
    spans.push(text("."));
    Some(spans)
}

/// How many squares a piece reaches, not counting squares its own side occupies.
fn reach(board: &Board, sq: Square) -> usize {
    let Some(color) = board.color_at(sq) else {
        return 0;
    };
    (board.attacks_from(sq) & !board.by_color(color)).count()
}

/// Doubled, or isolated without being passed.
fn is_weak_pawn(board: &Board, sq: Square) -> bool {
    let Some(color) = board.color_at(sq) else {
        return false;
    };
    let ours = board.pawns() & board.by_color(color);
    (ours & file_mask(sq.file())).count() > 1
        || (ours & neighbour_files(sq.file())).is_empty() && !is_front_passed_pawn(board, color, sq)
}

fn is_more_active(ctx: &PlyCtx) -> bool {
    reach(ctx.after.board(), ctx.to) > reach(ctx.before.board(), ctx.from)
}

fn activity_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if matches!(ctx.moved.role, Role::Pawn | Role::King)
        || ctx.castled
        || ctx.before.board().role_at(ctx.to).is_some()
    {
        return None;
    }
    let before = reach(ctx.before.board(), ctx.from);
    let after = reach(ctx.after.board(), ctx.to);
    if before == after {
        return None;
    }
    let verdict = if after > before {
        "more active"
    } else {
        "less active"
    };
    Some(vec![
        text(format!(
            "the {} reaches {after} squares from ",
            piece_name(ctx.moved.role)
        )),
        square(ctx.to),
        text(format!(", against {before} from ")),
        square(ctx.from),
        text(format!(": {verdict}.")),
    ])
}

fn file_mask(file: File) -> Bitboard {
    Bitboard::from_file(file)
}

fn adjacent_files(file: File) -> Bitboard {
    [file.offset(-1), Some(file), file.offset(1)]
        .into_iter()
        .flatten()
        .fold(Bitboard::EMPTY, |acc, f| acc | file_mask(f))
}

fn neighbour_files(file: File) -> Bitboard {
    adjacent_files(file) & !file_mask(file)
}

fn pawns_on_file(board: &Board, color: Color, file: File) -> Vec<Square> {
    (board.pawns() & board.by_color(color) & file_mask(file))
        .into_iter()
        .collect()
}

fn relative_rank(color: Color, sq: Square) -> u32 {
    u32::from(color.relative_rank(sq.rank()))
}

fn non_pawn_material(board: &Board, color: Color) -> i32 {
    let m = board.material_side(color);
    3 * i32::from(m.knight)
        + 3 * i32::from(m.bishop)
        + 5 * i32::from(m.rook)
        + 9 * i32::from(m.queen)
}

/// Squares strictly ahead of `sq` from `color`'s side.
fn ahead(sq: Square, color: Color) -> Bitboard {
    let rank = u32::from(sq.rank());
    (0..8u32)
        .filter(|r| match color {
            Color::White => *r > rank,
            Color::Black => *r < rank,
        })
        .fold(Bitboard::EMPTY, |acc, r| {
            acc | Bitboard::from_rank(Rank::new(r))
        })
}

fn is_front_passed_pawn(board: &Board, color: Color, sq: Square) -> bool {
    let Some(piece) = board.piece_at(sq) else {
        return false;
    };
    if piece.color != color || piece.role != Role::Pawn {
        return false;
    }
    let same_file = board.pawns() & board.by_color(color) & file_mask(sq.file());
    let forward = ahead(sq, color);
    let enemy_blockers =
        board.pawns() & board.by_color(!color) & adjacent_files(sq.file()) & forward;
    enemy_blockers.is_empty() && (same_file & forward).is_empty()
}

fn has_sound_capture_on(pos: &Chess, target: Square) -> bool {
    pos.capture_moves()
        .into_iter()
        .any(|mv| mv.to() == target && capture_gain(pos, mv) >= 0)
}

fn has_sound_pawn_capture_on(pos: &Chess, target: Square) -> bool {
    pos.capture_moves().into_iter().any(|mv| {
        mv.to() == target
            && mv.role() == Role::Pawn
            && mv.promotion().is_none()
            && capture_gain(pos, mv) >= 0
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct PawnStack {
    file: File,
    squares: Vec<Square>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KingShelterImpact {
    king: Square,
    directly_in_front: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct SidePawnDelta {
    stack: Option<PawnStack>,
    stack_newly_isolated: bool,
    other_isolated: Vec<Square>,
    new_passers: Vec<Square>,
    king_shelter: Option<KingShelterImpact>,
}

impl SidePawnDelta {
    fn has_damage(&self) -> bool {
        self.stack.is_some() || !self.other_isolated.is_empty() || self.king_shelter.is_some()
    }
}

fn same_damage(left: &SidePawnDelta, right: &SidePawnDelta) -> bool {
    left.stack == right.stack
        && left.stack_newly_isolated == right.stack_newly_isolated
        && left.other_isolated == right.other_isolated
        && left.king_shelter == right.king_shelter
}

struct ForcedPawnRecapture {
    defender: Color,
    single: Option<(String, String)>,
    must_recapture: bool,
    defender_delta: SidePawnDelta,
    mover_passers: Vec<Square>,
}

fn weakens_king_shelter(
    before: &Chess,
    after: &Chess,
    defender: Color,
    pawn_from: Square,
) -> Option<KingShelterImpact> {
    let before_board = before.board();
    let after_board = after.board();
    let king = before_board.king_of(defender)?;
    if after_board.king_of(defender) != Some(king) {
        return None;
    }
    let kr = relative_rank(defender, king);
    if kr > 1 {
        return None;
    }
    let on_wing = matches!(
        king.file(),
        File::A | File::B | File::C | File::F | File::G | File::H
    );
    let directly_in_front = pawn_from.file() == king.file();
    if !on_wing && (before.castles().has_color(defender) || !directly_in_front) {
        return None;
    }
    if pawn_from.file().distance(king.file()) > 1 {
        return None;
    }
    let pr = relative_rank(defender, pawn_from);
    if pr != kr + 1 && pr != kr + 2 {
        return None;
    }
    let remaining_shield =
        (after_board.pawns() & after_board.by_color(defender) & file_mask(pawn_from.file()))
            .into_iter()
            .any(|sq| {
                let r = relative_rank(defender, sq);
                r == kr + 1 || r == kr + 2
            });
    if remaining_shield || non_pawn_material(after_board, !defender) < 5 {
        return None;
    }
    Some(KingShelterImpact {
        king,
        directly_in_front,
    })
}

fn side_pawn_delta(before: &Chess, after: &Chess, mv: Move, side: Color) -> SidePawnDelta {
    let before_board = before.board();
    let after_board = after.board();
    let moved_is_own_pawn =
        before.turn() == side && mv.role() == Role::Pawn && mv.promotion().is_none();
    let moved_from = mv.from();
    let moved_to = mv.to();

    let mut delta = SidePawnDelta::default();

    if moved_is_own_pawn && moved_from.map(Square::file) != Some(moved_to.file()) {
        let before_count = pawns_on_file(before_board, side, moved_to.file()).len();
        let after_on_file = pawns_on_file(after_board, side, moved_to.file());
        if after_on_file.len() > before_count && after_on_file.len() >= 2 {
            delta.stack = Some(PawnStack {
                file: moved_to.file(),
                squares: after_on_file,
            });
        }
        if let Some(from) = moved_from {
            delta.king_shelter = weakens_king_shelter(before, after, side, from);
        }
    }

    let ours_before = before_board.pawns() & before_board.by_color(side);
    let ours_after = after_board.pawns() & after_board.by_color(side);
    for file in File::ALL {
        let after_pawns = pawns_on_file(after_board, side, file);
        if after_pawns.is_empty() || (ours_after & neighbour_files(file)).any() {
            continue;
        }
        let had_pawns_before = (ours_before & file_mask(file)).any();
        let newly_isolated = if had_pawns_before {
            (ours_before & neighbour_files(file)).any()
        } else if moved_is_own_pawn && moved_to.file() == file {
            moved_from.is_some_and(|from| (ours_before & neighbour_files(from.file())).any())
        } else {
            false
        };
        if newly_isolated {
            if delta.stack.as_ref().is_some_and(|s| s.file == file) {
                delta.stack_newly_isolated = true;
            } else {
                delta.other_isolated.extend(after_pawns);
            }
        }
    }

    for sq in ours_after {
        if !is_front_passed_pawn(after_board, side, sq) {
            continue;
        }
        let already_passed = if moved_is_own_pawn && sq == moved_to {
            moved_from.is_some_and(|from| is_front_passed_pawn(before_board, side, from))
        } else {
            is_front_passed_pawn(before_board, side, sq)
        };
        if !already_passed {
            delta.new_passers.push(sq);
        }
    }

    delta
}

/// Detect when a sound capture leaves the opponent with only pawn recapture(s) on the capture
/// square and every sound recapture damages pawn structure, exposes the king, or frees a passer.
fn forced_pawn_recapture(change: &PositionChange<'_>) -> Option<ForcedPawnRecapture> {
    change.played.capture()?;
    let gain = capture_gain(change.before, change.played);
    if gain < 0 || change.after.is_game_over() || helpers::mating_reply(change.after).is_some() {
        return None;
    }

    let recaptures: Vec<(Move, i32)> = change
        .after
        .capture_moves()
        .into_iter()
        .filter(|mv| mv.to() == change.to)
        .map(|mv| (mv, capture_gain(change.after, mv)))
        .collect();
    let best_gain = recaptures.iter().map(|(_, g)| *g).max()?;
    if best_gain <= 0 {
        return None;
    }
    let has_counter_capture = change
        .after
        .capture_moves()
        .into_iter()
        .any(|mv| mv.to() != change.to && capture_gain(change.after, mv) >= best_gain);
    if has_counter_capture {
        return None;
    }

    let best_recaptures: Vec<Move> = recaptures
        .iter()
        .filter(|(_, g)| *g == best_gain)
        .map(|(mv, _)| *mv)
        .collect();
    if best_recaptures.is_empty()
        || !best_recaptures
            .iter()
            .all(|mv| mv.role() == Role::Pawn && mv.promotion().is_none())
    {
        return None;
    }

    let us = change.moved.color;
    let them = change.after.turn();
    let mut deltas = Vec::with_capacity(best_recaptures.len());
    let mut mover_passer_sets = Vec::with_capacity(best_recaptures.len());
    for &recap in &best_recaptures {
        let after_recap = change.after.clone().play(recap).ok()?;
        let mut delta = side_pawn_delta(change.after, &after_recap, recap, them);
        if has_sound_capture_on(&after_recap, change.to) {
            if delta.stack_newly_isolated
                && let Some(stack) = &delta.stack
            {
                delta
                    .other_isolated
                    .extend(stack.squares.iter().copied().filter(|sq| *sq != change.to));
                delta
                    .other_isolated
                    .sort_by_key(|sq| (sq.file(), sq.rank()));
            }
            delta.stack = None;
            delta.stack_newly_isolated = false;
            delta.other_isolated.retain(|sq| *sq != change.to);
        }
        deltas.push(delta);
        mover_passer_sets.push(side_pawn_delta(change.after, &after_recap, recap, us).new_passers);
    }

    let first = &deltas[0];
    let stack = first
        .stack
        .as_ref()
        .filter(|s| deltas.iter().all(|d| d.stack.as_ref() == Some(*s)))
        .cloned();
    let stack_newly_isolated = stack.is_some() && deltas.iter().all(|d| d.stack_newly_isolated);
    let other_isolated: Vec<Square> = first
        .other_isolated
        .iter()
        .copied()
        .filter(|sq| deltas.iter().all(|d| d.other_isolated.contains(sq)))
        .collect();
    let king_shelter = first.king_shelter.and_then(|ks| {
        deltas
            .iter()
            .all(|d| d.king_shelter.is_some_and(|other| other.king == ks.king))
            .then_some(KingShelterImpact {
                king: ks.king,
                directly_in_front: deltas
                    .iter()
                    .all(|d| d.king_shelter.is_some_and(|other| other.directly_in_front)),
            })
    });
    let mover_passers: Vec<Square> = mover_passer_sets[0]
        .iter()
        .copied()
        .filter(|sq| mover_passer_sets.iter().all(|set| set.contains(sq)))
        .collect();

    let defender_delta = SidePawnDelta {
        stack,
        stack_newly_isolated,
        other_isolated,
        new_passers: Vec::new(),
        king_shelter,
    };
    if !defender_delta.has_damage() && mover_passers.is_empty() {
        return None;
    }

    let single = if best_recaptures.len() == 1 {
        helpers::san_of(change.after, &helpers::uci_of(best_recaptures[0]))
    } else {
        None
    };

    Some(ForcedPawnRecapture {
        defender: them,
        single,
        must_recapture: best_gain >= 3,
        defender_delta,
        mover_passers,
    })
}

fn direct_capture_clauses(ctx: &PositionChange<'_>, gain: i32) -> Vec<Vec<Span>> {
    let us = ctx.moved.color;
    let mover_pawn_stays = !has_sound_capture_on(ctx.after, ctx.to);
    let enemy_pawn_not_replaced = !has_sound_pawn_capture_on(ctx.after, ctx.to);
    let mut clauses = Vec::new();
    let mut own_passers_covered = false;

    if ctx.moved.role == Role::Pawn && ctx.played.promotion().is_none() && mover_pawn_stays {
        let own = side_pawn_delta(ctx.before, ctx.after, ctx.played, us);
        clauses.extend(delta_clauses(&own, None, false, ctx.perspective));
        own_passers_covered = true;
    }

    if gain >= 0 && enemy_pawn_not_replaced {
        let enemy = side_pawn_delta(ctx.before, ctx.after, ctx.played, !us);
        if !enemy.other_isolated.is_empty() {
            clauses.push(isolated_clause(
                &enemy.other_isolated,
                Some(!us),
                false,
                ctx.perspective,
            ));
        }
        if !own_passers_covered {
            let mut own_passers =
                side_pawn_delta(ctx.before, ctx.after, ctx.played, us).new_passers;
            if !mover_pawn_stays {
                own_passers.retain(|sq| *sq != ctx.to);
            }
            if !own_passers.is_empty() {
                clauses.push(passed_clause(&own_passers, None, false, ctx.perspective));
            }
        }
    }

    clauses
}

fn forced_recapture_clauses(
    forced: &ForcedPawnRecapture,
    finite: bool,
    perspective: &Perspective,
) -> Vec<Vec<Span>> {
    let mut clauses = delta_clauses(&forced.defender_delta, None, finite, perspective);
    if !forced.mover_passers.is_empty() {
        clauses.push(passed_clause(
            &forced.mover_passers,
            Some(!forced.defender),
            finite,
            perspective,
        ));
    }
    clauses
}

fn delta_clauses(
    delta: &SidePawnDelta,
    owner: Option<Color>,
    finite: bool,
    perspective: &Perspective,
) -> Vec<Vec<Span>> {
    let mut clauses = Vec::new();

    if let Some(stack) = &delta.stack {
        let mut clause = Vec::new();
        let n = stack.squares.len();
        if delta.stack_newly_isolated && delta.other_isolated.is_empty() {
            let verb = if finite { "leaves" } else { "leaving" };
            let adj = match n {
                2 => "doubled, isolated pawns on ",
                3 => "tripled, isolated pawns on ",
                _ => "stacked, isolated pawns on ",
            };
            copy::push(&mut clause, text(format!("{verb} {adj}")));
        } else {
            let lead = match (n, finite) {
                (2, false) => "doubling pawns on ".to_string(),
                (2, true) => "doubles pawns on ".to_string(),
                (3, false) => "tripling pawns on ".to_string(),
                (3, true) => "triples pawns on ".to_string(),
                (_, false) => format!("stacking {n} pawns on "),
                (_, true) => format!("stacks {n} pawns on "),
            };
            copy::push(&mut clause, text(lead));
        }
        push_squares(&mut clause, &stack.squares);
        clauses.push(clause);
    }

    if !delta.other_isolated.is_empty() {
        if delta.stack_newly_isolated {
            let verb = if finite { "isolates" } else { "isolating" };
            let noun = if delta.other_isolated.len() == 1 {
                "the pawn on "
            } else {
                "the pawns on "
            };
            let mut clause = vec![text(format!("{verb} them along with {noun}"))];
            push_squares(&mut clause, &delta.other_isolated);
            clauses.push(clause);
        } else {
            clauses.push(isolated_clause(
                &delta.other_isolated,
                owner,
                finite,
                perspective,
            ));
        }
    }

    if let Some(ks) = delta.king_shelter {
        let lead = match (ks.directly_in_front, finite) {
            (true, false) => "exposing the king on ",
            (true, true) => "exposes the king on ",
            (false, false) => "weakening the shelter around the king on ",
            (false, true) => "weakens the shelter around the king on ",
        };
        clauses.push(vec![text(lead), square(ks.king)]);
    }

    if !delta.new_passers.is_empty() {
        clauses.push(passed_clause(
            &delta.new_passers,
            owner,
            finite,
            perspective,
        ));
    }

    clauses
}

fn isolated_clause(
    squares: &[Square],
    owner: Option<Color>,
    finite: bool,
    perspective: &Perspective,
) -> Vec<Span> {
    let verb = if finite { "isolates" } else { "isolating" };
    let noun = if squares.len() == 1 { "pawn" } else { "pawns" };
    let subject = match owner {
        Some(side) => format!("{} {noun} on ", perspective.of(side).poss_lower),
        None => format!("the {noun} on "),
    };
    let mut spans = vec![text(format!("{verb} {subject}"))];
    push_squares(&mut spans, squares);
    spans
}

fn passed_clause(
    squares: &[Square],
    given_to: Option<Color>,
    finite: bool,
    perspective: &Perspective,
) -> Vec<Span> {
    let lead = match (given_to, squares.len() == 1, finite) {
        (Some(side), true, false) => {
            format!("giving {} a passed pawn on ", perspective.of(side).lower)
        }
        (Some(side), true, true) => {
            format!("gives {} a passed pawn on ", perspective.of(side).lower)
        }
        (Some(side), false, false) => {
            format!("giving {} passed pawns on ", perspective.of(side).lower)
        }
        (Some(side), false, true) => {
            format!("gives {} passed pawns on ", perspective.of(side).lower)
        }
        (None, true, false) => "creating a passed pawn on ".to_string(),
        (None, true, true) => "creates a passed pawn on ".to_string(),
        (None, false, false) => "creating passed pawns on ".to_string(),
        (None, false, true) => "creates passed pawns on ".to_string(),
    };
    let mut spans = vec![text(lead)];
    push_squares(&mut spans, squares);
    spans
}

fn push_squares(spans: &mut Vec<Span>, squares: &[Square]) {
    for (index, &sq) in squares.iter().enumerate() {
        if index > 0 {
            copy::push(
                spans,
                text(if index + 1 == squares.len() {
                    " and "
                } else {
                    ", "
                }),
            );
        }
        copy::push(spans, square(sq));
    }
}

/// Join consequence clauses with `, ` and a final `and` (using a serial comma for three or more
/// clauses so clauses that themselves contain `and` stay readable).
fn push_clauses(spans: &mut Vec<Span>, clauses: Vec<Vec<Span>>) {
    let len = clauses.len();
    for (index, clause) in clauses.into_iter().enumerate() {
        if index > 0 {
            copy::push(
                spans,
                text(if index + 1 == len {
                    if len >= 3 { ", and " } else { " and " }
                } else {
                    ", "
                }),
            );
        }
        for span in clause {
            copy::push(spans, span);
        }
    }
}

/// Describe the pawn that actually occupies the destination, including after captures.
fn pawn_structure(board: &Board, to: Square) -> Option<Vec<Span>> {
    let pawn = board.piece_at(to)?;
    if pawn.role != Role::Pawn {
        return None;
    }
    let us = pawn.color;
    let ours = board.pawns() & board.by_color(us);
    let same_file = ours & file_mask(to.file());
    let forward = ahead(to, us);
    let neighbours = neighbour_files(to.file());
    let enemy_blockers = board.pawns() & board.by_color(!us) & adjacent_files(to.file()) & forward;
    let is_isolated = (ours & neighbours).is_empty();
    let count = same_file.count();
    // Describe the front passer. A friendly pawn ahead blocks the rear pawn on this file.
    if enemy_blockers.is_empty() && (same_file & forward).is_empty() {
        return Some(passed_pawn_row(us, to, same_file));
    }
    if count > 1 {
        let others: Vec<Square> = same_file.into_iter().filter(|sq| *sq != to).collect();
        let description = match count {
            2 => " is doubled with the pawn on ".to_string(),
            3 => " is tripled with the pawns on ".to_string(),
            _ => {
                let file_char = (b'a' + u32::from(to.file()) as u8) as char;
                format!(" shares the {file_char}-file with the pawns on ")
            }
        };
        let mut spans = vec![text("the pawn on "), square(to), text(description)];
        push_squares(&mut spans, &others);
        if is_isolated {
            copy::push(&mut spans, text(" and is isolated"));
        }
        copy::push(&mut spans, text("."));
        return Some(spans);
    }
    if is_isolated {
        return Some(vec![
            text("the pawn on "),
            square(to),
            text(" is isolated, with no friendly pawn on an adjacent file."),
        ]);
    }
    if let Some(partner) = (ours & neighbours & Bitboard::from_rank(to.rank())).first() {
        return Some(vec![
            text("the pawns on "),
            square(to),
            text(" and "),
            square(partner),
            text(" stand side by side."),
        ]);
    }
    None
}

fn passed_pawn_row(us: Color, to: Square, same_file: Bitboard) -> Vec<Span> {
    let promote_rank = us.relative_rank(Rank::Eighth);
    let distance = to.rank().distance(promote_rank);
    let rank_word = if distance == 1 { "rank" } else { "ranks" };
    let count = same_file.count();
    if count <= 1 {
        return vec![
            text("the pawn on "),
            square(to),
            text(format!(
                " is passed and is {distance} {rank_word} from promotion."
            )),
        ];
    }
    let others: Vec<Square> = same_file.into_iter().filter(|sq| *sq != to).collect();
    let stack = match count {
        2 => "doubled with the pawn on ".to_string(),
        3 => "tripled with the pawns on ".to_string(),
        _ => {
            let file_char = (b'a' + u32::from(to.file()) as u8) as char;
            format!("sharing the {file_char}-file with the pawns on ")
        }
    };
    let mut spans = vec![
        text("the pawn on "),
        square(to),
        text(format!(
            " is passed ({distance} {rank_word} from promotion) and {stack}"
        )),
    ];
    push_squares(&mut spans, &others);
    copy::push(&mut spans, text("."));
    spans
}

fn home_minor(role: Role, file: File) -> bool {
    matches!(
        (role, file),
        (Role::Knight, File::B | File::G) | (Role::Bishop, File::C | File::F)
    )
}

fn home_minors(board: &Board, color: Color) -> usize {
    let rank = color.relative_rank(Rank::First);
    [File::B, File::C, File::F, File::G]
        .into_iter()
        .filter(|file| {
            let sq = Square::from_coords(*file, rank);
            board.color_at(sq) == Some(color)
                && board
                    .role_at(sq)
                    .is_some_and(|role| home_minor(role, *file))
        })
        .count()
}

fn development_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if ctx.phase != Phase::Opening {
        return None;
    }
    let us = ctx.moved.color;
    let ours = home_minors(ctx.after.board(), us);
    let theirs = home_minors(ctx.after.board(), !us);
    let count = |n: usize| match n {
        0 => "all minor pieces developed".to_string(),
        1 => "one minor piece still at home".to_string(),
        n => format!("{n} minor pieces still at home"),
    };
    let us_actor = ctx.perspective.of(us);
    let them_actor = ctx.perspective.of(!us);
    Some(vec![text(format!(
        "development: {} {} {}, {} {} {}.",
        us_actor.lower,
        us_actor.has(),
        count(ours),
        them_actor.lower,
        them_actor.has(),
        count(theirs)
    ))])
}

fn king_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if ctx.phase == Phase::Endgame || ctx.castled {
        return None;
    }
    let us = ctx.moved.color;
    let could = ctx.before.castles().has_color(us);
    let can = ctx.after.castles().has_color(us);
    if could && !can {
        let piece = piece_name(ctx.moved.role);
        return Some(vec![text(format!(
            "moving the {piece} gives up the right to castle for good."
        ))]);
    }
    None
}

fn material_row(ctx: &PlyCtx) -> Vec<Span> {
    let board = ctx.after.board();
    let side_value = |color: Color| -> i32 {
        let m = board.material_side(color);
        i32::from(m.pawn)
            + 3 * i32::from(m.knight)
            + 3 * i32::from(m.bishop)
            + 5 * i32::from(m.rook)
            + 9 * i32::from(m.queen)
    };
    let white = side_value(Color::White);
    let black = side_value(Color::Black);
    let diff = white - black;
    if diff == 0 {
        return vec![text(format!("material is level ({white} points each)."))];
    }
    let leader = ctx
        .perspective
        .of(if diff > 0 { Color::White } else { Color::Black });
    let n = diff.abs();
    vec![text(format!(
        "material: {} {} up {n} point{} ({white} to {black}).",
        leader.lower,
        leader.is(),
        if n == 1 { "" } else { "s" }
    ))]
}

pub(crate) fn cause_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if !ctx.class.retry_eligible() {
        return None;
    }
    let what = match ctx.cause? {
        BlunderCause::HungPiece => "a piece left without enough defenders".to_string(),
        BlunderCause::OneMoveTactic => {
            format!("a tactic {} can play straight away", ctx.other().lower)
        }
        BlunderCause::Mate => "a mating attack".to_string(),
        BlunderCause::EndgameTechnique => "endgame technique, not a tactic".to_string(),
        BlunderCause::MiscountedExchange => "an exchange that does not add up".to_string(),
        BlunderCause::AllowedFork => "a fork, one piece attacking two targets".to_string(),
        BlunderCause::PinOrSkewer => "a pin or skewer".to_string(),
        BlunderCause::DiscoveredAttack => "a discovered attack".to_string(),
        BlunderCause::TrappedPiece => "a piece left without a safe square".to_string(),
        BlunderCause::RemovedDefender => "a key defender that could be taken".to_string(),
        BlunderCause::Combination => "a sequence of moves that wins material".to_string(),
        BlunderCause::LostPawn => "a pawn left to be taken".to_string(),
        BlunderCause::AllowedPromotion => "a pawn that could not be stopped".to_string(),
        BlunderCause::Other => return None,
    };
    Some(vec![text(format!("what went wrong: {what}."))])
}

fn clock_text(ms: u64) -> String {
    let secs = (ms + 500) / 1000;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

fn clock_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    let think = ctx.think_ms?;
    let secs = (think + 500) / 1000;
    let spent = if secs < 60 {
        format!("{secs}s")
    } else {
        clock_text(think)
    };
    Some(vec![text(match ctx.clock_ms {
        Some(clock) => format!("clock: {spent} on this move, {} left.", clock_text(clock)),
        None => format!("clock: {spent} on this move."),
    })])
}

#[cfg(test)]
mod tests {
    use crate::{Span, coach_notes, copy, testkit};
    use openply_core::{MoveClass, Score};

    fn deeper_text(
        game: &openply_core::Game,
        scripts: &[testkit::Script],
        ply: u16,
    ) -> Vec<String> {
        let analysis = testkit::analysis_for(game, scripts);
        let note = coach_notes(game, &analysis)
            .into_iter()
            .find(|n| n.ply == ply)
            .expect("note");
        note.deeper.iter().map(|row| testkit::plain(row)).collect()
    }

    #[test]
    fn more_rows_carry_chances_material_and_activity() {
        let game = testkit::opera_game();
        let rows = deeper_text(&game, &[], 3);
        assert!(
            rows.iter()
                .any(|r| r.starts_with("winning chances for you")),
            "{rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.starts_with("material is level")),
            "{rows:?}"
        );
        assert!(
            rows.iter()
                .any(|r| r.contains("squares from f3") && r.contains("from g1")),
            "{rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.starts_with("development:")),
            "{rows:?}"
        );
    }

    fn why_at(game: &openply_core::Game, scripts: &[testkit::Script], ply: u16) -> String {
        let analysis = testkit::analysis_for(game, scripts);
        let note = coach_notes(game, &analysis)
            .into_iter()
            .find(|n| n.ply == ply)
            .expect("note");
        testkit::plain(&note.why)
    }

    #[test]
    fn pawn_kick_names_the_bishop_and_its_retreat_or_trade() {
        let game = testkit::game_from_san(
            "pgn:pawn-kick",
            &["e4", "e5", "Nf3", "Nc6", "Bb5", "Nf6", "O-O", "a6"],
        );
        for class in [MoveClass::Best, MoveClass::Book] {
            let analysis =
                testkit::analysis_for(&game, &[testkit::Script::new(8, class, 0.5, 0.5)]);
            let notes = coach_notes(&game, &analysis);
            let why = &notes.last().expect("note for a6").why;
            assert_eq!(
                testkit::plain(why),
                "the pawn on a6 kicks the bishop on b5. You can retreat or trade it for the knight on c6 with Bxc6."
            );
            assert!(why.iter().any(|span| matches!(
                span,
                Span::Move { san, uci } if san == "Bxc6" && uci == "b5c6"
            )));
        }
    }

    #[test]
    fn an_unrecapturable_capture_is_not_called_a_trade() {
        let game = testkit::game_from_fen_san(
            "pgn:pawn-kick-without-recapture",
            "r3k3/p7/2n5/1B6/8/8/8/4K3 b - - 0 4",
            &["a6"],
        );
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
            1,
        );
        assert!(why.contains("kicks the bishop on b5"), "{why}");
        assert!(!why.contains("trade"), "{why}");
    }

    #[test]
    fn a_pinned_pawn_cannot_kick_a_bishop() {
        let game = testkit::game_from_fen_san(
            "pgn:pinned-pawn",
            "k7/p7/2n5/1B6/8/8/8/R3K3 b - - 0 4",
            &["a6"],
        );
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
            1,
        );
        assert!(!why.contains("kicks"), "{why}");
    }

    #[test]
    fn new_threats_can_come_from_bishops_and_knights() {
        for (fen, san, expected) in [
            (
                "6k1/8/2r5/8/8/8/4B3/4K3 w - - 0 1",
                "Bb5",
                "the bishop on b5 now attacks the rook on c6.",
            ),
            (
                "4k3/8/8/4q3/8/8/8/1K4N1 w - - 0 1",
                "Nf3",
                "the knight on f3 now attacks the queen on e5.",
            ),
        ] {
            let game = testkit::game_from_fen_san("test:threat", fen, &[san]);
            let scripts = [testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)];
            assert_eq!(why_at(&game, &scripts, 1), expected);
            assert!(
                !deeper_text(&game, &scripts, 1)
                    .iter()
                    .any(|row| row == expected)
            );
        }
    }

    #[test]
    fn an_existing_attack_is_not_described_as_new() {
        let game = testkit::game_from_fen_san(
            "test:standing-attack",
            "4k3/8/2r5/1B6/8/8/8/4K3 w - - 0 1",
            &["Ba4"],
        );
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
            1,
        );
        assert!(!why.contains("now attacks"), "{why}");
    }

    #[test]
    fn quiet_opening_moves_explain_central_control_and_development() {
        let game = testkit::game_from_san("test:opening-ideas", &["e4", "e5", "Nf3"]);
        let scripts = [
            testkit::Script::new(1, MoveClass::Book, 0.5, 0.5),
            testkit::Script::new(3, MoveClass::Excellent, 0.5, 0.5),
        ];
        assert_eq!(
            why_at(&game, &scripts, 1),
            "the pawn occupies the centre on e4 and covers d5."
        );
        assert_eq!(
            why_at(&game, &scripts, 3),
            "this develops the knight from g1 to f3."
        );
    }

    #[test]
    fn both_sides_can_prepare_and_complete_either_fianchetto() {
        for (moves, wing, squares) in [
            (["g3", "g6", "Bg2", "Bg7"], "kingside", ["e4", "e5"]),
            (["b3", "b6", "Bb2", "Bb7"], "queenside", ["d4", "d5"]),
        ] {
            let game = testkit::game_from_san("test:fianchetto", &moves);
            let analysis =
                testkit::analysis_for(&game, &[testkit::Script::new(3, MoveClass::Book, 0.5, 0.5)]);
            let notes = coach_notes(&game, &analysis);
            for note in &notes[..2] {
                assert!(testkit::plain(&note.why).contains(&format!("possible {wing} fianchetto")));
            }
            for (note, centre) in notes[2..].iter().zip(squares) {
                let why = testkit::plain(&note.why);
                assert!(
                    why.contains(&format!("completing the {wing} fianchetto")),
                    "{why}"
                );
                assert!(
                    why.contains(&format!("Its line reaches {centre}.")),
                    "{why}"
                );
            }
        }
    }

    #[test]
    fn a_blocked_fianchetto_names_the_blocker_and_a_retreat_is_not_development() {
        let game = testkit::game_from_san("test:blocked", &["Nf3", "Nf6", "g3", "g6", "Bg2"]);
        let why = why_at(&game, &[], 5);
        assert!(
            why.contains("knight on f3 currently blocks the diagonal"),
            "{why}"
        );
        assert!(!why.contains("e4"));

        let game = testkit::game_from_fen_san(
            "test:retreat",
            "4k3/8/8/8/8/5BP1/8/4K3 w - - 0 1",
            &["Bg2"],
        );
        assert!(!why_at(&game, &[], 1).contains("fianchetto"));
    }

    #[test]
    fn the_engine_alternative_uses_the_same_move_ideas() {
        let game = testkit::game_from_san("test:better-move", &["a3"]);
        let scripts = [testkit::Script::new(1, MoveClass::Good, 0.54, 0.50).best("e2e4", &[])];
        let notes = coach_notes(&game, &testkit::analysis_for(&game, &scripts));
        let better = testkit::plain(&notes[0].better);
        assert!(
            better.starts_with("e4 was better. The pawn occupies the centre on e4 and covers d5."),
            "{better}"
        );

        let scripts = [testkit::Script::new(1, MoveClass::Good, 0.54, 0.50).best("h2h3", &[])];
        let notes = coach_notes(&game, &testkit::analysis_for(&game, &scripts));
        let better = testkit::plain(&notes[0].better);
        assert!(
            better.starts_with("h3 was better. Your score would have been "),
            "{better}"
        );
    }

    #[test]
    fn structure_claims_match_the_pawns_on_the_board() {
        for (fen, pawn, fact) in [
            (
                "4k3/8/8/P7/8/P7/P7/4K3 w - - 0 1",
                "a2",
                "is tripled with the pawns on a3 and a5 and is isolated",
            ),
            (
                "4k3/8/8/P7/8/P7/PP6/4K3 w - - 0 1",
                "a2",
                "is tripled with the pawns on a3 and a5.",
            ),
            (
                "4k3/5p2/5p1p/8/8/8/5P2/4K3 b - - 0 1",
                "f6",
                "is doubled with the pawn on f7 and is isolated",
            ),
            (
                "4k3/5p2/8/8/4P3/5P2/5P2/4K3 w - - 0 1",
                "f3",
                "is doubled with the pawn on f2.",
            ),
            (
                "4k3/8/8/P7/8/P7/P7/4K3 w - - 0 1",
                "a5",
                "is passed (3 ranks from promotion) and tripled with the pawns on a2 and a3.",
            ),
            ("4k3/8/6p1/7P/8/8/8/4K3 w - - 0 1", "h5", "is isolated"),
            ("4k3/8/7p/7P/8/8/8/4K3 w - - 0 1", "h5", "is isolated"),
            ("4k3/8/8/7p/6P1/8/8/4K3 b - - 0 1", "h5", "is isolated"),
            ("4k3/8/6P1/7p/8/8/8/4K3 b - - 0 1", "h5", "is passed"),
            (
                "4k3/6p1/8/8/6PP/8/8/4K3 w - - 0 1",
                "h4",
                "h4 and g4 stand side by side",
            ),
        ] {
            let pos = crate::motifs::parse_position(fen).unwrap();
            let row = super::pawn_structure(shakmaty::Position::board(&pos), pawn.parse().unwrap())
                .unwrap();
            let actual = testkit::plain(&row);
            assert!(actual.contains(fact), "{fen}: {actual}");
        }
    }

    #[test]
    fn passed_pawn_geometry_matches_every_two_pawn_placement() {
        use shakmaty::{Board, Color, Rank, Square};
        let pawn_squares: Vec<_> = Square::ALL
            .into_iter()
            .filter(|sq| !matches!(sq.rank(), Rank::First | Rank::Eighth))
            .collect();
        for us in [Color::White, Color::Black] {
            for &pawn in &pawn_squares {
                for &enemy in &pawn_squares {
                    if pawn == enemy {
                        continue;
                    }
                    let mut board = Board::empty();
                    board.set_piece_at(pawn, us.pawn());
                    board.set_piece_at(enemy, (!us).pawn());
                    let ahead = us.relative_rank(enemy.rank()) > us.relative_rank(pawn.rank());
                    let passed = !ahead || pawn.file().distance(enemy.file()) > 1;
                    let row = super::pawn_structure(&board, pawn).unwrap();
                    assert_eq!(
                        testkit::plain(&row).contains("is passed"),
                        passed,
                        "{us} {pawn} vs {enemy}"
                    );
                }
            }
        }
    }

    #[test]
    fn advanced_centre_pawns_cover_the_forward_diagonal_for_each_color() {
        for (fen, san, fact) in [
            (
                "4k3/3p4/8/8/4P3/8/5P2/4K3 w - - 0 1",
                "e5",
                "e5 and covers d6",
            ),
            (
                "4k3/5p2/8/4p3/8/8/3P4/4K3 b - - 0 1",
                "e4",
                "e4 and covers d3",
            ),
        ] {
            let game = testkit::game_from_fen_san("test:centre", fen, &[san]);
            let why = why_at(
                &game,
                &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
                1,
            );
            assert!(why.contains(fact), "{why}");
        }
    }

    #[test]
    fn endgame_notes_name_passed_pawns_and_promotions() {
        for (fen, san, expected) in [
            (
                "4k3/8/8/4P3/8/8/8/4K3 w - - 0 1",
                "e6",
                "the pawn on e6 is passed and is 2 ranks from promotion.",
            ),
            (
                "8/4P3/7k/8/8/8/8/4K3 w - - 0 1",
                "e8=Q",
                "the pawn promotes to a queen on e8.",
            ),
        ] {
            let game = testkit::game_from_fen_san("test:pawn-ending", fen, &[san]);
            let scripts = [testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)];
            let mut analysis = testkit::analysis_for(&game, &scripts);
            analysis.plies[0].phase = openply_core::Phase::Endgame;
            let notes = coach_notes(&game, &analysis);
            assert_eq!(testkit::plain(&notes[0].why), expected);
        }
    }

    fn says_one_of(text: &str, pool: &[&str]) -> bool {
        let pairs = [
            (crate::actor::Actor::you(), crate::actor::Actor::opponent()),
            (crate::actor::Actor::opponent(), crate::actor::Actor::you()),
            (
                crate::actor::Actor::color(openply_core::Color::White),
                crate::actor::Actor::color(openply_core::Color::Black),
            ),
            (
                crate::actor::Actor::color(openply_core::Color::Black),
                crate::actor::Actor::color(openply_core::Color::White),
            ),
        ];
        pool.iter().any(|template| {
            pairs.iter().any(|(mover, other)| {
                let slots = copy::Slots {
                    n: 3,
                    n2: 2,
                    mover: mover.clone(),
                    other: other.clone(),
                    ..copy::Slots::default()
                };
                copy::render(template, &slots)
                    .map(|spans| testkit::plain(&spans))
                    .is_some_and(|rendered| text.contains(&rendered))
            })
        })
    }

    #[test]
    fn an_error_says_what_it_did_to_the_game_not_two_percentages() {
        let game = testkit::opera_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(18, MoveClass::Blunder, 0.42, 0.16)],
            18,
        );
        assert!(says_one_of(&why, copy::STAKES_LEVEL_TO_LOST), "{why}");
        assert!(!why.contains('%'), "{why}");
        assert!(!why.contains("In plain terms"), "{why}");
    }

    #[test]
    fn each_change_of_standing_gets_its_own_sentence() {
        let game = testkit::opera_game();
        for (before, after, pool) in [
            (0.95, 0.85, copy::STAKES_STILL_WINNING),
            (0.90, 0.65, copy::STAKES_WIN_SLIPS),
            (0.70, 0.50, copy::STAKES_EDGE_GONE),
            (0.70, 0.30, copy::STAKES_TURNED),
            (0.90, 0.10, copy::STAKES_WIN_TO_LOSS),
            (0.50, 0.30, copy::STAKES_TIPS),
            (0.35, 0.10, copy::STAKES_WORSE_TO_LOST),
            (0.38, 0.28, copy::STAKES_DEEPER),
        ] {
            let why = why_at(
                &game,
                &[testkit::Script::new(18, MoveClass::Mistake, before, after)],
                18,
            );
            assert!(says_one_of(&why, pool), "{before} -> {after}: {why}");
        }
    }

    #[test]
    fn a_small_slip_or_a_lost_cause_gets_no_follow_up() {
        let game = testkit::opera_game();
        for (before, after) in [(0.50, 0.47), (0.61, 0.58), (0.15, 0.05)] {
            let why = why_at(
                &game,
                &[testkit::Script::new(
                    18,
                    MoveClass::Inaccuracy,
                    before,
                    after,
                )],
                18,
            );
            for (_, pool) in copy::STAKES_POOLS {
                assert!(!says_one_of(&why, pool), "{before} -> {after}: {why}");
            }
        }
    }

    /// Black's rook leaves the back rank, and Re8 is mate.
    fn back_rank_game() -> openply_core::Game {
        testkit::game_from_fen_san(
            "test:backrank",
            "3r2k1/5ppp/8/8/8/8/5PPP/4R1K1 b - - 0 1",
            &["Rd2"],
        )
    }

    #[test]
    fn a_castling_mate_does_not_say_the_king_gives_check() {
        let game = testkit::game_from_fen_san(
            "test:castle-mate",
            "8/8/8/8/2ppp3/2pkp1N1/8/R3K3 w Q - 0 30",
            &["O-O-O#"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.99, 1.0).best("e1c1", &[])],
        );
        let note = coach_notes(&game, &analysis).remove(0);
        let why = testkit::plain(&note.why);
        // The lead names no piece: the rook, not the king that moved, gives the check. (The king
        // on c1 does appear later, covering c2 and d2.)
        let lead = why.split(" It is delivered").next().unwrap_or_default();
        assert!(!lead.contains("king"), "{why}");
        assert!(says_one_of(lead, copy::WHY_MATE_EXPLAINED_PLAIN), "{why}");
        assert!(why.contains("It is delivered by castling"), "{why}");
    }

    #[test]
    fn an_old_miss_label_that_allows_a_longer_mate_names_the_mate() {
        let game = back_rank_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Miss, 0.90, 0.0).score_after(Score::Mate(-2))],
            1,
        );
        assert!(!says_one_of(&why, copy::WHY_MISS), "{why}");
    }

    #[test]
    fn a_mating_move_says_why_it_is_mate() {
        // ...Qh2#: the king cannot take the queen because of the bishop on c7, the bishop on a6
        // covers f1, and White's own pawns take f2 and g2.
        let game = testkit::game_from_fen_san(
            "test:qh2",
            "6k1/2b2ppp/b7/8/7q/8/5PP1/6K1 b - - 0 1",
            &["Qh2#"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.99, 1.0).best("h4h2", &[])],
        );
        let note = coach_notes(&game, &analysis).remove(0);
        let why = testkit::plain(&note.why);
        assert!(
            why.contains(
                "The king on g1 cannot take the queen on h2, because the bishop on c7 protects it"
            ),
            "{why}"
        );
        assert!(why.contains("f1 is covered by the bishop on a6"), "{why}");
        assert!(
            why.contains("its own pawns on f2 and g2 are in the way."),
            "{why}"
        );
        assert!(!why.contains("nowhere to go"), "{why}");
        let orange: Vec<(String, String)> = note
            .arrows
            .iter()
            .filter(|a| a.color == crate::ArrowColor::Orange)
            .map(|a| (a.from.clone(), a.to.clone()))
            .collect();
        assert!(orange.contains(&("c7".into(), "h2".into())), "{orange:?}");
        assert!(orange.contains(&("a6".into(), "f1".into())), "{orange:?}");
    }

    #[test]
    fn a_blundered_mate_in_one_names_the_mate_and_drops_the_percentages() {
        let game = back_rank_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Blunder, 0.50, 0.0).score_after(Score::Mate(-1))],
            1,
        );
        assert!(why.contains("Re8#"), "{why}");
        assert!(why.contains("mate"), "{why}");
        assert!(says_one_of(&why, copy::STAKES_MATE_NEXT_FROM_OPEN), "{why}");
        assert!(!why.contains('%'), "{why}");
    }

    #[test]
    fn a_mate_in_one_thrown_from_a_good_position_says_so() {
        let game = back_rank_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Blunder, 0.65, 0.0).score_after(Score::Mate(-1))],
            1,
        );
        assert!(why.contains("Re8#"), "{why}");
        assert!(
            says_one_of(&why, copy::STAKES_MATE_NEXT_FROM_AHEAD),
            "{why}"
        );
    }

    #[test]
    fn a_mate_in_one_thrown_from_a_winning_position_says_the_win_is_gone() {
        let game = back_rank_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Blunder, 0.90, 0.0).score_after(Score::Mate(-1))],
            1,
        );
        assert!(why.contains("Re8#"), "{why}");
        assert!(why.contains("mate"), "{why}");
        assert!(
            says_one_of(&why, copy::STAKES_MATE_NEXT_FROM_WINNING),
            "{why}"
        );
        assert!(!says_one_of(&why, copy::WHY_MISS), "{why}");
    }

    #[test]
    fn a_miss_that_allows_mate_in_one_names_the_mate() {
        // An older analysis (rules before grading-9) may still label this a Miss: the coach must
        // not soften it to "falls short".
        let game = back_rank_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Miss, 0.90, 0.0).score_after(Score::Mate(-1))],
            1,
        );
        assert!(why.contains("Re8#"), "{why}");
        assert!(!says_one_of(&why, copy::WHY_MISS), "{why}");
        assert!(
            says_one_of(&why, copy::STAKES_MATE_NEXT_FROM_WINNING),
            "{why}"
        );
    }

    #[test]
    fn a_longer_mate_allowed_gives_its_length() {
        let game = testkit::opera_game();
        let why =
            why_at(
                &game,
                &[testkit::Script::new(18, MoveClass::Blunder, 0.42, 0.0)
                    .score_after(Score::Mate(-3))],
                18,
            );
        assert!(says_one_of(&why, copy::STAKES_MATE_AGAINST), "{why}");
    }

    #[test]
    fn a_missed_longer_mate_is_not_called_a_mate_in_one() {
        let game = testkit::game_from_fen_san(
            "chesscom:miss3",
            "6k1/5ppp/8/8/8/8/8/R6K w - - 0 1",
            &["Rc1"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Miss, 0.99, 0.55)
                .best("a1a8", &[])
                .mate(3)
                .score_after(Score::Cp(40))],
        );
        let note = coach_notes(&game, &analysis).remove(0);
        let why = testkit::plain(&note.why);
        assert!(why.contains("Ra8"), "{why}");
        assert!(
            why.contains("mate in 3") || why.contains("in 3 moves"),
            "{why}"
        );
        assert!(!why.contains("on the spot"), "{why}");
        assert!(!why.contains("one move away"), "{why}");
        assert!(says_one_of(&why, copy::STAKES_MATE_GONE_THROWN), "{why}");
        let better = testkit::plain(&note.better);
        assert!(
            better.is_empty() || better.contains("forced mate in 3"),
            "{better}"
        );
    }

    #[test]
    fn a_great_move_says_what_it_kept_without_percentages() {
        let game = testkit::opera_game();
        for (before, after, pool) in [
            (0.50, 0.50, copy::STAKES_GOOD_HOLDS),
            (0.70, 0.70, copy::STAKES_GOOD_EDGE),
            (0.90, 0.92, copy::STAKES_GOOD_WINNING),
            (0.20, 0.20, copy::STAKES_GOOD_HANGS_ON),
        ] {
            let why = why_at(
                &game,
                &[testkit::Script::new(20, MoveClass::Great, before, after)],
                20,
            );
            assert!(says_one_of(&why, pool), "{before} -> {after}: {why}");
            assert!(!why.contains('%'), "{why}");
        }
    }

    #[test]
    fn a_passed_pawn_and_a_capture_are_named() {
        let game = testkit::game_from_fen_san(
            "test:passed",
            "4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1",
            &["exd5"],
        );
        let why = why_at(&game, &[], 1);
        assert!(why.contains("takes the pawn on d5"), "{why}");
        assert!(why.contains("creating a passed pawn on d5"), "{why}");
        assert!(!why.contains("isolat"), "{why}");
        let rows = deeper_text(&game, &[], 1);
        assert!(rows.iter().any(|r| r.contains("d5 is passed")), "{rows:?}");
    }

    #[test]
    fn a_king_move_that_forfeits_castling_is_called_out() {
        let game = testkit::game_from_san("test:king", &["e4", "e5", "Ke2"]);
        let rows = deeper_text(&game, &[], 3);
        assert!(
            rows.iter()
                .any(|r| r.contains("gives up the right to castle")),
            "{rows:?}"
        );
    }

    fn daminkon_game() -> openply_core::Game {
        testkit::game_from_san(
            "chesscom:188496722432",
            &[
                "e4", "e5", "Nf3", "Nc6", "Nc3", "Nf6", "Bc4", "Bc5", "d3", "d6", "Bg5", "h6",
                "Bxf6", "Qxf6", "O-O", "O-O", "Nb5", "Bb6", "c3", "a6", "Na3", "Bg4", "d4", "Bxf3",
                "Qxf3", "exd4", "Qxf6", "gxf6", "cxd4", "Bxd4", "Rad1", "f5", "exf5", "b5", "Bd5",
                "Bxb2", "Bxc6", "Rad8", "Nc2", "Rfe8", "Bxe8",
            ],
        )
    }

    #[test]
    fn queen_trade_forcing_pawn_recapture_explains_doubled_pawns_and_exposed_king() {
        let game = daminkon_game();
        let scripts = [
            testkit::Script::new(26, MoveClass::Good, 0.67, 0.58).best("f6f3", &["f6f3", "g2f3"]),
            testkit::Script::new(27, MoveClass::Best, 0.42, 0.42).best("f3f6", &["f3f6", "g7f6"]),
            testkit::Script::new(28, MoveClass::Best, 0.58, 0.58).best("g7f6", &["g7f6"]),
        ];
        let notes = coach_notes(&game, &testkit::analysis_for(&game, &scripts));

        // 7.Bxf6 and 12...Bxf3 can be met by Qxf6/Qxf3, so no forced pawn recapture is claimed.
        let ply13 = testkit::plain(&notes[12].why);
        assert!(!ply13.contains("has to recapture"), "{ply13}");
        let ply24 = testkit::plain(&notes[23].why);
        assert!(!ply24.contains("has to recapture"), "{ply24}");

        // 13...exd4 (Good): d4 is recapturable so no transient doubled-pawn claim; better Qxf3
        // explains White's forced gxf3 doubling f2/f3, isolating h2, and exposing g1.
        let ply26 = &notes[25];
        assert_eq!(
            testkit::plain(&ply26.why),
            "the pawn on e5 takes the pawn on d4."
        );
        let better26 = testkit::plain(&ply26.better);
        assert!(
            better26.starts_with(
                "Qxf3 was better. The queen on f6 takes the queen on f3, an even exchange. You have to recapture with gxf3, doubling pawns on f2 and f3, isolating the pawn on h2, and exposing the king on g1."
            ),
            "{better26}"
        );
        assert!(ply26.better.iter().any(|span| matches!(
            span,
            Span::Move { san, uci } if san == "gxf3" && uci == "g2f3"
        )));

        // 14.Qxf6: forces Black's gxf6 from in front of g8, doubling and isolating f6/f7 + h6.
        let ply27 = &notes[26];
        assert_eq!(
            testkit::plain(&ply27.why),
            "the queen on f3 takes the queen on f6, an even exchange. Your opponent has to recapture with gxf6, doubling pawns on f6 and f7, isolating them along with the pawn on h6, and exposing the king on g8."
        );
        assert!(ply27.why.iter().any(|span| matches!(
            span,
            Span::Move { san, uci } if san == "gxf6" && uci == "g7f6"
        )));

        // 14...gxf6 directly explains the doubled, isolated pawns and king exposure.
        let ply28 = &notes[27];
        assert_eq!(
            testkit::plain(&ply28.why),
            "the pawn on g7 takes the queen on f6, doubling pawns on f6 and f7, isolating them along with the pawn on h6, and exposing the king on g8."
        );

        // 17.exf5 doubles f2 and f5; 18...Bxb2 attacks a3 in why and isolates White's a2 in deeper.
        assert_eq!(
            testkit::plain(&notes[32].why),
            "the pawn on e4 takes the pawn on f5, doubling pawns on f2 and f5."
        );
        assert!(
            notes[35].deeper.iter().any(|row| {
                testkit::plain(row)
                    == "the bishop on d4 takes the pawn on b2, isolating your pawn on a2 and creating a passed pawn on c7."
            }),
            "{:?}",
            notes[35]
                .deeper
                .iter()
                .map(|r| testkit::plain(r))
                .collect::<Vec<_>>()
        );

        // Formatting invariants hold across every ply of the real game.
        for note in &notes {
            let text = testkit::note_text(note);
            assert!(!text.contains("  "), "ply {}: {text}", note.ply);
            assert!(!text.contains('{'), "ply {}: {text}", note.ply);
        }
        for pair in notes.windows(2) {
            assert_ne!(
                testkit::plain(&pair[0].why),
                testkit::plain(&pair[1].why),
                "ply {} and {} repeated why",
                pair[0].ply,
                pair[1].ply
            );
        }
    }

    #[test]
    fn allowing_a_damaging_forced_recapture_explains_the_inaccuracy() {
        let game = daminkon_game();
        let scripts = [
            testkit::Script::new(26, MoveClass::Inaccuracy, 0.67, 0.58)
                .best("f6f3", &["f6f3", "g2f3"]),
            testkit::Script::new(27, MoveClass::Best, 0.42, 0.42).best("f3f6", &["f3f6", "g7f6"]),
        ];
        let notes = coach_notes(&game, &testkit::analysis_for(&game, &scripts));
        let why26 = testkit::plain(&notes[25].why);
        assert!(
            why26.starts_with(
                "this allows Qxf6, forcing your opponent to recapture with gxf6, doubling pawns on f6 and f7, isolating them along with the pawn on h6, and exposing the king on g8."
            ),
            "{why26}"
        );
    }

    #[test]
    fn two_pawn_recaptures_only_claim_facts_true_for_both() {
        let game = testkit::game_from_san(
            "test:ruy-exchange",
            &["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Bxc6"],
        );
        let why = why_at(&game, &[], 7);
        assert_eq!(
            why,
            "the bishop on b5 takes the knight on c6, an even exchange. Your opponent has to recapture with a pawn, doubling pawns on c6 and c7."
        );
    }

    #[test]
    fn tripling_pawns_is_named_both_directly_and_via_forced_recapture() {
        let direct = testkit::game_from_fen_san(
            "test:triple-direct",
            "4k3/8/8/8/5n2/5PP1/4PP2/4K3 w - - 0 1",
            &["gxf4"],
        );
        assert_eq!(
            why_at(&direct, &[], 1),
            "the pawn on g3 takes the knight on f4, tripling pawns on f2, f3 and f4."
        );

        let forced = testkit::game_from_fen_san(
            "test:triple-forced",
            "r4rk1/5p2/5ppp/5q2/8/5Q2/5PPP/R4RK1 w - - 0 1",
            &["Qxf5"],
        );
        let why = why_at(&forced, &[], 1);
        assert!(
            why.contains("Your opponent has to recapture with gxf5"),
            "{why}"
        );
        assert!(why.contains("tripling pawns on f5, f6 and f7"), "{why}");
        assert!(
            why.contains("isolating them along with the pawn on h6"),
            "{why}"
        );
        assert!(why.contains("exposing the king on g8"), "{why}");
    }

    #[test]
    fn king_exposure_is_skipped_in_a_bare_endgame_and_scoped_for_wing_shield() {
        // Pure queen trade into K+P endgame: no pieces left to attack the king.
        let kp = testkit::game_from_fen_san(
            "test:kp-queen-trade",
            "6k1/5pp1/5q1p/8/8/5Q2/5PPP/6K1 w - - 0 1",
            &["Qxf6"],
        );
        let why = why_at(&kp, &[], 1);
        assert!(
            why.contains("Your opponent has to recapture with gxf6"),
            "{why}"
        );
        assert!(why.contains("doubling pawns on f6 and f7"), "{why}");
        assert!(
            why.contains("isolating them along with the pawn on h6"),
            "{why}"
        );
        assert!(
            !why.contains("exposing") && !why.contains("shelter"),
            "{why}"
        );

        // Adjacent wing shield pawn (h7 taking on g6 with king on g8 and rooks on board).
        let wing = testkit::game_from_fen_san(
            "test:wing-shield",
            "5rk1/5ppp/6q1/8/8/6Q1/5PPP/5RK1 w - - 0 1",
            &["Qxg6"],
        );
        let why = why_at(&wing, &[], 1);
        assert!(
            why.contains("weakening the shelter around the king on g8"),
            "{why}"
        );
    }

    #[test]
    fn piece_captures_name_newly_isolated_and_passed_pawns() {
        // Bishop takes b2 with no new piece attack -> why names White's newly isolated a2 pawn.
        let isolate = testkit::game_from_fen_san(
            "test:piece-isolates",
            "4k3/8/8/8/3b4/8/PP3PPP/4K3 b - - 0 1",
            &["Bxb2"],
        );
        assert_eq!(
            why_at(&isolate, &[], 1),
            "the bishop on d4 takes the pawn on b2, isolating your pawn on a2."
        );

        // Piece capture removing the last blocker of d4.
        let piece_cap = testkit::game_from_fen_san(
            "test:piece-creates-passer",
            "4k3/8/8/R2p4/3P4/8/8/4K3 w - - 0 1",
            &["Rxd5"],
        );
        assert_eq!(
            why_at(&piece_cap, &[], 1),
            "the rook on a5 takes the pawn on d5, creating a passed pawn on d4."
        );

        // Forced gxf6 clears the g7 blocker of White's h4 pawn.
        let forced_passer = testkit::game_from_fen_san(
            "test:forced-recap-passer",
            "5rk1/5pp1/5q2/8/7P/5Q2/5PP1/5RK1 w - - 0 1",
            &["Qxf6"],
        );
        let why = why_at(&forced_passer, &[], 1);
        assert!(why.contains("giving you a passed pawn on h4"), "{why}");

        // Pawn push error that bypasses Black's b5 pawn and turns it into a passer.
        let blunder_passer = testkit::game_from_fen_san(
            "test:concede-passer",
            "4k3/8/2p5/1p6/2P5/8/8/4K3 w - - 0 1",
            &["c5"],
        );
        let why = why_at(
            &blunder_passer,
            &[testkit::Script::new(1, MoveClass::Mistake, 0.50, 0.25).best("e1d2", &[])],
            1,
        );
        assert!(
            why.starts_with("moving the pawn to c5 gives your opponent a passed pawn on b5."),
            "{why}"
        );
    }

    #[test]
    fn self_inflicted_pawn_damage_explains_avoidable_recapture_errors() {
        // 7...gxf6 when 7...Qxf6 was available.
        let game = testkit::game_from_san(
            "test:avoidable-gxf6",
            &[
                "e4", "e5", "Nf3", "Nc6", "Nc3", "Nf6", "Bc4", "Bc5", "d3", "d6", "Bg5", "h6",
                "Bxf6", "gxf6",
            ],
        );
        let why = why_at(
            &game,
            &[testkit::Script::new(14, MoveClass::Inaccuracy, 0.50, 0.42).best("d8f6", &[])],
            14,
        );
        assert!(
            why.starts_with(
                "the pawn on g7 takes the bishop on f6, doubling pawns on f6 and f7 and isolating the pawn on h6."
            ),
            "{why}"
        );
    }

    #[test]
    fn transient_and_counterattacked_captures_avoid_false_structure_claims() {
        // Scotch 3...exd4: White immediately recaptures Nxd4, so d4 is not reported as doubled.
        let scotch =
            testkit::game_from_san("test:scotch", &["e4", "e5", "Nf3", "Nc6", "d4", "exd4"]);
        assert_eq!(
            why_at(&scotch, &[], 6),
            "the pawn on e5 takes the pawn on d4, an even exchange."
        );

        // Nxc5 where bxc5 replaces the c5 pawn: must not claim d4 became passed.
        let replaced = testkit::game_from_fen_san(
            "test:replaced-pawn",
            "4k3/8/1p6/2p5/3P4/3N4/8/4K3 w - - 0 1",
            &["Nxc5"],
        );
        let why = why_at(&replaced, &[], 1);
        assert!(!why.contains("passed"), "{why}");

        // Bxf6 when Black can counter-take White's queen on f3: gxf6 is not forced.
        let counter = testkit::game_from_fen_san(
            "test:counter-capture",
            "5rk1/5ppp/5n2/6B1/6b1/5Q2/5PPP/5RK1 w - - 0 1",
            &["Bxf6"],
        );
        let why = why_at(&counter, &[], 1);
        assert!(!why.contains("has to recapture"), "{why}");
    }

    #[test]
    fn en_passant_capture_names_doubled_and_passed_pawns() {
        let ep = testkit::game_from_fen_san(
            "test:en-passant-structure",
            "4k3/8/5p2/3pP3/8/8/3P4/4K3 w - d6 0 1",
            &["exd6"],
        );
        let why = why_at(&ep, &[], 1);
        assert_eq!(
            why,
            "the pawn on e5 takes the pawn on d5, leaving doubled, isolated pawns on d2 and d6 and creating a passed pawn on d6."
        );
    }

    #[test]
    fn pawn_trade_recapture_and_non_doubling_king_exposure_are_phrased_honestly() {
        // Pawn takes pawn where the only recapture cxd5 doubles Black's d-pawns.
        let pawn_trade = testkit::game_from_fen_san(
            "test:pawn-trade-double",
            "4k3/1p6/2pp4/3p4/4P3/8/8/4K3 w - - 0 1",
            &["exd5"],
        );
        assert_eq!(
            why_at(&pawn_trade, &[], 1),
            "the pawn on e4 takes the pawn on d5, an even exchange. Recapturing with cxd5 doubles pawns on d5 and d6 and isolates them along with the pawn on b7."
        );

        // Forced gxf6 with no f-pawn and e6 connected: exposes the king without claiming doubling.
        let expose_only = testkit::game_from_fen_san(
            "test:expose-only",
            "r3r1k1/6p1/4pq2/8/8/5Q2/5PP1/R4RK1 w - - 0 1",
            &["Qxf6"],
        );
        assert_eq!(
            why_at(&expose_only, &[], 1),
            "the queen on f3 takes the queen on f6, an even exchange. Your opponent has to recapture with gxf6, exposing the king on g8."
        );

        // Qxf6 defended by Bg5: after gxf6 White can take f6 right off, so f6 is not called doubled,
        // while f7, h6 and the king on g8 are still affected.
        let follow_up_capture = testkit::game_from_fen_san(
            "test:followup-captures-recap",
            "r4rk1/5pp1/5q1p/6B1/8/5Q2/5PPP/R4RK1 w - - 0 1",
            &["Qxf6"],
        );
        let why = why_at(&follow_up_capture, &[], 1);
        assert!(!why.contains("doubling"), "{why}");
        assert!(why.contains("isolating the pawns on f7 and h6"), "{why}");
        assert!(why.contains("exposing the king on g8"), "{why}");
    }
}
