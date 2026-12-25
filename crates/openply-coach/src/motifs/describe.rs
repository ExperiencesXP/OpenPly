//! One sentence per motif, in several wordings. The lead idea and the deeper row both come from
//! here with the same turn, so the coach can tell that they are the same sentence.
//!
//! A wording names the squares of the [`Motif`] by index: `{p0}` is "the knight on f3" and `{s0}`
//! is "f3". A piece is always read off the board after the move; if a square is empty the sentence
//! is dropped, never filled in.

use shakmaty::{Chess, Position, Role, Square};

use super::Motif;
use crate::Span;
use crate::copy;
use crate::helpers::piece_name;

const FORK: &[&str] = &[
    "{p0} forks {p1} and {p2}.",
    "{p0} attacks {p1} and {p2} at the same time.",
    "one move, two targets: {p0} hits both {p1} and {p2}.",
    "{p1} and {p2} are both under attack from {p0}, and only one of them can be saved.",
];
const ROYAL_FORK: &[&str] = &[
    "{p0} forks {p1} and {p2}, a royal fork.",
    "{p0} attacks {p1} and {p2} at the same time. The king has to come first.",
    "this is a royal fork: {p0} hits both {p1} and {p2}.",
    "{p1} and {p2} are both under attack from {p0}, and only the king can be saved.",
];
const PAWN_FORK: &[&str] = &[
    "{p0} forks {p1} and {p2}.",
    "this is a pawn fork: {p0} attacks {p1} and {p2}.",
    "a single pawn hits two pieces: {p0} attacks {p1} and {p2}.",
    "{p1} and {p2} are both under attack from {p0}, and only one of them can be saved.",
];
const PIN_ABSOLUTE: &[&str] = &[
    "{p0} holds {p1} in an absolute pin to {p2}.",
    "{p0} pins {p1} to {p2}, so it may not leave the line.",
    "{p1} is pinned: {p0} would give check to {p2} if it left the line.",
    "{p2} stands right behind {p1} on the line of {p0}. That is an absolute pin.",
];
const PIN_RELATIVE: &[&str] = &[
    "{p0} holds {p1} in a relative pin to {p2}.",
    "{p0} pins {p1} to {p2}. It may move, but the piece behind it would pay for that.",
    "{p1} shields {p2} from {p0}, so it is pinned.",
    "if {p1} leaves the line, {p0} attacks {p2}. That is a relative pin.",
];
const SKEWER: &[&str] = &[
    "{p0} attacks {p1}, and {p2} is on the same line behind it.",
    "{p0} skewers {p1} and {p2}.",
    "this is a skewer: {p0} attacks {p1}, with {p2} behind it.",
    "once {p1} steps off the line, {p0} attacks {p2} behind it.",
];
const TRAPPED: &[&str] = &[
    "{p1} has no safe square to go to.",
    "{p1} is trapped: {p0} attacks it and every way out is covered.",
    "{p0} attacks {p1}, and it has nowhere safe to run.",
    "there is no safe retreat for {p1}, which {p0} attacks.",
];
const DOUBLE_CHECK: &[&str] = &[
    "{p0} and {p1} give check together, so only a king move can answer.",
    "this is a double check: {p0} and {p1} both attack {p2}.",
    "{p2} is in check from {p0} and {p1} at once. Blocking or taking just one of them is not enough.",
    "two checks in one move, from {p0} and {p1}. {p2} has to move.",
];
const DISCOVERED_CHECK: &[&str] = &[
    "the move uncovers {p0}, which gives a discovered check to {p1}.",
    "this is a discovered check: with the line open, {p0} attacks {p1}.",
    "{p2} steps aside and {p0} gives check to {p1}.",
    "the check comes from {p0}, which was hidden until {p2} moved off its line.",
];
const DISCOVERED_CHECK_WINS: &[&str] = &[
    "the move uncovers a discovered check from {p0}, and there is no time to save {p3} from {p2}.",
    "this is a discovered check: {p0} attacks {p1} while {p2} attacks {p3}.",
    "{p2} attacks {p3} and uncovers a check from {p0} in the same move.",
    "{p1} has to answer the check from {p0} first, and {p2} then takes {p3}.",
];
const REMOVED_CAPTURED: &[&str] = &[
    "{p0} has taken the only defender of {p2}.",
    "the piece that guarded {p2} is gone, and nothing else protects it.",
    "this removes the defender: {p2} had no other protection than the piece {p0} just took.",
    "{p2} relied on one defender, and {p0} has just taken it.",
];
const REMOVED_CHASED: &[&str] = &[
    "{p0} attacks {p1}, the only defender of {p2}.",
    "{p1} alone protects {p2}, and {p0} now attacks that defender. One of the two will fall.",
    "{p0} goes after the defender: without {p1}, nothing protects {p2}.",
    "{p2} has a single defender, {p1}, and {p0} puts it under attack.",
];
const DEFLECTION: &[&str] = &[
    "if {p1} takes on {s0}, {p2} loses its only defender.",
    "{p1} is the only defender of {p2}, and {p0} lures it away.",
    "this is a deflection: {p1} cannot take on {s0} and still guard {p2}.",
    "{p0} asks {p1} to leave its post, where it is all that protects {p2}.",
];
const DEFLECTION_MATE: &[&str] = &[
    "only {p1} prevents mate on {s2}. If it takes on {s0}, {p3} delivers it.",
    "this is a deflection: if {p1} takes on {s0}, {p3} gives mate on {s2}.",
    "{p1} cannot take on {s0} and still stop {p3} from mating on {s2}.",
    "{p0} lures {p1} away from the defence of {s2}, where {p3} would give mate.",
];
const DECOY_MATE: &[&str] = &[
    "if {p1} takes on {s0}, {p3} gives mate on {s2}.",
    "this is a decoy: on {s0} the king can be mated by {p3} on {s2}.",
    "{p0} lures {p1} to {s0}, where {p3} mates on {s2}.",
    "taking on {s0} walks into mate: {p3} goes to {s2}.",
];
const DECOY_FORK: &[&str] = &[
    "if {p1} takes on {s0}, {p3} goes to {s2} and forks it with {p4}.",
    "this is a decoy: once {p1} has taken on {s0}, {p3} forks it and {p4} from {s2}.",
    "{p0} lures {p1} to {s0}, where {p3} can fork it with {p4} from {s2}.",
    "taking on {s0} puts {p1} on the wrong square: {p3} then hits it and {p4} from {s2}.",
];
const INTERFERENCE: &[&str] = &[
    "{p0} stands between {p1} and {p2}, which has lost its only defender.",
    "{p0} blocks the line on which {p1} protected {p2}.",
    "this is interference: {p0} cuts {p1} off from {p2}.",
    "{p1} no longer protects {p2}, because {p0} is in the way.",
];
const INTERMEZZO: &[&str] = &[
    "{p1} can wait. This check comes first, and the capture is still there after every reply.",
    "this is an in-between move: {p0} takes with check, and {p1} still falls afterwards.",
    "{p0} takes with check before anything else, and nothing can save {p1} in the meantime.",
    "there was no hurry to take {p1}. The check gains something first and loses nothing.",
];
const DESPERADO: &[&str] = &[
    "{p0} could not be saved, so it takes something on its way out.",
    "this is a desperado: {p0} was lost anyway and sells itself for what it can get.",
    "{p0} was lost wherever it went, so it goes down with a capture.",
    "there was no way to keep {p0}, and taking something first cuts the loss.",
];
const X_RAY: &[&str] = &[
    "{p2} is protected through {p1}: if that takes it, {p0} takes back.",
    "{p0} supports {p2} from behind {p1}, an X-ray defence.",
    "{p2} only looks undefended. If {p1} takes it, the line opens and {p0} takes back.",
    "{p1} stands between {p2} and {p0}, but taking would open that very line.",
];
const BATTERY: &[&str] = &[
    "{p0} now has {p1} behind it, and together they threaten {p2}.",
    "{p0} and {p1} form a battery against {p2}.",
    "{p0} and {p1} line up, and the threat is to take {p2}.",
    "with {p1} backing it up, {p0} threatens to take {p2}.",
];
const BATTERY_MATE: &[&str] = &[
    "{p0} now has {p1} behind it, and together they threaten mate on {s2}.",
    "{p0} and {p1} form a battery, with mate on {s2} as the threat.",
    "{p0} and {p1} line up against {s2}, where mate is threatened.",
    "with {p1} backing it up, {p0} threatens mate on {s2}.",
];
const ZUGZWANG: &[&str] = &[
    "this is zugzwang: every legal reply costs material or allows mate.",
    "nothing is threatened, but there is no safe reply. That is zugzwang.",
    "every reply makes things worse, and passing is not allowed. That is zugzwang.",
    "the duty to move is the problem here: each legal reply loses material or allows mate.",
];

