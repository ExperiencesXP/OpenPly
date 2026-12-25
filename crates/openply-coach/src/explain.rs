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

// The parts a fact is put together from (`copy::compose`).

fn word(value: impl Into<String>) -> Vec<Span> {
    vec![text(value)]
}

fn at(sq: Square) -> Vec<Span> {
    vec![square(sq)]
}

/// "knight on f3".
fn on(role: Role, sq: Square) -> Vec<Span> {
    vec![text(format!("{} on ", piece_name(role))), square(sq)]
}

fn move_span(san: &str, uci: &str) -> Vec<Span> {
    vec![Span::Move {
        san: san.to_string(),
        uci: uci.to_string(),
    }]
}

/// "f6, f7 and h6".
fn squares(list: &[Square]) -> Vec<Span> {
    let mut spans = Vec::new();
    push_squares(&mut spans, list);
    spans
}

/// One wording of a fact about this ply, with the mover as `{m}`.
fn tell(ctx: &PlyCtx, key: &str, pool: &[&str], parts: &[copy::Part<'_>]) -> Vec<Span> {
    copy::fact(ctx.wording_turn(), key, pool, &ctx.actor_slots(), parts)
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
        "development",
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

/// How far a move that was not played stands from the played one in the rotation of wordings, so a
/// note that describes both does not use the same sentence twice.
const OTHER_MOVE_TURN: u64 = 11;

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
    /// A move other than the one played: the engine's choice or a reply.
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
            turn: turn.wrapping_add(OTHER_MOVE_TURN),
        })
    }

    fn played(ctx: &'a PlyCtx) -> Option<Self> {
        let played = crate::brilliant::move_in(&ctx.before, &ctx.uci)?;
        let turn = ctx.wording_turn();
        let change = Self::new(
            &ctx.before,
            &ctx.after,
            played,
            ctx.phase,
            &ctx.perspective,
            turn,
        )?;
        Some(Self { turn, ..change })
    }

    /// One wording of a fact about this move, with the side that makes it as `{m}`.
    fn say(&self, key: &str, pool: &[&str], parts: &[copy::Part<'_>]) -> Vec<Span> {
        let slots = Slots {
            mover: self.perspective.of(self.moved.color).clone(),
            other: self.perspective.of(!self.moved.color).clone(),
            ..Slots::default()
        };
        copy::fact(self.turn, key, pool, &slots, parts)
    }

    /// Where the captured piece stood; the destination unless the capture is en passant.
    fn taken_square(&self) -> Square {
        if self.played.is_en_passant() {
            Square::from_coords(self.to.file(), self.from.rank())
        } else {
            self.to
        }
    }
}

pub(crate) mod ideas;

fn castling_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let side = ctx.played.castling_side()?;
    let us = ctx.moved.color;
    let ours = ctx.after.board().pawns() & ctx.after.board().by_color(us);
    let shield: Vec<Square> = (ours
        & adjacent_files(ctx.to.file())
        & Bitboard::from_rank(us.relative_rank(Rank::Second)))
    .into_iter()
    .collect();
    let mut pool = vec![
        "castling brings the king to {k} and the rook to {r}.",
        "the king tucks in on {k}, and the rook comes to {r} in the same move.",
        "with one move the king leaves the centre for {k} and the rook joins in on {r}.",
        "the king heads for {k}, and the rook swings over to {r}.",
        "castling settles the king on {k} and brings the rook to {r}.",
    ];
    if shield.len() > 1 {
        pool.extend([
            "castling puts the king on {k} behind the pawns on {pawns}, and the rook on {r}.",
            "the king goes to {k}, where the pawns on {pawns} shield it, and the rook comes to {r}.",
            "the pawns on {pawns} now stand in front of the king on {k}, and the rook has come to {r}.",
            "{m} {m:castle|castles} behind the pawns on {pawns}: king to {k}, rook to {r}.",
        ]);
    }
    Some(ctx.say(
        "castle",
        &pool,
        &[
            ("k", at(ctx.to)),
            ("r", at(side.rook_to(us))),
            ("pawns", squares(&shield)),
        ],
    ))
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
    Some(tell(
        ctx,
        "answered attack",
        &[
            "the {a} attacks the {t}, but {o} can move it out of the attack with {san}.",
            "the attack on the {t} does not last: {o} can step away with {san}.",
            "attacking the {t} with the {a} leaves {o} a simple answer in {san}.",
            "the {a} goes after the {t}, and {san} moves it to a safer square.",
            "{o} can answer the attack on the {t} by moving it with {san}.",
        ],
        &[
            ("a", on(ctx.moved.role, ctx.to)),
            ("t", on(reply.role(), target)),
            ("san", move_span(san, uci)),
        ],
    ))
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
                return Some(played.say(
                    "conceded passer",
                    &[
                        "moving the pawn to {to} gives {o} {x}.",
                        "with the pawn on {to}, {o} now {o:have|has} {x}.",
                        "putting the pawn on {to} leaves {o} with {x}.",
                        "the pawn goes to {to} and hands {o} {x}.",
                    ],
                    &[
                        ("to", at(played.to)),
                        ("x", passed_pawns(&enemy.new_passers)),
                    ],
                ));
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

    let clauses = forced_recapture_clauses(&forced, false, &ctx.perspective, ctx.wording_turn());
    if clauses.is_empty() {
        return None;
    }
    // The side that has to take back is the one that just moved.
    Some(tell(
        ctx,
        "allowed recapture",
        &[
            "this allows {reply}, forcing {m} to recapture with {back}, {clauses}.",
            "{o} can now play {reply}. {M} {m:have|has} to take back with {back}, {clauses}.",
            "after {reply}, {m} {m:have|has} to recapture with {back}, {clauses}.",
            "the trouble starts with {reply}: {m} must take back with {back}, {clauses}.",
            "it lets {o} play {reply}, and {m} must recapture with {back}, {clauses}.",
        ],
        &[
            ("reply", move_span(reply_san, reply_uci)),
            ("back", forced.recapture()),
            ("clauses", joined(clauses)),
        ],
    ))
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
    Some(change.say(
        "escape",
        &[
            "the {p} moves out of the {role}’s attack, from {from} to {to}.",
            "the {a} was attacking the {p} on {from}, so it moves to {to}.",
            "{to} is a safer square for the {p}, which the {a} was attacking on {from}.",
            "the {p} leaves {from}, where the {a} could take it, for {to}.",
            "the {a} had its eye on {from}, and the {p} steps aside to {to}.",
            "with the {a} attacking {from}, the {p} relocates to {to}.",
        ],
        &[
            ("p", word(piece_name(change.moved.role))),
            ("role", word(piece_name(attack.role()))),
            ("a", on(attack.role(), attack.from()?)),
            ("from", at(change.from)),
            ("to", at(change.to)),
        ],
    ))
}

fn check_evasion_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    if !ctx.before.is_check() {
        return None;
    }
    let board = ctx.before.board();
    let checker = ctx.before.checkers().first()?;
    let taken = ctx.taken_square();
    let king = ctx.moved.role == Role::King;
    let (key, pool): (&str, &[&str]) = if ctx.played.is_capture() {
        if ctx.before.checkers().contains(taken) {
            (
                "evasion capture",
                &[
                    "the {p} answers the check by taking the {t}.",
                    "the check is over: the {p} from {from} takes the checking {t}.",
                    "the {p} takes the {t}, which was giving check.",
                    "the checking {t} is captured by the {p}.",
                    "the {p} deals with the check at its source and takes the {t}.",
                ],
            )
        } else if king {
            (
                "evasion king capture",
                &[
                    "the king leaves the check by taking the {t}.",
                    "the king gets out of check and takes the {t} on the way.",
                    "taking the {t} also takes the king out of the check from the {c}.",
                    "the king answers the check from the {c} by capturing the {t}.",
                ],
            )
        } else {
            // An en passant capture can close the line of the check.
            ("evasion plain", &["the {p} answers the check from {to}."])
        }
    } else if king {
        (
            "evasion king",
            &[
                "the king steps out of check to {to}.",
                "the king gets away from the check by the {c} and goes to {to}.",
                "the king leaves {from} for {to} to escape the check from the {c}.",
                "{to} takes the king out of the check from the {c}.",
                "with the {c} giving check, the king moves over to {to}.",
            ],
        )
    } else {
        (
            "evasion block",
            &[
                "the {p} blocks the check on {to}.",
                "the {p} steps in on {to}, between the king on {k} and the checking {c}.",
                "the {p} from {from} closes the line on {to} and stops the check from the {c}.",
                "the {c} gave check, and the {p} now shields the king from {to}.",
                "the {p} gets in the way on {to}, so the check from the {c} is over.",
            ],
        )
    };
    Some(ctx.say(
        key,
        pool,
        &[
            ("p", word(piece_name(ctx.moved.role))),
            ("t", on(ctx.played.capture().unwrap_or(Role::Pawn), taken)),
            ("c", on(board.role_at(checker)?, checker)),
            ("k", at(board.king_of(ctx.moved.color)?)),
            ("from", at(ctx.from)),
            ("to", at(ctx.to)),
        ],
    ))
}

