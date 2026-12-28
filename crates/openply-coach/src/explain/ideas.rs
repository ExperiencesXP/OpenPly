//! Candidate explanations share one legal board transition. Scores order evidence,
//! never alter the move grade. A replay always starts on the pre-move diagram.
use super::*;
use crate::prose::Node;
use crate::{Arrow, ArrowColor, brilliant::move_in, motifs::Motif};
use helpers::{san_of, uci_of};
use openply_analysis::sacrifice::{self, Idea};

mod board;
mod comparison;
mod endings;
mod plans;
mod tactics;

pub(crate) struct Candidate {
    pub concept: &'static str,
    pub rank: u8,
    pub spans: Prose,
    pub arrows: Vec<Arrow>,
    pub line: Vec<String>,
}

impl Candidate {
    fn new(concept: &'static str, rank: u8, spans: Prose) -> Self {
        Self {
            concept,
            rank,
            spans,
            arrows: vec![],
            line: vec![],
        }
    }
    fn mark(mut self, from: Square, to: Square) -> Self {
        if from != to {
            self.arrows.push(Arrow {
                from: from.to_string(),
                to: to.to_string(),
                color: ArrowColor::Orange,
            });
        }
        self
    }
    fn replay(mut self, line: Vec<String>) -> Self {
        self.line = line;
        self
    }
}

pub(crate) fn played(ctx: &PlyCtx, recent: Option<&str>) -> Vec<Candidate> {
    let Some(c) = PositionChange::played(ctx) else {
        return vec![];
    };
    if ctx.is_mate || ctx.class == MoveClass::Forced && !ctx.after.is_stalemate() {
        return vec![];
    }
    let mut list = Vec::new();
    if ctx.after.is_stalemate() {
        let reason = "this is stalemate. The king is not in check and there are no legal moves, so the game is drawn.";
        list.push(Candidate::new("stalemate", 110, word(reason)));
    } else if ctx.after.is_insufficient_material() {
        list.push(Candidate::new(
            "dead position",
            110,
            word("the game is drawn by insufficient material. Neither side can checkmate."),
        ));
    } else if ctx.class.retry_eligible() {
        list.extend(comparison::punishment(ctx));
        if ctx.punish.is_none() {
            list.extend(plans::danger(&c, ctx));
        }
        list.extend(endings::error(&c, ctx));
        if ctx.own_loose.is_some()
            && (ctx.cause == Some(BlunderCause::HungPiece)
                || (ctx.ep_loss > 0.15 && ctx.punish.is_none() && ctx.class != MoveClass::Miss))
        {
            list.extend(comparison::loose(ctx));
        }
        if list.is_empty() {
            list.extend(board::error(&c, ctx));
        }
    } else if !ctx.after.is_game_over() {
        list = collect(&c, &ctx.played_motifs, ctx.class == MoveClass::Brilliant);
        if ctx.class == MoveClass::Brilliant {
            list.retain(|v| v.concept == "sacrifice" || v.rank >= 95);
        }
    }
    // On a good move a personality leads with the kind of idea it cares about. An error keeps its
    // order: what it cost comes first for everyone.
    let taste = |v: &Candidate| {
        if ctx.class.is_positive()
            && ctx.voice.persona == crate::CoachPersona::Tactician
            && tactics::is_tactic(v.concept)
        {
            40
        } else if ctx.class.is_positive() && ctx.class != MoveClass::Brilliant && v.rank < 90 {
            // A doubled or isolated pawn is no way to introduce a good move.
            let weak = v.concept == "structure" && is_weak_pawn(ctx.after.board(), ctx.to);
            if weak {
                0
            } else {
                ctx.voice.persona.taste(v.concept)
            }
        } else {
            0
        }
    };
    // Avoid re-teaching an incidental theme on consecutive moves.
    list.sort_by_key(|v| {
        std::cmp::Reverse((v.rank + taste(v)).saturating_sub(
            if Some(v.concept) == recent && v.rank < 70 {
                10
            } else {
                0
            },
        ))
    });
    list
}

