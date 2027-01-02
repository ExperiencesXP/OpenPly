//! The talk about one position, over every position of the real games in `spec/`. Each claim is
//! checked against the search it came from or against the board, by other means than the code uses.

use openply_analysis::winprob::expected_points;
use openply_core::{GameEvals, Line, PositionEval, Score};
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{Chess, Position};

use crate::copy::tests::BAD_GRAMMAR;
use crate::testkit::plain;
use crate::{
    CoachAddressing, CoachDetail, CoachPersona, CoachVoice, PositionQuestion, PositionReply, Span,
    TriedMove, motifs, position_talk,
};

/// The stored searches of eight real games: Stockfish 17 and 19.
fn games() -> Vec<GameEvals> {
    let read = |json: &str| serde_json::from_str::<serde_json::Value>(json).unwrap();
    let mut all = vec![
        read(include_str!("../../../spec/parity/kjsdiweh/evals.json")),
        read(include_str!("../../../spec/grading/short-game.json"))["evals"].take(),
    ];
    for file in [
        include_str!("../../../spec/grading/real-brilliant-cases.json"),
        include_str!("../../../spec/grading/chesscom-reference-games.json"),
        include_str!("../../../spec/grading/real-near-best.json"),
        include_str!("../../../spec/grading/real-mate-cases.json"),
    ] {
        for case in read(file)["cases"].as_array_mut().unwrap() {
            all.push(case["evals"].take());
        }
    }
    all.into_iter()
        .map(|value| serde_json::from_value(value).unwrap())
        .collect()
}

fn voices() -> Vec<CoachVoice> {
    let mut all = Vec::new();
    for persona in CoachPersona::ALL {
        for detail in [
            CoachDetail::Brief,
            CoachDetail::Normal,
            CoachDetail::Detailed,
        ] {
            all.push(CoachVoice {
                addressing: CoachAddressing::You,
                persona,
                detail,
                ..CoachVoice::default()
            });
        }
    }
    all
}

/// The move that leads from one stored position to the next.
fn between(before: &PositionEval, after: &PositionEval) -> Option<String> {
    let (from, to) = (
        motifs::parse_position(&before.fen)?,
        motifs::parse_position(&after.fen)?,
    );
    from.legal_moves().into_iter().find_map(|mv| {
        let next = from.clone().play(mv).ok()?;
        (next.board() == to.board()).then(|| UciMove::from_standard(mv).to_string())
    })
}

