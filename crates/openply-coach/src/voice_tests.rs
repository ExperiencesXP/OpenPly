//! The crate's promises, checked for every personality, length and way of addressing the players.

use openply_core::{BlunderCause, Color, Game, GameAnalysis, MoveClass, Score};

use crate::actor::Actor;
use crate::copy::tests::BAD_GRAMMAR;
use crate::copy::{Slots, render};
use crate::testkit::{self, Script, note_text, plain};
use crate::{
    CoachAddressing, CoachDetail, CoachNote, CoachPersona, CoachQuestion, CoachVoice,
    coach_notes_with_addressing, coach_notes_with_voice, game_summary_line_with_voice,
};
use crate::{persona, story};

pub(crate) const DETAILS: [CoachDetail; 3] = [
    CoachDetail::Brief,
    CoachDetail::Normal,
    CoachDetail::Detailed,
];
const ADDRESSINGS: [CoachAddressing; 3] = [
    CoachAddressing::You,
    CoachAddressing::Colors,
    CoachAddressing::Names,
];

pub(crate) fn voices() -> impl Iterator<Item = CoachVoice> {
    CoachPersona::ALL.into_iter().flat_map(|persona| {
        DETAILS.into_iter().flat_map(move |detail| {
            ADDRESSINGS.into_iter().map(move |addressing| CoachVoice {
                addressing,
                persona,
                detail,
                ..CoachVoice::default()
            })
        })
    })
}

fn voice(persona: CoachPersona, detail: CoachDetail) -> CoachVoice {
    CoachVoice {
        persona,
        detail,
        ..CoachVoice::default()
    }
}

/// The Opera game with a story in it: the same error twice, a comeback and a low clock.
pub(crate) fn eventful() -> (Game, GameAnalysis) {
    let mut game = testkit::opera_game();
    let scripts = [
        Script::new(6, MoveClass::Mistake, 0.50, 0.20)
            .cause(BlunderCause::HungPiece)
            .best("b8c6", &["b8c6", "f1b5", "g8f6"]),
        Script::new(11, MoveClass::Blunder, 0.80, 0.45)
            .cause(BlunderCause::MiscountedExchange)
            .best("f3b3", &["f3b3", "d8d7"]),
        Script::new(12, MoveClass::Best, 0.55, 0.55).best("g8f6", &["g8f6", "f3b3", "d8e7"]),
        Script::new(18, MoveClass::Blunder, 0.55, 0.16)
            .cause(BlunderCause::HungPiece)
            .best("h7h6", &["h7h6", "g5f6", "e7f6"])
            .clock(2_500, 20_000),
        Script::new(19, MoveClass::Brilliant, 0.84, 0.86).best("c3b5", &["c3b5", "c6b5", "c4b5"]),
        Script::new(27, MoveClass::Great, 0.86, 0.86),
        Script::new(28, MoveClass::Inaccuracy, 0.14, 0.08).best("f6d7", &["f6d7", "b5d7"]),
        Script::new(33, MoveClass::Best, 1.0, 1.0),
    ];
    testkit::apply_clocks(&mut game, &scripts);
    let analysis = testkit::analysis_for(&game, &scripts);
    (game, analysis)
}

pub(crate) fn games() -> Vec<(Game, GameAnalysis)> {
    let opera = testkit::opera_game();
    let opera_analysis = testkit::opera_analysis(&opera);
    let back_rank = testkit::game_from_fen_san(
        "test:back-rank",
        "4r1k1/5ppp/8/8/8/8/P4PPP/6K1 w - - 0 1",
        &["a3", "Re1#"],
    );
    let back_rank_analysis = testkit::analysis_for(
        &back_rank,
        &[
            Script::new(1, MoveClass::Blunder, 0.5, 0.0)
                .best("h2h3", &["h2h3", "g8f8"])
                .score_after(Score::Mate(-1)),
            Script::new(2, MoveClass::Best, 1.0, 1.0).best("e8e1", &["e8e1"]),
        ],
    );
    vec![
        (opera, opera_analysis),
        eventful(),
        (back_rank, back_rank_analysis),
    ]
}

