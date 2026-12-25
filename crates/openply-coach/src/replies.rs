//! Questions the reader can put back to the coach, answered from the stored analysis. The answers
//! are written with the note, so asking one never starts a search and never contacts a model.
//!
//! Each function here answers one question, or returns nothing when the analysis has no answer. An
//! answer never repeats a fact the note or an earlier answer already stated ([`Told`]). `dialogue`
//! then decides which question leads on to which.

use openply_core::{BlunderCause, MoveClass, Phase, Score};
use serde::{Deserialize, Serialize};
use shakmaty::{Chess, Position};

use crate::Span;
use crate::copy::{self, Slots, Varier};
use crate::explain::{self, ideas};
use crate::helpers::{self, Threat};
use crate::ply::PlyCtx;
use crate::prose::{self, Part, Prose, number, text, word};
use crate::story::Earlier;
use crate::{CoachPersona, dialogue, lines};

/// A question the reader can ask. The UI owns the visible wording and skips one it does not know.
///
/// The questions on a note itself (not the ones in [`CoachReply::next`]) never need
/// [`CoachReply::about`] to be worded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoachQuestion {
    /// "Why?"
    Why,
    /// "What should I look for?"
    LookFor,
    /// "Show me the plan."
    Plan,
    /// "What if I had played Nf3?" Always names the move in [`CoachReply::about`].
    WhatIf,
    /// "What was my opponent threatening?" Before the move, that is.
    Threat,
    /// "What is the best reply?"
    BestReply,
    /// "Did my opponent see it?"
    Answered,
    /// "How do I see this next time?"
    NextTime,
    /// "Did I do this before in this game?"
    SeenBefore,
    /// "What makes this move work?"
    WhatWorked,
    /// "What were the alternatives?"
    Alternatives,
    /// "What comes next?"
    WhatNext,
    /// "Where did the game turn?" This one and the rest are about the whole game.
    TurningPoint,
    /// "What went well?"
    WentWell,
    /// "What is the one thing to work on?"
    WorkOn,
    /// "Which moment should I replay?"
    Replay,
    /// "What happened with Nf3?" Always names the move in [`CoachReply::about`].
    WhatHappened,
    /// "Where else did it happen?"
    WhereElse,
    /// "Did the clock matter?"
    Clock,
    /// "How did the game come back?"
    Comeback,
    /// "What was the best run of moves?"
    Streak,
    /// "How did the opening go?"
    Opening,
}

/// The move a question or its answer is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoachAbout {
    pub san: String,
    pub uci: String,
    /// Where to jump: the move itself, or for a move that was not played ([`CoachQuestion::WhatIf`])
    /// the move it would have replaced.
    pub ply: u16,
}

/// One question with its answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachReply {
    pub question: CoachQuestion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<CoachAbout>,
    pub answer: Vec<Span>,
    /// The questions this answer leads on to. A conversation is at most three questions deep, and no
    /// question comes up twice in it with the same move.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub next: Vec<CoachReply>,
}

/// How many moves of the engine's line the plan shows.
pub(crate) const PLAN_MOVES: usize = 6;
/// A capture is worth calling a threat when it wins at least this much, in pawn units.
pub(crate) const THREAT_GAIN: i32 = 2;
/// Expected points between the move played and another one that count as a real difference.
pub(crate) const CLEAR_GAP: f64 = 0.05;
/// Below this gap in expected points no answer speaks of a real difference: the words for the two
/// positions can differ all the same.
pub(crate) const SLIGHT_GAP: f64 = 0.10;
/// A lead in material that makes trading pieces good advice.
const CONVERT_POINTS: i32 = 3;

/// The facts the reader has already heard about this move.
struct Told(Vec<Prose>);

impl Told {
    /// Notes `row` down and says whether it is new.
    fn first_time(&mut self, row: &Prose) -> bool {
        let new = !self.0.iter().any(|told| told == row);
        if new {
            self.0.push(row.clone());
        }
        new
    }

