//! How a conversation is laid out: which questions come first, and which answer leads on to which.
//!
//! The answers are written once, by `replies` and `talk`, and each is placed exactly once, so no
//! answer comes up twice however the reader walks through them. A personality decides the order; the
//! table of parents decides what a question can follow, so a follow-up always fits what was just said.

use crate::persona::CoachPersona;
use crate::{CoachQuestion, CoachReply};

use CoachQuestion::{
    Alternatives, Answered, BestReply, Clock, Comeback, LookFor, NextTime, Opening, Plan, Replay,
    SeenBefore, Streak, Threat, TurningPoint, WentWell, WhatHappened, WhatIf, WhatNext, WhatWorked,
    WhereElse, Why, WorkOn,
};

/// At most this many questions are offered at a time.
pub(crate) const WIDTH: usize = 3;
/// A conversation is at most this many questions deep.
pub(crate) const DEPTH: usize = 3;

/// The order in which this personality asks about a move: the first ones open the conversation.
pub(crate) fn move_order(persona: CoachPersona, good: bool) -> &'static [CoachQuestion] {
    match (persona, good) {
        (CoachPersona::Classic, false) => &[Why, LookFor, Plan, WhatIf, BestReply, Answered],
        (CoachPersona::Mentor, false) => &[LookFor, Why, WhatIf, Plan, NextTime, SeenBefore],
        (CoachPersona::Tactician, false) => &[BestReply, LookFor, Threat, Answered, Why],
        (CoachPersona::Strategist, false) => &[Plan, Why, LookFor, WhatIf, Threat],
        (CoachPersona::Competitor, false) => &[Why, BestReply, Plan, Answered, SeenBefore],
        (CoachPersona::Classic, true) => &[WhatWorked, Why, LookFor, Plan, Alternatives],
        (CoachPersona::Mentor, true) => &[WhatWorked, LookFor, Why, NextTime, Plan],
        (CoachPersona::Tactician, true) => &[WhatWorked, WhatNext, LookFor, Threat, Plan],
        (CoachPersona::Strategist, true) => &[Plan, WhatWorked, Why, Alternatives, LookFor],
        (CoachPersona::Competitor, true) => &[Alternatives, WhatWorked, WhatNext, LookFor, Why],
    }
}

/// The same for the talk about the whole game.
pub(crate) fn talk_order(persona: CoachPersona) -> &'static [CoachQuestion] {
    match persona {
        CoachPersona::Classic => &[TurningPoint, WentWell, WorkOn, WhatHappened, WhatIf],
        CoachPersona::Mentor => &[WentWell, WorkOn, Replay, Streak, NextTime],
        CoachPersona::Tactician => &[TurningPoint, Replay, WentWell, Comeback, WhatHappened],
        CoachPersona::Strategist => &[Opening, TurningPoint, WorkOn, WhereElse, WhatHappened],
        CoachPersona::Competitor => &[TurningPoint, Clock, WorkOn, WhatIf, Comeback],
    }
}

/// Whether a question makes sense before anything was said.
fn opens(question: CoachQuestion) -> bool {
    !matches!(
        question,
        WhatIf | Answered | NextTime | SeenBefore | WhatHappened | WhereElse | Comeback | Streak
    )
}

