//! The conversations: every question under every personality, on real games.

use std::collections::HashSet;

use openply_core::{Game, GameAnalysis, GameEvals, MoveClass, PositionEval};
use shakmaty::Position;

use crate::copy::tests::BAD_GRAMMAR;
use crate::testkit::{self, Script, plain};
use crate::voice_tests;
use crate::{
    CoachAddressing, CoachDetail, CoachNote, CoachPersona, CoachQuestion, CoachReply, CoachVoice,
    coach_notes_with_evals, game_talk_with_voice,
};

fn show(replies: &[CoachReply], depth: usize, out: &mut String) {
    for reply in replies {
        let about = reply
            .about
            .as_ref()
            .map(|a| format!(" [{} @{}]", a.san, a.ply))
            .unwrap_or_default();
        out.push_str(&format!(
            "{}{:?}{about}: {}\n",
            "    ".repeat(depth),
            reply.question,
            plain(&reply.answer)
        ));
        show(&reply.next, depth + 1, out);
    }
}

/// Prints whole conversations, so the copy can be read in the test output.
#[test]
fn conversations_read_like_conversations() {
    for number in 1..=3 {
        let (game, analysis, evals) = testkit::preview_game(number);
        for persona in CoachPersona::ALL {
            let voice = CoachVoice {
                persona,
                detail: CoachDetail::Normal,
                ..CoachVoice::default()
            };
            let mut out = format!("== game {number} {}\n", persona.name());
            show(&game_talk_with_voice(&game, &analysis, voice), 1, &mut out);
            for note in coach_notes_with_evals(&game, &analysis, Some(&evals), voice) {
                out.push_str(&format!(
                    "{} {} [{}] {} | {} | {}\n",
                    note.ply,
                    analysis.plies[usize::from(note.ply) - 1].san,
                    note.class.id(),
                    plain(&note.why),
                    plain(&note.better),
                    plain(&note.aside)
                ));
                show(&note.replies, 1, &mut out);
            }
            println!("{out}");
        }
    }
}

/// A balanced game once opened its summary in lower case.
#[test]
fn every_summary_starts_with_a_capital() {
    for number in 1..=3 {
        let (game, analysis, _) = testkit::preview_game(number);
        for persona in CoachPersona::ALL {
            let voice = CoachVoice {
                persona,
                ..CoachVoice::default()
            };
            let line = plain(&crate::game_summary_line_with_voice(
                &game, &analysis, voice,
            ));
            assert!(line.starts_with(char::is_uppercase), "{line}");
        }
    }
}

/// 24.Rxd4 and what followed on the board.
const ROOK_LINE: &[&str] = &["d1d4", "c5d4", "e1e7", "a7b6", "f4d4", "b6a5", "b2b4"];