fn why_and_aside(notes: &[CoachNote]) -> Vec<String> {
    notes
        .iter()
        .map(|n| format!("{} {} {}", plain(&n.why), plain(&n.better), plain(&n.aside)))
        .collect()
}

#[test]
fn ids_are_stable_and_match_the_stored_value() {
    let ids: Vec<&str> = CoachPersona::ALL.iter().map(|p| p.id()).collect();
    assert_eq!(
        ids,
        ["classic", "mentor", "tactician", "strategist", "competitor"]
    );
    for persona in CoachPersona::ALL {
        let json = serde_json::to_value(persona).unwrap();
        assert_eq!(json, persona.id());
        assert_eq!(
            serde_json::from_value::<CoachPersona>(json).unwrap(),
            persona
        );
        assert!(!persona.name().is_empty() && persona.description().ends_with('.'));
    }
    assert_eq!(CoachPersona::default(), CoachPersona::Classic);
}

#[test]
fn the_default_voice_is_the_one_the_addressing_functions_use() {
    let (game, analysis) = eventful();
    assert_eq!(
        coach_notes_with_addressing(&game, &analysis, CoachAddressing::You),
        coach_notes_with_voice(&game, &analysis, CoachVoice::default())
    );
}

#[test]
fn every_voice_is_deterministic_readable_and_complete() {
    for (game, analysis) in games() {
        for voice in voices() {
            let notes = coach_notes_with_voice(&game, &analysis, voice);
            assert_eq!(notes, coach_notes_with_voice(&game, &analysis, voice));
            assert_eq!(notes.len(), analysis.plies.len());
            for note in &notes {
                let text = note_text(note);
                let at = format!("{voice:?} ply {}: {text}", note.ply);
                assert!(!note.why.is_empty(), "no why, {at}");
                assert!(!text.contains(['{', '}']), "unrendered slot, {at}");
                assert!(!text.contains("  "), "double space, {at}");
                assert!(!text.contains("!!") && !text.contains(".."), "{at}");
                assert!(!plain(&note.why).contains('%'), "{at}");
                if voice.persona != CoachPersona::Tactician {
                    assert!(!text.contains('!'), "exclamation mark, {at}");
                }
                for part in [&note.why, &note.better, &note.aside] {
                    let part = plain(part);
                    assert!(
                        part.is_empty() || part.ends_with(['.', '!', '?']),
                        "unfinished sentence, {at}"
                    );
                }
                for bad in BAD_GRAMMAR {
                    assert!(!text.contains(bad), "{bad}, {at}");
                }
            }
            let summary = plain(&game_summary_line_with_voice(&game, &analysis, voice));
            assert!(
                summary.ends_with(['.', '!']) && !summary.contains(['{', '}']),
                "{summary}"
            );
        }
    }
}

#[test]
fn no_voice_criticises_a_good_move() {
    for (game, analysis) in games() {
        for voice in voices() {
            for note in coach_notes_with_voice(&game, &analysis, voice) {
                if !note.class.is_positive() {
                    continue;
                }
                let text = note_text(&note).to_lowercase();
                for word in ["hanging", "blunder", "lost", "punish", "mistake"] {
                    assert!(
                        !text.contains(word),
                        "{voice:?} ply {} says {word}: {text}",
                        note.ply
                    );
                }
                // "More" may list a retreat as a fact; the coach's own words leave it out.
                let mut said = plain(&note.why) + &plain(&note.aside);
                testkit::walk(&note.replies, &mut |reply, _| {
                    said.push_str(&plain(&reply.answer));
                });
                for phrase in [
                    "less active",
                    "less room",
                    "was more active",
                    "down from",
                    "is isolated",
                    "stands alone",
                    "is doubled",
                    "so they are doubled",
                    "went wrong",
                    "the reason it fails",
                ] {
                    assert!(!said.contains(phrase), "{voice:?} ply {}: {said}", note.ply);
                }
            }
        }
    }
}