/// The sentence for `motif` in the position after the move.
pub(crate) fn sentence(after: &Chess, motif: &Motif, turn: u64) -> Option<Vec<Span>> {
    let mut at = Vec::with_capacity(motif.squares.len());
    for square in &motif.squares {
        at.push(square.parse::<Square>().ok()?);
    }
    let role = |index: usize| after.board().role_at(*at.get(index)?);
    let pool = match motif.id {
        "fork" if role(0) == Some(Role::Pawn) => PAWN_FORK,
        "fork" if role(1) == Some(Role::King) && role(2) == Some(Role::Queen) => ROYAL_FORK,
        // The king is always saved; what falls is the other piece.
        "fork" if role(1) == Some(Role::King) => &FORK[..3],
        "fork" => FORK,
        "pin_absolute" => PIN_ABSOLUTE,
        "pin_relative" => PIN_RELATIVE,
        "skewer" => SKEWER,
        "trapped_piece" => TRAPPED,
        "double_check" => DOUBLE_CHECK,
        "discovered_check" if at.len() > 3 => DISCOVERED_CHECK_WINS,
        "discovered_check" => DISCOVERED_CHECK,
        "removed_defender" if at.first() == at.get(1) => REMOVED_CAPTURED,
        "removed_defender" => REMOVED_CHASED,
        "deflection" if at.len() > 3 => DEFLECTION_MATE,
        "deflection" => DEFLECTION,
        "decoy" if at.len() > 4 => DECOY_FORK,
        "decoy" => DECOY_MATE,
        "interference" => INTERFERENCE,
        "intermezzo" => INTERMEZZO,
        "desperado" => DESPERADO,
        "x_ray" => X_RAY,
        "battery" if at.len() > 3 => BATTERY_MATE,
        "battery" => BATTERY,
        "zugzwang" => ZUGZWANG,
        "discovered_attack" => &["the move uncovers {p0}, which now attacks {p1}."],
        "hanging_piece" => &["{p1} is loose and can be taken."],
        "overloaded_defender" => &["{p0} is defending more than it can hold."],
        "mate_threat" => &["mate is threatened on {s1}."],
        "back_rank_threat" => &["mate on the back rank is threatened."],
        "promotion_threat" => &["a pawn is one step from promoting on {s1}."],
        _ => return None,
    };
    fill(copy::wording(turn, motif.id, pool)?, after, &at)
}

fn fill(template: &str, after: &Chess, at: &[Square]) -> Option<Vec<Span>> {
    let mut spans = Vec::new();
    let text = |text: String| Span::Text { text };
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        copy::push(&mut spans, text(rest[..open].to_string()));
        let token = rest.get(open + 1..open + 3)?;
        let square = *at.get(token[1..].parse::<usize>().ok()?)?;
        if token.starts_with('p') {
            let article = if capital_next(rest, open, &spans) {
                "The"
            } else {
                "the"
            };
            let name = piece_name(after.board().role_at(square)?);
            copy::push(&mut spans, text(format!("{article} {name} on ")));
        }
        copy::push(
            &mut spans,
            Span::Square {
                text: square.to_string(),
                square: square.to_string(),
            },
        );
        rest = &rest[open + 4..];
    }
    copy::push(&mut spans, text(rest.to_string()));
    spans.retain(|span| !matches!(span, Span::Text { text } if text.is_empty()));
    Some(spans)
}

/// Whether a piece name at `open` starts a second sentence.
fn capital_next(rest: &str, open: usize, spans: &[Span]) -> bool {
    !spans.is_empty() && rest[..open].ends_with(". ")
}