fn promotion_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let role = ctx.played.promotion()?;
    Some(ctx.say(
        "promotion",
        &[
            "the pawn promotes to a {r} on {to}.",
            "the pawn reaches {to} and becomes a {r}.",
            "a new {r} appears on {to}: the pawn has gone all the way.",
            "the pawn from {from} arrives on {to} and turns into a {r}.",
            "{to} is the last step, and the pawn becomes a {r}.",
        ],
        &[
            ("r", word(piece_name(role))),
            ("from", at(ctx.from)),
            ("to", at(ctx.to)),
        ],
    ))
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
        return Some(ctx.say(
            "fianchetto start",
            &[
                "the pawn clears {entry} for a possible {wing} fianchetto.",
                "the pawn makes room on {entry}, so the bishop on {home} has a way to the long diagonal.",
                "with {entry} free, a {wing} fianchetto is possible for the bishop on {home}.",
                "the pawn step to {to} gives the bishop on {home} a way out through {entry}.",
                "the pawn on {to} prepares a {wing} fianchetto, with {entry} free for the bishop on {home}.",
            ],
            &[
                ("entry", at(entry)),
                ("home", at(home)),
                ("to", at(ctx.to)),
                ("wing", word(wing)),
            ],
        ));
    }
    if ctx.moved.role != Role::Bishop || ctx.from != home || ctx.to != entry {
        return None;
    }
    let pawn = [Rank::Third, Rank::Fourth]
        .into_iter()
        .map(|rank| relative(flank, rank))
        .find(|sq| board.piece_at(*sq) == Some(Role::Pawn.of(us)))?;

    let mut why = ctx.say(
        "fianchetto",
        &[
            "the bishop develops to {entry}, completing the {wing} fianchetto on the long diagonal.",
            "the {wing} fianchetto is complete: the bishop takes its place on {entry}, on the long diagonal.",
            "the bishop settles on {entry} behind the pawn on {pawn}, a {wing} fianchetto on the long diagonal.",
            "with the pawn on {pawn} in front of it, the bishop takes up the long diagonal from {entry}.",
        ],
        &[
            ("entry", at(entry)),
            ("pawn", at(pawn)),
            ("wing", word(wing)),
        ],
    );
    let inside = relative(bishop_file, Rank::Third);
    let line = match board.role_at(inside) {
        Some(piece) => ctx.say(
            "fianchetto blocked",
            &[
                "The {x} currently blocks the diagonal.",
                "For now the {x} stands in its way.",
                "It will see further once the {x} moves.",
                "The {x} is still in front of it on that diagonal.",
            ],
            &[("x", on(piece, inside))],
        ),
        None => ctx.say(
            "fianchetto open",
            &[
                "Its line reaches {c}.",
                "From there it bears on {c}.",
                "It already looks at {c}.",
                "Nothing stands between it and {c}.",
            ],
            &[("c", at(relative(centre_file, Rank::Fourth)))],
        ),
    };
    copy::push_sentence(&mut why, line);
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
    let mut why = ctx.say(
        "development",
        &[
            "this develops the {p} from {from} to {to}",
            "the {p} leaves {from} and joins the game on {to}",
            "the {p} comes into play on {to}",
            "one more piece in the game: the {p} goes from {from} to {to}",
            "the {p} gets off the back rank and lands on {to}",
            "{m} {m:bring|brings} the {p} out to {to}",
            "out comes the {p}, from {from} to {to}",
            "the {p} from {from} takes up a post on {to}",
        ],
        &[
            ("p", word(piece_name(ctx.moved.role))),
            ("from", at(ctx.from)),
            ("to", at(ctx.to)),
        ],
    );
    for span in development_detail(ctx).unwrap_or_default() {
        copy::push(&mut why, span);
    }
    copy::push(&mut why, text("."));
    Some(why)
}

/// What the developed piece does from its new square, as the end of the sentence: the pawn it
/// attacks, the piece it guards, the centre squares it covers, or the way it clears for castling.
fn development_detail(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let board = ctx.after.board();
    let us = ctx.moved.color;
    let sees = board.attacks_from(ctx.to);
    let mut details: Vec<(&str, [&str; 4], Vec<Span>)> = Vec::new();
    if let Some(target) = (sees & board.pawns() & board.by_color(!us)).first() {
        details.push((
            "develop attack",
            [
                ", attacking the {x}",
                ", where it attacks the {x}",
                ", with the {x} in its sights",
                ", and it hits the {x}",
            ],
            on(Role::Pawn, target),
        ));
    }
    // Only a piece under attack needs the guard.
    if let Some(guarded) = (sees & board.by_color(us) & !board.kings())
        .into_iter()
        .find(|sq| board.attacks_to(*sq, !us, board.occupied()).any())
    {
        details.push((
            "develop guard",
            [
                ", guarding the {x}",
                ", where it protects the {x}",
                ", and it defends the {x}",
                ", with the {x} now under its protection",
            ],
            on(board.role_at(guarded)?, guarded),
        ));
    }
    let centre: Vec<Square> = [Square::D4, Square::E4, Square::D5, Square::E5]
        .into_iter()
        .filter(|sq| sees.contains(*sq))
        .collect();
    if !centre.is_empty() {
        details.push((
            "develop centre",
            [
                ", with an eye on {x}",
                ", where it covers {x} in the centre",
                ", and it now bears on {x}",
                ", controlling {x}",
            ],
            squares(&centre),
        ));
    }
    let wing = if ctx.from.file() > File::E {
        shakmaty::CastlingSide::KingSide
    } else {
        shakmaty::CastlingSide::QueenSide
    };
    if let Some(rook) = ctx.after.castles().rook(us, wing)
        && let Some(king) = board.king_of(us)
        && (shakmaty::attacks::between(king, rook) & board.occupied()).is_empty()
    {
        details.push((
            "develop castle",
            [
                ", which leaves nothing between the king and the rook on {x}",
                ", clearing the last piece between the king and the rook on {x}",
                ", and now no piece stands between the king and the rook on {x}",
                ", which clears the way to the rook on {x} for castling",
            ],
            at(rook),
        ));
    }
    let (key, pool, x) = copy::pick_wording(ctx.turn, "develop detail", details)?;
    Some(ctx.say(key, &pool, &[("x", x)]))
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
    let board = ctx.after.board();
    let us = ctx.moved.color;
    let covered = (board.attacks_from(ctx.to) & file_mask(neighbor)).single_square()?;
    // A bishop at home that had no move of its own before the pawn went.
    let freed =
        (board.bishops() & board.by_color(us) & Bitboard::from_rank(us.relative_rank(Rank::First)))
            .into_iter()
            .find(|sq| reach(ctx.before.board(), *sq) == 0 && reach(board, *sq) > 0);
    let mut pool = vec![
        "the pawn occupies the centre on {to} and covers {c}.",
        "the pawn takes its share of the centre on {to} and keeps an eye on {c}.",
        "a pawn on {to} claims space in the centre and guards {c}.",
        "the pawn plants itself on {to}, in the centre, and covers {c}.",
        "{to} is a central square, and from there the pawn also covers {c}.",
        "{m} {m:stake|stakes} a claim in the centre with the pawn on {to}, which covers {c}.",
    ];
    if freed.is_some() {
        pool.extend([
            "the pawn goes to {to} in the centre, covers {c} and opens a line for the bishop on {b}.",
            "the pawn on {to} covers {c}, and the bishop on {b} now has a way out.",
            "two jobs in one: the pawn takes a central post on {to}, covering {c}, and frees the bishop on {b}.",
        ]);
    }
    Some(ctx.say(
        "centre",
        &pool,
        &[
            ("to", at(ctx.to)),
            ("c", at(covered)),
            ("b", at(freed.unwrap_or(ctx.from))),
        ],
    ))
}

