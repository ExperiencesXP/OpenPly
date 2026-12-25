//! Compare the archive owner's choices from the same position in different games.

use std::collections::{BTreeMap, HashMap, HashSet};

use openply_core::{Color, Game, GameAnalysis, START_FEN};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Position};

use crate::model::{GameFacts, PositionChoice, PositionExample, PositionSample, RecurringPosition};

const MAX_POSITIONS: usize = 12;
const EXAMPLES_PER_CHOICE: usize = 3;

/// Key by the four FEN fields that identify the legal position. Keep castling rights and legal
/// en passant. Ignore the counters so that the same board reached by transposition can match.
fn position_key(position: &Chess) -> String {
    let fen = Fen::from_position(position, EnPassantMode::Legal).to_string();
    fen.rsplitn(3, ' ').last().unwrap_or(&fen).to_owned()
}

pub(crate) fn samples(game: &Game, analysis: &GameAnalysis, color: Color) -> Vec<PositionSample> {
    let initial = game.initial_fen.trim();
    let initial = if initial.is_empty() {
        START_FEN
    } else {
        initial
    };
    let Some(mut position) = Fen::from_ascii(initial.as_bytes())
        .ok()
        .and_then(|fen| fen.into_position::<Chess>(CastlingMode::Standard).ok())
    else {
        return Vec::new();
    };
    let owner = match color {
        Color::White => shakmaty::Color::White,
        Color::Black => shakmaty::Color::Black,
    };
    let grades: HashMap<_, _> = analysis.plies.iter().map(|p| (p.ply, p)).collect();
    let mut seen = HashSet::new();
    let mut samples = Vec::new();
    for record in &game.moves {
        let Some(mv) = UciMove::from_ascii(record.uci.as_bytes())
            .ok()
            .and_then(|uci| uci.to_move(&position).ok())
        else {
            break;
        };
        if position.turn() == owner
            && let Some(grade) = grades.get(&record.ply)
            && grade.color == color
            && grade.uci == record.uci
            && grade.ep_loss.is_finite()
        {
            let fen = position_key(&position);
            if seen.insert(fen.clone()) {
                samples.push(PositionSample {
                    fen,
                    ply: record.ply,
                    uci: record.uci.clone(),
                    san: record.san.clone(),
                    ep_loss: grade.ep_loss.clamp(0.0, 1.0),
                });
            }
        }
        // UciMove::to_move already checked legality against this exact position.
        position.play_unchecked(mv);
    }
    samples
}

#[derive(Default)]
struct Choice<'a> {
    count: u32,
    loss: f64,
    san: &'a str,
    examples: Vec<PositionExample>,
}

pub(crate) fn recurring(games: &[GameFacts]) -> Vec<RecurringPosition> {
    let mut by_fen = HashMap::<&str, Vec<(&GameFacts, &PositionSample)>>::new();
    for game in games {
        if let Some(analysis) = &game.analysis {
            for sample in &analysis.positions {
                by_fen.entry(&sample.fen).or_default().push((game, sample));
            }
        }
    }

    let mut positions = by_fen
        .into_iter()
        .filter(|(_, games)| {
            games
                .iter()
                .skip(1)
                .any(|(_, sample)| sample.uci != games[0].1.uci)
        })
        .map(|(fen, games)| {
            let mut choices = BTreeMap::<&str, Choice<'_>>::new();
            for (game, sample) in games {
                let choice = choices.entry(&sample.uci).or_default();
                choice.count += 1;
                choice.loss += sample.ep_loss;
                choice.san = &sample.san;
                if choice.examples.len() < EXAMPLES_PER_CHOICE {
                    choice.examples.push(PositionExample {
                        game_id: game.id.clone(),
                        ply: sample.ply,
                        opponent: game.opponent.clone(),
                    });
                }
            }
            let mut choices: Vec<_> = choices
                .into_iter()
                .map(|(uci, choice)| PositionChoice {
                    uci: uci.to_owned(),
                    san: choice.san.to_owned(),
                    games: choice.count,
                    mean_ep_loss: choice.loss / f64::from(choice.count),
                    examples: choice.examples,
                })
                .collect();
            choices.sort_by(|a, b| {
                a.mean_ep_loss
                    .total_cmp(&b.mean_ep_loss)
                    .then(a.uci.cmp(&b.uci))
            });
            let spread = choices.last().unwrap().mean_ep_loss - choices[0].mean_ep_loss;
            let position = RecurringPosition {
                fen: format!("{fen} 0 1"),
                games: choices.iter().map(|c| c.games).sum(),
                choices,
            };
            (spread, position)
        })
        .collect::<Vec<_>>();
    positions.sort_by(|(sa, a), (sb, b)| {
        sb.total_cmp(sa)
            .then(b.games.cmp(&a.games))
            .then(a.fen.cmp(&b.fen))
    });
    positions
        .into_iter()
        .take(MAX_POSITIONS)
        .map(|(_, position)| position)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn play(position: Chess, uci: &str) -> Chess {
        let mv = UciMove::from_ascii(uci.as_bytes())
            .unwrap()
            .to_move(&position)
            .unwrap();
        position.play(mv).unwrap()
    }

    #[test]
    fn transposed_positions_match_despite_different_halfmove_counts() {
        let a = ["g1f3", "g8f6", "d2d4", "d7d5"]
            .into_iter()
            .fold(Chess::default(), play);
        let b = ["d2d4", "d7d5", "g1f3", "g8f6"]
            .into_iter()
            .fold(Chess::default(), play);
        assert_ne!(
            Fen::from_position(&a, EnPassantMode::Legal).to_string(),
            Fen::from_position(&b, EnPassantMode::Legal).to_string()
        );
        assert_eq!(position_key(&a), position_key(&b));
    }

    #[test]
    fn compares_two_choices_and_keeps_exact_review_plies() {
        use crate::model::Outcome;
        use crate::testkit::{Profile, Rng, analysed, game};

        let mut rng = Rng(1);
        let games = [("a", "c2c4", "c4", 0.02), ("b", "e2e3", "e3", 0.16)].map(
            |(id, uci, san, ep_loss)| {
                let mut game = analysed(
                    game(id, 0, Color::White, Outcome::Win, "Opening"),
                    &mut rng,
                    &Profile::default(),
                );
                game.analysis
                    .as_mut()
                    .unwrap()
                    .positions
                    .push(PositionSample {
                        fen: position_key(&Chess::default()),
                        ply: 5,
                        san: san.into(),
                        uci: uci.into(),
                        ep_loss,
                    });
                game
            },
        );
        assert!(recurring(&games[..1]).is_empty());
        let report = recurring(&games);
        assert_eq!(report.len(), 1);
        assert_eq!(report[0].games, 2);
        assert_eq!(report[0].choices[0].san, "c4");
        assert_eq!(report[0].choices[1].mean_ep_loss, 0.16);
        assert_eq!(report[0].choices[1].examples[0].game_id, "b");
        assert_eq!(report[0].choices[1].examples[0].ply, 5);
    }
}