/// Whether a skewer or trapped piece of the move played holds up on the board.
pub(crate) fn is_proven(ctx: &PlyCtx, motif: &Motif) -> bool {
    PositionChange::played(ctx).is_some_and(|c| tactics::is_proven(&c, motif))
}

pub(crate) fn alternative(ctx: &PlyCtx, uci: &str) -> Option<Candidate> {
    alternatives(ctx, uci).into_iter().next()
}

/// Every idea behind the move `uci` that was not played, the most important first.
pub(crate) fn alternatives(ctx: &PlyCtx, uci: &str) -> Vec<Candidate> {
    let Some(mv) = move_in(&ctx.before, uci) else {
        return Vec::new();
    };
    let Ok(after) = ctx.before.clone().play(mv) else {
        return Vec::new();
    };
    let Some(c) = PositionChange::new(
        &ctx.before,
        &after,
        mv,
        ctx.phase,
        &ctx.perspective,
        ctx.wording_turn(),
    ) else {
        return Vec::new();
    };
    if after.is_stalemate() {
        return vec![Candidate::new(
            "stalemate",
            110,
            word("it secures a draw by stalemate."),
        )];
    }
    let mut list = collect(
        &c,
        &ctx.best_motifs,
        ctx.best_class == Some(MoveClass::Brilliant),
    );
    if let Some(lesson) = crate::lesson::alternative(ctx, uci) {
        list.push(Candidate::new("defensive line", 106, lesson));
    }
    list.extend(comparison::contrast(ctx, &c));
    // Of two ideas with the same rank the later one leads.
    list.reverse();
    list.sort_by_key(|v| std::cmp::Reverse(v.rank));
    list
}

fn collect(c: &PositionChange<'_>, motifs: &[Motif], brilliant: bool) -> Vec<Candidate> {
    let mut list = Vec::new();
    if brilliant || c.after.is_check() || c.played.is_capture() {
        list.extend(offer(c, brilliant));
    }
    for m in motifs {
        match m.id {
            // An uncovered check has its own motif, which says more.
            "discovered_attack" if !c.after.is_check() => list.extend(discovered(c, m)),
            "overloaded_defender" => list.extend(overload(c, m)),
            "fork" | "pin_absolute" | "pin_relative" => {
                if let Some(spans) = crate::ply::describe_motif(c.after, m, c.turn) {
                    list.push(Candidate::new(
                        m.id,
                        if m.id == "fork" { 92 } else { 75 },
                        spans,
                    ));
                }
            }
            _ => {}
        }
    }
    // The offer already says who is drawn where, with the moves.
    let offered = list.iter().any(|v| v.concept == "sacrifice");
    list.extend(
        tactics::recognize(c, motifs)
            .into_iter()
            .filter(|v| !offered || !matches!(v.concept, "deflection" | "decoy")),
    );
    list.extend(board::recognize(c));
    list.extend(endings::recognize(c));
    list.extend(plans::rook(c));
    list.extend(plans::outpost(c));
    list.extend(plans::pawn_break(c));
    list.extend(plans::prevent(c));
    let mut add = |name, rank, spans: Option<Prose>| {
        if let Some(spans) = spans {
            list.push(Candidate::new(name, rank, spans))
        }
    };
    add("promotion", 80, promotion_idea(c));
    add("castle", 28, castling_idea(c));
    add("evasion", 82, check_evasion_idea(c));
    add("check", 65, check_row(c));
    add("escape", 62, escape_idea(c));
    add("attack", 58, attack_idea(c));
    add(
        "capture",
        if capture_gain(c.before, c.played) >= 3 {
            79
        } else {
            54
        },
        capture_row(c),
    );
    add("fianchetto", 46, fianchetto_idea(c));
    add(
        "structure",
        42,
        pawn_structure(c.after.board(), c.to, c.turn),
    );
    add("development", 30, development_idea(c));
    add("centre", 25, center_pawn_idea(c));
    list
}

fn sq(m: &Motif, i: usize) -> Option<Square> {
    m.squares.get(i)?.parse().ok()
}