    /// `row` as a sentence at the end of `answer`, unless it was said before.
    fn add(&mut self, answer: &mut Prose, row: Prose) {
        if self.first_time(&row) {
            copy::push_sentence(answer, row);
        }
    }
}

fn reply(ctx: &PlyCtx, question: CoachQuestion, answer: &Prose) -> CoachReply {
    CoachReply {
        question,
        about: None,
        answer: answer.spans(ctx.voice.language),
        next: Vec::new(),
    }
}

/// One line in this personality's words. Every question has its own key, so the words vary from move
/// to move on their own.
pub(crate) fn say(
    ctx: &PlyCtx,
    varier: &mut Varier,
    key: &'static str,
    slots: &Slots,
) -> Option<Prose> {
    let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x6000_0006);
    let mut spans = copy::say(
        varier,
        key,
        lines::pool(ctx.voice.persona, key),
        slots,
        hash,
    )?;
    copy::capitalise(&mut spans);
    Some(spans)
}

/// The conversation about this move, or nothing when fewer than two questions have an answer.
/// `shown` holds the sentences the note already says, so an answer adds something.
pub(crate) fn build(
    ctx: &PlyCtx,
    shown: &[&Prose],
    earlier: Option<&Earlier>,
    varier: &mut Varier,
) -> Vec<CoachReply> {
    if ctx.after.is_game_over() || matches!(ctx.class, MoveClass::Book | MoveClass::Forced) {
        return Vec::new();
    }
    let mut told = Told(shown.iter().map(|row| (*row).clone()).collect());
    let mut replies = Vec::new();
    let mut offer = |question, answer: Option<Prose>| {
        if let Some(answer) = answer.filter(|spans| !spans.is_empty()) {
            replies.push(reply(ctx, question, &answer));
        }
    };
    use CoachQuestion::*;
    offer(WhatWorked, what_worked(ctx, &mut told));
    offer(Why, why(ctx, &mut told));
    offer(LookFor, look_for(ctx, varier));
    offer(Plan, plan(ctx, varier));
    offer(BestReply, best_reply(ctx, varier));
    offer(Threat, threat(ctx, varier));
    offer(Answered, answered(ctx, varier));
    offer(WhatNext, what_next(ctx, varier));
    offer(NextTime, next_time(ctx, varier));
    offer(Alternatives, alternatives(ctx, varier));
    replies.extend(better_move(ctx, &mut told, varier));
    replies.extend(other_move(ctx, varier));
    replies.extend(earlier.and_then(|earlier| seen_before(ctx, earlier, varier)));
    dialogue::arrange(
        replies,
        dialogue::move_order(ctx.voice.persona, !ctx.class.retry_eligible()),
    )
}

/// The cause and the numbers behind an error, then the facts this personality looks at.
fn why(ctx: &PlyCtx, told: &mut Told) -> Option<Prose> {
    let mut answer = Prose::new();
    let rows = explain::why_rows(ctx);
    let facts: Vec<_> = explain::facts(ctx, ctx.voice.persona)
        .into_iter()
        .filter(|fact| !rows.contains(fact) && !explain::is_labelled(fact))
        .take(2)
        .collect();
    for row in rows.into_iter().chain(facts) {
        told.add(&mut answer, row);
    }
    Some(answer)
}

/// What to check in a position like this one, with the move that shows it.
fn look_for(ctx: &PlyCtx, varier: &mut Varier) -> Option<Prose> {
    let mut slots = Slots {
        san: ctx.best.clone().filter(|_| ctx.has_better_move()),
        san2: ctx.punish.clone(),
        ..ctx.actor_slots()
    };
    let key = if !ctx.class.retry_eligible() {
        slots.san2 = ctx.engine_reply.clone();
        slots.san2.as_ref()?;
        "look_reply"
    } else if ctx.mate_reply.is_some() {
        slots.san2 = ctx.mate_reply.clone();
        "look_mate"
    } else if matches!(ctx.score_before, Score::Mate(n) if n > 0) && slots.san.is_some() {
        "look_own_mate"
    } else if ctx.punish.is_some() {
        "look_capture"
    } else if ctx.cause == Some(BlunderCause::EndgameTechnique) && slots.san.is_some() {
        "look_endgame"
    } else if slots.san.is_some() {
        "look_candidate"
    } else {
        return None;
    };
    say(ctx, varier, key, &slots)
}