#[test]
fn neutral_addressing_never_says_you() {
    for (game, analysis) in games() {
        for voice in voices().filter(|v| v.addressing != CoachAddressing::You) {
            let mut text: String = coach_notes_with_voice(&game, &analysis, voice)
                .iter()
                .map(|n| note_text(n) + " ")
                .collect();
            text.push_str(&plain(&game_summary_line_with_voice(
                &game, &analysis, voice,
            )));
            for word in text
                .to_lowercase()
                .split(|c: char| !c.is_ascii_alphabetic())
            {
                assert!(
                    !["you", "your", "yours", "opponent"].contains(&word),
                    "{voice:?} leaked {word}"
                );
            }
        }
    }
}

/// Every phrase a personality owns, so a template that no test game reaches is checked too.
#[test]
fn every_personal_phrase_renders_agrees_and_stays_kind() {
    let people = [
        (Actor::you(), Actor::opponent()),
        (Actor::opponent(), Actor::you()),
        (Actor::color(Color::White), Actor::color(Color::Black)),
        (Actor::named("Morphy"), Actor::named("Allies")),
    ];
    let mut templates: Vec<(CoachPersona, String, &str)> = Vec::new();
    for persona in CoachPersona::ALL {
        for key in persona::KEYS {
            let Some(pool) = persona::pool(persona, key) else {
                continue;
            };
            assert!(pool.len() >= 8, "{persona:?} {key}: {}", pool.len());
            let distinct: std::collections::HashSet<_> = pool.iter().collect();
            assert_eq!(
                distinct.len(),
                pool.len(),
                "a phrasing twice: {persona:?} {key}"
            );
            // A template that needs a slot others in the pool do not must not be the only choice.
            templates.extend(pool.iter().map(|t| (persona, key.to_string(), *t)));
        }
    }
    for (persona, kind, pool) in story::all_lines() {
        assert!(pool.len() >= 3, "{persona:?} {kind:?}");
        templates.extend(pool.iter().map(|t| (persona, format!("{kind:?}"), *t)));
    }
    for persona in CoachPersona::ALL {
        for key in crate::lines::KEYS {
            let pool = crate::lines::pool(persona, key);
            assert!(pool.len() >= 3, "{persona:?} {key}");
            templates.extend(pool.iter().map(|t| (persona, key.to_string(), *t)));
        }
    }
    for (mover, other) in people {
        let neutral = !mover.is_you && !other.is_you;
        let slots = Slots {
            piece: "knight",
            sq: "f6".to_string(),
            sq2: "d8".to_string(),
            san: Some(("Nf3".to_string(), "g1f3".to_string())),
            san2: Some(("Qxb2".to_string(), "d4b2".to_string())),
            eval: "+1.4".to_string(),
            n: 5,
            n2: 9,
            pv: "Qxf7+ Kh8".to_string(),
            opening: "Sicilian Defense".to_string(),
            count: crate::prose::word("second"),
            phrase: crate::prose::word("allowed a fork"),
            leader: crate::prose::word("White was better for most of the game"),
            ending: crate::prose::word("Black won"),
            mover,
            other,
        };
        for (persona, key, template) in &templates {
            let at = format!("{persona:?} {key}: {template}");
            let text = plain(&render(template, &slots).unwrap_or_else(|| panic!("{at}")));
            assert!(
                !template.contains('!') || *persona == CoachPersona::Tactician,
                "{at}"
            );
            for bad in BAD_GRAMMAR {
                assert!(!text.contains(bad), "{bad}: {text}");
            }
            let lower = text.to_lowercase();
            // Nothing in the stored analysis says these, so no fixed phrase may either.
            for claim in [
                "nothing drops",
                "nothing falls",
                "no single",
                "harmless",
                "exposed",
                "without protection",
                "no support",
                "sharper",
                "livelier",
                "quieter",
            ] {
                assert!(!lower.contains(claim), "unsupported claim: {text}");
            }
            for word in lower.split(|c: char| !c.is_ascii_alphabetic()) {
                assert!(
                    ![
                        "stupid",
                        "dumb",
                        "idiot",
                        "terrible",
                        "awful",
                        "pathetic",
                        "lazy",
                        "careless",
                        "embarrassing",
                        "ridiculous",
                        "clueless",
                        "patzer",
                    ]
                    .contains(&word),
                    "unkind: {text}"
                );
                if neutral && key != "summary" {
                    assert!(!["you", "your", "yours"].contains(&word), "{text}");
                }
            }
            let mut rest = *template;
            while let Some(position) = rest.find("{piece}") {
                let before = &rest[..position];
                assert!(
                    before.ends_with("the ") || before.ends_with("The ") || before.ends_with("a "),
                    "missing article, {at}"
                );
                rest = &rest[position + "{piece}".len()..];
            }
        }
    }
}