/// Kasparov against Topalov, Wijk aan Zee 1999: 44 moves, graded like a club game, with a slip of
/// some size every few moves.
fn long_game() -> (Game, GameAnalysis) {
    const MOVES: &str = "e4 d6 d4 Nf6 Nc3 g6 Be3 Bg7 Qd2 c6 f3 b5 Nge2 Nbd7 Bh6 Bxh6 Qxh6 Bb7 a3 e5 \
        O-O-O Qe7 Kb1 a6 Nc1 O-O-O Nb3 exd4 Rxd4 c5 Rd1 Nb6 g3 Kb8 Na5 Ba8 Bh3 d5 Qf4+ Ka7 Rhe1 \
        d4 Nd5 Nbxd5 exd5 Qd6 Rxd4 cxd4 Re7+ Kb6 Qxd4+ Kxa5 b4+ Ka4 Qc3 Qxd5 Ra7 Bb7 Rxb7 Qc4 \
        Qxf6 Kxa3 Qxa6+ Kxb4 c3+ Kxc3 Qa1+ Kd2 Qb2+ Kd1 Bf1 Rd2 Rd7 Rxd7 Bxc4 bxc4 Qxh8 Rd3 Qa8 \
        c3 Qa4+ Ke1 f4 f5 Kc1 Rd2 Qa7";
    let sans: Vec<&str> = MOVES.split_whitespace().collect();
    let mut game = testkit::game_from_san("chesscom:long", &sans);
    // Five minutes each, spent evenly: both clocks run low about ten moves from the end.
    game.time_control.initial_ms = 300_000;
    for (index, record) in game.moves.iter_mut().enumerate() {
        record.think_ms = Some(8_000);
        record.clock_ms = Some(
            300_000_u64
                .saturating_sub(8_000 * (index as u64 / 2 + 1))
                .max(4_000),
        );
    }
    let slips = [
        (13, MoveClass::Inaccuracy, 0.55, 0.49),
        (18, MoveClass::Inaccuracy, 0.51, 0.45),
        (23, MoveClass::Mistake, 0.55, 0.43),
        (28, MoveClass::Mistake, 0.57, 0.44),
        (33, MoveClass::Inaccuracy, 0.56, 0.50),
        (38, MoveClass::Mistake, 0.50, 0.38),
        (44, MoveClass::Inaccuracy, 0.38, 0.32),
        (48, MoveClass::Blunder, 0.32, 0.12),
        (55, MoveClass::Miss, 0.88, 0.72),
        (62, MoveClass::Mistake, 0.28, 0.16),
        (68, MoveClass::Inaccuracy, 0.16, 0.10),
        (75, MoveClass::Inaccuracy, 0.90, 0.84),
        (80, MoveClass::Blunder, 0.16, 0.03),
    ];
    let mut scripts: Vec<Script> = slips
        .into_iter()
        .map(|(ply, class, before, after)| Script::new(ply, class, before, after))
        .collect();
    scripts.push(Script::new(47, MoveClass::Brilliant, 0.66, 0.68).best("d1d4", ROOK_LINE));
    scripts.push(Script::new(71, MoveClass::Great, 0.90, 0.90));
    for ply in (9..=87).filter(|ply| ply % 7 == 0) {
        if !scripts.iter().any(|s| s.ply == ply) {
            scripts.push(Script::new(ply, MoveClass::Excellent, f64::NAN, f64::NAN));
        }
    }
    // An excellent move keeps the score it finds.
    let mut white = 0.5;
    scripts.sort_by_key(|s| s.ply);
    for script in &mut scripts {
        let own = |white: f64| {
            if script.ply % 2 == 1 {
                white
            } else {
                1.0 - white
            }
        };
        if script.ep_after.is_nan() {
            (script.ep_before, script.ep_after) = (own(white), own(white));
        }
        white = own(script.ep_after);
    }
    let mut analysis = testkit::analysis_for(&game, &scripts);
    // The engine preferred some other legal move at every slip.
    for (index, ply) in analysis.plies.iter_mut().enumerate() {
        if ply.class.retry_eligible() {
            let before = crate::motifs::parse_position(&game.moves[index - 1].fen_after).unwrap();
            ply.best_uci = before
                .legal_moves()
                .into_iter()
                .map(crate::helpers::uci_of)
                .find(|uci| *uci != ply.uci);
            ply.best_pv = ply.best_uci.iter().cloned().collect();
        }
    }
    (game, analysis)
}

/// Every sentence the coach has ready that names nothing on the board. These are the ones a reader
/// would recognise when they come back.
fn set_phrases(persona: CoachPersona) -> HashSet<String> {
    let personal = crate::persona::KEYS
        .iter()
        .filter_map(|key| crate::persona::pool(persona, key));
    let answers = crate::lines::KEYS
        .iter()
        .map(|key| crate::lines::pool(persona, key));
    let story = crate::story::all_lines()
        .into_iter()
        .map(|(_, _, pool)| pool);
    let stakes = crate::copy::STAKES_POOLS.iter().map(|(_, pool)| *pool);
    let shared = crate::copy::POOLS.iter().copied();
    personal
        .chain(answers)
        .chain(story)
        .chain(stakes)
        .chain(shared)
        .flatten()
        // "Checkmate." states a fact, and an answer about a mating line has to be able to say it.
        .filter(|line| !line.contains('{') && **line != "checkmate.")
        .map(|line| line.to_lowercase())
        .collect()
}