/// The engine's main line from this position. The searches before and after a move can expect
/// different replies. Once the engine's own move is on the board the later one counts, because the
/// other answers take the reply from there.
fn main_line(ctx: &PlyCtx) -> Vec<String> {
    let played = ctx.best_pv.first() == Some(&ctx.uci);
    match ctx.next_line.first() {
        Some(reply) if played && ctx.best_pv.get(1) != Some(reply) => std::iter::once(&ctx.uci)
            .chain(&ctx.next_line)
            .cloned()
            .collect(),
        _ => ctx.best_pv.clone(),
    }
}

/// The engine's main line from this position, in words where the line has a clear point.
pub(crate) fn plan(ctx: &PlyCtx, varier: &mut Varier) -> Option<Prose> {
    let line = crate::ply::san_line(&ctx.before, &main_line(ctx), PLAN_MOVES);
    if line.len() < 2 {
        return None;
    }
    let slots = Slots {
        san: ctx.best.clone(),
        pv: line[1..].join(" "),
        ..ctx.actor_slots()
    };
    let mut answer = say(ctx, varier, "plan", &slots)?;
    if let Some(point) = crate::lesson::continuation(ctx) {
        copy::push_sentence(&mut answer, point);
    }
    Some(answer)
}

/// The strongest reply to an error, where it leads, and who has more material at the end of it.
fn best_reply(ctx: &PlyCtx, varier: &mut Varier) -> Option<Prose> {
    if ctx.mate_reply.is_some() {
        return None;
    }
    let line = crate::ply::san_line(&ctx.after, &ctx.reply_line, PLAN_MOVES);
    if line.len() < 2 {
        return None;
    }
    let slots = Slots {
        san2: ctx.engine_reply.clone(),
        pv: line[1..].join(" "),
        ..ctx.actor_slots()
    };
    let mut answer = say(ctx, varier, "reply", &slots)?;
    if let Some(row) = line_balance(ctx, &ctx.after, &ctx.reply_line, line.len(), When::After) {
        copy::push_sentence(&mut answer, row);
    }
    Some(answer)
}

/// The position after `moves` of `line`.
pub(crate) fn line_end(from: &Chess, line: &[String], moves: usize) -> Option<Chess> {
    let mut at = from.clone();
    for uci in line.iter().take(moves) {
        at = crate::motifs::play_uci(&at, uci)?;
    }
    Some(at)
}

/// Whether a count of the material means something here: no check to answer and no capture that wins
/// something for the side to move.
pub(crate) fn is_settled(at: &Chess) -> bool {
    !at.is_check()
        && !at
            .capture_moves()
            .into_iter()
            .any(|mv| openply_analysis::see::capture_gain(at, mv) > 0)
}