#[test]
fn the_same_game_reads_differently_under_each_personality() {
    let (game, analysis) = eventful();
    let read: Vec<Vec<String>> = CoachPersona::ALL
        .into_iter()
        .map(|p| {
            why_and_aside(&coach_notes_with_voice(
                &game,
                &analysis,
                voice(p, CoachDetail::Normal),
            ))
        })
        .collect();
    let summaries: Vec<String> = CoachPersona::ALL
        .into_iter()
        .map(|p| {
            plain(&game_summary_line_with_voice(
                &game,
                &analysis,
                voice(p, CoachDetail::Normal),
            ))
        })
        .collect();
    for a in 0..read.len() {
        for b in a + 1..read.len() {
            let different = read[a].iter().zip(&read[b]).filter(|(x, y)| x != y).count();
            assert!(
                different * 2 > read[a].len(),
                "{:?} and {:?} differ on only {different} of {} moves",
                CoachPersona::ALL[a],
                CoachPersona::ALL[b],
                read[a].len()
            );
            assert_ne!(summaries[a], summaries[b]);
        }
    }
}

#[test]
fn every_voice_names_the_same_better_move_and_keeps_the_grade() {
    let (game, analysis) = eventful();
    let facts = |v: CoachVoice| -> Vec<_> {
        coach_notes_with_voice(&game, &analysis, v)
            .into_iter()
            .map(|n| (n.class, n.better.first().cloned(), n.buttons, n.arrows))
            .collect()
    };
    // The idea a personality leads with brings its own orange arrows and its button, which starts
    // with the move played. What the move allowed and what was better look the same for everyone.
    let shared = |v: CoachVoice| -> Vec<_> {
        facts(v)
            .into_iter()
            .zip(&analysis.plies)
            .map(|((class, better, mut buttons, mut arrows), ply)| {
                buttons.retain(|b| {
                    b.action != crate::VisualAction::ShowIdea || b.line.first() != Some(&ply.uci)
                });
                arrows.retain(|a| a.color != crate::ArrowColor::Orange);
                (class, better, buttons, arrows)
            })
            .collect()
    };
    let expected = shared(CoachVoice::default());
    for v in voices() {
        assert_eq!(shared(v), expected, "{v:?}");
        let normal = voice(v.persona, CoachDetail::Normal);
        assert_eq!(facts(v), facts(normal), "{v:?}");
    }
}

#[test]
fn length_changes_how_much_is_said() {
    for (game, analysis) in games().into_iter().take(2) {
        for persona in CoachPersona::ALL {
            let length = |detail| -> usize {
                why_and_aside(&coach_notes_with_voice(
                    &game,
                    &analysis,
                    voice(persona, detail),
                ))
                .iter()
                .map(String::len)
                .sum()
            };
            let (brief, normal, detailed) = (
                length(CoachDetail::Brief),
                length(CoachDetail::Normal),
                length(CoachDetail::Detailed),
            );
            assert!(brief < normal && normal < detailed, "{persona:?}");
        }
    }
}

#[test]
fn the_coach_refers_back_to_earlier_moves() {
    let (game, analysis) = eventful();
    for persona in CoachPersona::ALL {
        let notes = coach_notes_with_voice(&game, &analysis, voice(persona, CoachDetail::Normal));
        // Black was losing after 3...Bg4 and is back after White's 6.Bc4.
        let comeback = plain(&notes[10].aside);
        let summary = plain(&game_summary_line_with_voice(
            &game,
            &analysis,
            voice(persona, CoachDetail::Detailed),
        ));
        assert!(
            comeback.contains("Bg4 on move 3") || comeback.contains("turn"),
            "{persona:?}: {comeback}"
        );
        assert!(summary.contains("Bg4 on move 3"), "{persona:?}: {summary}");
    }
}