#[test]
fn a_forty_move_game_does_not_repeat_itself() {
    let mut report = String::new();
    let mut games: Vec<(Game, GameAnalysis, Option<GameEvals>)> = (1..=3)
        .map(testkit::preview_game)
        .map(|(game, analysis, evals)| (game, analysis, Some(evals)))
        .collect();
    let (game, analysis) = long_game();
    games.push((game, analysis, None));
    for (game, analysis, evals) in &games {
        for persona in CoachPersona::ALL {
            let voice = CoachVoice {
                persona,
                ..CoachVoice::default()
            };
            let phrases = set_phrases(persona);
            let mut text = String::new();
            for note in coach_notes_with_evals(game, analysis, evals.as_ref(), voice) {
                for part in [&note.why, &note.better, &note.aside] {
                    text.push_str(&plain(part).to_lowercase());
                    text.push('\n');
                }
                testkit::walk(&note.replies, &mut |reply, _| {
                    text.push_str(&plain(&reply.answer).to_lowercase());
                    text.push('\n');
                });
            }
            for phrase in phrases {
                let times = text
                    .match_indices(phrase.as_str())
                    .filter(|(at, _)| !text[..*at].ends_with(char::is_alphabetic))
                    .count();
                if times > 1 {
                    report.push_str(&format!(
                        "{} {persona:?}: {times} times: {phrase}\n",
                        game.id.as_str()
                    ));
                }
            }
        }
    }
    assert!(report.is_empty(), "\n{report}");
}

/// Every conversation of every test game: the ones about a move with their note, then the talk.
fn conversations(voice: CoachVoice) -> Vec<(String, Option<CoachNote>, Vec<CoachReply>)> {
    let mut games: Vec<(Game, GameAnalysis, Option<GameEvals>)> = voice_tests::games()
        .into_iter()
        .chain([long_game()])
        .map(|(game, analysis)| (game, analysis, None))
        .collect();
    games.extend((1..=3).map(|number| {
        let (game, analysis, evals) = testkit::preview_game(number);
        (game, analysis, Some(evals))
    }));
    let mut all = Vec::new();
    for (game, analysis, evals) in &games {
        let at = |what: String| format!("{} {voice:?} {what}", game.id.as_str());
        for note in coach_notes_with_evals(game, analysis, evals.as_ref(), voice) {
            let replies = note.replies.clone();
            all.push((at(format!("ply {}", note.ply)), Some(note), replies));
        }
        all.push((
            at("talk".to_string()),
            None,
            game_talk_with_voice(game, analysis, voice),
        ));
    }
    all
}

fn sentences(text: &str) -> Vec<String> {
    text.split_inclusive(['.', '!', '?'])
        .map(|sentence| sentence.trim().to_lowercase())
        .filter(|sentence| sentence.len() > 12)
        .collect()
}

/// The shape both sides of the contract rely on.
#[test]
fn a_conversation_offers_up_to_three_questions_at_a_time_and_goes_three_deep() {
    for persona in CoachPersona::ALL {
        let voice = CoachVoice {
            persona,
            ..CoachVoice::default()
        };
        let mut deepest = 0;
        for (at, _, replies) in conversations(voice) {
            assert!(matches!(replies.len(), 0 | 2 | 3), "{at}");
            let mut asked = Vec::new();
            testkit::walk(&replies, &mut |reply, depth| {
                deepest = deepest.max(depth);
                assert!(depth <= 3 && reply.next.len() <= 3, "{at}");
                let key = (reply.question, reply.about.clone());
                assert!(!asked.contains(&key), "{at} asks {key:?} twice");
                asked.push(key);
                if matches!(
                    reply.question,
                    CoachQuestion::WhatIf | CoachQuestion::WhatHappened
                ) {
                    assert!(reply.about.is_some(), "{at} {:?}", reply.question);
                }
            });
        }
        assert_eq!(deepest, 3, "{persona:?}");
    }
}