/// The questions whose answer leads on to `question`, best fit first.
fn follows(question: CoachQuestion) -> &'static [CoachQuestion] {
    match question {
        Why => &[WhatWorked, BestReply, LookFor, Plan],
        LookFor => &[Why, WhatNext, WhatWorked, Plan],
        Plan => &[Why, WhatWorked, LookFor, BestReply],
        WhatIf => &[
            Alternatives,
            Plan,
            Replay,
            WhatHappened,
            WhatIf,
            Why,
            LookFor,
        ],
        Threat => &[LookFor, BestReply, Why, WhatWorked],
        BestReply => &[Why, LookFor, Plan],
        Answered => &[BestReply, Why, LookFor],
        NextTime => &[LookFor, WhatWorked, WorkOn, Threat, Why],
        SeenBefore => &[NextTime, Why, LookFor],
        WhatWorked => &[Why, Plan, LookFor],
        Alternatives => &[WhatWorked, Why, Plan],
        WhatNext => &[Plan, WhatWorked, LookFor, Why],
        TurningPoint => &[Replay, WentWell, WorkOn],
        WentWell => &[TurningPoint, WorkOn, Replay],
        WorkOn => &[TurningPoint, Clock, Replay, WentWell],
        Replay => &[WorkOn, TurningPoint, WentWell],
        WhatHappened => &[TurningPoint, WentWell, WorkOn],
        WhereElse => &[WorkOn, NextTime],
        Clock => &[WorkOn, TurningPoint, WentWell],
        Comeback => &[TurningPoint, WentWell, Clock],
        Streak => &[WentWell, Comeback, TurningPoint],
        Opening => &[WentWell, TurningPoint, WorkOn],
    }
}

/// The order in which the questions that did not open the conversation are placed: the ones others
/// can follow go first.
const PLACING: &[CoachQuestion] = &[
    WhatWorked,
    Why,
    LookFor,
    Plan,
    BestReply,
    Alternatives,
    TurningPoint,
    WentWell,
    WorkOn,
    Replay,
    WhatNext,
    Threat,
    NextTime,
    Clock,
    Opening,
    WhatHappened,
    Comeback,
    Streak,
    WhatIf,
    Answered,
    SeenBefore,
    WhereElse,
];

struct Node {
    reply: CoachReply,
    parent: Option<usize>,
    depth: usize,
}

/// Lays out `replies` as a conversation in the order of `order`. Empty when fewer than two questions
/// can open it.
pub(crate) fn arrange(replies: Vec<CoachReply>, order: &[CoachQuestion]) -> Vec<CoachReply> {
    let rank = |question: CoachQuestion| {
        order
            .iter()
            .position(|q| *q == question)
            .unwrap_or(order.len())
    };
    let mut waiting = replies;
    waiting.sort_by_key(|reply| rank(reply.question));
    let mut nodes: Vec<Node> = Vec::with_capacity(waiting.len());
    let mut later = Vec::new();
    for reply in waiting {
        if nodes.len() < WIDTH && opens(reply.question) {
            nodes.push(Node {
                reply,
                parent: None,
                depth: 1,
            });
        } else {
            later.push(reply);
        }
    }
    if nodes.len() < 2 {
        return Vec::new();
    }
    later.sort_by_key(|reply| PLACING.iter().position(|q| *q == reply.question));
    for reply in later {
        let Some(parent) = place(&nodes, &reply) else {
            continue;
        };
        nodes.push(Node {
            depth: nodes[parent].depth + 1,
            parent: Some(parent),
            reply,
        });
    }
    // Children always come after their parent, so taking nodes from the end hands every answer over
    // complete.
    let mut top = Vec::new();
    while let Some(mut node) = nodes.pop() {
        node.reply.next.reverse();
        node.reply.next.sort_by_key(|reply| rank(reply.question));
        match node.parent {
            Some(parent) => nodes[parent].reply.next.push(node.reply),
            None => top.push(node.reply),
        }
    }
    top.reverse();
    top
}

/// The answer `reply` should follow: the best fit with room for it, or nothing when it fits nowhere.
fn place(nodes: &[Node], reply: &CoachReply) -> Option<usize> {
    let room = |index: usize| {
        nodes[index].depth < DEPTH
            && nodes.iter().filter(|n| n.parent == Some(index)).count() < WIDTH
    };
    let same_move = |index: usize| {
        let about = nodes[index].reply.about.as_ref().map(|a| a.ply);
        reply.about.as_ref().map(|a| a.ply) == about
    };
    follows(reply.question).iter().find_map(|question| {
        let fits: Vec<usize> = (0..nodes.len())
            .filter(|index| nodes[*index].reply.question == *question && room(*index))
            .collect();
        // Several moves can carry the same question; stay with the one just talked about.
        fits.iter()
            .copied()
            .find(|index| same_move(*index))
            .or(fits.first().copied())
    })
}
