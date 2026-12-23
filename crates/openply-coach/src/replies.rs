//! Questions the reader can put back to the coach, answered from the stored analysis. The answers
//! are written with the note, so asking one never starts a search and never contacts a model.

use openply_core::{BlunderCause, MoveClass, Score};
use serde::{Deserialize, Serialize};
use shakmaty::Position;

use crate::Span;
use crate::copy::{self, Slots, Varier};
use crate::explain;
use crate::ply::PlyCtx;

/// A question the reader can ask about a move. The UI owns the visible wording.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoachQuestion {
    /// "Why?"
    Why,
    /// "What should I look for?"
    LookFor,
    /// "Show me the plan."
    Plan,
}

/// One question with its answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachReply {
    pub question: CoachQuestion,
    pub answer: Vec<Span>,
}

/// How many moves of the engine's line the plan shows.
const PLAN_MOVES: usize = 6;

/// Two or three questions that fit this move, or none when fewer than two have an answer. `shown`
/// holds the sentences the note already says, so an answer adds something.
pub(crate) fn build(ctx: &PlyCtx, shown: &[&[Span]], varier: &mut Varier) -> Vec<CoachReply> {
    if ctx.after.is_game_over() || matches!(ctx.class, MoveClass::Book | MoveClass::Forced) {
        return Vec::new();
    }
    let replies: Vec<CoachReply> = [
        (CoachQuestion::Why, why(ctx, shown)),
        (CoachQuestion::LookFor, look_for(ctx, varier)),
        (CoachQuestion::Plan, plan(ctx)),
    ]
    .into_iter()
    .filter_map(|(question, answer)| {
        answer
            .filter(|spans| !spans.is_empty())
            .map(|answer| CoachReply { question, answer })
    })
    .collect();
    if replies.len() < 2 {
        return Vec::new();
    }
    replies
}

/// The cause and the numbers behind an error, then the facts this personality looks at.
fn why(ctx: &PlyCtx, shown: &[&[Span]]) -> Option<Vec<Span>> {
    let mut answer = Vec::new();
    let rows = explain::why_rows(ctx);
    let facts = explain::facts(ctx, ctx.voice.persona);
    for row in rows.iter().chain(
        facts
            .iter()
            .filter(|fact| !rows.contains(fact) && !explain::is_labelled(fact))
            .take(2),
    ) {
        if !shown.contains(&row.as_slice()) {
            copy::push_sentence(&mut answer, row.clone());
        }
    }
    Some(answer)
}

/// What to check in a position like this one, with the move that shows it.
fn look_for(ctx: &PlyCtx, varier: &mut Varier) -> Option<Vec<Span>> {
    let mut slots = Slots {
        san: ctx.best.clone().filter(|_| ctx.has_better_move()),
        san2: ctx.punish.clone(),
        ..ctx.actor_slots()
    };
    let (key, pool): (&'static str, &'static [&'static str]) = if !ctx.class.retry_eligible() {
        slots.san2 = ctx.engine_reply.clone();
        slots.san2.as_ref()?;
        ("look_reply", LOOK_REPLY)
    } else if ctx.mate_reply.is_some() {
        slots.san2 = ctx.mate_reply.clone();
        ("look_mate", LOOK_MATE)
    } else if matches!(ctx.score_before, Score::Mate(n) if n > 0) && slots.san.is_some() {
        ("look_own_mate", LOOK_OWN_MATE)
    } else if ctx.punish.is_some() {
        ("look_capture", LOOK_CAPTURE)
    } else if ctx.cause == Some(BlunderCause::EndgameTechnique) && slots.san.is_some() {
        ("look_endgame", LOOK_ENDGAME)
    } else if slots.san.is_some() {
        ("look_candidate", LOOK_CANDIDATE)
    } else {
        return None;
    };
    let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x6000_0006);
    copy::say(varier, key, pool, &slots, hash)
}

/// The engine's main line from this position, in words where the line has a clear point.
fn plan(ctx: &PlyCtx) -> Option<Vec<Span>> {
    let line = crate::ply::san_line(&ctx.before, &ctx.best_pv, PLAN_MOVES);
    if line.len() < 2 {
        return None;
    }
    let (san, uci) = ctx.best.clone()?;
    let mut answer = vec![
        Span::Text {
            text: "The plan starts with ".to_string(),
        },
        Span::Move { san, uci },
        Span::Text {
            text: format!(". The engine's line continues {}.", line[1..].join(" ")),
        },
    ];
    if let Some(point) = crate::lesson::continuation(ctx) {
        copy::push_sentence(&mut answer, vec![Span::Text { text: point }]);
    }
    Some(answer)
}

const LOOK_REPLY: &[&str] = &[
    "Look for the best reply before moving on. The engine expects {san2}.",
    "Ask what {o} {o:want|wants} to do next. The engine's answer is {san2}.",
    "The reply to prepare for is {san2}.",
    "Think one move ahead: {san2} is the engine's choice for {o}.",
];

const LOOK_MATE: &[&str] = &[
    "Before every move, look at each check {o} can give. Here one of them, {san2}, is mate.",
    "Look at the squares around {mp} king first. {san2} is mate here.",
    "Start with the checks: {san2} is the one that matters here.",
    "Ask which checks {o} {o:have|has} after the move. {san2} is mate.",
];

const LOOK_OWN_MATE: &[&str] = &[
    "Look at every check before anything else. {san} starts a forced mate.",
    "With the king exposed, go through the forcing moves first. {san} is the one that mates by force.",
    "Checks first, then captures. {san} leads to mate by force.",
    "Ask whether the king can still escape. After {san} it cannot, with best play.",
];

const LOOK_CAPTURE: &[&str] = &[
    "Before letting go of a piece, look at every capture {o} {o:have|has}. {san2} is the one that costs material here.",
    "Count attackers and defenders on the squares that changed. That is how {san2} shows up.",
    "Ask what {o} can take after the move. The answer here is {san2}.",
    "Look at captures first when checking a move: {san2} wins material.",
];

const LOOK_ENDGAME: &[&str] = &[
    "In an ending, compare king moves, pawn moves and passed pawns one by one. The engine picks {san}.",
    "Look at which pawns can still advance and which king is closer. The engine's move is {san}.",
    "Fewer pieces means each move can be checked further ahead. Compare the result with {san}.",
];

const LOOK_CANDIDATE: &[&str] = &[
    "Pick two or three candidate moves and compare them. {san} belongs on that list.",
    "Ask what the move improves and what it leaves behind, then compare it with {san}.",
    "Look for one more candidate before deciding. Here that was {san}.",
    "Compare the position after the move with the position after {san}.",
];

#[cfg(test)]
pub(crate) const POOLS: &[&[&str]] = &[
    LOOK_REPLY,
    LOOK_MATE,
    LOOK_OWN_MATE,
    LOOK_CAPTURE,
    LOOK_ENDGAME,
    LOOK_CANDIDATE,
];