#[test]
fn every_question_has_a_readable_answer_under_every_voice() {
    let mut asked: HashSet<(CoachPersona, CoachQuestion)> = HashSet::new();
    for voice in voice_tests::voices() {
        for (at, note, replies) in conversations(voice) {
            let good = note.as_ref().is_some_and(|note| note.class.is_positive());
            testkit::walk(&replies, &mut |reply, _| {
                asked.insert((voice.persona, reply.question));
                let text = plain(&reply.answer);
                let at = format!("{at} {:?}: {text}", reply.question);
                assert!(text.ends_with(['.', '!', '?']), "unfinished, {at}");
                assert!(!text.contains(['{', '}']), "unrendered, {at}");
                assert!(
                    !text.contains("  ") && !text.contains("..") && !text.contains(" ."),
                    "{at}"
                );
                assert!(!text.starts_with(char::is_whitespace), "{at}");
                if voice.persona != CoachPersona::Tactician {
                    assert!(!text.contains('!'), "exclamation mark, {at}");
                }
                for bad in BAD_GRAMMAR {
                    assert!(!text.contains(bad), "{bad}, {at}");
                }
                for by in ["by you ", "by you.", "by your opponent"] {
                    assert!(!text.contains(by), "{by}, {at}");
                }
                let words: Vec<String> = text
                    .to_lowercase()
                    .split(|c: char| !c.is_ascii_alphabetic())
                    .map(str::to_string)
                    .collect();
                let has = |list: &[&str]| words.iter().any(|w| list.contains(&w.as_str()));
                if voice.addressing != CoachAddressing::You {
                    assert!(!has(&["you", "your", "yours", "opponent"]), "{at}");
                }
                if good {
                    assert!(
                        !has(&["hanging", "blunder", "lost", "punish", "mistake", "slip"]),
                        "{at}"
                    );
                }
            });
        }
    }
    use CoachQuestion::*;
    for persona in CoachPersona::ALL {
        for question in [
            Why,
            LookFor,
            Plan,
            WhatIf,
            Threat,
            BestReply,
            Answered,
            NextTime,
            SeenBefore,
            WhatWorked,
            Alternatives,
            WhatNext,
            TurningPoint,
            WentWell,
            WorkOn,
            Replay,
            WhatHappened,
            WhereElse,
            Clock,
            Comeback,
            Streak,
            Opening,
        ] {
            assert!(
                asked.contains(&(persona, question)),
                "no test game lets {persona:?} ask {question:?}"
            );
        }
    }
}

#[test]
fn no_answer_repeats_the_note_or_another_answer() {
    let mut report = String::new();
    for persona in CoachPersona::ALL {
        for detail in voice_tests::DETAILS {
            let voice = CoachVoice {
                persona,
                detail,
                ..CoachVoice::default()
            };
            for (at, note, replies) in conversations(voice) {
                let mut heard: Vec<String> = Vec::new();
                if let Some(note) = &note {
                    for part in [&note.why, &note.better, &note.time, &note.aside] {
                        heard.extend(sentences(&plain(part)));
                    }
                }
                testkit::walk(&replies, &mut |reply, _| {
                    for sentence in sentences(&plain(&reply.answer)) {
                        if heard.contains(&sentence) {
                            report.push_str(&format!("{at} {:?}: {sentence}\n", reply.question));
                        }
                        heard.push(sentence);
                    }
                });
            }
        }
    }
    assert!(report.is_empty(), "\n{report}");
}

/// Every move an answer names can be drawn, and every jump leads to the move it names.
#[test]
fn an_answer_names_real_moves() {
    for number in 1..=3 {
        let (game, analysis, evals) = testkit::preview_game(number);
        let fens: Vec<&str> = std::iter::once(game.initial_fen.as_str())
            .chain(game.moves.iter().map(|m| m.fen_after.as_str()))
            .collect();
        for persona in CoachPersona::ALL {
            let voice = CoachVoice {
                persona,
                ..CoachVoice::default()
            };
            let talk = game_talk_with_voice(&game, &analysis, voice);
            assert!(talk.len() >= 2);
            let notes = coach_notes_with_evals(&game, &analysis, Some(&evals), voice);
            for replies in notes.iter().map(|note| &note.replies).chain([&talk]) {
                testkit::walk(replies, &mut |reply, _| {
                    let Some(about) = &reply.about else { return };
                    let at = usize::from(about.ply) - 1;
                    let before = crate::motifs::parse_position(fens[at]).unwrap();
                    let (san, _) = crate::helpers::san_of(&before, &about.uci).unwrap();
                    assert_eq!(san, about.san, "{:?}", reply.question);
                    if reply.question != CoachQuestion::WhatIf {
                        assert_eq!(game.moves[at].uci, about.uci, "{:?}", reply.question);
                    }
                });
            }
        }
    }
}

