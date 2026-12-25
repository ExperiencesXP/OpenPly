//! The coach in Spanish and German, over the games of [`crate::corpus`]: every sentence is there,
//! nothing is left in English, and each language names the same moves, squares, evaluations and
//! figures as the English copy.
//!
//! With `COACH_LANGUAGES=<folder>` the first test writes the text of each language to read.

use std::collections::BTreeSet;
use std::fmt::Write as _;

use crate::corpus::{self, Case};
use crate::{
    CoachLanguage, CoachReply, CoachVoice, Span, TriedMove, coach_notes_with_evals,
    game_summary_line_with_voice, game_talk_with_voice, lang, position_talk, testkit,
};

const TRANSLATED: [CoachLanguage; 2] = [CoachLanguage::Es, CoachLanguage::De];

/// One paragraph the reader sees, with what it is.
struct Said {
    place: String,
    spans: Vec<Span>,
}

impl Said {
    fn text(&self) -> String {
        testkit::plain(&self.spans)
    }
}

fn replies(out: &mut Vec<Said>, place: &str, all: Vec<CoachReply>) {
    for reply in all {
        let place = format!("{place} > {:?}", reply.question);
        out.push(Said {
            place: place.clone(),
            spans: reply.answer,
        });
        replies(out, &place, reply.next);
    }
}

fn everything(case: &Case, voice: CoachVoice) -> Vec<Said> {
    let mut out = Vec::new();
    for note in coach_notes_with_evals(&case.game, &case.analysis, case.evals.as_ref(), voice) {
        let parts = [
            ("why", note.why),
            ("better", note.better),
            ("missed", note.missed),
            ("time", note.time),
            ("aside", note.aside),
        ];
        for (name, spans) in parts {
            out.push(Said {
                place: format!("{} {name}", note.ply),
                spans,
            });
        }
        for row in note.deeper {
            out.push(Said {
                place: format!("{} deeper", note.ply),
                spans: row,
            });
        }
        for button in note.buttons {
            out.push(Said {
                place: format!("{} button", note.ply),
                spans: vec![Span::Text { text: button.label }],
            });
        }
        replies(&mut out, &note.ply.to_string(), note.replies);
    }
    out.push(Said {
        place: "summary".into(),
        spans: game_summary_line_with_voice(&case.game, &case.analysis, voice),
    });
    replies(
        &mut out,
        "game",
        game_talk_with_voice(&case.game, &case.analysis, voice),
    );
    if let Some(evals) = &case.evals {
        for (index, eval) in evals.positions.iter().enumerate() {
            let tried = index.checked_sub(1).and_then(|i| {
                Some(TriedMove {
                    before: &evals.positions[i],
                    uci: &case.game.moves.get(i)?.uci,
                })
            });
            for reply in position_talk(eval, tried, voice) {
                out.push(Said {
                    place: format!("position {index} > {:?}", reply.question),
                    spans: reply.answer,
                });
            }
        }
    }
    out
}

/// The moves, squares, evaluations and figures of a paragraph. English starts a sentence with
/// "Exd5", so capitals do not count.
fn facts(spans: &[Span]) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    for span in spans {
        match span {
            Span::Move { san, uci } => {
                out.insert(format!("{san} {uci}"));
            }
            Span::Square { square, .. } => {
                out.insert(square.clone());
            }
            Span::Eval { text } => {
                out.insert(text.clone());
            }
            Span::Text { text } => out.extend(
                text.split(|ch: char| !ch.is_ascii_alphanumeric())
                    .filter(|word| word.chars().any(|ch| ch.is_ascii_digit()))
                    .map(str::to_string),
            ),
        }
    }
    out.iter().map(|fact| fact.to_lowercase()).collect()
}

/// Whether a letter follows a move, square or evaluation without a space, or the other way round.
fn glued(spans: &[Span]) -> bool {
    let text_of = |span: &Span| testkit::plain(std::slice::from_ref(span));
    spans.windows(2).any(|pair| {
        let (left, right) = (text_of(&pair[0]), text_of(&pair[1]));
        left.ends_with(char::is_alphanumeric) && right.starts_with(char::is_alphanumeric)
    })
}

/// Words no Spanish or German sentence of the coach contains.
const ENGLISH: &[&str] = &[
    "the", "and", "is", "are", "this", "that", "with", "move", "moves", "you", "your", "of", "it",
    "but", "white", "black", "pawn", "knight", "bishop", "rook", "queen", "king", "check", "mate",
];

/// The names in a game that every language keeps as they are.
struct Names {
    /// Of the openings its positions belong to.
    openings: Vec<String>,
    players: [String; 2],
}

impl Names {
    fn of(case: &Case) -> Self {
        let book = openply_analysis::book::OpeningBook::bundled();
        let positions = case.game.moves.iter().map(|record| &record.fen_after);
        let mut openings: Vec<String> = positions
            .filter_map(|fen| Some(book.at(fen)?.name.clone()))
            .chain(case.game.opening.iter().map(|opening| opening.name.clone()))
            .collect();
        openings.sort_by_key(|name| std::cmp::Reverse(name.len()));
        openings.dedup();
        Self {
            openings,
            players: [&case.game.white, &case.game.black].map(|player| player.name.clone()),
        }
    }

