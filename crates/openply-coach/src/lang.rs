//! The languages of the coach.
//!
//! Every English template has one Spanish and one German sentence in `translations/*.txt`, found
//! by the English text. A translation puts the same values where its own grammar needs them:
//!
//! | Token | Meaning |
//! |---|---|
//! | `{san}`, `{sq}`, `{n}`, `{pv}` … | The value, as in English. |
//! | `{p}`, `{piece}` | A piece with its article and square: "der Springer auf f3", "el caballo de f3". |
//! | `{p:den}`, `{p:einem}`, `{p:al}` | The same in another case, or with another article. |
//! | `{p:-}`, `{p:-den}` | The bare name: "Bauer", or "Bauern" as the German accusative has it. |
//! | `{p:er\|sie}` | The first for a masculine piece, the second for a feminine one. |
//! | `{p:#steht\|stehen}` | The first for one piece or square, the second for several. |
//! | `{n:Zug\|Züge}` | The first for 1, the second for every other figure. |
//! | `{m}`, `{o}` | The player as the subject. Spanish leaves "tú" out. |
//! | `{m:acc}`, `{m:dat}`, `{m:gen}` | German cases: "dich", "deinem Gegner", "von Weiß". |
//! | `{m:a}`, `{m:de}`, `{m:con}`, `{m:obj}` | Spanish, after a preposition: "a tu rival", "ti". |
//! | `{m:hast\|hat}` | The first for "you". Spanish has a third form for the colours, which are plural ("las blancas"). Without one it is formed from the second. |
//! | `{mp:den König}`, `{mp:del rey}` | What belongs to the player: "deinen König", "den König von Weiß". The feminine dative and genitive is written `derf`. |
//! | `{x:2}` | The second form of an inserted clause. Forms are separated by ` ~ `. |
//!
//! Tokens may stand inside the options of another token. A sentence starts with a capital on its
//! own, also when its first word is a value.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};
use shakmaty::Role;

use crate::Span;
use crate::actor::{Actor, ActorKind};
use crate::copy::Slots;
use crate::prose::{Node, Noun, Prose, Say};

/// The language of the coach's sentences. Moves and squares are the same in all of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoachLanguage {
    #[default]
    En,
    Es,
    De,
}

impl CoachLanguage {
    pub const ALL: [CoachLanguage; 3] = [Self::En, Self::Es, Self::De];

    /// The language of a tag such as "de" or "es-MX". English for every other tag.
    pub fn from_tag(tag: &str) -> Self {
        let primary = tag.split(['-', '_']).next().unwrap_or_default();
        if primary.eq_ignore_ascii_case("es") {
            Self::Es
        } else if primary.eq_ignore_ascii_case("de") {
            Self::De
        } else {
            Self::En
        }
    }
}

/// The Spanish and German for one English template.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Entry {
    pub es: &'static str,
    pub de: &'static str,
}

const FILES: &[&str] = &[
    include_str!("translations/board.txt"),
    include_str!("translations/copy.txt"),
    include_str!("translations/ideas.txt"),
    include_str!("translations/lines.txt"),
    include_str!("translations/mates.txt"),
    include_str!("translations/panel.txt"),
    include_str!("translations/persona.txt"),
    include_str!("translations/story.txt"),
    include_str!("translations/words.txt"),
];

/// Every translation by its English text. Comments start with `#`; an entry is an `en` line
/// followed by its `es` and `de` lines, each in quotes so that spaces at the ends survive.
pub(crate) fn catalogue() -> &'static HashMap<&'static str, Entry> {
    static CATALOGUE: OnceLock<HashMap<&'static str, Entry>> = OnceLock::new();
    CATALOGUE.get_or_init(|| {
        let mut all = HashMap::new();
        for file in FILES {
            let mut english = "";
            for line in file.lines() {
                let Some((language, value)) = entry_line(line) else {
                    continue;
                };
                if language == "en" {
                    english = value;
                    continue;
                }
                let entry: &mut Entry = all.entry(english).or_default();
                match language {
                    "es" => entry.es = value,
                    "de" => entry.de = value,
                    _ => {}
                }
            }
        }
        all
    })
}

