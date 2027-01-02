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

/// The tokens of a translation, also those inside the options of another, without what they ask.
fn names(translation: &str) -> BTreeSet<&str> {
    let after = translation.split('{').skip(1);
    after
        .map(|rest| &rest[..rest.find([':', '}']).unwrap_or(rest.len())])
        .collect()
}

/// The players of a sentence. A translation may name them in another way than the English does.
fn is_player(token: &str) -> bool {
    matches!(
        token,
        "m" | "o" | "mp" | "op" | "M" | "O" | "Mp" | "Op" | "m_yours"
    )
}

#[test]
fn every_translation_has_the_values_of_its_english_sentence() {
    let mut wrong = Vec::new();
    for (english, entry) in lang::catalogue() {
        let values: BTreeSet<&str> = names(english)
            .into_iter()
            .filter(|token| !is_player(token))
            .collect();
        for (language, words) in [("es", entry.es), ("de", entry.de)] {
            if words.trim().is_empty() {
                wrong.push(format!("{language} is missing: {english}"));
            }
            for form in words.split(" ~ ") {
                let ours: BTreeSet<&str> = names(form)
                    .into_iter()
                    .filter(|token| !is_player(token))
                    .collect();
                if ours != values {
                    wrong.push(format!("{language} {ours:?} for {english}\n   {form}"));
                }
                if form.matches('{').count() != form.matches('}').count() {
                    wrong.push(format!("{language} braces do not match: {form}"));
                }
            }
            for (open, close) in [('¡', '!'), ('¿', '?')] {
                if language == "es" && words.matches(open).count() != words.matches(close).count() {
                    wrong.push(format!("es opens and closes {close} differently: {words}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Sentences in the source that no reader sees, or that the interface words itself.
const UNSPOKEN: &[&str] = &[
    "a value is missing for: {template}",
    "no value for {token}",
    "not translated: {template}",
    // The descriptions of the personalities come from the interface (`coachVoice.*`).
    "Measured and factual. ",
    "Patient and encouraging. ",
    "Lively and direct. ",
    "Calm and positional. ",
    "Practical and dry. ",
];

/// The string literals of `source`, with their line breaks joined as the compiler does.
fn literals(source: &str) -> Vec<String> {
    let mut found = Vec::new();
    for line in source
        .replace("\\\n", "\u{0}")
        .lines()
        .filter(|line| !line.trim_start().starts_with("//"))
    {
        let mut inside: Option<String> = None;
        let mut chars = line.chars().peekable();
        while let Some(ch) = chars.next() {
            match (&mut inside, ch) {
                (None, '"') => inside = Some(String::new()),
                (Some(_), '"') => found.extend(inside.take()),
                (Some(text), '\\') => text.extend(chars.next()),
                (Some(_), '\u{0}') => while chars.next_if(|ch| ch.is_whitespace()).is_some() {},
                (Some(text), ch) => text.push(ch),
                (None, _) => {}
            }
        }
    }
    found
}

fn sources(folder: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        // The facts for a language model stay English, and tests are not prose.
        if name.starts_with("grounding") || name.contains("test") || name == "corpus.rs" {
            continue;
        }
        if path.is_dir() {
            sources(&path, out);
        } else if name.ends_with(".rs") && name != "lang.rs" && name != "prose.rs" {
            out.push(path);
        }
    }
}

#[test]
fn every_sentence_in_the_source_is_translated() {
    let mut files = Vec::new();
    let root = concat!(env!("CARGO_MANIFEST_DIR"), "/src");
    sources(std::path::Path::new(root), &mut files);
    let mut missing = Vec::new();
    let mut translated = 0;
    for path in files {
        let source = std::fs::read_to_string(&path).unwrap().replace('\r', "");
        let source = source.replace("#[cfg(test)]\npub(crate) mod ", "#[cfg(test)]\nmod ");
        let spoken = source
            .split("#[cfg(test)]\nmod ")
            .next()
            .unwrap_or_default();
        for text in literals(spoken) {
            let sentence = text.contains(' ')
                && (text.contains('{') || text.trim_end().ends_with(['.', '!', '?']));
            if !sentence || UNSPOKEN.iter().any(|known| text.starts_with(known)) {
                continue;
            }
            if lang::is_translated(&text) {
                translated += 1;
            } else {
                missing.push(format!("{}: {text}", path.display()));
            }
        }
    }
    assert!(translated > 3000, "only {translated} found");
    assert!(missing.is_empty(), "{}", missing.join("\n"));
}

#[test]
fn every_language_is_as_varied_as_the_english() {
    let found = corpus::each(|index, case| {
        let mut said: [BTreeSet<String>; 3] = Default::default();
        for voice in corpus::voices(index) {
            for (language, said) in CoachLanguage::ALL.into_iter().zip(&mut said) {
                let voice = CoachVoice { language, ..voice };
                said.extend(everything(case, voice).iter().map(Said::text));
            }
        }
        said
    });
    let mut all: [BTreeSet<String>; 3] = Default::default();
    for said in found {
        for (all, said) in all.iter_mut().zip(said) {
            all.extend(said);
        }
    }
    let [english, spanish, german] = all.map(|said| said.len());
    // Two English wordings may fall together in another language, but only now and then.
    for (name, count) in [("Spanish", spanish), ("German", german)] {
        assert!(
            count * 100 >= english * 98,
            "{name} has {count} paragraphs for {english} English ones"
        );
    }
}

/// The words of a question in the interface, from its catalogs.
fn asked(reply: &CoachReply, language: CoachLanguage) -> String {
    let id = serde_json::to_value(reply.question).unwrap();
    let id = id.as_str().unwrap();
    let file = format!(
        "{}/../../apps/openply/ui/src/i18n/{}.ts",
        env!("CARGO_MANIFEST_DIR"),
        format!("{language:?}").to_lowercase()
    );
    let catalog = std::fs::read_to_string(file).unwrap();
    let key = format!("'coachVoice.ask.{id}': \"");
    let words = catalog.split(&key).nth(1).unwrap();
    let words = words.split('"').next().unwrap();
    match &reply.about {
        Some(about) => words.replace("{san}", &about.san),
        None => words.to_string(),
    }
}

fn talk(out: &mut String, replies: &[CoachReply], language: CoachLanguage, depth: usize) {
    for reply in replies {
        let answer = testkit::plain(&reply.answer);
        let question = asked(reply, language);
        writeln!(out, "{}- *{question}* {answer}", "  ".repeat(depth)).unwrap();
        talk(out, &reply.next, language, depth + 1);
    }
}

/// Writes conversations in the three languages for a native speaker to read:
/// `COACH_SAMPLES=docs/coach-samples.md cargo test -p openply-coach samples -- --ignored`.
#[test]
#[ignore = "writes a document"]
fn samples_for_native_speakers() {
    let Ok(path) = std::env::var("COACH_SAMPLES") else {
        return;
    };
    let names = [
        (CoachLanguage::En, "English"),
        (CoachLanguage::Es, "Español"),
        (CoachLanguage::De, "Deutsch"),
    ];
    let found = corpus::each(|_, case| {
        // Only a real game reads well enough to judge the words by.
        if !case.id.starts_with("preview:") {
            return None;
        }
        let error = case.game.user_color.and_then(|you| {
            let voice = CoachVoice::default();
            coach_notes_with_evals(&case.game, &case.analysis, case.evals.as_ref(), voice)
                .into_iter()
                .zip(&case.analysis.plies)
                .filter(|(note, ply)| ply.color == you && note.ply > 8 && note.better.len() > 1)
                .map(|(note, _)| (note.replies.len(), note.ply))
                .max_by_key(|(replies, ply)| (*replies, std::cmp::Reverse(*ply)))
        });
        error.map(|(_, at)| {
            let mut out = String::new();
            let game = case.game.moves[..usize::from(at)].iter().enumerate();
            let moves = game.map(|(index, record)| match index % 2 {
                0 => format!("{}. {}", index / 2 + 1, record.san),
                _ => record.san.clone(),
            });
            let moves: Vec<String> = moves.collect();
            writeln!(out, "The game up to the move: {}\n", moves.join(" ")).unwrap();
            for persona in crate::CoachPersona::ALL {
                writeln!(out, "## A move and its answers: {}\n", persona.id()).unwrap();
                for (language, name) in names {
                    let voice = CoachVoice {
                        persona,
                        language,
                        ..CoachVoice::default()
                    };
                    let evals = case.evals.as_ref();
                    let notes = coach_notes_with_evals(&case.game, &case.analysis, evals, voice);
                    let note = notes.into_iter().find(|note| note.ply == at).unwrap();
                    writeln!(out, "### {name}\n").unwrap();
                    for part in [
                        &note.why,
                        &note.missed,
                        &note.better,
                        &note.time,
                        &note.aside,
                    ] {
                        if !part.is_empty() {
                            writeln!(out, "{}\n", testkit::plain(part)).unwrap();
                        }
                    }
                    talk(&mut out, &note.replies, language, 0);
                    out.push('\n');
                }
            }
            writeln!(out, "## The whole game\n").unwrap();
            for (language, name) in names {
                let voice = CoachVoice {
                    language,
                    ..CoachVoice::default()
                };
                writeln!(out, "### {name}\n").unwrap();
                let line = game_summary_line_with_voice(&case.game, &case.analysis, voice);
                writeln!(out, "{}\n", testkit::plain(&line)).unwrap();
                let game = game_talk_with_voice(&case.game, &case.analysis, voice);
                talk(&mut out, &game, language, 0);
                out.push('\n');
            }
            if let Some(evals) = &case.evals {
                writeln!(out, "## The same position on the Analysis board\n").unwrap();
                for (language, name) in names {
                    let voice = CoachVoice {
                        language,
                        ..CoachVoice::default()
                    };
                    writeln!(out, "### {name}\n").unwrap();
                    let tried = TriedMove {
                        before: &evals.positions[usize::from(at) - 1],
                        uci: &case.game.moves[usize::from(at) - 1].uci,
                    };
                    for reply in
                        position_talk(&evals.positions[usize::from(at)], Some(tried), voice)
                    {
                        writeln!(out, "- {}", testkit::plain(&reply.answer)).unwrap();
                    }
                    out.push('\n');
                }
            }
            (error.unwrap().0, out)
        })
    });
    let best = found
        .into_iter()
        .flatten()
        .max_by_key(|(replies, _)| *replies)
        .unwrap();
    let head = "# The coach in three languages\n\n\
        Sample conversations for someone who speaks Spanish or German as a first language. They come\n\
        from the program itself (`samples_for_native_speakers` in `crates/openply-coach`). **No native\n\
        speaker has reviewed them yet.** Corrections are welcome: every sentence is in\n\
        `crates/openply-coach/src/translations`, below its English original. A note continues the\n\
        headline of its card, so it may start with a small letter.\n\n";
    std::fs::write(path, format!("{head}{}\n", best.1.trim_end())).unwrap();
}

/// "Te rindes", not "se rindes": a pronoun that goes with the player's verb agrees with it.
#[test]
fn pronouns_agree_with_the_player() {
    assert_eq!(lang::plural("Le"), "Les");
    let players = ["{m:", "{o:"];
    let wrong: Vec<&str> = lang::catalogue()
        .values()
        .filter(|entry| {
            let reflexive = |word: &str| {
                players
                    .iter()
                    .any(|player| entry.es.contains(&format!("{word} {player}")))
            };
            let dative = entry.es.contains(":a}")
                && [" le ", "Le "]
                    .iter()
                    .any(|word| entry.es.contains(word) || entry.es.starts_with("le "));
            reflexive(" se") || dative
        })
        .map(|entry| entry.es)
        .collect();
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn an_exposed_piece_agrees_with_its_gender() {
    let say = |template, role, language| {
        crate::prose::say(
            template,
            &crate::copy::Slots {
                piece: crate::helpers::piece_name(role),
                sq: "d4".into(),
                ..Default::default()
            },
            Vec::new(),
        )
        .plain(language)
    };
    let spanish = "the {piece} on {sq} is vulnerable to a profitable capture.";
    let german = "the {piece} on {sq} is exposed to a material gain.";
    use crate::CoachLanguage::{De, Es};
    use shakmaty::Role::{Knight, Queen, Rook};
    assert!(say(spanish, Queen, Es).contains("dama de d4 está expuesta"));
    assert!(say(spanish, Rook, Es).contains("torre de d4 está expuesta"));
    assert!(say(spanish, Knight, Es).contains("caballo de d4 está expuesto"));
    assert!(say(german, Queen, De).contains("dass sie Material"));
    assert!(say(german, Rook, De).contains("dass er Material"));
}

#[test]
fn a_mentor_asks_what_you_threaten() {
    let slots = crate::copy::Slots {
        other: crate::actor::Actor::you(),
        san2: Some(("Qh7#".into(), "h5h7".into())),
        ..Default::default()
    };
    let pool = crate::persona::pool(crate::CoachPersona::Mentor, "why_mate_in_one").unwrap();
    let said: Vec<String> = pool
        .iter()
        .map(|template| {
            crate::prose::say(template, &slots, Vec::new()).plain(crate::CoachLanguage::En)
        })
        .collect();
    assert!(
        said.iter().any(|text| text.contains("what you threaten: ")),
        "{said:?}"
    );
}

/// What belongs to "you" is "tu" or "tuyo", never "la partida de ti".
#[test]
fn spanish_uses_a_possessive_for_you() {
    let slots = crate::copy::Slots {
        mover: crate::actor::Actor::you(),
        other: crate::actor::Actor::you(),
        n2: 12,
        san: Some(("Qh7".into(), "h5h7".into())),
        san2: Some(("Qh7#".into(), "h5h7".into())),
        ..Default::default()
    };
    for (template, expected) in [
        (
            "One move from {o} ends the game: {san2}.",
            "Una jugada tuya",
        ),
        (
            "Never count {m} out: this was losing after {san} on move {n2}!",
            "perdida tu partida:",
        ),
        ("a gift from {o}, returned unopened.", "un regalo tuyo,"),
        ("Saving this now takes help from {o}.", "ahora tu ayuda."),
    ] {
        let said = crate::prose::say(template, &slots, Vec::new()).plain(crate::CoachLanguage::Es);
        assert!(said.contains(expected), "{said}");
    }
}