/// Every position with the move that led to it, in one voice.
fn each(
    voice: CoachVoice,
    mut check: impl FnMut(&PositionEval, Option<TriedMove<'_>>, Vec<PositionReply>),
) {
    for game in games() {
        for (index, eval) in game.positions.iter().enumerate() {
            let before = index.checked_sub(1).map(|i| &game.positions[i]);
            let uci = before.and_then(|before| between(before, eval));
            let tried = before
                .zip(uci.as_deref())
                .map(|(before, uci)| TriedMove { before, uci });
            check(eval, tried, position_talk(eval, tried, voice));
        }
    }
}

fn answer(replies: &[PositionReply], question: PositionQuestion) -> Option<String> {
    replies
        .iter()
        .find(|r| r.question == question)
        .map(|r| plain(&r.answer))
}

fn material(pos: &Chess, side: shakmaty::Color) -> i32 {
    let worth = [1, 3, 3, 5, 9];
    pos.board()
        .iter()
        .map(|(_, piece)| {
            let value = worth.get(piece.role as usize - 1).copied().unwrap_or(0);
            if piece.color == side { value } else { -value }
        })
        .sum()
}

/// Prints the talk of a few positions, so the copy can be read in the test output.
#[test]
fn print_position_talks() {
    let voice = CoachVoice::default();
    let mut at = 0;
    each(voice, |eval, _, replies| {
        at += 1;
        if at % 9 == 0 {
            println!("{}", eval.fen);
            for reply in replies {
                let about = reply
                    .about
                    .map(|a| format!(" [{}]", a.san))
                    .unwrap_or_default();
                println!("  {:?}{about}: {}", reply.question, plain(&reply.answer));
            }
        }
    });
}

#[test]
fn every_answer_reads_well_in_every_voice() {
    for voice in voices() {
        each(voice, |eval, tried, replies| {
            assert_eq!(
                replies,
                position_talk(eval, tried, voice),
                "the same facts, the same words"
            );
            for reply in &replies {
                let text = plain(&reply.answer);
                let at = format!("{voice:?} {} {:?}: {text}", eval.fen, reply.question);
                assert!(text.ends_with(['.', '!']), "{at}");
                assert!(
                    text.starts_with(|c: char| c.is_uppercase() || c.is_ascii_alphabetic()),
                    "{at}"
                );
                for bad in BAD_GRAMMAR
                    .iter()
                    .copied()
                    .chain(["  ", "..", "{", "}", " .", "%"])
                {
                    assert!(!text.contains(bad), "{bad}, {at}");
                }
                let lower = text.to_lowercase();
                let words: Vec<_> = lower.split(|c: char| !c.is_ascii_alphabetic()).collect();
                for you in ["you", "your", "opponent"] {
                    assert!(!words.contains(&you), "nobody is you here, {at}");
                }
                assert!(!reply.basis.is_empty(), "{at}");
            }
            let mut asked: Vec<_> = replies.iter().map(|r| r.question).collect();
            asked.dedup();
            assert_eq!(asked.len(), replies.len());
        });
    }
}

/// Every move an answer names is legal in the position, in the one before, or along a line of
/// either search.
#[test]
fn every_named_move_comes_from_the_search_or_the_board() {
    each(CoachVoice::default(), |eval, tried, replies| {
        let mut known: Vec<(String, String)> = Vec::new();
        let searched = [Some(eval), tried.map(|t| t.before)];
        for search in searched.into_iter().flatten() {
            let pos = motifs::parse_position(&search.fen).unwrap();
            let mut boards = vec![pos.clone()];
            // A threat is a move of the side that is not to move.
            boards.extend(pos.clone().swap_turn().ok());
            for line in &search.lines {
                let mut at = pos.clone();
                for uci in &line.pv {
                    let Some(next) = motifs::play_uci(&at, uci) else {
                        break;
                    };
                    at = next;
                    boards.push(at.clone());
                }
            }
            if let Some(tried) = tried {
                boards.extend(motifs::play_uci(&pos, tried.uci));
            }
            for board in boards {
                for mv in board.legal_moves() {
                    known.push((
                        SanPlus::from_move(board.clone(), mv).to_string(),
                        UciMove::from_standard(mv).to_string(),
                    ));
                }
            }
        }
        for reply in &replies {
            for span in &reply.answer {
                if let Span::Move { san, uci } = span {
                    assert!(
                        known.iter().any(|(s, u)| s == san && u == uci),
                        "{san} {uci} in {}: {}",
                        eval.fen,
                        plain(&reply.answer)
                    );
                }
            }
        }
    });
}

/// The words for who is better, and the points of material behind them.
#[test]
fn the_verdict_matches_the_score() {
    let mut seen = [0; 4];
    each(CoachVoice::default(), |eval, _, replies| {
        let Some(best) = eval.best() else { return };
        let pos = motifs::parse_position(&eval.fen).unwrap();
        let Some(said) = answer(&replies, PositionQuestion::Standing) else {
            return;
        };
        let white = |score: Score| {
            if pos.turn().is_white() {
                score
            } else {
                score.negate()
            }
        };
        let expected = match white(best.score) {
            Score::Mate(n) => format!(
                "{} has a forced mate in {}",
                if n > 0 { "White" } else { "Black" },
                n.abs()
            ),
            score @ Score::Cp(_) => match expected_points(score) {
                ep if ep >= 0.75 => "White is winning".to_string(),
                ep if ep >= 0.60 => "White is better".to_string(),
                ep if ep > 0.40 => "the game is level".to_string(),
                ep if ep > 0.25 => "Black is better".to_string(),
                _ => "Black is winning".to_string(),
            },
        };
        assert!(said.contains(&expected), "{expected}: {said}");
        let end = best
            .pv
            .iter()
            .take(6)
            .try_fold(pos.clone(), |at, uci| motifs::play_uci(&at, uci));
        let lead = |at: &Chess, name: &str| {
            material(
                at,
                if name == "White" {
                    shakmaty::Color::White
                } else {
                    shakmaty::Color::Black
                },
            )
        };
        for name in ["White", "Black"] {
            for n in 1..40 {
                let points = format!("{n} point{} of material", if n == 1 { "" } else { "s" });
                if said.contains(&format!(
                    "At the end of the engine's line {name} is {points} ahead"
                )) {
                    seen[0] += 1;
                    assert_eq!(lead(end.as_ref().unwrap(), name), n, "{}: {said}", eval.fen);
                } else if said.contains(&format!("{name} is {points} ahead")) {
                    seen[1] += 1;
                    assert_eq!(lead(&pos, name), n, "{}: {said}", eval.fen);
                } else if said.contains(&format!("{name} is {points} behind")) {
                    seen[2] += 1;
                    assert_eq!(lead(&pos, name), -n, "{}: {said}", eval.fen);
                    assert!(
                        lead(end.as_ref().unwrap(), name) < 0,
                        "{}: {said}",
                        eval.fen
                    );
                }
            }
        }
        if said.contains("Material is level too") {
            assert_eq!(material(&pos, shakmaty::Color::White), 0);
        } else if said.contains("Material is level at the end") {
            seen[3] += 1;
            assert_eq!(material(end.as_ref().unwrap(), shakmaty::Color::White), 0);
        }
    });
    assert!(seen.iter().filter(|n| **n > 0).count() >= 3, "{seen:?}");
}

#[test]
fn a_threat_works_with_a_free_move_and_is_stopped_when_it_says_so() {
    let mut seen = [0; 3];
    each(CoachVoice::default(), |eval, _, replies| {
        let pos = motifs::parse_position(&eval.fen).unwrap();
        let Some(reply) = replies
            .iter()
            .find(|r| r.question == PositionQuestion::Danger)
        else {
            return;
        };
        let said = plain(&reply.answer);
        if pos.is_check() {
            seen[0] += 1;
            assert!(said.contains("check"), "{said}");
            return;
        }
        let (threat, stops) = reply.basis.split_once('|').unwrap();
        let free = pos.clone().swap_turn().unwrap();
        let mv = threat.parse::<UciMove>().unwrap().to_move(&free).unwrap();
        let won = |at: &Chess, mv| openply_analysis::see::capture_gain(at, mv);
        if said.contains("mate") {
            assert!(free.clone().play(mv).unwrap().is_checkmate(), "{said}");
        } else {
            assert!(won(&free, mv) >= 2, "{said}");
            assert!(said.contains(&mv.to().to_string()), "{said}");
        }
        if !stops.is_empty() {
            seen[1] += 1;
            assert_eq!(stops, eval.best().unwrap().uci);
            let after = motifs::play_uci(&pos, stops).unwrap();
            assert!(!after.is_check(), "a check only puts it off: {said}");
            assert!(
                !eval.best().unwrap().pv.iter().take(8).any(|m| m == threat),
                "{said}"
            );
            let again = threat.parse::<UciMove>().unwrap().to_move(&after).ok();
            assert!(
                again.is_none_or(|again| {
                    let mates = after.clone().play(again).unwrap().is_checkmate();
                    let same = again.capture() == mv.capture() && won(&after, again) >= 2;
                    !mates && !same || (mates && !said.contains("mate"))
                }),
                "{}: {said}",
                eval.fen
            );
        } else {
            seen[2] += 1;
        }
    });
    assert!(seen[0] > 0 && seen[1] > 0, "{seen:?}");
}

#[test]
fn the_best_move_and_the_line_are_the_engines() {
    each(CoachVoice::default(), |eval, _, replies| {
        let Some(best) = eval.best() else { return };
        for reply in &replies {
            let said = plain(&reply.answer);
            match reply.question {
                PositionQuestion::BestMove => {
                    let about = reply.about.as_ref().unwrap();
                    assert_eq!(about.uci, best.uci);
                    assert!(said.contains(&about.san));
                    let only_ranked = said.matches(['.', '!']).count() < 2;
                    assert!(!only_ranked, "says what the move does: {said}");
                    // What is said about the second move goes by the gap between the two.
                    let gap = eval
                        .lines
                        .get(1)
                        .map(|second| expected_points(best.score) - expected_points(second.score));
                    if reply.basis.contains("pos_close") {
                        assert!(gap.unwrap().abs() < 0.03, "{said}");
                    } else if reply.basis.contains("pos_gap") {
                        assert!(gap.unwrap() >= 0.10, "{said}");
                    }
                }
                PositionQuestion::Line => {
                    let mut at = motifs::parse_position(&eval.fen).unwrap();
                    let mut from = 0;
                    for uci in best.pv.iter().take(6) {
                        let mv = uci.parse::<UciMove>().unwrap().to_move(&at).unwrap();
                        let san = SanPlus::from_move(at.clone(), mv).to_string();
                        from += said[from..]
                            .find(&san)
                            .unwrap_or_else(|| panic!("{san}: {said}"));
                        at = at.play(mv).unwrap();
                    }
                }
                _ => {}
            }
        }
    });
}

#[test]
fn a_tried_move_is_judged_by_both_searches() {
    let mut seen = std::collections::BTreeMap::<String, u32>::new();
    each(CoachVoice::default(), |eval, tried, replies| {
        let Some(reply) = replies
            .iter()
            .find(|r| r.question == PositionQuestion::Tried)
        else {
            return;
        };
        let tried = tried.unwrap();
        let said = plain(&reply.answer);
        let key = reply.basis.split('|').next().unwrap().to_string();
        *seen.entry(key.clone()).or_default() += 1;
        assert_eq!(reply.about.as_ref().unwrap().uci, tried.uci);
        if key == "mate" {
            assert!(motifs::parse_position(&eval.fen).unwrap().is_checkmate());
            return;
        }
        let best = tried.before.best().unwrap();
        let after = eval
            .best()
            .map_or(0.5, |line| 1.0 - expected_points(line.score));
        let loss = expected_points(best.score) - after;
        match key.as_str() {
            "pos_tried_best" => assert_eq!(best.uci, tried.uci),
            "pos_tried_near" => assert!(loss < 0.05 && best.uci != tried.uci, "{said}"),
            _ => assert!(loss >= 0.05 && best.uci != tried.uci, "{said}"),
        }
    });
    for key in [
        "pos_tried_best",
        "pos_tried_near",
        "pos_tried_same",
        "pos_tried_change",
    ] {
        assert!(seen.contains_key(key), "{key}: {seen:?}");
    }
}

fn eval(fen: &str, depth: u16, lines: &[(&str, Score, &[&str])]) -> PositionEval {
    PositionEval {
        fen: fen.to_string(),
        depth,
        lines: lines
            .iter()
            .map(|(uci, score, pv)| Line {
                uci: uci.to_string(),
                score: *score,
                pv: pv.iter().map(|m| m.to_string()).collect(),
                depth,
                nodes: None,
            })
            .collect(),
        source: None,
        search_ms: None,
    }
}

const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
const AFTER_E4: &str = "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq - 0 1";

#[test]
fn nothing_is_said_about_a_search_that_has_not_settled() {
    let voice = CoachVoice::default();
    let e4: &[&str] = &["e2e4", "e7e5", "g1f3"];
    let shallow = eval(START, 6, &[("e2e4", Score::Cp(30), e4)]);
    assert!(position_talk(&shallow, None, voice).is_empty());
    assert!(position_talk(&eval(START, 20, &[]), None, voice).is_empty());
    assert!(position_talk(&eval("not a position", 20, &[]), None, voice).is_empty());
    // A line that is not legal here belongs to another position.
    assert!(
        position_talk(
            &eval(START, 20, &[("e7e5", Score::Cp(0), &["e7e5"])]),
            None,
            voice
        )
        .is_empty()
    );
}

#[test]
fn a_tried_move_needs_the_search_of_the_position_it_was_played_in() {
    let voice = CoachVoice::default();
    let deep = eval(START, 20, &[("e2e4", Score::Cp(30), &["e2e4", "e7e5"])]);
    let here = eval(AFTER_E4, 20, &[("e7e5", Score::Cp(-30), &["e7e5", "g1f3"])]);
    let asks = |before: &PositionEval, uci: &str| {
        position_talk(&here, Some(TriedMove { before, uci }), voice)
            .iter()
            .any(|r| r.question == PositionQuestion::Tried)
    };
    assert!(asks(&deep, "e2e4"));
    assert!(!asks(&deep, "d2d4"), "another move");
    assert!(!asks(&here, "e2e4"), "another position");
    let shallow = eval(START, 6, &[("e2e4", Score::Cp(30), &["e2e4"])]);
    assert!(!asks(&shallow, "e2e4"));
}

#[test]
fn a_finished_game_needs_no_search() {
    let voice = CoachVoice::default();
    let mated = eval(
        "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3",
        0,
        &[],
    );
    let talk = position_talk(&mated, None, voice);
    assert_eq!(talk.len(), 1);
    assert_eq!(plain(&talk[0].answer), "It is checkmate. Black has won.");
    let stale = eval("7k/5Q2/6K1/8/8/8/8/8 b - - 0 1", 0, &[]);
    assert!(plain(&position_talk(&stale, None, voice)[0].answer).contains("stalemate"));
    let bare = eval("7k/8/6K1/8/8/8/8/8 b - - 0 1", 0, &[]);
    assert!(plain(&position_talk(&bare, None, voice)[0].answer).contains("drawn"));
}

/// More depth with the same view keeps an answer good; another best move does not.
#[test]
fn the_basis_follows_the_engines_mind_not_its_depth() {
    let voice = CoachVoice::default();
    let long: &[&str] = &["e2e4", "e7e5", "g1f3", "b8c6", "f1b5"];
    let short: &[&str] = &["e2e4", "e7e5", "g1f3"];
    let basis = |ev: &PositionEval, question| {
        position_talk(ev, None, voice)
            .into_iter()
            .find(|r| r.question == question)
            .map(|r| r.basis)
    };
    let one = eval(START, 18, &[("e2e4", Score::Cp(28), short)]);
    let deeper = eval(START, 30, &[("e2e4", Score::Cp(35), long)]);
    let other = eval(START, 30, &[("d2d4", Score::Cp(35), &["d2d4", "d7d5"])]);
    for question in [
        PositionQuestion::Standing,
        PositionQuestion::BestMove,
        PositionQuestion::Line,
    ] {
        assert_eq!(
            basis(&one, question),
            basis(&deeper, question),
            "{question:?}"
        );
    }
    assert_ne!(
        basis(&one, PositionQuestion::BestMove),
        basis(&other, PositionQuestion::BestMove)
    );
    assert_ne!(
        basis(&one, PositionQuestion::Line),
        basis(&other, PositionQuestion::Line)
    );
    // Whoever is to move, the verdict is about White and Black.
    let black = eval(
        AFTER_E4,
        20,
        &[("e7e5", Score::Cp(-200), &["e7e5", "g1f3"])],
    );
    assert!(
        basis(&black, PositionQuestion::Standing)
            .unwrap()
            .starts_with("White is better")
    );
}