/// Who is ahead in material after `moves` of `line`, unless the line stops in the middle of an
/// exchange. `when` opens the sentence: two answers of one conversation can end on the same count.
pub(crate) fn line_balance(
    ctx: &PlyCtx,
    from: &Chess,
    line: &[String],
    moves: usize,
    when: When,
) -> Option<Prose> {
    let at = line_end(from, line, moves)?;
    if at.is_checkmate() {
        return Some(word("it ends in checkmate."));
    }
    if !is_settled(&at) {
        return None;
    }
    let lead = helpers::material_lead(&at, shakmaty::Color::White);
    if lead == 0 {
        return Some(word(match when {
            When::After => "after those moves material is level.",
            When::Mainline => "at the end of it material is level.",
            When::Sideline => "at the end of that line material is level.",
        }));
    }
    let slots = Slots {
        mover: ctx
            .perspective
            .of(if lead > 0 {
                shakmaty::Color::White
            } else {
                shakmaty::Color::Black
            })
            .clone(),
        ..Slots::default()
    };
    Some(prose::say(
        match when {
            When::After => "after those moves {m} {m:are|is} {p} of material ahead.",
            When::Mainline => "at the end of it {m} {m:are|is} {p} of material ahead.",
            When::Sideline => "at the end of that line {m} {m:are|is} {p} of material ahead.",
        },
        &slots,
        vec![("p", points(lead.abs()))],
    ))
}

/// The line a balance belongs to.
#[derive(Debug, Clone, Copy)]
pub(crate) enum When {
    After,
    Mainline,
    Sideline,
}

/// "3 points"
pub(crate) fn points(n: i32) -> Prose {
    let template = if n == 1 { "{n} point" } else { "{n} points" };
    say_plain(template, vec![("n", number(n))])
}

fn say_plain(template: &'static str, parts: Vec<Part>) -> Prose {
    prose::say(template, &Slots::default(), parts)
}

/// What the other side was about to do before this move, and whether the move dealt with it.
fn threat(ctx: &PlyCtx, varier: &mut Varier) -> Option<Prose> {
    let threat = helpers::threat_by(&ctx.before, !ctx.moved.color, THREAT_GAIN)?;
    let slots = threat_slots(ctx, &threat);
    let mut answer = say(
        ctx,
        varier,
        if threat.target.is_some() {
            "threat_capture"
        } else {
            "threat_mate"
        },
        &slots,
    )?;
    let played = Slots {
        san: Some((ctx.san.clone(), ctx.uci.clone())),
        ..ctx.actor_slots()
    };
    let left = threat.still_works(&ctx.after, THREAT_GAIN);
    // On a good move an unanswered threat would read as criticism; the engine sees more there.
    let key = match (left, ctx.class.retry_eligible()) {
        (true, true) => "threat_left",
        (true, false) => return Some(answer),
        (false, _) => "threat_gone",
    };
    if let Some(outcome) = say(ctx, varier, key, &played) {
        copy::push_sentence(&mut answer, outcome);
    }
    Some(answer)
}

pub(crate) fn threat_slots(ctx: &PlyCtx, threat: &Threat) -> Slots {
    let (piece, sq) = threat.target.map_or(("", String::new()), |(role, square)| {
        (helpers::piece_name(role), square.to_string())
    });
    Slots {
        san2: Some(threat.mv.clone()),
        piece,
        sq,
        ..ctx.actor_slots()
    }
}

/// Whether the other side took the chance an error gave.
fn answered(ctx: &PlyCtx, varier: &mut Varier) -> Option<Prose> {
    if !ctx.class.retry_eligible() || ctx.class == MoveClass::Inaccuracy {
        return None;
    }
    let next = ctx.next.as_ref()?;
    let key = match next.class {
        _ if next.is_best => "answered_yes",
        MoveClass::Brilliant | MoveClass::Great | MoveClass::Best => "answered_yes",
        MoveClass::Excellent | MoveClass::Good => "answered_close",
        class if class.retry_eligible() => "answered_no",
        _ => return None,
    };
    let slots = Slots {
        san2: Some((next.san.clone(), next.uci.clone())),
        phrase: explain::standing_then(ctx.mover(), 1.0 - next.ep_after),
        ..ctx.actor_slots()
    };
    say(ctx, varier, key, &slots)
}