/// A slider that now attacks a piece. An uncovered check is the `discovered_check` motif.
fn discovered(c: &PositionChange<'_>, m: &Motif) -> Option<Candidate> {
    let (from, to) = (sq(m, 0)?, sq(m, 1)?);
    let b = c.after.board();
    let threat = c.after.clone().swap_turn().ok()?;
    let caps = threat.capture_moves();
    let takes = |piece: Square| {
        caps.iter()
            .any(|mv| mv.from() == Some(piece) && mv.to() == to)
    };
    if !takes(from) {
        return None;
    }
    let both = takes(c.to);
    let mut spans = c.say(
        "discovered_attack",
        &[
            "the move uncovers the {s}, which now attacks the {t}.",
            "a line opens for the {s}, and it now attacks the {t}.",
            "this is a discovered attack: the {s} now bears on the {t}.",
            if both {
                "with the line open, the {s} attacks the {t}."
            } else {
                "with the line open, the {s} attacks the {t} as well."
            },
        ],
        vec![
            ("s", on(b.role_at(from)?, from)),
            ("t", on(b.role_at(to)?, to)),
        ],
    );
    if both {
        copy::push_sentence(
            &mut spans,
            prose::say(
                "The {c} attacks the same target.",
                &Slots::default(),
                vec![("c", on(b.role_at(c.to)?, c.to))],
            ),
        );
    }
    let mut result = Candidate::new("discovery", if both { 90 } else { 72 }, spans).mark(from, to);
    if both {
        result = result.mark(c.to, to)
    }
    Some(result)
}

// Verify a concrete removal of the sole defender. A hypothetical sequence
// illustrates the threat only if the opponent lets us start it.
fn overload(c: &PositionChange<'_>, m: &Motif) -> Option<Candidate> {
    if has_sound_capture_on(c.after, c.to) {
        return None;
    }
    let (guard, a, b) = (sq(m, 0)?, sq(m, 1)?, sq(m, 2)?);
    let pos = c.after.clone().swap_turn().ok()?;
    let board = pos.board();
    let old = c.before.board();
    let us = c.before.turn();
    if [a, b].iter().all(|&s| {
        old.piece_at(s) == board.piece_at(s)
            && old.attacks_to(s, us, old.occupied()).any()
            && old.attacks_to(s, !us, old.occupied()) == Bitboard::from(guard)
    }) {
        return None;
    }
    for (first, second) in [(a, b), (b, a)] {
        for take in pos
            .capture_moves()
            .into_iter()
            .filter(|mv| mv.to() == first)
        {
            let next = pos.clone().play(take).ok()?;
            let Some(answer) = next
                .capture_moves()
                .into_iter()
                .find(|mv| mv.from() == Some(guard) && mv.to() == first)
            else {
                continue;
            };
            let last = next.clone().play(answer).ok()?;
            let Some(finish) = last.capture_moves().into_iter().find(|mv| {
                mv.to() == second
                    && capture_gain(&last, *mv) > 0
                    && capture_gain(&last, *mv)
                        + helpers::value(take.capture().unwrap_or(Role::Pawn))
                        > helpers::value(take.role())
            }) else {
                continue;
            };
            let mut spans = c.say(
                "overloaded_defender",
                &[
                    "the {g} is the only defender of both {a} and {b}.",
                    "the {g} has two jobs, as the only defender of {a} and {b}.",
                    "the {g} is overloaded: nothing else guards {a} and {b}.",
                    "the {g} has to guard {a} and {b} alone.",
                ],
                vec![
                    ("g", on(board.role_at(guard)?, guard)),
                    ("a", at(first)),
                    ("b", at(second)),
                ],
            );
            copy::push_sentence(
                &mut spans,
                prose::say(
                    "If the threat is ignored, {x} followed by {y} draws it away and allows {z}.",
                    &Slots::default(),
                    vec![
                        ("x", text(san_of(&pos, &uci_of(take))?.0).into()),
                        ("y", text(san_of(&next, &uci_of(answer))?.0).into()),
                        ("z", text(san_of(&last, &uci_of(finish))?.0).into()),
                    ],
                ),
            );
            return Some(
                Candidate::new("overload", 81, spans)
                    .mark(guard, first)
                    .mark(guard, second),
            );
        }
    }
    None
}

