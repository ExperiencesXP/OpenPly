//! A richer wording of the deterministic coach's note, written by the user's model.
//!
//! The built-in note is always shown first. The rewrite replaces it only when every move it names
//! is one OpenPly already stands behind here: an engine line, a move of the game, or a move of the
//! built-in note. A move that is merely legal is an unsupported claim, so it is not enough.

use super::{
    ChatMessage, GroundingContext, PositionFacts, ReplySegment, SQUARE_WORDS, Shape,
    ValidatedReply, previous_word, shape, system_prompt, tokens, truncate_chars, validate_reply,
};
use super::{MAX_TURN_CHARS, MoveCheck};
use crate::persona::CoachPersona;

/// Characters a rewritten note may have. A longer one no longer reads as a note.
const MAX_REWRITE_CHARS: usize = 900;

/// The messages that ask for a rewrite, or `None` when there is no graded move with a note.
/// `language` is the English name of the language to write in; `None` keeps the note's own.
pub fn rewrite_messages(
    facts: &PositionFacts,
    persona: CoachPersona,
    language: Option<&str>,
) -> Option<Vec<ChatMessage>> {
    let note = facts.coach_note.as_deref()?;
    let ply = facts.ply.as_ref()?;
    let language = language
        .map(|name| format!(" Write in {name}."))
        .unwrap_or_default();
    let request = format!(
        "Rewrite the coach's note below about {}, which is graded {}. Keep its verdict and every \
         fact, and explain the reason behind it more vividly, in at most four sentences. Name only \
         moves from the note or from FACTS.engine_lines, each in double brackets. Reply with the \
         note alone: no greeting, heading or question.{language}\n\nNOTE:\n{}",
        ply.san,
        ply.class,
        truncate_chars(note, MAX_TURN_CHARS)
    );
    Some(vec![
        ChatMessage {
            role: "system".to_string(),
            content: system_prompt(
                &GroundingContext::Position(Box::new(facts.clone())),
                persona,
            ),
        },
        ChatMessage {
            role: "user".to_string(),
            content: request,
        },
    ])
}

/// The checked rewrite, or `None` when the built-in note has to stay.
pub fn check_rewrite(text: &str, facts: &PositionFacts) -> Option<ValidatedReply> {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > MAX_REWRITE_CHARS {
        return None;
    }
    let note = facts.coach_note.as_deref()?;
    let in_note = placed_moves(&validate_reply(note, Some(facts)));
    let reply = validate_reply(text, Some(facts));
    let backed = reply.segments.iter().all(|segment| match segment {
        ReplySegment::Text { text } => !names_an_unchecked_pawn_move(text, note),
        ReplySegment::Move { check, .. } if *check == MoveCheck::Engine => true,
        ReplySegment::Move {
            fen: Some(fen),
            uci: Some(uci),
            ..
        } => was_played(facts, fen, uci) || in_note.contains(&(fen.clone(), uci.clone())),
        ReplySegment::Move { .. } => false,
    });
    backed.then_some(reply)
}

/// The moves of `reply` with the position each one was found in.
fn placed_moves(reply: &ValidatedReply) -> Vec<(String, String)> {
    reply
        .segments
        .iter()
        .filter_map(|segment| match segment {
            ReplySegment::Move {
                fen: Some(fen),
                uci: Some(uci),
                ..
            } => Some((fen.clone(), uci.clone())),
            _ => None,
        })
        .collect()
}

fn was_played(facts: &PositionFacts, fen: &str, uci: &str) -> bool {
    let place = |fen: &str| super::parse(fen).map(|position| super::epd(&position)).ok();
    let here = place(fen);
    let same = |other: &str| here.is_some() && place(other) == here;
    facts
        .ply
        .as_ref()
        .is_some_and(|ply| ply.uci == uci && same(&facts.fen))
        || facts.game.as_ref().is_some_and(|game| {
            game.checks
                .iter()
                .any(|check| check.uci == uci && same(&check.fen_before))
        })
}

/// `validate_reply` leaves a bare `e5` that is not legal as text, because it is most likely a
/// square. Here it must read as one, or already stand in the note.
fn names_an_unchecked_pawn_move(text: &str, note: &str) -> bool {
    let in_note = tokens(note);
    tokens(text).iter().any(|token| {
        shape(&token.text) == Shape::BarePawn
            && !in_note.iter().any(|known| known.text == token.text)
            && !previous_word(&text[..token.start])
                .is_some_and(|word| SQUARE_WORDS.contains(&word.as_str()))
    })
}
