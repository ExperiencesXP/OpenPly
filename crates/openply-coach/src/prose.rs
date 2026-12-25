//! Sentences before they have a language.
//!
//! The coach decides what to say, and in which of its wordings, on the English templates. The
//! result is a [`Prose`]: a list of [`Node`]s that keep the template and its typed values apart.
//! Only [`Prose::spans`] turns it into words. So a language never changes a choice, a fact or a
//! move, and the English copy is the same whatever else is translated.
//!
//! An English template is also the key of its translations (`translations/*.txt`, see `lang.rs`).

use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use shakmaty::{Role, Square};

use crate::Span;
use crate::actor::Actor;
use crate::copy::Slots;
use crate::helpers::piece_name;
use crate::lang::{self, CoachLanguage};

/// One named part of a sentence: `("t", prose)` fills `{t}`.
pub(crate) type Part = (&'static str, Prose);

#[derive(Debug, Clone)]
pub(crate) enum Node {
    /// Text that is the same in every language: punctuation, figures, names, lines in SAN.
    Text {
        text: String,
    },
    Move {
        san: String,
        uci: String,
    },
    Square {
        text: String,
        square: String,
    },
    Eval {
        text: String,
    },
    /// A template with its values, or a word on its own.
    Say(Arc<Say>),
    /// A piece, which other languages have to inflect.
    Noun(Noun),
    /// A player in the middle of a sentence.
    Player(Actor),
    /// The next letter is a capital.
    Capital,
    /// The text before and after stay separate spans.
    Break,
    /// A sentence inside a longer text, where a [`Node::Break`] has no effect.
    Joined(Prose),
}

#[derive(Debug)]
pub(crate) struct Say {
    pub template: &'static str,
    pub slots: Slots,
    pub parts: Vec<Part>,
}

/// "the knight on f3", "knight on f3" or "knight".
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Noun {
    pub role: Role,
    pub at: Option<Square>,
    /// Whether the English comes with "the". Most templates bring their own.
    pub the: bool,
    /// Whether the square can be shown on the board. One from a later position of a line cannot.
    pub linked: bool,
}

/// A run of nodes. Two of them are equal when they read the same.
#[derive(Debug, Clone, Default)]
pub(crate) struct Prose(Vec<Node>);

impl Deref for Prose {
    type Target = Vec<Node>;
    fn deref(&self) -> &Vec<Node> {
        &self.0
    }
}

impl DerefMut for Prose {
    fn deref_mut(&mut self) -> &mut Vec<Node> {
        &mut self.0
    }
}

impl From<Node> for Prose {
    fn from(node: Node) -> Self {
        Self(vec![node])
    }
}

impl From<Vec<Node>> for Prose {
    fn from(nodes: Vec<Node>) -> Self {
        Self(nodes)
    }
}

impl From<&'static str> for Prose {
    fn from(words: &'static str) -> Self {
        word(words)
    }
}

impl IntoIterator for Prose {
    type Item = Node;
    type IntoIter = std::vec::IntoIter<Node>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.into_iter()
    }
}

impl FromIterator<Node> for Prose {
    fn from_iter<T: IntoIterator<Item = Node>>(nodes: T) -> Self {
        Self(nodes.into_iter().collect())
    }
}

impl PartialEq for Prose {
    fn eq(&self, other: &Self) -> bool {
        self.english() == other.english()
    }
}

impl Prose {
    pub(crate) const fn new() -> Self {
        Self(Vec::new())
    }

    /// The words in `language`.
    pub(crate) fn spans(&self, language: CoachLanguage) -> Vec<Span> {
        match language {
            CoachLanguage::En => self.english(),
            _ => lang::render(self, language),
        }
    }

    /// The words in `language` without their links to the board.
    pub(crate) fn plain(&self, language: CoachLanguage) -> String {
        self.spans(language)
            .into_iter()
            .map(|span| match span {
                Span::Text { text } | Span::Square { text, .. } | Span::Eval { text } => text,
                Span::Move { san, .. } => san,
            })
            .collect()
    }

    pub(crate) fn english(&self) -> Vec<Span> {
        let mut out = English::default();
        out.nodes(&self.0);
        out.spans
    }

