//! The summary at the top of the summary screen: who was better and when, where the game turned and
//! how it ended, then what stood out over the whole game.

use openply_core::{Color, Game, GameAnalysis, GameResult};

use crate::Span;
use crate::actor::{Actor, Perspective};
use crate::copy::{self, Slots};
use crate::persona::{self, CoachDetail, CoachVoice};
use crate::prose::{self, Prose, word};
use crate::story::Story;

/// Minimum expected-points swing (white's point of view) for a ply to count as the turning point.
const TURNING_POINT_SWING: f64 = 0.15;
/// Above this average expected score the lead is worth calling.
const LEANING_EP: f64 = 0.58;

/// The result line of a game without a turning point.
const NO_TURN: &[&str] = &[
    "{leader}, with no single turning point, and {ending}.",
    "{leader}, no single move decided it, and {ending}.",
    "{leader}, without one big swing along the way, and {ending}.",
    "{leader}, and {ending}. No single move turned the game.",
    "{leader}, and {ending}. The game was decided in small steps, not in one move.",
    "{leader}, the balance never swung on one move, and {ending}.",
];

/// The result line, followed by one thing that stood out (none for a brief coach, up to three for
/// a detailed one).
pub(crate) fn summary_line(
    game: &Game,
    analysis: &GameAnalysis,
    voice: impl Into<CoachVoice>,
) -> Vec<Span> {
    let voice = voice.into();
    if analysis.plies.len() < 4 {
        return word("this game is too short to summarise.").spans(voice.language);
    }

    let perspective = Perspective::for_game(game, voice.addressing);
    let mut line = result_line(game, analysis, &perspective, voice);
    let limit = match voice.detail {
        CoachDetail::Brief => 0,
        CoachDetail::Normal => 1,
        CoachDetail::Detailed => 3,
    };
    if limit > 0 {
        let hash = copy::hash_for(voice.persona, game.id.as_str(), 0, 0x9000_0009);
        for highlight in
            Story::new(game, analysis).highlights(voice.persona, &perspective, limit, hash)
        {
            copy::push_sentence(&mut line, highlight);
        }
    }
    line.spans(voice.language)
}

fn result_line(
    game: &Game,
    analysis: &GameAnalysis,
    perspective: &Perspective,
    voice: CoachVoice,
) -> Prose {
    let white_ep = white_expected_scores(analysis);
    let mut slots = Slots {
        leader: leader_text(&white_ep, perspective),
        ending: ending_text(game, perspective),
        ..Slots::default()
    };

    let Some((ply, san, uci)) = turning_point(analysis, &white_ep) else {
        let hash = copy::hash_for(voice.persona, game.id.as_str(), 0, 0x4000_0004);
        return copy::say(
            &mut copy::Varier::default(),
            "summary_steady",
            NO_TURN,
            &slots,
            hash,
        )
        .unwrap_or_default();
    };
    slots.san = Some((san, uci));
    slots.n = move_number(game, ply);

    let hash = copy::hash_for(voice.persona, game.id.as_str(), 0, 0x4000_0004);
    let pool = persona::pool(voice.persona, "summary").unwrap_or(copy::SUMMARY);
    copy::say(&mut copy::Varier::default(), "summary", pool, &slots, hash).unwrap_or_default()
}

/// The move number of 1-based `ply`, counted from the start position's fullmove number and side to
/// move, so a game set up from a FEN with Black to move (or at move 30) is numbered correctly.
pub(crate) fn move_number(game: &Game, ply: u16) -> u64 {
    let fields: Vec<&str> = game.initial_fen.split_whitespace().collect();
    let black_first = fields.get(1) == Some(&"b");
    let start = fields
        .get(5)
        .and_then(|n| n.parse::<u64>().ok())
        .filter(|n| *n > 0)
        .unwrap_or(1);
    let offset = u64::from(ply.saturating_sub(1)) + u64::from(black_first);
    start + offset / 2
}

/// The ply the summary names as the turning point, when the game has one.
pub(crate) fn turning_ply(analysis: &GameAnalysis) -> Option<u16> {
    if analysis.plies.len() < 4 {
        return None;
    }
    turning_point(analysis, &white_expected_scores(analysis)).map(|(ply, _, _)| ply)
}