pub(crate) fn entry_line(line: &'static str) -> Option<(&'static str, &'static str)> {
    let (language, value) = line.split_once(' ')?;
    let value = value.strip_prefix('"')?.strip_suffix('"')?;
    (language != "#").then_some((language, value))
}

fn translation(english: &str, language: CoachLanguage) -> Option<&'static str> {
    let entry = catalogue().get(english)?;
    let words = match language {
        CoachLanguage::En => return None,
        CoachLanguage::Es => entry.es,
        CoachLanguage::De => entry.de,
    };
    (!words.is_empty()).then_some(words)
}

/// Whether `english` has words in every other language.
pub(crate) fn is_translated(english: &str) -> bool {
    let entry = catalogue().get(english).copied().unwrap_or_default();
    !entry.es.is_empty() && !entry.de.is_empty()
}

/// The words of `prose` in Spanish or German.
pub(crate) fn render(prose: &Prose, language: CoachLanguage) -> Vec<Span> {
    let mut out = Writer {
        language,
        spans: Vec::new(),
        capital: false,
        ended: false,
        swallow: false,
    };
    out.nodes(prose, &Shape::default());
    out.spans
}

/// How a value is asked for: a case or article for its nouns and players, and which form of its
/// clause.
#[derive(Debug, Clone, Copy, Default)]
struct Shape<'a> {
    case: &'a str,
    form: usize,
}