    /// Whether the English copy has a capital only because a name, a colour or a move comes first.
    fn lead(&self, original: &str) -> bool {
        let word = original.split(' ').next().unwrap_or_default();
        if word.contains(|ch: char| ch.is_ascii_digit()) {
            return true;
        }
        let players = self.players.iter().map(String::as_str);
        players
            .chain(["White", "Black"])
            .any(|name| !name.is_empty() && original.starts_with(name))
    }
}

/// What is wrong with the form of `text`.
fn slips(text: &str, original: &str, names: &Names, language: CoachLanguage) -> Vec<String> {
    let mut out = Vec::new();
    for bad in [
        "{", "}", "~", "|", "  ", " ,", " .", " ;", "..", ",,", ",.", ".,", "::", " :",
    ] {
        if text.contains(bad) {
            out.push(format!("has {bad:?}"));
        }
    }
    if text.trim() != text || text.is_empty() {
        out.push("has a space at an end".into());
    }
    let openings = names.openings.iter();
    let prose = openings.fold(text.to_string(), |text, name| {
        text.replace(name.as_str(), "")
    });
    for word in prose.split(|ch: char| !ch.is_alphanumeric()) {
        let lower = word.to_lowercase();
        let spanish_mate = language == CoachLanguage::Es && lower == "mate";
        if ENGLISH.contains(&lower.as_str()) && !spanish_mate {
            out.push(format!("has the English word {word:?}"));
        }
    }
    // A fragment starts small in every language, and a move keeps the small letter of its file.
    let first = (original.starts_with(char::is_uppercase) && !names.lead(original)).then_some(0);
    let starts_small = first
        .into_iter()
        .chain(text.match_indices(['.', '!', '?']).map(|(at, _)| at + 1))
        .filter(|at| *at == 0 || text[*at..].starts_with(' '))
        .filter_map(|at| {
            text[at..]
                .split(|ch: char| !ch.is_alphanumeric())
                .find(|word| !word.is_empty())
        })
        .any(|word| {
            word.starts_with(char::is_lowercase) && !word.contains(|ch: char| ch.is_ascii_digit())
        });
    if starts_small {
        out.push("starts a sentence with a small letter".into());
    }
    out
}

#[test]
fn every_language_says_the_same_things() {
    let found = corpus::each(|index, case| {
        let mut wrong = Vec::new();
        let names = Names::of(case);
        let mut dumps = [String::new(), String::new()];
        for voice in corpus::voices(index) {
            let english = everything(case, voice);
            for (language, dump) in TRANSLATED.into_iter().zip(&mut dumps) {
                let said = everything(case, CoachVoice { language, ..voice });
                let label = format!("{} {voice:?} {language:?}", case.id);
                if said.len() != english.len() {
                    wrong.push(format!("{label}: {} for {}", said.len(), english.len()));
                }
                for (ours, theirs) in said.iter().zip(&english) {
                    let (text, original) = (ours.text(), theirs.text());
                    writeln!(dump, "{} {}\n{original}\n{text}\n", case.id, ours.place).unwrap();
                    if original.is_empty() && text.is_empty() {
                        continue;
                    }
                    let mut slips = slips(&text, &original, &names, language);
                    if ours.place != theirs.place {
                        slips.push(format!("stands at {}", theirs.place));
                    }
                    if glued(&ours.spans) {
                        slips.push("has a word stuck to a move, square or figure".into());
                    }
                    let (a, b) = (facts(&ours.spans), facts(&theirs.spans));
                    if a != b {
                        slips.push(format!("names other facts: {a:?} for {b:?}"));
                    }
                    if !slips.is_empty() {
                        wrong.push(format!("{slips:?}\n   {original}\n   {text}"));
                    }
                }
            }
        }
        (wrong, dumps)
    });
    if let Ok(folder) = std::env::var("COACH_LANGUAGES") {
        for (index, language) in TRANSLATED.iter().enumerate() {
            let text: String = found
                .iter()
                .map(|(_, dumps)| dumps[index].as_str())
                .collect();
            std::fs::write(format!("{folder}/{language:?}.txt"), text).unwrap();
        }
    }
    let missing = lang::missing::all();
    assert!(missing.is_empty(), "not translated: {missing:#?}");
    let wrong: BTreeSet<String> = found.into_iter().flat_map(|(wrong, _)| wrong).collect();
    if let Ok(folder) = std::env::var("COACH_LANGUAGES") {
        let list: Vec<&str> = wrong.iter().map(String::as_str).collect();
        std::fs::write(format!("{folder}/wrong.txt"), list.join("\n")).unwrap();
    }
    assert!(
        wrong.is_empty(),
        "{} paragraphs, such as:\n{}",
        wrong.len(),
        wrong
            .iter()
            .take(12)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
}