fn chances_row(ctx: &PlyCtx) -> Vec<Span> {
    let before = pct(ctx.ep_before);
    let after = pct(ctx.ep_after);
    let pool: &[&str] = if before == after {
        &[
            "winning chances for {m}: {before}% before the move, {after}% after it{best}.",
            "winning chances for {m} stay at {after}%{best}.",
            "winning chances for {m}: still {after}%{best}.",
            "winning chances for {m} do not move from {after}%{best}.",
        ]
    } else {
        &[
            "winning chances for {m}: {before}% before the move, {after}% after it{best}.",
            "winning chances for {m} go from {before}% to {after}%{best}.",
            "winning chances for {m}: {after}% now, {before}% before this move{best}.",
            "winning chances for {m}: from {before}% to {after}%{best}.",
        ]
    };
    let best = ctx
        .ep_if_best
        .filter(|best| ctx.has_better_move() && pct(*best) > after)
        .map(|best| format!(" ({}% with the engine's move)", pct(best)))
        .unwrap_or_default();
    tell(
        ctx,
        "chances",
        pool,
        &[
            ("before", word(before.to_string())),
            ("after", word(after.to_string())),
            ("best", word(best)),
        ],
    )
}

fn capture_row(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let taken = ctx.played.capture()?;
    let gain = capture_gain(ctx.before, ctx.played);
    let mut spans = ctx.say(
        "capture",
        &[
            "the {a} takes the {v}",
            "the {a} captures the {v}",
            "{m} {m:take|takes} the {v} with the {a}",
            "the {a} removes the {v}",
            "off comes the {v}: the {a} takes it",
            "the {v} falls to the {a}",
            "the {v} is taken by the {a}",
        ],
        &[
            ("a", on(ctx.moved.role, ctx.from)),
            ("v", on(taken, ctx.taken_square())),
        ],
    );
    if gain == 0 {
        copy::push(&mut spans, text(", "));
        copy::push(
            &mut spans,
            text(
                copy::wording(
                    ctx.turn,
                    "even trade",
                    &[
                        "an even exchange",
                        "an equal trade",
                        "an exchange that comes out level",
                        "a trade of equal value",
                    ],
                )
                .unwrap_or("an even exchange"),
            ),
        );
    }
    if let Some(forced) = forced_pawn_recapture(ctx) {
        copy::push(&mut spans, text("."));
        let finite = !forced.must_recapture;
        let clauses = forced_recapture_clauses(&forced, finite, ctx.perspective, ctx.turn);
        if !clauses.is_empty() {
            let (key, pool): (&str, &[&str]) = if forced.must_recapture {
                (
                    "must recapture",
                    &[
                        "{O} {o:have|has} to recapture with {back}, {clauses}.",
                        "{O} must take back with {back}, {clauses}.",
                        "That forces {o} to recapture with {back}, {clauses}.",
                        "{O} {o:need|needs} to take back with {back}, {clauses}.",
                    ],
                )
            } else {
                (
                    "may recapture",
                    &[
                        "Recapturing with {back} {clauses}.",
                        "Taking back with {back} {clauses}.",
                        "The recapture with {back} {clauses}.",
                        "If {o} {o:recapture|recaptures} with {back}, that {clauses}.",
                    ],
                )
            };
            copy::push_sentence(
                &mut spans,
                ctx.say(
                    key,
                    pool,
                    &[("back", forced.recapture()), ("clauses", joined(clauses))],
                ),
            );
        }
        return Some(spans);
    }

    let clauses = direct_capture_clauses(ctx, gain);
    if !clauses.is_empty() {
        copy::push(&mut spans, text(", "));
        for span in joined(clauses) {
            copy::push(&mut spans, span);
        }
    } else if gain > 0
        && !ctx.after.is_game_over()
        && !ctx.after.capture_moves().iter().any(|mv| mv.to() == ctx.to)
    {
        for span in ctx.say(
            "free capture",
            &[
                ", and nothing can take it back",
                ", and {o} cannot recapture",
                ", with no recapture available",
                ", and {o} {o:have|has} no way to take back",
            ],
            &[],
        ) {
            copy::push(&mut spans, span);
        }
    }
    copy::push(&mut spans, text("."));
    Some(spans)
}

fn check_row(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    if !ctx.after.is_check() || ctx.after.is_checkmate() {
        return None;
    }
    let board = ctx.after.board();
    let replies = ctx.after.legal_moves();
    let king = board.king_of(!ctx.moved.color)?;
    let checkers = ctx.after.checkers();
    // The piece that moved, unless it only opened the line for another one.
    let checker = if checkers.contains(ctx.to) {
        ctx.to
    } else {
        checkers.first()?
    };
    let mut spans = ctx.say(
        "check",
        &[
            "the {c} gives check to the king on {k}.",
            "the king on {k} is in check from the {c}.",
            "check: the {c} attacks the king on {k}.",
            "the {c} checks the king on {k}.",
            "it is check, with the {c} aiming at the king on {k}.",
        ],
        &[("c", on(board.role_at(checker)?, checker)), ("k", at(king))],
    );
    let stuck = !replies.iter().any(|mv| mv.role() == Role::King);
    let (key, pool): (&str, &[&str]) = match (replies.len(), stuck) {
        (1, _) => (
            "one reply",
            &[
                "{O} {o:have|has} only one legal reply.",
                "The only legal reply is {only}.",
                "{O} can only answer with {only}.",
                "One legal move is left, {only}.",
            ],
        ),
        (_, true) => (
            "king stuck",
            &[
                "The king has no legal move of its own, so another piece has to help.",
                "The king itself cannot move, which leaves {n} legal replies.",
                "None of the {n} legal replies is a king move.",
                "{O} {o:have|has} {n} legal replies, and none of them moves the king.",
            ],
        ),
        _ => (
            "replies",
            &[
                "{O} {o:have|has} {n} legal replies.",
                "That leaves {o} {n} legal replies.",
                "There are {n} legal ways to answer it.",
                "{O} can choose from {n} legal replies.",
            ],
        ),
    };
    // Plain SAN: the reply is not playable from the position under review.
    let only = replies
        .first()
        .and_then(|mv| helpers::san_of(ctx.after, &helpers::uci_of(*mv)))?
        .0;
    copy::push_sentence(
        &mut spans,
        ctx.say(
            key,
            pool,
            &[("only", word(only)), ("n", word(replies.len().to_string()))],
        ),
    );
    Some(spans)
}