#[test]
fn the_personalities_lead_the_conversation_differently() {
    let (game, analysis, evals) = testkit::preview_game(3);
    let mut openers = HashSet::new();
    let mut talks = HashSet::new();
    for persona in CoachPersona::ALL {
        let voice = CoachVoice {
            persona,
            ..CoachVoice::default()
        };
        let questions = |replies: &[CoachReply]| -> Vec<(usize, CoachQuestion)> {
            let mut all = Vec::new();
            testkit::walk(replies, &mut |reply, depth| {
                all.push((depth, reply.question))
            });
            all
        };
        let notes = coach_notes_with_evals(&game, &analysis, Some(&evals), voice);
        openers.insert(
            notes
                .iter()
                .map(|note| questions(&note.replies))
                .collect::<Vec<_>>(),
        );
        talks.insert(questions(&game_talk_with_voice(&game, &analysis, voice)));
    }
    assert_eq!(openers.len(), CoachPersona::ALL.len());
    assert_eq!(talks.len(), CoachPersona::ALL.len());
}

#[test]
fn the_evaluations_only_add_answers() {
    let (game, analysis, evals) = testkit::preview_game(3);
    let voice = CoachVoice::default();
    let with = coach_notes_with_evals(&game, &analysis, Some(&evals), voice);
    let without = crate::coach_notes_with_voice(&game, &analysis, voice);
    let strip = |notes: Vec<CoachNote>| -> Vec<CoachNote> {
        notes
            .into_iter()
            .map(|note| CoachNote {
                replies: Vec::new(),
                ..note
            })
            .collect()
    };
    assert_eq!(strip(with), strip(without));
}

