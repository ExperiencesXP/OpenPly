//! The piece letters a reply writes its moves with.
//!
//! The prompt asks for English letters, but a model answering in German or Spanish often writes
//! `Sf3` or `Cf3`. German: K D T L S. Spanish: R D T A C, where R is the king, not the rook.

use super::{Shape, shape, tokens};
use crate::lang::CoachLanguage;

const ENGLISH: &[&str] = &[
    "the", "is", "and", "of", "it", "that", "with", "for", "after", "this", "you", "your", "but",
];
const GERMAN: &[&str] = &[
    "der", "die", "das", "und", "ist", "nicht", "ein", "eine", "mit", "auf", "den", "dem", "nach",
    "wird", "dann", "auch", "oder", "aber", "du", "dein", "wäre", "besser", "jetzt", "gewinnt",
];
const SPANISH: &[&str] = &[
    "el", "la", "los", "las", "que", "es", "un", "una", "con", "para", "del", "por", "se", "y",
    "en", "pero", "tu", "era", "mejor", "ahora", "gana", "después",
];

pub(super) struct Notation {
    language: CoachLanguage,
    /// For a Spanish reply: whether its other moves show which letters it uses.
    spanish_letters: Option<bool>,
}

impl Notation {
    pub(super) fn of(reply: &str) -> Notation {
        let initials: Vec<char> = tokens(reply)
            .iter()
            .filter(|token| is_piece_move(&token.text))
            .filter_map(|token| token.text.chars().next())
            .collect();
        let uses = |letters: &str| initials.iter().any(|c| letters.contains(*c));
        let language = language_of(reply).unwrap_or(if uses("SL") {
            CoachLanguage::De
        } else if uses("ACDT") {
            CoachLanguage::Es
        } else {
            CoachLanguage::En
        });
        let spanish_letters = if uses("DTAC") {
            Some(true)
        } else {
            uses("KQBN").then_some(false)
        };
        Notation {
            language,
            spanish_letters,
        }
    }

    /// `token` with English piece letters. Two readings only for an R in a Spanish reply that
    /// does not show elsewhere whether it means the rook or the king; the prompt's letter is first.
    pub(super) fn readings(&self, token: &str) -> Vec<String> {
        let english = token.to_string();
        let Some(first) = token.chars().next().filter(|_| is_piece_move(token)) else {
            return vec![self.promotion(token).unwrap_or(english)];
        };
        let with = |piece: char| format!("{piece}{}", &token[1..]);
        if self.language == CoachLanguage::Es && first == 'R' {
            return match self.spanish_letters {
                Some(true) => vec![with('K')],
                Some(false) => vec![english],
                None => vec![english, with('K')],
            };
        }
        vec![self.piece(first).map_or(english, with)]
    }

    fn piece(&self, letter: char) -> Option<char> {
        match (self.language, letter) {
            (CoachLanguage::De | CoachLanguage::Es, 'D') => Some('Q'),
            (CoachLanguage::De | CoachLanguage::Es, 'T') => Some('R'),
            (CoachLanguage::De, 'L') | (CoachLanguage::Es, 'A') => Some('B'),
            (CoachLanguage::De, 'S') | (CoachLanguage::Es, 'C') => Some('N'),
            _ => None,
        }
    }

    /// "e8=D" and "e8D" as "e8=Q".
    fn promotion(&self, token: &str) -> Option<String> {
        let core = token.trim_end_matches(['+', '#']);
        let piece = self.piece(core.chars().next_back()?)?;
        let pawn = core[..core.len() - 1].trim_end_matches('=');
        let english = format!("{pawn}={piece}{}", &token[core.len()..]);
        (pawn.ends_with(['1', '8']) && shape(&english) == Shape::Move).then_some(english)
    }
}

/// Whether `token` is a piece letter of any of the languages in front of a move.
fn is_piece_move(token: &str) -> bool {
    token.starts_with(['K', 'Q', 'R', 'B', 'N', 'D', 'T', 'L', 'S', 'A', 'C'])
        && shape(&format!("N{}", &token[1..])) == Shape::Move
}

fn language_of(reply: &str) -> Option<CoachLanguage> {
    let text = reply.to_lowercase();
    let mut counts = [0usize; 3];
    for word in text.split(|c: char| !c.is_alphabetic()) {
        for (count, words) in counts.iter_mut().zip([ENGLISH, GERMAN, SPANISH]) {
            *count += usize::from(words.contains(&word));
        }
    }
    let [english, german, spanish] = counts;
    if counts == [0; 3] {
        None
    } else if german > english && german >= spanish {
        Some(CoachLanguage::De)
    } else if spanish > english {
        Some(CoachLanguage::Es)
    } else {
        Some(CoachLanguage::En)
    }
}