/// Look for a retreat or an even trade for the minor piece attacked by a pawn push.
fn pawn_kick(ctx: &PositionChange<'_>, target: Square, role: Role) -> Vec<Span> {
    let mut retreat = None;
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
            None if !can_recapture => retreat = retreat.or(Some(reply)),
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

    let mut spans = ctx.say(
        "kick",
        &[
            "the pawn on {to} kicks the {t}.",
            "the pawn step to {to} asks the {t} a question.",
            "the {t} is now attacked by the pawn on {to}.",
            "the pawn on {to} chases the {t}.",
            "a pawn attacks a piece: {to} hits the {t}.",
        ],
        &[("to", at(ctx.to)), ("t", on(role, target))],
    );
    let san = |mv: Move| {
        let uci = helpers::uci_of(mv);
        helpers::san_of(ctx.after, &uci).map_or_else(Vec::new, |(san, uci)| move_span(&san, &uci))
    };
    let name = word(piece_name(role));
    let choice = if let Some((taken, reply)) = trade {
        let pool: &[&str] = if retreat.is_some() {
            &[
                "{O} can retreat or trade it for the {v} with {san}.",
                "{O} can move the {p} away, or trade it for the {v} with {san}.",
                "The choice is between a retreat and {san}, trading it for the {v}.",
                "It can go back, or {o} can trade it for the {v} with {san}.",
            ]
        } else {
            &[
                "{O} can trade it for the {v} with {san}.",
                "The {p} can be traded for the {v} with {san}.",
                "One answer is {san}, a trade for the {v}.",
                "With {san}, {o} can trade it for the {v}.",
            ]
        };
        ctx.say(
            "kick trade",
            pool,
            &[
                ("v", on(taken, reply.to())),
                ("san", san(reply)),
                ("p", name),
            ],
        )
    } else if let Some(reply) = retreat {
        ctx.say(
            "kick retreat",
            &[
                "{O} can retreat the {p}.",
                "{O} can move the {p} to safety, for example with {san}.",
                "The {p} still has a safe square, such as {sq}.",
                "It can step back, for instance with {san}.",
            ],
            &[("san", san(reply)), ("sq", at(reply.to())), ("p", name)],
        )
    } else {
        Vec::new()
    };
    copy::push_sentence(&mut spans, choice);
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
    let mut named = Vec::new();
    for (index, (sq, role)) in targets.iter().enumerate() {
        if index > 0 {
            copy::push(
                &mut named,
                text(if index + 1 == targets.len() {
                    " and "
                } else {
                    ", "
                }),
            );
        }
        copy::push(&mut named, text("the "));
        for span in on(*role, *sq) {
            copy::push(&mut named, span);
        }
    }
    let mut pool = vec![
        "the {a} now attacks {t}.",
        "the {a} takes aim at {t}.",
        "{t} now {be} under attack from the {a}.",
        "from {to} the {p} hits {t}.",
        "there is a new threat: the {a} attacks {t}.",
        "{o} {o:have|has} to watch {t}, now attacked by the {a}.",
        "the {a} goes after {t}.",
    ];
    if let [(target, role)] = targets.as_slice() {
        if board
            .attacks_to(*target, ctx.after.turn(), board.occupied())
            .is_empty()
        {
            pool.extend([
                "the {a} attacks {t}, which nothing defends.",
                "{t} has no defender, and the {a} now attacks it.",
                "the {a} finds a loose target: {t}.",
            ]);
        } else if helpers::value(*role) > helpers::value(moved.role) {
            pool.extend([
                "the {a} attacks a bigger piece, {t}.",
                "{t} is worth more than the {p} on {to} that now attacks it.",
            ]);
        }
    }
    Some(ctx.say(
        "attack",
        &pool,
        &[
            ("a", on(moved.role, ctx.to)),
            ("p", word(piece_name(moved.role))),
            ("to", at(ctx.to)),
            ("t", named),
            ("be", word(if targets.len() == 1 { "is" } else { "are" })),
        ],
    ))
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
    let count = |n: usize| format!("{n} square{}", if n == 1 { "" } else { "s" });
    let pool: &[&str] = match after.cmp(&before) {
        std::cmp::Ordering::Equal => return None,
        std::cmp::Ordering::Greater => &[
            "the {p} reaches {after} from {to}, against {before} from {from}: more active.",
            "from {to} the {p} covers {after}, up from {before} on {from}.",
            "the {p} had {before} to go to on {from}, and has {after} on {to}.",
            "{to} gives the {p} more room: {after}, compared with {before} from {from}.",
            "moving from {from} to {to} takes the {p} from {before} to {after}.",
        ],
        std::cmp::Ordering::Less => &[
            "the {p} reaches {after} from {to}, against {before} from {from}: less active.",
            "from {to} the {p} covers {after}, down from {before} on {from}.",
            "the {p} had {before} to go to on {from}, and only {after} on {to}.",
            "{to} gives the {p} less room: {after}, compared with {before} from {from}.",
            "the {p} was more active on {from}: {before} there, {after} from {to}.",
        ],
    };
    Some(tell(
        ctx,
        "activity",
        pool,
        &[
            ("p", word(piece_name(ctx.moved.role))),
            ("from", at(ctx.from)),
            ("to", at(ctx.to)),
            ("before", word(count(before))),
            ("after", word(count(after))),
        ],
    ))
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

impl ForcedPawnRecapture {
    /// The recapture by name when there is one, else "a pawn".
    fn recapture(&self) -> Vec<Span> {
        match &self.single {
            Some((san, uci)) => move_span(san, uci),
            None => word("a pawn"),
        }
    }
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
        clauses.extend(delta_clauses(&own, None, false, ctx.perspective, ctx.turn));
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
                ctx.turn,
            ));
        }
        if !own_passers_covered {
            let mut own_passers =
                side_pawn_delta(ctx.before, ctx.after, ctx.played, us).new_passers;
            if !mover_pawn_stays {
                own_passers.retain(|sq| *sq != ctx.to);
            }
            if !own_passers.is_empty() {
                clauses.push(passed_clause(
                    &own_passers,
                    None,
                    false,
                    ctx.perspective,
                    ctx.turn,
                ));
            }
        }
    }

    clauses
}

fn forced_recapture_clauses(
    forced: &ForcedPawnRecapture,
    finite: bool,
    perspective: &Perspective,
    turn: u64,
) -> Vec<Vec<Span>> {
    let mut clauses = delta_clauses(&forced.defender_delta, None, finite, perspective, turn);
    if !forced.mover_passers.is_empty() {
        clauses.push(passed_clause(
            &forced.mover_passers,
            Some(!forced.defender),
            finite,
            perspective,
            turn,
        ));
    }
    clauses
}

fn delta_clauses(
    delta: &SidePawnDelta,
    owner: Option<Color>,
    finite: bool,
    perspective: &Perspective,
    turn: u64,
) -> Vec<Vec<Span>> {
    let mut clauses = Vec::new();

    if let Some(stack) = &delta.stack {
        let doubled = match stack.squares.len() {
            2 => "doubled",
            3 => "tripled",
            _ => "stacked",
        };
        let pool: &[Clause] = if delta.stack_newly_isolated && delta.other_isolated.is_empty() {
            &[
                (
                    "leaving {n}, isolated pawns on {x}",
                    "leaves {n}, isolated pawns on {x}",
                ),
                (
                    "making the pawns on {x} {n} and isolated",
                    "makes the pawns on {x} {n} and isolated",
                ),
                (
                    "resulting in {n}, isolated pawns on {x}",
                    "results in {n}, isolated pawns on {x}",
                ),
                (
                    "creating {n}, isolated pawns on {x}",
                    "creates {n}, isolated pawns on {x}",
                ),
            ]
        } else {
            &[
                ("leaving {n} pawns on {x}", "leaves {n} pawns on {x}"),
                ("making the pawns on {x} {n}", "makes the pawns on {x} {n}"),
                (
                    "resulting in {n} pawns on {x}",
                    "results in {n} pawns on {x}",
                ),
                (
                    "putting {n} pawns on the {f}-file, on {x}",
                    "puts {n} pawns on the {f}-file, on {x}",
                ),
            ]
        };
        clauses.push(clause(
            turn,
            "stack clause",
            pool,
            finite,
            &[
                ("n", word(doubled)),
                ("f", word(stack.file.to_string())),
                ("x", squares(&stack.squares)),
            ],
        ));
    }

    if !delta.other_isolated.is_empty() {
        if delta.stack_newly_isolated {
            clauses.push(clause(
                turn,
                "stack isolated clause",
                &[
                    (
                        "isolating them along with the {x}",
                        "isolates them along with the {x}",
                    ),
                    (
                        "isolating them as well as the {x}",
                        "isolates them as well as the {x}",
                    ),
                    (
                        "leaving them isolated, together with the {x}",
                        "leaves them isolated, together with the {x}",
                    ),
                    (
                        "isolating both them and the {x}",
                        "isolates both them and the {x}",
                    ),
                ],
                finite,
                &[("x", pawns_on(&delta.other_isolated))],
            ));
        } else {
            clauses.push(isolated_clause(
                &delta.other_isolated,
                owner,
                finite,
                perspective,
                turn,
            ));
        }
    }

    if let Some(ks) = delta.king_shelter {
        let pool: &[Clause] = if ks.directly_in_front {
            &[
                ("exposing the king on {x}", "exposes the king on {x}"),
                ("opening up the king on {x}", "opens up the king on {x}"),
                (
                    "taking the pawn from in front of the king on {x}",
                    "takes the pawn from in front of the king on {x}",
                ),
                (
                    "leaving the king on {x} more open",
                    "leaves the king on {x} more open",
                ),
            ]
        } else {
            &[
                (
                    "weakening the shelter around the king on {x}",
                    "weakens the shelter around the king on {x}",
                ),
                (
                    "loosening the pawn cover around the king on {x}",
                    "loosens the pawn cover around the king on {x}",
                ),
                (
                    "taking a pawn away from the shelter of the king on {x}",
                    "takes a pawn away from the shelter of the king on {x}",
                ),
                (
                    "thinning out the pawns around the king on {x}",
                    "thins out the pawns around the king on {x}",
                ),
            ]
        };
        clauses.push(clause(
            turn,
            "shelter clause",
            pool,
            finite,
            &[("x", at(ks.king))],
        ));
    }

    if !delta.new_passers.is_empty() {
        clauses.push(passed_clause(
            &delta.new_passers,
            owner,
            finite,
            perspective,
            turn,
        ));
    }

    clauses
}