    /// The English up to the first move or square.
    pub(crate) fn opening_words(&self) -> String {
        match self.english().into_iter().next() {
            Some(Span::Text { text }) => text,
            _ => String::new(),
        }
    }
}

/// Text that needs no translation.
pub(crate) fn text(value: impl Into<String>) -> Node {
    Node::Text { text: value.into() }
}

/// Words that are translated on their own.
pub(crate) fn word(words: &'static str) -> Prose {
    say(words, &Slots::default(), Vec::new())
}

/// `template` with its values.
pub(crate) fn say(template: &'static str, slots: &Slots, parts: Vec<Part>) -> Prose {
    if template.is_empty() {
        return Prose::new();
    }
    Prose::from(Node::Say(Arc::new(Say {
        template,
        slots: slots.clone(),
        parts,
    })))
}

pub(crate) fn number(n: impl ToString) -> Prose {
    text(n.to_string()).into()
}

pub(crate) fn player(actor: &Actor) -> Prose {
    Node::Player(actor.clone()).into()
}

pub(crate) fn square(sq: Square) -> Node {
    square_named(&sq.to_string())
}

pub(crate) fn square_named(name: &str) -> Node {
    Node::Square {
        text: name.to_string(),
        square: name.to_string(),
    }
}

pub(crate) fn move_named(san: &str, uci: &str) -> Prose {
    Node::Move {
        san: san.to_string(),
        uci: uci.to_string(),
    }
    .into()
}

/// "knight"
pub(crate) fn piece(role: Role) -> Prose {
    Node::Noun(Noun {
        role,
        at: None,
        the: false,
        linked: true,
    })
    .into()
}

/// "knight on f3"
pub(crate) fn on(role: Role, sq: Square) -> Prose {
    Node::Noun(Noun {
        role,
        at: Some(sq),
        the: false,
        linked: true,
    })
    .into()
}

/// "knight on f3" in a position the board does not show: the square is plain text.
pub(crate) fn later(role: Role, sq: Square) -> Prose {
    Node::Noun(Noun {
        role,
        at: Some(sq),
        the: false,
        linked: false,
    })
    .into()
}

/// "the knight on f3"
pub(crate) fn the(role: Role, sq: Square) -> Prose {
    Node::Noun(Noun {
        role,
        at: Some(sq),
        the: true,
        linked: true,
    })
    .into()
}

/// "a, b and c", or "a, b, and c" with `comma`.
pub(crate) fn list(items: Vec<Prose>, comma: bool) -> Prose {
    let len = items.len();
    let mut all = Prose::new();
    for (index, item) in items.into_iter().enumerate() {
        if index > 0 && index + 1 < len {
            all.push(text(", "));
        } else if index > 0 && comma && len > 2 {
            all.extend(word(", and "));
        } else if index > 0 {
            all.extend(word(" and "));
        }
        all.extend(item);
    }
    all
}

/// Whether every token of `template` has a value.
pub(crate) fn fits(template: &str, slots: &Slots) -> bool {
    tokens(template).is_some_and(|tokens| tokens.iter().all(|token| slots.has(token)))
}

/// The tokens of an English template, or `None` when its braces do not match.
pub(crate) fn tokens(template: &str) -> Option<Vec<&str>> {
    let mut found = Vec::new();
    let mut rest = template;
    while let Some(open) = rest.find(['{', '}']) {
        if rest[open..].starts_with('}') {
            return None;
        }
        let close = open + rest[open..].find('}')?;
        found.push(&rest[open + 1..close]);
        rest = &rest[close + 1..];
    }
    Some(found)
}

/// Writes the templates as they stand.
#[derive(Default)]
struct English {
    spans: Vec<Span>,
    capital: bool,
    apart: bool,
    joined: bool,
}

impl English {
    fn push(&mut self, value: &str) {
        if value.is_empty() {
            return;
        }
        let mut value = value.to_string();
        if std::mem::take(&mut self.capital)
            && let Some(initial) = value.get_mut(..1)
        {
            initial.make_ascii_uppercase();
        }
        if !std::mem::take(&mut self.apart)
            && let Some(Span::Text { text }) = self.spans.last_mut()
        {
            text.push_str(&value);
            return;
        }
        self.spans.push(Span::Text { text: value });
    }