/// How to recognise this kind of position next time: a habit, not a move.
fn next_time(ctx: &PlyCtx, varier: &mut Varier) -> Option<Prose> {
    let key = match ctx.class {
        MoveClass::Brilliant => "next_brilliant",
        MoveClass::Great => "next_great",
        class if !class.retry_eligible() => return None,
        _ if ctx.mate_reply.is_some() || ctx.mate_available => "next_king",
        _ => habit(ctx.cause, ctx.phase),
    };
    // A habit is worth hearing once. When this kind of error has used them all up, the question goes.
    let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x6000_0006);
    let mut line = |persona| {
        copy::say_once(
            varier,
            key,
            lines::pool(persona, key),
            &ctx.actor_slots(),
            hash,
        )
    };
    let mut spans = line(ctx.voice.persona).or_else(|| line(CoachPersona::Classic))?;
    copy::capitalise(&mut spans);
    Some(spans)
}

/// The habit that helps against one cause of errors, as a key in `lines`.
pub(crate) fn habit(cause: Option<BlunderCause>, phase: Phase) -> &'static str {
    match cause {
        Some(
            BlunderCause::HungPiece
            | BlunderCause::MiscountedExchange
            | BlunderCause::RemovedDefender
            | BlunderCause::TrappedPiece
            | BlunderCause::LostPawn,
        ) => "next_safety",
        Some(
            BlunderCause::OneMoveTactic
            | BlunderCause::AllowedFork
            | BlunderCause::PinOrSkewer
            | BlunderCause::DiscoveredAttack
            | BlunderCause::Combination,
        ) => "next_tactic",
        Some(BlunderCause::Mate) => "next_king",
        Some(BlunderCause::EndgameTechnique | BlunderCause::AllowedPromotion) => "next_endgame",
        Some(BlunderCause::Other) | None if phase == Phase::Endgame => "next_endgame",
        Some(BlunderCause::Other) | None => "next_quiet",
    }
}

/// The same kind of error earlier in the game, and what each of them cost.
fn seen_before(ctx: &PlyCtx, earlier: &Earlier, varier: &mut Varier) -> Option<CoachReply> {
    let cost = |loss: f64| (loss * 100.0).round() as i64;
    let (then, now) = (cost(earlier.loss), cost(ctx.ep_loss));
    let slots = Slots {
        san: Some((earlier.about.san.clone(), earlier.about.uci.clone())),
        n2: earlier.number,
        phrase: word(earlier.phrase),
        ending: say_plain(
            if then == 1 {
                "That one cost {n} percentage point of winning chances, this one {n2}"
            } else {
                "That one cost {n} percentage points of winning chances, this one {n2}"
            },
            vec![("n", number(then)), ("n2", number(now))],
        ),
        ..ctx.actor_slots()
    };
    Some(CoachReply {
        about: Some(earlier.about.clone()),
        ..reply(
            ctx,
            CoachQuestion::SeenBefore,
            &say(ctx, varier, "seen", &slots)?,
        )
    })
}

/// What makes a Brilliant or Great move work: the material it offers and the point of the line.
fn what_worked(ctx: &PlyCtx, told: &mut Told) -> Option<Prose> {
    if !matches!(ctx.class, MoveClass::Brilliant | MoveClass::Great) {
        return None;
    }
    let mut answer = Prose::new();
    if ctx.class == MoveClass::Brilliant && ctx.sacrificed > 0 {
        let offered = points(i32::try_from(ctx.sacrificed).unwrap_or(0));
        let offer = prose::say(
            "{m} {m:offer|offers} up to {p} of material.",
            &ctx.actor_slots(),
            vec![("p", offered)],
        );
        told.add(&mut answer, offer);
    }
    // The reason in the note is the first idea; these are the others.
    let ideas = ideas::played(ctx, None);
    for idea in ideas.into_iter().filter(|idea| idea.rank >= 40).take(3) {
        told.add(&mut answer, idea.spans);
    }
    let main = main_line(ctx);
    let on_line = ctx.best_pv.first() == Some(&ctx.uci);
    if on_line
        && let Some(row) = line_balance(ctx, &ctx.before, &main, PLAN_MOVES, When::Mainline)
        && main.len() > 1
    {
        let line = crate::ply::san_line(&ctx.before, &main, PLAN_MOVES);
        copy::push_sentence(
            &mut answer,
            say_plain(
                "play it out with {line}, and {row}",
                vec![("line", text(line[1..].join(" ")).into()), ("row", row)],
            ),
        );
    }
    Some(answer)
}

