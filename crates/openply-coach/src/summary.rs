//! One sentence for the top of the summary screen: who was better and when, where the game
//! turned, and how it ended.

use openply_core::{Color, Game, GameAnalysis, GameResult, MoveClass, PlyAnalysis};

use crate::Span;
use crate::copy::{self, Slots};

/// Minimum expected-points swing (white's point of view) for a ply to count as the turning point.
const TURNING_POINT_SWING: f64 = 0.15;
/// Above this average expected score the lead is worth calling.
const LEANING_EP: f64 = 0.58;
/// At most this many missed brilliants are named in the summary line; the rest are counted.
const MISSED_NAMED_LIMIT: usize = 3;

pub(crate) fn summary_line(game: &Game, analysis: &GameAnalysis) -> Vec<Span> {
    if analysis.plies.len() < 4 {
        return vec![Span::Text {
            text: "this game is too short to summarise.".to_string(),
        }];
    }

    let white_ep = white_expected_scores(analysis);
    let mut slots = Slots {
        leader: leader_text(&white_ep),
        ending: ending_text(game),
        ..Slots::default()
    };

    let Some((ply, san, uci)) = turning_point(analysis, &white_ep) else {
        let mut spans = vec![Span::Text {
            text: format!(
                "{}, with no single turning point, and {}.",
                slots.leader, slots.ending
            ),
        }];
        spans.extend(missed_brilliants(analysis, game));
        return spans;
    };
    slots.san = Some((san, uci));
    slots.n = u64::from(ply.div_ceil(2));

    let hash = copy::hash(game.id.as_str(), 0, 0x4000_0004);
    let usable: Vec<&'static str> = copy::SUMMARY
        .iter()
        .copied()
        .filter(|t| copy::render(t, &slots).is_some())
        .collect();
    let mut varier = copy::Varier::default();
    let template = varier
        .pick("summary", &usable, hash)
        .unwrap_or(copy::SUMMARY[0]);
    let mut spans = copy::render(template, &slots).unwrap_or_default();
    spans.extend(missed_brilliants(analysis, game));
    spans
}

/// The SAN of a move in the position before ply `ply`.
fn best_san(game: &Game, ply: u16, uci: &str) -> Option<String> {
    let index = usize::from(ply.saturating_sub(1));
    let fen = if index == 0 {
        game.initial_fen.clone()
    } else {
        game.moves.get(index - 1)?.fen_after.clone()
    };
    let position = crate::motifs::parse_position(&fen)?;
    crate::helpers::san_of(&position, uci).map(|(san, _)| san)
}

/// "White had a brilliant in hand (8.Bxf7+).": the engine's move would have been Brilliant, per
/// side. This is the count chess.com's review leaves out — the played move is graded, the move that
/// was there is not. Rules `openply-grading-4`.
fn missed_brilliants(analysis: &GameAnalysis, game: &Game) -> Vec<Span> {
    let side = |color: Color| -> Vec<&PlyAnalysis> {
        analysis
            .plies
            .iter()
            .filter(|ply| ply.color == color && ply.best_class == Some(MoveClass::Brilliant))
            .collect()
    };
    let white = side(Color::White);
    let black = side(Color::Black);
    if white.is_empty() && black.is_empty() {
        return Vec::new();
    }
    let mut spans = Vec::new();
    for (color, missed) in [(Color::White, &white), (Color::Black, &black)] {
        if missed.is_empty() {
            continue;
        }
        let name = match color {
            Color::White => game.white.name.as_str(),
            Color::Black => game.black.name.as_str(),
        };
        let count = if missed.len() == 1 {
            "a brilliant".to_string()
        } else {
            format!("{} brilliants", missed.len())
        };
        let moves: Vec<String> = missed
            .iter()
            .take(MISSED_NAMED_LIMIT)
            .map(|ply| {
                let number = ply.ply.div_ceil(2);
                let dots = if ply.color == Color::White {
                    "."
                } else {
                    "…"
                };
                let san = ply
                    .best_uci
                    .as_deref()
                    .and_then(|uci| best_san(game, ply.ply, uci))
                    .unwrap_or_else(|| ply.san.clone());
                format!("{number}{dots}{san}")
            })
            .collect();
        let listed = if missed.len() > MISSED_NAMED_LIMIT {
            format!(", starting with {}", moves[0])
        } else {
            format!(" ({})", moves.join(", "))
        };
        spans.push(Span::Text {
            text: format!(" {name} had {count} in hand{listed}."),
        });
    }
    spans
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

fn leader_text(white_ep: &[f64]) -> String {
    let mean = white_ep.iter().sum::<f64>() / white_ep.len() as f64;
    if mean > LEANING_EP {
        "White was better for most of the game".to_string()
    } else if mean < 1.0 - LEANING_EP {
        "Black was better for most of the game".to_string()
    } else {
        "the game stayed balanced for a long time".to_string()
    }
}

/// The ply where the game turned: a key move with a real swing, else the biggest swing.
fn turning_point(analysis: &GameAnalysis, white_ep: &[f64]) -> Option<(u16, String, String)> {
    let mut best: Option<(f64, usize)> = None;
    let mut best_key: Option<(f64, usize)> = None;
    let mut previous = 0.5_f64;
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

fn ending_text(game: &Game) -> String {
    let outcome = match game.result {
        GameResult::WhiteWins => "White won",
        GameResult::BlackWins => "Black won",
        GameResult::Draw => return "the game ended in a draw".to_string(),
        GameResult::Unknown => return "the game stopped without a result".to_string(),
    };
    let termination = game
        .termination
        .as_deref()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let how = if termination.contains("time") || termination.contains("forfeit") {
        " on time"
    } else if termination.contains("resign") {
        " by resignation"
    } else if termination.contains("mate") || termination.contains("checkmate") {
        " with mate on the board"
    } else if termination.contains("abandon") {
        " after an abandoned game"
    } else {
        ""
    };
    format!("{outcome}{how}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;

    #[test]
    fn a_short_game_gets_a_plain_line() {
        let game = testkit::game_from_san("chesscom:short", &["e4", "e5"]);
        let analysis = testkit::analysis_for(&game, &[]);
        let spans = summary_line(&game, &analysis);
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
        let text = testkit::plain(&summary_line(&game, &analysis));
        assert!(text.contains("White was better"), "{text}");
        assert!(text.contains("won"), "{text}");
        assert!(text.ends_with('.'), "{text}");
    }

    #[test]
    fn the_summary_is_deterministic() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        assert_eq!(
            summary_line(&game, &analysis),
            summary_line(&game, &analysis)
        );
    }

    #[test]
    fn endings_read_naturally() {
        let mut game = testkit::game_from_san("chesscom:t", &["e4", "e5"]);
        game.result = GameResult::BlackWins;
        game.termination = Some("Time forfeit".to_string());
        assert_eq!(ending_text(&game), "Black won on time");
        game.result = GameResult::Draw;
        assert_eq!(ending_text(&game), "the game ended in a draw");
    }
}