/// White's expected score after every ply, so one series describes the whole game.
fn white_expected_scores(analysis: &GameAnalysis) -> Vec<f64> {
    analysis
        .plies
        .iter()
        .map(|ply| {
            if ply.color == Color::White {
                ply.ep_after
            } else {
                1.0 - ply.ep_after
            }
        })
        .collect()
}

fn leader_text(white_ep: &[f64], perspective: &Perspective) -> Prose {
    let mean = white_ep.iter().sum::<f64>() / white_ep.len() as f64;
    if mean > LEANING_EP {
        better(perspective.of_core(Color::White))
    } else if mean < 1.0 - LEANING_EP {
        better(perspective.of_core(Color::Black))
    } else {
        word("The game stayed balanced for a long time")
    }
}

fn better(leader: &Actor) -> Prose {
    about(leader, "{M} {m:were|was} better for most of the game")
}

/// A template about one player.
fn about(actor: &Actor, template: &'static str) -> Prose {
    let slots = Slots {
        mover: actor.clone(),
        ..Slots::default()
    };
    prose::say(template, &slots, Vec::new())
}

/// The ply where the game turned: a key move with a real swing, else the biggest swing.
fn turning_point(analysis: &GameAnalysis, white_ep: &[f64]) -> Option<(u16, String, String)> {
    let mut best: Option<(f64, usize)> = None;
    let mut best_key: Option<(f64, usize)> = None;
    let first = analysis.plies.first()?;
    let mut previous = if first.color == Color::White {
        first.ep_before
    } else {
        1.0 - first.ep_before
    };
    for (index, ply) in analysis.plies.iter().enumerate() {
        let Some(&now) = white_ep.get(index) else {
            continue;
        };
        let swing = (now - previous).abs();
        previous = now;
        if swing < TURNING_POINT_SWING {
            continue;
        }
        if best.is_none_or(|(top, _)| swing > top) {
            best = Some((swing, index));
        }
        if ply.class.is_key() && best_key.is_none_or(|(top, _)| swing > top) {
            best_key = Some((swing, index));
        }
    }
    let (_, index) = best_key.or(best)?;
    let ply = analysis.plies.get(index)?;
    Some((ply.ply, ply.san.clone(), ply.uci.clone()))
}

fn ending_text(game: &Game, perspective: &Perspective) -> Prose {
    let winner = match game.result {
        GameResult::WhiteWins => perspective.of_core(Color::White),
        GameResult::BlackWins => perspective.of_core(Color::Black),
        GameResult::Draw => return word("the game ended in a draw"),
        GameResult::Unknown => return word("the game stopped without a result"),
    };
    let termination = termination_reason(game.termination.as_deref().unwrap_or_default());
    let how = if termination.contains("time forfeit")
        || termination.contains("on time")
        || termination.contains("timeout")
        || termination == "time"
    {
        "{m} won on time"
    } else if termination.contains("resign") {
        "{m} won by resignation"
    } else if termination.contains("mate") {
        "{m} won with mate on the board"
    } else if termination.contains("abandon") {
        "{m} won after an abandoned game"
    } else {
        "{m} won"
    };
    about(winner, how)
}