#[test]
fn a_reply_stored_without_the_new_fields_still_reads() {
    let old: CoachReply = serde_json::from_str(r#"{"question":"why","answer":[]}"#).unwrap();
    assert!(old.about.is_none() && old.next.is_empty());
    assert_eq!(
        serde_json::to_string(&old).unwrap(),
        r#"{"question":"why","answer":[]}"#
    );
}

/// "As played" has one verdict per conversation, also when an alternative scores about the same but
/// lands on the other side of a word like "worse".
#[test]
fn close_alternatives_share_the_verdict_on_the_move_played() {
    let mut seen = 0;
    for number in 1..=3 {
        let (game, analysis, evals) = testkit::preview_game(number);
        for persona in CoachPersona::ALL {
            let voice = CoachVoice {
                persona,
                ..CoachVoice::default()
            };
            for note in coach_notes_with_evals(&game, &analysis, Some(&evals), voice) {
                let ply = &analysis.plies[usize::from(note.ply) - 1];
                testkit::walk(&note.replies, &mut |reply, _| {
                    let text = plain(&reply.answer);
                    if [
                        "about the same as",
                        "changes little",
                        "hardly any difference",
                    ]
                    .iter()
                    .any(|s| text.contains(s))
                    {
                        seen += 1;
                        let people =
                            crate::actor::Perspective::for_game(&game, CoachAddressing::You);
                        let mover = people.of_core(ply.color);
                        let other = people.of_core(ply.color.other());
                        let verdict =
                            crate::explain::outcome(mover, other, ply.score_after, ply.ep_after);
                        assert!(
                            text.contains(&plain(&verdict)),
                            "{number} {persona:?}: {text}"
                        );
                    }
                });
            }
        }
    }
    assert!(seen > 0);
}

/// A Brilliant move with its engine lines stored is as much worth talking about as a mistake.
#[test]
fn a_brilliant_move_starts_a_conversation_under_every_personality() {
    let (game, analysis) = long_game();
    let line = |score: i32, pv: &[&str]| openply_core::Line {
        uci: pv[0].to_string(),
        score: openply_core::Score::Cp(score),
        pv: pv.iter().map(|uci| uci.to_string()).collect(),
        depth: 16,
        nodes: None,
    };
    let (_, _, mut evals) = testkit::preview_game(1);
    let empty = PositionEval {
        lines: Vec::new(),
        ..evals.positions[0].clone()
    };
    evals.positions = vec![empty; game.moves.len() + 1];
    evals.positions[46].fen = game.moves[45].fen_after.clone();
    evals.positions[46].lines = vec![
        line(200, ROOK_LINE),
        line(20, &["a5c6", "a8c6", "d5c6", "d6c6"]),
    ];
    for persona in CoachPersona::ALL {
        let voice = CoachVoice {
            persona,
            ..CoachVoice::default()
        };
        let notes = coach_notes_with_evals(&game, &analysis, Some(&evals), voice);
        let note = notes.iter().find(|note| note.ply == 47).unwrap();
        let mut out = format!(
            "== {}: {} {}\n",
            persona.name(),
            plain(&note.why),
            plain(&note.aside)
        );
        show(&note.replies, 1, &mut out);
        println!("{out}");
        let mut asked = Vec::new();
        testkit::walk(&note.replies, &mut |reply, _| {
            asked.push(reply.question);
            // The line after the move expects another reply than the one before it, and has the say.
            if reply.question == CoachQuestion::Plan {
                let text = plain(&reply.answer);
                assert!(
                    text.contains("b4") && !text.contains(" cxd4 Re7+"),
                    "{text}"
                );
            }
        });
        for question in [
            CoachQuestion::Plan,
            CoachQuestion::LookFor,
            CoachQuestion::Alternatives,
        ] {
            assert!(asked.contains(&question), "{persona:?} {question:?}");
        }
    }
}

#[test]
fn the_clock_answer_counts_only_moves_after_the_clock_ran_low() {
    let sans = ["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Ba4", "Nf6"];
    for persona in CoachPersona::ALL {
        for (later, told) in [(false, None), (true, Some("1 "))] {
            let mut game = testkit::game_from_san("pgn:clock-low", &sans);
            game.time_control.initial_ms = 300_000;
            let mut scripts = vec![
                Script::new(1, MoveClass::Good, 0.55, 0.54).clock(10_000, 290_000),
                Script::new(3, MoveClass::Mistake, 0.54, 0.40).clock(265_000, 25_000),
                Script::new(5, MoveClass::Good, 0.40, 0.39).clock(2_000, 23_000),
            ];
            if later {
                scripts.push(Script::new(7, MoveClass::Mistake, 0.40, 0.25).clock(2_000, 21_000));
            }
            testkit::apply_clocks(&mut game, &scripts);
            let analysis = testkit::analysis_for(&game, &scripts);
            let voice = CoachVoice {
                persona,
                ..CoachVoice::default()
            };
            let mut answers = Vec::new();
            testkit::walk(
                &game_talk_with_voice(&game, &analysis, voice),
                &mut |reply, _| {
                    answers.push(plain(&reply.answer));
                },
            );
            let all = answers.join("\n");
            let clock = answers
                .iter()
                .find(|a| a.contains("half a minute"))
                .unwrap_or_else(|| panic!("{persona:?}: no clock answer in {all}"));
            let counted = [
                "came after that.",
                "came with the clock",
                "After that point came",
            ]
            .iter()
            .any(|part| clock.contains(part))
                && clock.contains(char::is_numeric)
                && !clock.contains("no costly move came after it");
            match told {
                Some(count) => assert!(counted && clock.contains(count), "{clock}"),
                None => {
                    assert!(
                        clock.contains("costly") || clock.contains("cost something"),
                        "{clock}"
                    );
                    assert!(
                        !clock.contains("1 of the") && !clock.contains("came 1"),
                        "{clock}"
                    );
                    assert!(!clock.contains("nothing costly"), "{clock}");
                }
            }
        }
    }
}

#[test]
fn a_promoted_piece_that_is_taken_is_not_called_a_pawn() {
    let fen = "q5k1/4P3/8/8/8/8/8/3Q2K1 w - - 0 1";
    let game = testkit::game_from_fen_san("pgn:promotion", fen, &["e8=Q+", "Qxe8"]);
    let scripts = [
        Script::new(1, MoveClass::Mistake, 0.6, 0.4).best("d1d8", &["d1d8"]),
        Script::new(2, MoveClass::Best, 0.6, 0.6).best("a8e8", &["a8e8"]),
    ];
    let analysis = testkit::analysis_for(&game, &scripts);
    for persona in CoachPersona::ALL {
        let voice = CoachVoice {
            persona,
            ..CoachVoice::default()
        };
        let why = plain(&coach_notes_with_evals(&game, &analysis, None, voice)[0].why);
        assert!(
            !why.contains("pawn on e8") && !why.contains("pawn goes to e8"),
            "{why}"
        );
        assert!(why.contains("queen"), "{why}");
    }
}