/// One consequence in two forms: "isolating the pawn on a2" after a comma, and "isolates the pawn on
/// a2" as the verb of its own sentence.
type Clause = (&'static str, &'static str);

fn clause(
    turn: u64,
    key: &str,
    pool: &[Clause],
    finite: bool,
    parts: &[copy::Part<'_>],
) -> Vec<Span> {
    let Some((participle, verb)) = copy::wording(turn, key, pool) else {
        return Vec::new();
    };
    copy::compose(
        if finite { verb } else { participle },
        &Slots::default(),
        parts,
    )
}

/// "pawn on a2", or "pawns on a2 and c2".
fn pawns_on(list: &[Square]) -> Vec<Span> {
    let mut spans = word(if list.len() == 1 {
        "pawn on "
    } else {
        "pawns on "
    });
    push_squares(&mut spans, list);
    spans
}

fn isolated_clause(
    squares: &[Square],
    owner: Option<Color>,
    finite: bool,
    perspective: &Perspective,
    turn: u64,
) -> Vec<Span> {
    let whose = owner.map_or("the", |side| perspective.of(side).poss_lower.as_str());
    clause(
        turn,
        "isolated clause",
        &[
            ("isolating {w} {x}", "isolates {w} {x}"),
            ("leaving {w} {x} isolated", "leaves {w} {x} isolated"),
            (
                "cutting {w} {x} off from other pawns",
                "cuts {w} {x} off from other pawns",
            ),
            (
                "leaving {w} {x} with no pawn on a neighbouring file",
                "leaves {w} {x} with no pawn on a neighbouring file",
            ),
        ],
        finite,
        &[("w", word(whose)), ("x", pawns_on(squares))],
    )
}

fn passed_clause(
    list: &[Square],
    given_to: Option<Color>,
    finite: bool,
    perspective: &Perspective,
    turn: u64,
) -> Vec<Span> {
    let pool: &[Clause] = if given_to.is_some() {
        &[
            ("giving {s} {x}", "gives {s} {x}"),
            ("leaving {s} with {x}", "leaves {s} with {x}"),
            ("handing {s} {x}", "hands {s} {x}"),
            ("letting {s} have {x}", "lets {s} have {x}"),
        ]
    } else {
        &[
            ("creating {x}", "creates {x}"),
            ("producing {x}", "produces {x}"),
            ("making {x}", "makes {x}"),
            ("resulting in {x}", "results in {x}"),
        ]
    };
    clause(
        turn,
        "passed clause",
        pool,
        finite,
        &[
            (
                "s",
                word(given_to.map_or("", |side| perspective.of(side).lower.as_str())),
            ),
            ("x", passed_pawns(list)),
        ],
    )
}

/// "a passed pawn on d5", or "passed pawns on d5 and f5".
fn passed_pawns(list: &[Square]) -> Vec<Span> {
    let mut spans = word(if list.len() == 1 {
        "a passed pawn on "
    } else {
        "passed pawns on "
    });
    push_squares(&mut spans, list);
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
fn joined(clauses: Vec<Vec<Span>>) -> Vec<Span> {
    let len = clauses.len();
    let mut spans = Vec::new();
    for (index, clause) in clauses.into_iter().enumerate() {
        if index > 0 {
            copy::push(
                &mut spans,
                text(if index + 1 == len {
                    if len >= 3 { ", and " } else { " and " }
                } else {
                    ", "
                }),
            );
        }
        for span in clause {
            copy::push(&mut spans, span);
        }
    }
    spans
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
        return Some(passed_pawn_row(board, us, to, same_file));
    }
    let turn = board_turn(board, to);
    let say = |key: &str, pool: &[&str], parts: &[copy::Part<'_>]| {
        copy::fact(turn, key, pool, &Slots::default(), parts)
    };
    if count > 1 {
        let others: Vec<Square> = same_file.into_iter().filter(|sq| *sq != to).collect();
        let all: Vec<Square> = same_file.into_iter().collect();
        let pool: &[&str] = if is_isolated {
            &[
                "the pawn on {to} is {n} with the {others} and is isolated.",
                "the pawns on {all} are {n} on the {f}-file, with no friendly pawn next to them.",
                "the pawn on {to} shares the {f}-file with the {others}: {n} and isolated.",
                "the {f}-file holds the pawns on {all}, {n} and isolated.",
            ]
        } else {
            &[
                "the pawn on {to} is {n} with the {others}.",
                "the pawns on {all} are {n} on the {f}-file.",
                "the pawn on {to} shares the {f}-file with the {others}, so they are {n}.",
                "the {f}-file now holds {n} pawns, on {all}.",
            ]
        };
        return Some(say(
            "stack",
            pool,
            &[
                ("to", at(to)),
                ("n", word(stack_word(count))),
                ("f", word(to.file().to_string())),
                ("others", pawns_on(&others)),
                ("all", squares(&all)),
            ],
        ));
    }
    if is_isolated {
        return Some(say(
            "isolated",
            &[
                "the pawn on {to} is isolated, with no friendly pawn on an adjacent file.",
                "the pawn on {to} stands alone: isolated, with no friendly pawn on the files next to it.",
                "the pawn on {to} is isolated, so pieces have to defend it.",
                "with no friendly pawn on the files beside it, the pawn on {to} is isolated.",
            ],
            &[("to", at(to))],
        ));
    }
    if let Some(partner) = (ours & neighbours & Bitboard::from_rank(to.rank())).first() {
        let cover: Vec<Square> = (board.attacks_from(to) | board.attacks_from(partner))
            .into_iter()
            .collect();
        return Some(say(
            "phalanx",
            &[
                "the pawns on {to} and {p} stand side by side.",
                "the pawns on {to} and {p} stand side by side and cover {cover}.",
                "the pawn on {to} lines up next to the pawn on {p}. Together they cover {cover}.",
                "next to the pawn on {p}, the pawn on {to} helps to cover {cover}.",
                "a pair of pawns on {to} and {p} now covers {cover}.",
                "{to} and {p} hold neighbouring pawns, which control {cover} between them.",
            ],
            &[
                ("to", at(to)),
                ("p", at(partner)),
                ("cover", squares(&cover)),
            ],
        ));
    }
    None
}

/// "doubled", "tripled" or "stacked", for the pawns of one side on one file.
fn stack_word(count: usize) -> &'static str {
    match count {
        2 => "doubled",
        3 => "tripled",
        _ => "stacked",
    }
}

/// Where a fact stands in the rotation of wordings when only the board is known: the same board
/// always gives the same wording.
fn board_turn(board: &Board, to: Square) -> u64 {
    let pieces = format!("{:x}{:x}", board.occupied().0, board.white().0);
    copy::hash_for(CoachPersona::Classic, &pieces, u16::from(u8::from(to)), 0)
}