    fn span(&mut self, span: Span) {
        self.capital = false;
        self.apart = false;
        self.spans.push(span);
    }

    fn nodes(&mut self, nodes: &[Node]) {
        for node in nodes {
            match node {
                Node::Text { text } => self.push(text),
                Node::Move { san, uci } => self.span(Span::Move {
                    san: san.clone(),
                    uci: uci.clone(),
                }),
                Node::Square { text, square } => self.span(Span::Square {
                    text: text.clone(),
                    square: square.clone(),
                }),
                Node::Eval { text } => self.span(Span::Eval { text: text.clone() }),
                Node::Say(say) => self.say(say),
                Node::Noun(noun) => self.noun(noun),
                Node::Player(actor) => self.push(&actor.lower),
                Node::Capital => self.capital = true,
                Node::Break => self.apart = !self.joined,
                Node::Joined(prose) => {
                    let outer = std::mem::replace(&mut self.joined, true);
                    self.nodes(prose);
                    self.joined = outer;
                }
            }
        }
    }

    fn noun(&mut self, noun: &Noun) {
        let the = if !noun.the {
            ""
        } else if matches!(self.spans.last(), Some(Span::Text { text }) if text.ends_with(". ")) {
            "The "
        } else {
            "the "
        };
        let name = piece_name(noun.role);
        match noun.at {
            Some(sq) if !noun.linked => self.push(&format!("{the}{name} on {sq}")),
            Some(sq) => {
                self.push(&format!("{the}{name} on "));
                self.span(Span::Square {
                    text: sq.to_string(),
                    square: sq.to_string(),
                });
            }
            None => self.push(&format!("{the}{name}")),
        }
    }

    fn say(&mut self, say: &Say) {
        let mut rest = say.template;
        while let Some((before, tail)) = rest.split_once('{') {
            if !before.is_empty() {
                self.push(before);
            }
            let (token, after) = tail.split_once('}').unwrap_or((tail, ""));
            match say.parts.iter().find(|(name, _)| *name == token) {
                Some((_, part)) => self.nodes(part),
                None => self.slot(token, &say.slots),
            }
            rest = after;
        }
        if !rest.is_empty() {
            self.push(rest);
        }
    }

    fn slot(&mut self, token: &str, slots: &Slots) {
        debug_assert!(slots.has(token), "no value for {token}");
        for (prefix, actor) in [("m:", &slots.mover), ("o:", &slots.other)] {
            if let Some((second, third)) = token
                .strip_prefix(prefix)
                .and_then(|pair| pair.split_once('|'))
            {
                self.push(actor.verb(second, third));
                return;
            }
        }
        let square = |name: &String| Span::Square {
            text: name.clone(),
            square: name.clone(),
        };
        let mover = &slots.mover;
        let other = &slots.other;
        match token {
            "piece" => self.push(slots.piece),
            "sq" => self.span(square(&slots.sq)),
            "sq2" => self.span(square(&slots.sq2)),
            "san" | "san2" => {
                let named = if token == "san" {
                    &slots.san
                } else {
                    &slots.san2
                };
                if let Some((san, uci)) = named.clone() {
                    self.span(Span::Move { san, uci });
                }
            }
            "eval" => self.span(Span::Eval {
                text: slots.eval.clone(),
            }),
            "n" => self.push(&slots.n.to_string()),
            "n2" => self.push(&slots.n2.to_string()),
            "pv" => self.push(&slots.pv),
            "opening" => self.push(&slots.opening),
            "leader" => self.nodes(&slots.leader),
            "count" => self.nodes(&slots.count),
            "phrase" => self.nodes(&slots.phrase),
            "ending" => self.nodes(&slots.ending),
            "m" => self.push(&mover.lower),
            "M" => self.push(&mover.cap),
            "mp" => self.push(&mover.poss_lower),
            "Mp" => self.push(&mover.poss_cap),
            "m_yours" => self.push(&mover.pred_poss),
            "o" => self.push(&other.lower),
            "O" => self.push(&other.cap),
            "op" => self.push(&other.poss_lower),
            "Op" => self.push(&other.poss_cap),
            _ => {}
        }
    }
}