fn offer(c: &PositionChange<'_>, brilliant: bool) -> Option<Candidate> {
    let s = sacrifice::offered_by(c.before, c.played)?;
    if s.preexisting && !brilliant {
        return None;
    }
    let accept = c
        .after
        .capture_moves()
        .into_iter()
        .find(|mv| mv.from() == Some(s.offer.from) && mv.to() == s.offer.square)?;
    let reply = uci_of(accept);
    let san = san_of(c.after, &reply)?.0;
    let offered = on(s.offer.role, s.offer.square);
    let say = |template, parts| prose::say(template, &Slots::default(), parts);
    let mut line = vec![uci_of(c.played), reply];
    // The engine can support an offer without an immediate tactical payoff.
    // Show the legal acceptance and leave any later moves to the verified PV.
    if brilliant && s.idea == Idea::Sound {
        let template = if s.preexisting {
            "the {p} can still be taken with {san}."
        } else {
            "the {p} can be taken with {san}."
        };
        let spans = say(template, vec![("p", offered), ("san", text(san).into())]);
        return Some(
            Candidate::new("sacrifice", 94, spans)
                .mark(s.offer.from, s.offer.square)
                .replay(line),
        );
    }
    let after = c.after.clone().play(accept).ok()?;
    let mut drawn = None;
    let (capture, target) = match s.idea {
        Idea::Decoy {
            capture,
            target,
            taker,
            ..
        } => {
            // On a recapture the taker lands on the target. It hasn't
            // abandoned that square, even if it used to defend it.
            if target == s.offer.square {
                if !brilliant {
                    return None;
                }
            } else {
                drawn = Some((taker, target));
            }
            (capture, Some(target))
        }
        Idea::Mate { capture } => (capture, None),
        Idea::Material {
            capture, target, ..
        } if brilliant => (capture, Some(target)),
        _ => return None,
    };
    // The spans of this sentence end where its clauses do.
    let clause = |prose: Prose| {
        let mut nodes = Prose::from(Node::Break);
        nodes.extend(prose);
        nodes
    };
    let draw = drawn.map_or_else(Prose::new, |(taker, from)| {
        clause(say(
            " to draw the {d} away from {from}",
            vec![("d", piece(taker)), ("from", at(from))],
        ))
    });
    let mut spans = say(
        if s.preexisting {
            "the {p} is left under attack{draw}"
        } else {
            "the {p} is offered{draw}"
        },
        vec![("p", offered), ("draw", draw)],
    );
    let follow = move_in(&after, &capture)?;
    let is_mate = after.clone().play(follow).ok()?.is_checkmate();
    if !is_mate && (target.is_none() || capture_gain(&after, follow) <= 0) {
        return None;
    }
    let forced = c.after.legal_moves().len() == 1;
    let mut parts = vec![("x", text(san_of(&after, &capture)?.0).into())];
    let end = if is_mate {
        "{x} delivers checkmate"
    } else if follow.to() == s.offer.square {
        if after.clone().play(follow).ok()?.is_check() {
            "{x} recaptures with check"
        } else {
            "{x} recaptures"
        }
    } else {
        parts.push(("v", on(follow.capture()?, follow.to())));
        "{x} takes the {v}"
    };
    let opens = shakmaty::attacks::between(follow.from()?, follow.to()).contains(s.offer.from);
    spans.extend(clause(say(
        match (forced, opens) {
            (true, true) => ". The only reply, {san}, clears {f} for the {r}. {end}.",
            (true, false) => ". After the only reply, {san}, {end}.",
            (false, true) => ". If {san}, {f} is vacated and {end}.",
            (false, false) => ". If {san}, {end}.",
        },
        vec![
            ("san", text(san).into()),
            ("f", at(s.offer.from)),
            ("r", piece(follow.role())),
            ("end", clause(say(end, parts))),
        ],
    )));
    line.push(capture);
    Some(
        Candidate::new("sacrifice", if is_mate { 105 } else { 94 }, spans)
            .mark(s.offer.from, s.offer.square)
            .replay(line),
    )
}

#[cfg(test)]
mod tests;