fn passed_pawn_row(board: &Board, us: Color, to: Square, same_file: Bitboard) -> Vec<Span> {
    let distance = to.rank().distance(us.relative_rank(Rank::Eighth));
    let ranks = format!(
        "{distance} {}",
        if distance == 1 { "rank" } else { "ranks" }
    );
    let others: Vec<Square> = same_file.into_iter().filter(|sq| *sq != to).collect();
    let guard = (board.attacks_to(to, us, board.occupied()) & board.pawns()).first();
    let (key, pool): (&str, &[&str]) = if !others.is_empty() {
        (
            "passed stack",
            &[
                "the pawn on {to} is passed ({d} from promotion) and {n} with the {others}.",
                "the pawn on {to} is a passed pawn with {d} to go, {n} with the {others}.",
                "the passed pawn on {to} is {d} from promotion. It is {n} with the {others}.",
                "no enemy pawn can stop the passed pawn on {to}, which is {n} with the {others} and has {d} to go.",
            ],
        )
    } else if guard.is_some() {
        (
            "passed guarded",
            &[
                "the pawn on {to} is passed, protected by the pawn on {g}, and {d} from promotion.",
                "the passed pawn on {to} has the pawn on {g} behind it and {d} to go to promotion.",
                "a protected passed pawn: {to} is held by the pawn on {g}, {d} from promotion.",
                "the pawn on {g} protects the passed pawn on {to}, which is {d} from promotion.",
            ],
        )
    } else {
        (
            "passed",
            &[
                "the pawn on {to} is passed and is {d} from promotion.",
                "no enemy pawn can stop the passed pawn on {to}, which is {d} from promotion.",
                "the pawn on {to} is a passed pawn with {d} left to go.",
                "the passed pawn on {to} has {d} to go before it promotes.",
                "a passed pawn stands on {to}, {d} from promotion.",
            ],
        )
    };
    copy::fact(
        board_turn(board, to),
        key,
        pool,
        &Slots::default(),
        &[
            ("to", at(to)),
            ("d", word(ranks)),
            ("n", word(stack_word(same_file.count()))),
            ("g", at(guard.unwrap_or(to))),
            ("others", pawns_on(&others)),
        ],
    )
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
        0 => "no minor piece left at home".to_string(),
        1 => "one minor piece still at home".to_string(),
        n => format!("{n} minor pieces still at home"),
    };
    Some(tell(
        ctx,
        "development row",
        &[
            "development: {m} {m:have|has} {a}, {o} {o:have|has} {b}.",
            "development so far: {a} for {m}, {b} for {o}.",
            "development: {o} {o:have|has} {b}, and {m} {m:have|has} {a}.",
            "development, counted in minor pieces still on their first squares: {x} for {m}, {y} for {o}.",
        ],
        &[
            ("a", word(count(ours))),
            ("b", word(count(theirs))),
            ("x", word(ours.to_string())),
            ("y", word(theirs.to_string())),
        ],
    ))
}

fn king_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if ctx.phase == Phase::Endgame || ctx.castled {
        return None;
    }
    let us = ctx.moved.color;
    let could = ctx.before.castles().has_color(us);
    let can = ctx.after.castles().has_color(us);
    if !could || can {
        return None;
    }
    Some(tell(
        ctx,
        "castling right",
        &[
            "moving the {p} gives up the right to castle for good.",
            "after this {p} move, {m} can no longer castle.",
            "the {p} has left {from}, and with it goes the right to castle.",
            "{m} {m:give|gives} up castling with this {p} move.",
            "with the {p} gone from {from}, castling is off the table for {m}.",
        ],
        &[
            ("p", word(piece_name(ctx.moved.role))),
            ("from", at(ctx.from)),
        ],
    ))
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
    let points = |n: i32| crate::replies::points(n);
    if white == black {
        return tell(
            ctx,
            "material level",
            &[
                "material is level ({n} each).",
                "material is even, with {n} on each side.",
                "material: level, {n} each.",
                "material stands at {n} for both sides.",
            ],
            &[("n", word(points(white)))],
        );
    }
    let ahead = ctx.perspective.of(if white > black {
        Color::White
    } else {
        Color::Black
    });
    let (more, less) = (white.max(black), white.min(black));
    copy::fact(
        ctx.wording_turn(),
        "material",
        &[
            "material: {m} {m:are|is} up {n} ({more} to {less}).",
            "material: {m} {m:lead|leads} by {n}, {more} to {less}.",
            "material count: {more} to {less}, so {m} {m:are|is} {n} ahead.",
            "material is {more} to {less}, {n} in {mp} favour.",
        ],
        &Slots {
            mover: ahead.clone(),
            ..Slots::default()
        },
        &[
            ("n", word(points(more - less))),
            ("more", word(more.to_string())),
            ("less", word(less.to_string())),
        ],
    )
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
    Some(tell(
        ctx,
        "cause",
        &[
            "what went wrong: {what}.",
            "this comes down to {what}.",
            "the reason it fails: {what}.",
            "the cause: {what}.",
            "at the root of it: {what}.",
        ],
        &[("what", word(what))],
    ))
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
    let pool: &[&str] = if ctx.clock_ms.is_some() {
        &[
            "clock: {spent} on this move, {left} left.",
            "clock: {spent} spent here, {left} to go.",
            "clock: {left} left after {spent} on this move.",
            "clock: this move took {spent}, leaving {left}.",
        ]
    } else {
        &[
            "clock: {spent} on this move.",
            "clock: {spent} spent here.",
            "clock: this move took {spent}.",
            "clock: {spent} went into this move.",
        ]
    };
    Some(tell(
        ctx,
        "clock",
        pool,
        &[
            ("spent", word(spent)),
            (
                "left",
                word(ctx.clock_ms.map(clock_text).unwrap_or_default()),
            ),
        ],
    ))
}

#[cfg(test)]
mod tests {
    use crate::testkit::says;
    use crate::{Span, coach_notes, copy, testkit};