/// What a good move sets up: a threat of its own, a won ending, or the move the engine has ready.
fn what_next(ctx: &PlyCtx, varier: &mut Varier) -> Option<Prose> {
    if ctx.class.retry_eligible() {
        return None;
    }
    if let Some(threat) = helpers::threat_by(&ctx.after, ctx.moved.color, THREAT_GAIN)
        && threat.target.is_some()
    {
        let slots = Slots {
            san: Some(threat.mv.clone()),
            ..threat_slots(ctx, &threat)
        };
        return say(ctx, varier, "then_threat", &slots);
    }
    let key = matches!(ctx.class, MoveClass::Brilliant | MoveClass::Great);
    let lead = helpers::material_lead(&ctx.after, ctx.moved.color);
    if key && lead >= CONVERT_POINTS && explain::is_winning(ctx.ep_after) {
        let slots = Slots {
            n: u64::from(lead.unsigned_abs()),
            ..ctx.actor_slots()
        };
        return say(ctx, varier, "then_convert", &slots);
    }
    let [reply, follow, ..] = ctx.next_line.as_slice() else {
        return None;
    };
    if !key {
        return None;
    }
    let after_reply = crate::motifs::play_uci(&ctx.after, reply)?;
    let slots = Slots {
        san2: helpers::san_of(&ctx.after, reply),
        san: helpers::san_of(&after_reply, follow),
        ..ctx.actor_slots()
    };
    say(ctx, varier, "then_line", &slots)
}

/// The moves the engine ranked behind a Brilliant or Great one, when the evaluations are stored.
fn alternatives(ctx: &PlyCtx, varier: &mut Varier) -> Option<Prose> {
    if !matches!(ctx.class, MoveClass::Brilliant | MoveClass::Great) {
        return None;
    }
    let other = ctx.options.iter().find(|option| option.uci != ctx.uci)?;
    // The note says how far this move stands above the rest. Stay silent when the stored lines do
    // not show it, instead of saying something else.
    if ctx.ep_after - other.ep < CLEAR_GAP {
        return None;
    }
    let slots = Slots {
        san: Some((other.san.clone(), other.uci.clone())),
        phrase: explain::outcome(ctx.mover(), ctx.other(), other.score, other.ep),
        ..ctx.actor_slots()
    };
    let mut answer = say(ctx, varier, "alternatives", &slots)?;
    let gap = ((ctx.ep_after - other.ep) * 100.0).round() as i64;
    let less = if gap == 1 {
        "that is {n} percentage point of winning chances less."
    } else {
        "that is {n} percentage points of winning chances less."
    };
    copy::push_sentence(&mut answer, say_plain(less, vec![("n", number(gap))]));
    Some(answer)
}