/// The reason part of a PGN `Termination` value, lower-cased, without the player name chess.com
/// puts in front ("Sometimes won by resignation" -> "by resignation"). chess.com usernames have no
/// spaces, so the name is exactly the token before "won". Lichess values ("Time forfeit",
/// "Normal") carry no name and are returned whole.
fn termination_reason(raw: &str) -> String {
    let lower = raw.to_lowercase();
    let tokens: Vec<&str> = lower.split_whitespace().collect();
    let rest = match tokens.as_slice() {
        [_name, "won", rest @ ..] => rest,
        all => all,
    };
    rest.join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CoachAddressing, testkit};

    #[test]
    fn a_short_game_gets_a_plain_line() {
        let game = testkit::game_from_san("chesscom:short", &["e4", "e5"]);
        let analysis = testkit::analysis_for(&game, &[]);
        let spans = summary_line(&game, &analysis, CoachAddressing::You);
        assert_eq!(
            spans,
            vec![Span::Text {
                text: "this game is too short to summarise.".to_string()
            }]
        );
    }

    #[test]
    fn the_summary_names_the_leader_the_turn_and_the_result() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);

        let you_text = testkit::plain(&summary_line(&game, &analysis, CoachAddressing::You));
        assert!(you_text.contains("You were better"), "{you_text}");
        assert!(you_text.contains("you won"), "{you_text}");
        assert!(you_text.ends_with('.'), "{you_text}");

        let colors_text = testkit::plain(&summary_line(&game, &analysis, CoachAddressing::Colors));
        assert!(colors_text.contains("White was better"), "{colors_text}");
        assert!(colors_text.contains("White won"), "{colors_text}");

        let names_text = testkit::plain(&summary_line(&game, &analysis, CoachAddressing::Names));
        assert!(names_text.contains("Morphy was better"), "{names_text}");
        assert!(names_text.contains("Morphy won"), "{names_text}");
    }

    #[test]
    fn the_summary_falls_back_to_colors_when_user_color_is_unknown() {
        let mut game = testkit::opera_game();
        game.user_color = None;
        let analysis = testkit::opera_analysis(&game);
        let text = testkit::plain(&summary_line(&game, &analysis, CoachAddressing::You));
        assert!(text.contains("White was better"), "{text}");
        assert!(text.contains("White won"), "{text}");
    }

    #[test]
    fn the_summary_is_deterministic() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        assert_eq!(
            summary_line(&game, &analysis, CoachAddressing::You),
            summary_line(&game, &analysis, CoachAddressing::You)
        );
    }

    #[test]
    fn endings_read_naturally() {
        let mut game = testkit::game_from_san("chesscom:t", &["e4", "e5"]);
        game.result = GameResult::BlackWins;
        game.termination = Some("Time forfeit".to_string());
        assert_eq!(
            testkit::plain(&ending_text(&game, &Perspective::colors()).english()),
            "Black won on time"
        );
        assert_eq!(
            testkit::plain(
                &ending_text(&game, &Perspective::for_game(&game, CoachAddressing::You)).english()
            ),
            "your opponent won on time"
        );
        game.result = GameResult::Draw;
        assert_eq!(
            testkit::plain(&ending_text(&game, &Perspective::colors()).english()),
            "the game ended in a draw"
        );
    }

    #[test]
    fn move_numbers_follow_the_start_position() {
        let mut game = testkit::game_from_san("chesscom:n", &["e4", "e5"]);
        assert_eq!(move_number(&game, 1), 1);
        assert_eq!(move_number(&game, 2), 1);
        assert_eq!(move_number(&game, 3), 2);
        // Black to move at move 30: ply 1 is 30..., ply 2 is 31.
        game.initial_fen = "4k3/8/8/8/8/8/8/4K3 b - - 0 30".to_string();
        assert_eq!(move_number(&game, 1), 30);
        assert_eq!(move_number(&game, 2), 31);
        assert_eq!(move_number(&game, 3), 31);
    }

    #[test]
    fn a_player_name_in_the_termination_does_not_decide_how_the_game_ended() {
        let mut game = testkit::game_from_san("chesscom:t", &["e4", "e5"]);
        game.result = GameResult::WhiteWins;
        for (termination, expected) in [
            ("Sometimes won by resignation", "White won by resignation"),
            ("Mateusz won on time", "White won on time"),
            (
                "Timekeeper won by checkmate",
                "White won with mate on the board",
            ),
            ("Time forfeit", "White won on time"),
            ("Normal", "White won"),
        ] {
            game.termination = Some(termination.to_string());
            assert_eq!(
                testkit::plain(&ending_text(&game, &Perspective::colors()).english()),
                expected,
                "{termination}"
            );
        }
    }
}

#[test]
fn an_existing_lead_is_not_a_turning_point() {
    use crate::testkit::{Script, analysis_for, game_from_fen_san};
    let game = game_from_fen_san(
        "lead",
        "6k1/8/8/8/8/8/3Q4/7K b - - 0 1",
        &["Kf8", "Qe3", "Kg8", "Qe4"],
    );
    let analysis = analysis_for(
        &game,
        &[Script::new(1, openply_core::MoveClass::Best, 0.02, 0.02)],
    );
    assert_eq!(turning_ply(&analysis), None);
}