    /// How a note can say that only one kind of reply is possible.
    const FORCED: &str = "to recapture with|must take back|must recapture|to take back with";
    const TRADE: &str = "exchange|trade";
    const ISOLATED: &str = "isolat|off from other pawns|with no pawn on a neighbouring file";
    /// What one check of the pawn structure can claim, for a note that must not claim any of it.
    const STRUCTURE: &str = "doubl|tripl|isolat|passed|king on|neighbouring|other pawns";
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
            rows.iter()
                .any(|r| r.starts_with("material") && says(r, &["39", "level|even|both"])),
            "{rows:?}"
        );
        assert!(
            rows.iter()
                .any(|r| says(r, &["knight", "f3", "g1", "3 squares", "5 squares"])),
            "{rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.starts_with("development")),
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
            let text = testkit::plain(why);
            assert!(
                says(
                    &text,
                    &["pawn", "a6", "bishop on b5", "trad", "knight on c6"]
                ),
                "{text}"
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
        assert!(says(&why, &["pawn", "a6", "bishop on b5"]), "{why}");
        assert!(!says(&why, &[TRADE]) && !why.contains("trad"), "{why}");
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
        assert!(!why.contains("bishop on b5"), "{why}");
    }

    #[test]
    fn new_threats_can_come_from_bishops_and_knights() {
        for (fen, san, expected) in [
            (
                "6k1/8/2r5/8/8/8/4B3/4K3 w - - 0 1",
                "Bb5",
                ["bishop", "b5", "rook on c6"],
            ),
            (
                "4k3/8/8/4q3/8/8/8/1K4N1 w - - 0 1",
                "Nf3",
                ["knight", "f3", "queen on e5"],
            ),
        ] {
            let game = testkit::game_from_fen_san("test:threat", fen, &[san]);
            let scripts = [testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)];
            let why = why_at(&game, &scripts, 1);
            assert!(says(&why, &expected), "{why}");
            assert!(!deeper_text(&game, &scripts, 1).contains(&why), "{why}");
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
        assert!(!why.contains("rook on c6"), "{why}");
    }

    #[test]
    fn quiet_opening_moves_explain_central_control_and_development() {
        let game = testkit::game_from_san("test:opening-ideas", &["e4", "e5", "Nf3"]);
        let scripts = [
            testkit::Script::new(1, MoveClass::Book, 0.5, 0.5),
            testkit::Script::new(3, MoveClass::Excellent, 0.5, 0.5),
        ];
        let centre = why_at(&game, &scripts, 1);
        assert!(says(&centre, &["pawn", "e4", "d5"]), "{centre}");
        let develops = why_at(&game, &scripts, 3);
        assert!(says(&develops, &["knight", "f3"]), "{develops}");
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
                let why = testkit::plain(&note.why);
                assert!(
                    says(
                        &why,
                        &[&format!("{wing} fianchetto|the bishop on "), "g2|g7|b2|b7"]
                    ),
                    "{why}"
                );
            }
            for (note, centre) in notes[2..].iter().zip(squares) {
                let why = testkit::plain(&note.why);
                assert!(
                    says(
                        &why,
                        &[&format!("{wing} fianchetto|bishop"), "long diagonal"]
                    ),
                    "{why}"
                );
                assert!(why.ends_with(&format!(" {centre}.")), "{why}");
            }
        }
    }

    #[test]
    fn a_blocked_fianchetto_names_the_blocker_and_a_retreat_is_not_development() {
        let game = testkit::game_from_san("test:blocked", &["Nf3", "Nf6", "g3", "g6", "Bg2"]);
        let why = why_at(&game, &[], 5);
        assert!(
            says(
                &why,
                &["long diagonal", "The knight on f3|the knight on f3"]
            ),
            "{why}"
        );
        assert!(!why.contains("e4"), "{why}");

        let game = testkit::game_from_fen_san(
            "test:retreat",
            "4k3/8/8/8/8/5BP1/8/4K3 w - - 0 1",
            &["Bg2"],
        );
        let why = why_at(&game, &[], 1);
        assert!(!says(&why, &["fianchetto|long diagonal"]), "{why}");
    }

    #[test]
    fn the_engine_alternative_uses_the_same_move_ideas() {
        let game = testkit::game_from_san("test:better-move", &["a3"]);
        let scripts = [testkit::Script::new(1, MoveClass::Good, 0.54, 0.50).best("e2e4", &[])];
        let notes = coach_notes(&game, &testkit::analysis_for(&game, &scripts));
        let better = testkit::plain(&notes[0].better);
        assert!(
            better.starts_with("e4 ") && says(&better, &["pawn", "d5"]),
            "{better}"
        );

        let scripts = [testkit::Script::new(1, MoveClass::Good, 0.54, 0.50).best("h2h3", &[])];
        let notes = coach_notes(&game, &testkit::analysis_for(&game, &scripts));
        let better = testkit::plain(&notes[0].better);
        assert!(
            better.starts_with("h3 ")
                && says(&better, &["Your score|your score|for you"])
                && !says(&better, &["cent|develop|cover"]),
            "{better}"
        );
    }

    #[test]
    fn structure_claims_match_the_pawns_on_the_board() {
        for (fen, pawn, fact) in [
            (
                "4k3/8/8/P7/8/P7/P7/4K3 w - - 0 1",
                "a2",
                &[
                    "tripled",
                    "a2",
                    "a3",
                    "a5",
                    "isolated|no friendly pawn next to them",
                ][..],
            ),
            (
                "4k3/8/8/P7/8/P7/PP6/4K3 w - - 0 1",
                "a2",
                &["tripled", "a2", "a3", "a5"][..],
            ),
            (
                "4k3/5p2/5p1p/8/8/8/5P2/4K3 b - - 0 1",
                "f6",
                &[
                    "doubled",
                    "f6",
                    "f7",
                    "isolated|no friendly pawn next to them",
                ][..],
            ),
            (
                "4k3/5p2/8/8/4P3/5P2/5P2/4K3 w - - 0 1",
                "f3",
                &["doubled", "f3", "f2"][..],
            ),
            (
                "4k3/8/8/P7/8/P7/P7/4K3 w - - 0 1",
                "a5",
                &[
                    "passed pawn|is passed",
                    "3 ranks",
                    "tripled",
                    "a2",
                    "a3",
                    "a5",
                ][..],
            ),
            (
                "4k3/8/6p1/7P/8/8/8/4K3 w - - 0 1",
                "h5",
                &["h5", "is isolated|isolated, with"][..],
            ),
            (
                "4k3/8/7p/7P/8/8/8/4K3 w - - 0 1",
                "h5",
                &["h5", "is isolated|isolated, with"][..],
            ),
            (
                "4k3/8/8/7p/6P1/8/8/4K3 b - - 0 1",
                "h5",
                &["h5", "is isolated|isolated, with"][..],
            ),
            (
                "4k3/8/6P1/7p/8/8/8/4K3 b - - 0 1",
                "h5",
                &["passed", "h5"][..],
            ),
            ("4k3/6p1/8/8/6PP/8/8/4K3 w - - 0 1", "h4", &["g4", "h4"][..]),
        ] {
            let pos = crate::motifs::parse_position(fen).unwrap();
            let row = super::pawn_structure(shakmaty::Position::board(&pos), pawn.parse().unwrap())
                .unwrap();
            let actual = testkit::plain(&row);
            assert!(says(&actual, fact), "{fen}: {actual}");
            for (claim, word) in [
                ("doubl", "doubled"),
                ("tripl", "tripled"),
                ("isolat", "isolated"),
            ] {
                let expected = fact.iter().any(|part| part.contains(word));
                assert!(expected || !actual.contains(claim), "{fen}: {actual}");
            }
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
                        testkit::plain(&row).contains("passed"),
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
                ["pawn", "e5", "d6"],
            ),
            (
                "4k3/5p2/8/4p3/8/8/3P4/4K3 b - - 0 1",
                "e4",
                ["pawn", "e4", "d3"],
            ),
        ] {
            let game = testkit::game_from_fen_san("test:centre", fen, &[san]);
            let why = why_at(
                &game,
                &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
                1,
            );
            assert!(says(&why, &fact), "{why}");
        }
    }

    #[test]
    fn endgame_notes_name_passed_pawns_and_promotions() {
        for (fen, san, expected) in [
            (
                "4k3/8/8/4P3/8/8/8/4K3 w - - 0 1",
                "e6",
                ["passed", "e6", "2 ranks"],
            ),
            (
                "8/4P3/7k/8/8/8/8/4K3 w - - 0 1",
                "e8=Q",
                ["pawn", "queen", "e8"],
            ),
        ] {
            let game = testkit::game_from_fen_san("test:pawn-ending", fen, &[san]);
            let scripts = [testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)];
            let mut analysis = testkit::analysis_for(&game, &scripts);
            analysis.plies[0].phase = openply_core::Phase::Endgame;
            let notes = coach_notes(&game, &analysis);
            let why = testkit::plain(&notes[0].why);
            assert!(says(&why, &expected), "{why}");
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
        assert!(
            says(
                &why,
                &["the pawn on d5", "the pawn on e4", "a passed pawn on d5"]
            ),
            "{why}"
        );
        assert!(!says(&why, &[ISOLATED]), "{why}");
        let rows = deeper_text(&game, &[], 1);
        assert!(
            rows.iter().any(|r| says(r, &["passed", "d5", "3 ranks"])),
            "{rows:?}"
        );
    }

    #[test]
    fn a_king_move_that_forfeits_castling_is_called_out() {
        let game = testkit::game_from_san("test:king", &["e4", "e5", "Ke2"]);
        let rows = deeper_text(&game, &[], 3);
        assert!(rows.iter().any(|r| says(r, &["castl", "king"])), "{rows:?}");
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
        assert!(!says(&ply13, &[FORCED]), "{ply13}");
        let ply24 = testkit::plain(&notes[23].why);
        assert!(!says(&ply24, &[FORCED]), "{ply24}");

        // 13...exd4 (Good): d4 is recapturable so no transient doubled-pawn claim; better Qxf3
        // explains White's forced gxf3 doubling f2/f3, isolating h2, and exposing g1.
        let ply26 = &notes[25];
        let why26 = testkit::plain(&ply26.why);
        assert!(
            says(&why26, &["the pawn on e5", "the pawn on d4"]) && !says(&why26, &[STRUCTURE]),
            "{why26}"
        );
        let better26 = testkit::plain(&ply26.better);
        assert!(
            better26.starts_with("Qxf3 ")
                && says(
                    &better26,
                    &[
                        "queen on f3",
                        "queen on f6",
                        TRADE,
                        FORCED,
                        "gxf3",
                        "doubl",
                        "f2 and f3",
                        ISOLATED,
                        "the pawn on h2",
                        "the king on g1",
                    ],
                ),
            "{better26}"
        );
        assert!(ply26.better.iter().any(|span| matches!(
            span,
            Span::Move { san, uci } if san == "gxf3" && uci == "g2f3"
        )));

        // 14.Qxf6: forces Black's gxf6 from in front of g8, doubling and isolating f6/f7 + h6.
        let ply27 = &notes[26];
        let why27 = testkit::plain(&ply27.why);
        assert!(
            says(
                &why27,
                &[
                    "the queen on f3",
                    TRADE,
                    FORCED,
                    "gxf6",
                    "the queen on f6",
                    "doubl",
                    "f6 and f7",
                    ISOLATED,
                    "the pawn on h6",
                    "the king on g8",
                ],
            ),
            "{why27}"
        );
        assert!(ply27.why.iter().any(|span| matches!(
            span,
            Span::Move { san, uci } if san == "gxf6" && uci == "g7f6"
        )));

        // 14...gxf6 directly explains the doubled, isolated pawns and king exposure.
        let ply28 = &notes[27];
        let why28 = testkit::plain(&ply28.why);
        assert!(
            says(
                &why28,
                &[
                    "the pawn on g7",
                    "the queen on f6",
                    "doubl",
                    "f6 and f7",
                    ISOLATED,
                    "the pawn on h6",
                    "the king on g8",
                ],
            ),
            "{why28}"
        );

        // 17.exf5 doubles f2 and f5; 18...Bxb2 attacks a3 in why and isolates White's a2 in deeper.
        let why33 = testkit::plain(&notes[32].why);
        assert!(
            says(
                &why33,
                &["the pawn on e4", "the pawn on f5", "doubl", "f2 and f5"]
            ) && !says(&why33, &[ISOLATED]),
            "{why33}"
        );
        assert!(
            notes[35].deeper.iter().any(|row| {
                says(
                    &testkit::plain(row),
                    &[
                        "the bishop on d4",
                        "the pawn on b2",
                        ISOLATED,
                        "your pawn on a2",
                        "a passed pawn on c7",
                    ],
                )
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
            says(
                &why26,
                &[
                    "Qxf6",
                    "our opponent",
                    FORCED,
                    "gxf6",
                    "doubl",
                    "f6 and f7",
                    ISOLATED,
                    "the pawn on h6",
                    "the king on g8",
                ],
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
        assert!(
            says(
                &why,
                &[
                    "the bishop on b5",
                    "the knight on c6",
                    TRADE,
                    FORCED,
                    "with a pawn",
                    "doubl",
                    "c6 and c7",
                ],
            ) && !says(&why, &[ISOLATED]),
            "{why}"
        );
    }

    #[test]
    fn tripling_pawns_is_named_both_directly_and_via_forced_recapture() {
        let direct = testkit::game_from_fen_san(
            "test:triple-direct",
            "4k3/8/8/8/5n2/5PP1/4PP2/4K3 w - - 0 1",
            &["gxf4"],
        );
        let why = why_at(&direct, &[], 1);
        assert!(
            says(
                &why,
                &[
                    "the pawn on g3",
                    "the knight on f4",
                    "tripl",
                    "f2, f3 and f4"
                ]
            ) && !says(&why, &[ISOLATED]),
            "{why}"
        );

        let forced = testkit::game_from_fen_san(
            "test:triple-forced",
            "r4rk1/5p2/5ppp/5q2/8/5Q2/5PPP/R4RK1 w - - 0 1",
            &["Qxf5"],
        );
        let why = why_at(&forced, &[], 1);
        assert!(says(&why, &["our opponent", FORCED, "gxf5"]), "{why}");
        assert!(says(&why, &["tripl", "f5, f6 and f7"]), "{why}");
        assert!(says(&why, &[ISOLATED, "the pawn on h6"]), "{why}");
        assert!(why.contains("the king on g8"), "{why}");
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
        assert!(says(&why, &["our opponent", FORCED, "gxf6"]), "{why}");
        assert!(says(&why, &["doubl", "f6 and f7"]), "{why}");
        assert!(says(&why, &[ISOLATED, "the pawn on h6"]), "{why}");
        assert!(!says(&why, &["the king|expos|shelter"]), "{why}");

        // Adjacent wing shield pawn (h7 taking on g6 with king on g8 and rooks on board).
        let wing = testkit::game_from_fen_san(
            "test:wing-shield",
            "5rk1/5ppp/6q1/8/8/6Q1/5PPP/5RK1 w - - 0 1",
            &["Qxg6"],
        );
        let why = why_at(&wing, &[], 1);
        assert!(
            says(&why, &["shelter|pawn cover|pawns around", "the king on g8"]),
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
        let why = why_at(&isolate, &[], 1);
        assert!(
            says(
                &why,
                &[
                    "the bishop on d4",
                    "the pawn on b2",
                    ISOLATED,
                    "your pawn on a2"
                ]
            ) && !why.contains("passed"),
            "{why}"
        );

        // Piece capture removing the last blocker of d4.
        let piece_cap = testkit::game_from_fen_san(
            "test:piece-creates-passer",
            "4k3/8/8/R2p4/3P4/8/8/4K3 w - - 0 1",
            &["Rxd5"],
        );
        let why = why_at(&piece_cap, &[], 1);
        assert!(
            says(
                &why,
                &["the rook on a5", "the pawn on d5", "a passed pawn on d4"]
            ) && !says(&why, &[ISOLATED]),
            "{why}"
        );

        // Forced gxf6 clears the g7 blocker of White's h4 pawn.
        let forced_passer = testkit::game_from_fen_san(
            "test:forced-recap-passer",
            "5rk1/5pp1/5q2/8/7P/5Q2/5PP1/5RK1 w - - 0 1",
            &["Qxf6"],
        );
        let why = why_at(&forced_passer, &[], 1);
        assert!(
            says(
                &why,
                &["you with|you a passed|you have", "a passed pawn on h4"]
            ),
            "{why}"
        );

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
            says(
                &why,
                &["pawn", "c5", "your opponent", "a passed pawn on b5"]
            ),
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
            says(
                &why,
                &[
                    "the pawn on g7",
                    "the bishop on f6",
                    "doubl",
                    "f6 and f7",
                    ISOLATED,
                    "the pawn on h6",
                ],
            ) && !why.contains("the king on"),
            "{why}"
        );
    }

    #[test]
    fn transient_and_counterattacked_captures_avoid_false_structure_claims() {
        // Scotch 3...exd4: White immediately recaptures Nxd4, so d4 is not reported as doubled.
        let scotch =
            testkit::game_from_san("test:scotch", &["e4", "e5", "Nf3", "Nc6", "d4", "exd4"]);
        let why = why_at(&scotch, &[], 6);
        assert!(
            says(&why, &["the pawn on e5", "the pawn on d4", TRADE]) && !says(&why, &[STRUCTURE]),
            "{why}"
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
        assert!(!says(&why, &[FORCED]), "{why}");
    }

    #[test]
    fn en_passant_capture_names_doubled_and_passed_pawns() {
        let ep = testkit::game_from_fen_san(
            "test:en-passant-structure",
            "4k3/8/5p2/3pP3/8/8/3P4/4K3 w - d6 0 1",
            &["exd6"],
        );
        let why = why_at(&ep, &[], 1);
        assert!(
            says(
                &why,
                &[
                    "the pawn on e5",
                    "the pawn on d5",
                    "doubled",
                    "isolated",
                    "d2 and d6",
                    "a passed pawn on d6",
                ],
            ),
            "{why}"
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
        let why = why_at(&pawn_trade, &[], 1);
        assert!(
            says(
                &why,
                &[
                    "the pawn on e4",
                    "the pawn on d5",
                    TRADE,
                    "cxd5",
                    "doubl",
                    "d5 and d6",
                    ISOLATED,
                    "the pawn on b7",
                ],
            ) && !says(&why, &[FORCED]),
            "{why}"
        );

        // Forced gxf6 with no f-pawn and e6 connected: exposes the king without claiming doubling.
        let expose_only = testkit::game_from_fen_san(
            "test:expose-only",
            "r3r1k1/6p1/4pq2/8/8/5Q2/5PP1/R4RK1 w - - 0 1",
            &["Qxf6"],
        );
        let why = why_at(&expose_only, &[], 1);
        assert!(
            says(
                &why,
                &[
                    "the queen on f3",
                    "the queen on f6",
                    TRADE,
                    "our opponent",
                    FORCED,
                    "gxf6",
                    "the king on g8",
                ],
            ) && !says(&why, &["doubl|isolat|passed"]),
            "{why}"
        );

        // Qxf6 defended by Bg5: after gxf6 White can take f6 right off, so f6 is not called doubled,
        // while f7, h6 and the king on g8 are still affected.
        let follow_up_capture = testkit::game_from_fen_san(
            "test:followup-captures-recap",
            "r4rk1/5pp1/5q1p/6B1/8/5Q2/5PPP/R4RK1 w - - 0 1",
            &["Qxf6"],
        );
        let why = why_at(&follow_up_capture, &[], 1);
        assert!(!why.contains("doubl"), "{why}");
        assert!(says(&why, &[ISOLATED, "the pawns on f7 and h6"]), "{why}");
        assert!(why.contains("the king on g8"), "{why}");
    }
}
