//! Single sentences for the Review panels beside the notes: the opponent's threat and "why not
//! this move?". Their facts come from the shell, which searches the positions; the words live here
//! so that they have the same languages as the rest of the coach.

use crate::Span;
use crate::copy::Slots;
use crate::lang::{self, CoachLanguage};
use crate::prose::{self, Prose};

/// A value in a panel sentence.
#[derive(Debug, Clone)]
pub enum PanelFact {
    /// A move the reader can point at.
    Move { san: String, uci: String },
    /// An evaluation such as "+1.4".
    Eval(String),
    /// Figures and moves that are the same in every language.
    Text(String),
    /// English words that have a translation of their own, with their figures.
    Words(&'static str, Vec<(&'static str, PanelFact)>),
    /// Such words in a row: "forks two pieces, pins a piece and removes a defender".
    List(Vec<&'static str>),
}

impl From<PanelFact> for Prose {
    fn from(fact: PanelFact) -> Self {
        match fact {
            PanelFact::Move { san, uci } => prose::move_named(&san, &uci),
            PanelFact::Eval(value) => {
                let slots = Slots {
                    eval: value,
                    ..Slots::default()
                };
                prose::say("{eval}", &slots, Vec::new())
            }
            PanelFact::Text(value) => prose::text(value).into(),
            PanelFact::Words(template, facts) => sentence(template, facts),
            PanelFact::List(items) => {
                let items = items.into_iter().map(|item| sentence(item, Vec::new()));
                prose::list(items.collect(), false)
            }
        }
    }
}

fn sentence(template: &'static str, facts: Vec<(&'static str, PanelFact)>) -> Prose {
    // Holds for English readers too, so every test that meets a sentence proves it is translated.
    debug_assert!(lang::is_translated(template), "not translated: {template}");
    let parts = facts.into_iter().map(|(name, fact)| (name, fact.into()));
    prose::say(template, &Slots::default(), parts.collect())
}

/// `template`, an English sentence, in `language` and with its facts.
pub fn panel_sentence(
    language: CoachLanguage,
    template: &'static str,
    facts: Vec<(&'static str, PanelFact)>,
) -> Vec<Span> {
    sentence(template, facts).spans(language)
}

/// The same as plain text, for places that have no links to the board.
pub fn panel_text(
    language: CoachLanguage,
    template: &'static str,
    facts: Vec<(&'static str, PanelFact)>,
) -> String {
    sentence(template, facts).plain(language)
}