/// "What if I had played the engine's move?": where it leaves the game, what it stops, and what else
/// it does.
fn better_move(ctx: &PlyCtx, told: &mut Told, varier: &mut Varier) -> Option<CoachReply> {
    let (san, uci) = ctx.best.clone().filter(|_| ctx.has_better_move())?;
    let ep = ctx.ep_if_best.filter(|_| ctx.class.retry_eligible())?;
    let with = explain::outcome(ctx.mover(), ctx.other(), ctx.score_before, ep);
    let without = explain::outcome(ctx.mover(), ctx.other(), ctx.score_after, ctx.ep_after);
    let key = if with == without {
        "if_same"
    } else if ep - ctx.ep_after < SLIGHT_GAP {
        "if_slight"
    } else {
        "if_change"
    };
    let slots = Slots {
        san: Some((san.clone(), uci.clone())),
        phrase: with,
        ending: without,
        ..ctx.actor_slots()
    };
    let mut answer = say(ctx, varier, key, &slots)?;
    let better = crate::motifs::play_uci(&ctx.before, &uci)?;
    if crate::lesson::alternative(ctx, &uci).is_none()
        && let Some(row) = stops_the_reply(ctx, &better)
    {
        copy::push_sentence(&mut answer, row);
    }
    // The note names the first idea behind the move.
    let extra = ideas::alternatives(ctx, &uci)
        .into_iter()
        .skip(1)
        .find(|idea| idea.rank >= 40);
    if let Some(mut idea) = extra.map(|idea| idea.spans) {
        if ctx.voice.detail == crate::CoachDetail::Brief {
            idea.clear();
        }
        if !idea.is_empty() {
            told.add(&mut answer, idea);
        }
    }
    Some(CoachReply {
        about: Some(CoachAbout {
            san,
            uci,
            ply: ctx.ply,
        }),
        ..reply(ctx, CoachQuestion::WhatIf, &answer)
    })
}

/// Whether the reply that wins material in the game still does after the better move.
fn stops_the_reply(ctx: &PlyCtx, better: &Chess) -> Option<Prose> {
    let (san, uci) = ctx.punish.clone()?;
    let same = crate::brilliant::move_in(better, &uci);
    let works = same.is_some_and(|mv| openply_analysis::see::capture_gain(better, mv) > 0);
    if works {
        return None;
    }
    let slots = Slots {
        san: Some((san, uci)),
        ..Slots::default()
    };
    copy::render(
        if same.is_some_and(|mv| mv.capture().is_some()) {
            "{san} no longer wins material there."
        } else {
            "{san} is not possible there."
        },
        &slots,
    )
}

/// "What if I had played ...?" for another move the engine looked at, when the evaluations are stored.
fn other_move(ctx: &PlyCtx, varier: &mut Varier) -> Option<CoachReply> {
    let matters = ctx.class.is_key() || ctx.class.retry_eligible();
    let best = ctx.best.as_ref().map(|(_, uci)| uci);
    let option = ctx
        .options
        .iter()
        .find(|option| matters && option.uci != ctx.uci && Some(&option.uci) != best)?;
    let gap = option.ep - ctx.ep_after;
    let key = if gap > CLEAR_GAP {
        "if_better"
    } else if gap < -CLEAR_GAP {
        "if_worse"
    } else {
        "if_equal"
    };
    let slots = Slots {
        san: Some((option.san.clone(), option.uci.clone())),
        phrase: if key == "if_equal" {
            // Two moves this close can fall on either side of a word like "worse". The word for the
            // move played is the one the other answers use.
            explain::outcome(ctx.mover(), ctx.other(), ctx.score_after, ctx.ep_after)
        } else {
            explain::outcome(ctx.mover(), ctx.other(), option.score, option.ep)
        },
        ..ctx.actor_slots()
    };
    let line = crate::ply::san_line(&ctx.before, &option.pv, PLAN_MOVES);
    // On a good move the alternatives answer has already compared the two.
    let mut answer = if ctx.class.retry_eligible() {
        say(ctx, varier, key, &slots)?
    } else if line.len() > 1 && ctx.ep_after - option.ep >= CLEAR_GAP {
        Prose::new()
    } else {
        return None;
    };
    if line.len() > 1 {
        let line_text = vec![("line", text(line.join(" ")).into())];
        copy::push_sentence(&mut answer, say_plain("one line goes {line}.", line_text));
        if let Some(row) = line_balance(ctx, &ctx.before, &option.pv, line.len(), When::Sideline) {
            copy::push_sentence(&mut answer, row);
        }
    }
    Some(CoachReply {
        about: Some(CoachAbout {
            san: option.san.clone(),
            uci: option.uci.clone(),
            ply: ctx.ply,
        }),
        ..reply(ctx, CoachQuestion::WhatIf, &answer)
    })
}