#[derive(Clone, Copy)]
enum Value<'a> {
    Actor(&'a Actor),
    Owner(&'a Actor),
    Noun(Noun),
    Prose(&'a Prose),
    Number(u64),
    Text(&'a str),
    Square(&'a str),
    Eval(&'a str),
    Move(&'a (String, String)),
}

struct Writer {
    language: CoachLanguage,
    spans: Vec<Span>,
    /// The next letter is a capital.
    capital: bool,
    /// The text so far ends with a full stop, so a space starts a new sentence.
    ended: bool,
    /// A pronoun was left out together with the space after it.
    swallow: bool,
}

impl Writer {
    fn append(&mut self, value: &str) {
        if value.is_empty() {
            return;
        }
        if let Some(Span::Text { text }) = self.spans.last_mut() {
            text.push_str(value);
        } else {
            self.spans.push(Span::Text {
                text: value.to_string(),
            });
        }
    }

    /// Writes words of the language, with a capital where a sentence starts.
    fn words(&mut self, value: &str) {
        let mut written = String::with_capacity(value.len());
        for ch in value.chars() {
            if std::mem::take(&mut self.swallow) {
                if ch == ' ' {
                    continue;
                }
                // Nothing follows the pronoun, so the space before it goes instead.
                if !ch.is_alphanumeric()
                    && let Some(Span::Text { text }) = self.spans.last_mut()
                    && text.ends_with(' ')
                {
                    text.pop();
                }
            }
            if ch.is_whitespace() {
                self.capital |= self.ended;
                self.ended = false;
                written.push(ch);
            } else if ch.is_alphanumeric() {
                self.ended = false;
                if std::mem::take(&mut self.capital) {
                    written.extend(ch.to_uppercase());
                } else {
                    written.push(ch);
                }
            } else {
                if matches!(ch, '.' | '!' | '?') {
                    self.ended = true;
                }
                written.push(ch);
            }
        }
        self.append(&written);
    }

    /// Writes a name, a figure or a line of moves as it is.
    fn verbatim(&mut self, value: &str) {
        if value.chars().any(char::is_alphanumeric) {
            self.swallow = false;
            self.capital = false;
            self.ended = false;
            self.append(value);
        } else {
            self.words(value);
        }
    }

    fn span(&mut self, span: Span) {
        self.swallow = false;
        self.capital = false;
        self.ended = false;
        self.spans.push(span);
    }

    fn square(&mut self, name: &str) {
        self.span(Span::Square {
            text: name.to_string(),
            square: name.to_string(),
        });
    }

    fn place(&mut self, noun: &Noun, sq: shakmaty::Square) {
        if noun.linked {
            self.square(&sq.to_string());
        } else {
            self.verbatim(&sq.to_string());
        }
    }

    fn nodes(&mut self, nodes: &[Node], shape: &Shape<'_>) {
        for node in nodes {
            match node {
                Node::Text { text } => self.verbatim(text),
                Node::Move { san, uci } => self.span(Span::Move {
                    san: san.clone(),
                    uci: uci.clone(),
                }),
                Node::Square { square, .. } => self.square(square),
                Node::Say(say) => self.say(say, shape),
                Node::Noun(noun) => self.noun(noun, shape.case, false),
                Node::Player(actor) => self.actor(actor, shape.case),
                Node::Capital => self.capital = true,
                Node::Break => {}
                Node::Joined(prose) => self.nodes(prose, shape),
            }
        }
    }

    fn say(&mut self, say: &Say, shape: &Shape<'_>) {
        let Some(translated) = translation(say.template, self.language) else {
            #[cfg(test)]
            missing::note(say.template);
            // A sentence in the wrong language still tells the reader what happened.
            for span in Prose::from(Node::Say(std::sync::Arc::new(Say {
                template: say.template,
                slots: say.slots.clone(),
                parts: say.parts.clone(),
            })))
            .english()
            {
                match span {
                    Span::Text { text } => self.verbatim(&text),
                    other => self.span(other),
                }
            }
            return;
        };
        self.capital |= starts_sentence(say.template);
        let form = translated
            .split(" ~ ")
            .nth(shape.form)
            .or_else(|| translated.split(" ~ ").next())
            .unwrap_or(translated);
        self.template(form, say);
    }

    /// Writes one form of a translated template.
    fn template(&mut self, template: &str, say: &Say) {
        let mut rest = template;
        while let Some(open) = rest.find('{') {
            self.words(&rest[..open]);
            let Some(close) = closing(&rest[open..]) else {
                debug_assert!(false, "braces do not match in: {template}");
                break;
            };
            self.token(&rest[open + 1..open + close], say, template);
            rest = &rest[open + close + 1..];
        }
        self.words(rest);
    }

    fn token(&mut self, token: &str, say: &Say, template: &str) {
        let (name, ask) = token.split_once(':').unwrap_or((token, ""));
        let Some(value) = value(name, say) else {
            debug_assert!(false, "no value for {{{token}}} in: {template}");
            return;
        };
        if let Value::Owner(actor) = value {
            self.owned(actor, ask, say);
            return;
        }
        let options = options(ask);
        if options.len() > 1 {
            self.pick(value, &options, say);
            return;
        }
        match value {
            Value::Actor(actor) => self.actor(actor, ask),
            Value::Noun(noun) => self.noun(&noun, ask, false),
            Value::Prose(prose) => {
                let shape = match ask.parse::<usize>() {
                    Ok(form) => Shape {
                        case: "",
                        form: form.saturating_sub(1),
                    },
                    Err(_) => Shape { case: ask, form: 0 },
                };
                self.nodes(prose, &shape);
            }
            Value::Number(n) => self.verbatim(&n.to_string()),
            Value::Text(text) => self.verbatim(text),
            Value::Square(name) => self.square(name),
            Value::Eval(text) => self.span(Span::Eval {
                text: text.to_string(),
            }),
            Value::Move((san, uci)) => self.span(Span::Move {
                san: san.clone(),
                uci: uci.clone(),
            }),
            Value::Owner(_) => {}
        }
    }

    /// Chooses the option that agrees with the value.
    fn pick(&mut self, value: Value<'_>, options: &[&str], say: &Say) {
        let index = match value {
            Value::Actor(actor) => match actor.kind {
                ActorKind::You => 0,
                ActorKind::White | ActorKind::Black => 2,
                ActorKind::Opponent | ActorKind::Name => 1,
            },
            Value::Noun(noun) => usize::from(is_feminine(noun.role, self.language)),
            Value::Number(n) => usize::from(n != 1),
            Value::Prose(prose) if options[0].starts_with('#') => {
                usize::from(things(prose) > 1 || figure(prose).is_some_and(|n| n != 1))
            }
            Value::Prose(prose) => first_noun(prose).map_or_else(
                || usize::from(figure(prose).is_some_and(|n| n != 1)),
                |noun| usize::from(is_feminine(noun.role, self.language)),
            ),
            _ => 0,
        };
        if index == 2 && options.len() == 2 {
            if self.language == CoachLanguage::Es {
                self.template(&plural(options[1]), say);
            } else {
                self.template(options[1], say);
            }
            return;
        }
        let option = options.get(index).copied().unwrap_or_default();
        self.template(option.strip_prefix('#').unwrap_or(option), say);
    }

    fn actor(&mut self, actor: &Actor, case: &str) {
        let kind = actor.kind;
        let name = actor.lower.as_str();
        if self.language == CoachLanguage::De {
            let words = match (kind, case) {
                (ActorKind::You, "acc") => "dich",
                (ActorKind::You, "dat") => "dir",
                (ActorKind::You, "gen") => "von dir",
                (ActorKind::You, _) => "du",
                (ActorKind::Opponent, "acc") => "deinen Gegner",
                (ActorKind::Opponent, "dat") => "deinem Gegner",
                (ActorKind::Opponent, "gen") => "deines Gegners",
                (ActorKind::Opponent, _) => "dein Gegner",
                (ActorKind::White, "gen") => "von Weiß",
                (ActorKind::White, _) => "Weiß",
                (ActorKind::Black, "gen") => "von Schwarz",
                (ActorKind::Black, _) => "Schwarz",
                (ActorKind::Name, "gen") => {
                    self.words("von ");
                    return self.verbatim(name);
                }
                (ActorKind::Name, _) => return self.verbatim(name),
            };
            return self.words(words);
        }
        let words = match (kind, case) {
            // The verb says who it is.
            (ActorKind::You, "") => {
                self.swallow = true;
                return;
            }
            (ActorKind::You, "a") => "a ti",
            (ActorKind::You, "de") => "de ti",
            (ActorKind::You, "con") => "contigo",
            (ActorKind::You, _) => "ti",
            (_, "a" | "de" | "con") => {
                self.words(case);
                self.words(" ");
                return self.actor(actor, "obj");
            }
            (ActorKind::Opponent, _) => "tu rival",
            (ActorKind::White, _) => "las blancas",
            (ActorKind::Black, _) => "las negras",
            (ActorKind::Name, _) => return self.verbatim(name),
        };
        self.words(words);
    }

    /// `owned` is an article and a noun, "den König" or "la dama", or a token for a piece.
    fn owned(&mut self, actor: &Actor, owned: &str, say: &Say) {
        // The noun first, on its own, so that its article can become a possessive.
        let mut inner = Writer {
            language: self.language,
            spans: Vec::new(),
            capital: false,
            ended: false,
            swallow: false,
        };
        let mut place = None;
        if owned.starts_with('{') {
            let end = closing(owned).unwrap_or(owned.len() - 1);
            let (name, ask) = owned[1..end]
                .split_once(':')
                .unwrap_or((&owned[1..end], ""));
            let noun = match value(name, say) {
                Some(Value::Noun(noun)) => Some(noun),
                Some(Value::Prose(prose)) => first_noun(prose),
                _ => None,
            };
            debug_assert!(noun.is_some(), "no piece for: {owned}");
            if let Some(noun) = noun {
                place = noun.at.map(|sq| (noun, sq));
                inner.noun(&Noun { at: None, ..noun }, ask, true);
            }
            inner.template(&owned[end + 1..], say);
        } else {
            inner.template(owned, say);
        }
        let thing = match inner.spans.first() {
            Some(Span::Text { text }) => text.as_str(),
            _ => "",
        };
        let (article, noun) = thing.split_once(' ').unwrap_or((thing, ""));
        if actor.kind == ActorKind::You {
            self.words(possessive(article, self.language));
        } else {
            self.words(if article == "derf" { "der" } else { article });
        }
        self.words(" ");
        self.words(noun);
        let german = self.language == CoachLanguage::De;
        if actor.kind != ActorKind::You {
            self.words(" ");
            self.actor(actor, if german { "gen" } else { "de" });
        }
        if let Some((noun, sq)) = place {
            self.words(if german { " auf " } else { " en " });
            self.place(&noun, sq);
        }
    }

    fn noun(&mut self, noun: &Noun, case: &str, owned: bool) {
        let feminine = is_feminine(noun.role, self.language);
        if self.language == CoachLanguage::De {
            let (article, inflected) = match (case, feminine) {
                ("-", _) => ("", false),
                ("-den", _) => ("", !feminine),
                ("" | "der", false) => ("der ", false),
                ("" | "der" | "den", true) => ("die ", false),
                ("den", false) => ("den ", true),
                ("dem", false) => ("dem ", true),
                ("des", false) => ("des ", true),
                ("dem" | "des", true) if owned => ("derf ", false),
                ("dem" | "des", true) => ("der ", false),
                ("ein", false) => ("ein ", false),
                ("ein" | "einen", true) => ("eine ", false),
                ("einen", false) => ("einen ", true),
                ("einem", false) => ("einem ", true),
                ("einem", true) => ("einer ", false),
                _ => {
                    debug_assert!(false, "unknown case: {case}");
                    ("", false)
                }
            };
            self.words(article);
            let name = match noun.role {
                Role::Pawn if inflected => "Bauern",
                Role::Pawn => "Bauer",
                Role::Knight => "Springer",
                Role::Bishop => "Läufer",
                Role::Rook => "Turm",
                Role::Queen => "Dame",
                Role::King => "König",
            };
            self.words(name);
            if case == "des" && !feminine && noun.role != Role::Pawn {
                self.words(if noun.role == Role::Rook { "es" } else { "s" });
            }
            if let Some(sq) = noun.at {
                self.words(" auf ");
                self.place(noun, sq);
            }
            return;
        }
        let article = match (case, feminine) {
            ("-", _) => "",
            ("" | "el", false) => "el ",
            ("" | "el", true) => "la ",
            ("al", false) => "al ",
            ("al", true) => "a la ",
            ("del", false) => "del ",
            ("del", true) => "de la ",
            ("un", false) => "un ",
            ("un", true) => "una ",
            _ => {
                debug_assert!(false, "unknown article: {case}");
                ""
            }
        };
        self.words(article);
        self.words(match noun.role {
            Role::Pawn => "peón",
            Role::Knight => "caballo",
            Role::Bishop => "alfil",
            Role::Rook => "torre",
            Role::Queen => "dama",
            Role::King => "rey",
        });
        if let Some(sq) = noun.at {
            self.words(" de ");
            self.place(noun, sq);
        }
    }
}

fn value<'a>(name: &str, say: &'a Say) -> Option<Value<'a>> {
    if let Some((_, part)) = say.parts.iter().find(|(part, _)| *part == name) {
        return Some(Value::Prose(part));
    }
    slot(name, &say.slots)
}

fn slot<'a>(name: &str, slots: &'a Slots) -> Option<Value<'a>> {
    if !slots.has(name) {
        return None;
    }
    Some(match name {
        "m" => Value::Actor(&slots.mover),
        "o" => Value::Actor(&slots.other),
        "mp" => Value::Owner(&slots.mover),
        "op" => Value::Owner(&slots.other),
        "piece" => Value::Noun(Noun {
            role: role_named(slots.piece)?,
            at: None,
            the: false,
            linked: true,
        }),
        "sq" => Value::Square(&slots.sq),
        "sq2" => Value::Square(&slots.sq2),
        "san" => Value::Move(slots.san.as_ref()?),
        "san2" => Value::Move(slots.san2.as_ref()?),
        "eval" => Value::Eval(&slots.eval),
        "n" => Value::Number(slots.n),
        "n2" => Value::Number(slots.n2),
        "pv" => Value::Text(&slots.pv),
        "opening" => Value::Text(&slots.opening),
        "count" => Value::Prose(&slots.count),
        "phrase" => Value::Prose(&slots.phrase),
        "leader" => Value::Prose(&slots.leader),
        "ending" => Value::Prose(&slots.ending),
        _ => return None,
    })
}

fn role_named(name: &str) -> Option<Role> {
    Role::ALL
        .into_iter()
        .find(|role| crate::helpers::piece_name(*role) == name)
}

fn is_feminine(role: Role, language: CoachLanguage) -> bool {
    role == Role::Queen || role == Role::Rook && language == CoachLanguage::Es
}

/// The pieces and squares named in a part.
fn things(prose: &[Node]) -> usize {
    prose
        .iter()
        .filter(|node| matches!(node, Node::Noun(_) | Node::Square { .. }))
        .count()
}

fn first_noun(prose: &[Node]) -> Option<Noun> {
    prose.iter().find_map(|node| match node {
        Node::Noun(noun) => Some(*noun),
        _ => None,
    })
}

/// The figure a part consists of.
fn figure(prose: &[Node]) -> Option<u64> {
    match prose {
        [Node::Text { text }] => text.parse().ok(),
        _ => None,
    }
}

/// Whether the English starts a sentence: with a capital, or with a name in its capital form.
fn starts_sentence(english: &str) -> bool {
    let first = english.strip_prefix('{').unwrap_or(english);
    first.starts_with(|c: char| c.is_ascii_uppercase())
}

/// The position of the brace that closes the one `text` starts with.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0_usize;
    for (index, ch) in text.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(index);
                }
            }
            _ => {}
        }
    }
    None
}