#[test]
fn a_repeated_error_names_the_first_one() {
    let game = testkit::opera_game();
    let analysis = testkit::analysis_for(
        &game,
        &[
            Script::new(6, MoveClass::Mistake, 0.50, 0.40).cause(BlunderCause::AllowedFork),
            Script::new(12, MoveClass::Mistake, 0.40, 0.30).cause(BlunderCause::AllowedFork),
            Script::new(18, MoveClass::Mistake, 0.30, 0.26).cause(BlunderCause::PinOrSkewer),
        ],
    );
    for persona in CoachPersona::ALL {
        let notes = coach_notes_with_voice(&game, &analysis, voice(persona, CoachDetail::Normal));
        let text = plain(&notes[11].aside);
        assert!(
            text.contains("Bg4") && text.contains("move 3") && text.contains("allowed a fork"),
            "{persona:?}: {text}"
        );
        assert!(!plain(&notes[5].aside).contains("allowed a fork"));
        assert!(!plain(&notes[17].aside).contains("Bg4"));
    }
}

#[test]
fn replies_fit_the_move_and_come_in_twos_or_threes() {
    for (game, analysis) in games() {
        for v in voices() {
            let notes = coach_notes_with_voice(&game, &analysis, v);
            for note in &notes {
                assert!(matches!(note.replies.len(), 0 | 2 | 3));
                for reply in &note.replies {
                    let answer = plain(&reply.answer);
                    assert!(answer.ends_with(['.', '!']), "{answer}");
                    assert_ne!(answer, plain(&note.why));
                }
            }
        }
    }
    let (game, analysis) = eventful();
    let notes = coach_notes_with_voice(&game, &analysis, CoachVoice::default());
    let asked: Vec<CoachQuestion> = notes[17].replies.iter().map(|r| r.question).collect();
    assert_eq!(
        asked,
        [
            CoachQuestion::Why,
            CoachQuestion::LookFor,
            CoachQuestion::Plan
        ]
    );
    let plan = plain(&notes[17].replies[2].answer);
    assert!(
        plan.contains("h6") && plan.contains("Bxf6 Qxf6"),
        "the plan is the stored line: {plan}"
    );
}

#[test]
fn a_note_stored_without_the_new_fields_still_reads() {
    let (game, analysis) = eventful();
    let note = coach_notes_with_voice(&game, &analysis, CoachVoice::default()).remove(17);
    let mut json = serde_json::to_value(&note).unwrap();
    let object = json.as_object_mut().unwrap();
    object.remove("aside");
    object.remove("replies");
    let old: CoachNote = serde_json::from_value(json).unwrap();
    assert!(old.aside.is_empty() && old.replies.is_empty());
    assert_eq!(old.why, note.why);
}

/// Prints one game under every personality, so the copy can be read in the test output.
#[test]
fn the_eventful_game_reads_like_five_coaches() {
    let (game, analysis) = eventful();
    for persona in CoachPersona::ALL {
        let v = voice(persona, CoachDetail::Normal);
        println!(
            "== {}\nsummary: {}",
            persona.name(),
            plain(&game_summary_line_with_voice(&game, &analysis, v))
        );
        for note in coach_notes_with_voice(&game, &analysis, v) {
            println!(
                "{:>2} {} [{}]\n   why:    {}\n   better: {}\n   time:   {}\n   aside:  {}",
                note.ply,
                analysis.plies[usize::from(note.ply) - 1].san,
                note.class.id(),
                plain(&note.why),
                plain(&note.better),
                plain(&note.time),
                plain(&note.aside)
            );
            for reply in &note.replies {
                println!("   {:?}: {}", reply.question, plain(&reply.answer));
            }
        }
    }
}