/// Splits at the bars outside of nested tokens.
pub(crate) fn options(ask: &str) -> Vec<&str> {
    let mut depth = 0_usize;
    let mut from = 0;
    let mut all = Vec::new();
    for (index, ch) in ask.char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => depth = depth.saturating_sub(1),
            '|' if depth == 0 => {
                all.push(&ask[from..index]);
                from = index + 1;
            }
            _ => {}
        }
    }
    all.push(&ask[from..]);
    all
}

/// The third person plural of a Spanish verb in the third person singular, or the plural of a
/// pronoun. Options it cannot derive carry their own third form; a test checks that.
pub(crate) fn plural(singular: &str) -> String {
    match singular {
        "es" => "son".to_string(),
        "le" => "les".to_string(),
        "Le" => "Les".to_string(),
        "se" | "su" | "sus" | "" => singular.to_string(),
        _ => format!("{singular}n"),
    }
}

/// "dein" for "der", "tu" for "la".
fn possessive(article: &str, language: CoachLanguage) -> &'static str {
    if language == CoachLanguage::De {
        match article {
            "der" | "das" => "dein",
            "die" => "deine",
            "den" => "deinen",
            "dem" => "deinem",
            "derf" => "deiner",
            "des" => "deines",
            _ => {
                debug_assert!(false, "no possessive for: {article}");
                "dein"
            }
        }
    } else {
        match article {
            "el" | "la" => "tu",
            "los" | "las" => "tus",
            "al" => "a tu",
            "del" => "de tu",
            _ => {
                debug_assert!(false, "no possessive for: {article}");
                "tu"
            }
        }
    }
}

/// The templates a test asked for that have no translation.
#[cfg(test)]
pub(crate) mod missing {
    use std::collections::BTreeSet;
    use std::sync::Mutex;

    static MISSING: Mutex<BTreeSet<&'static str>> = Mutex::new(BTreeSet::new());

    pub(crate) fn note(template: &'static str) {
        MISSING.lock().unwrap().insert(template);
    }

    pub(crate) fn all() -> Vec<&'static str> {
        MISSING.lock().unwrap().iter().copied().collect()
    }
}
