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
    examples: Vec<(&'a GameFacts, u16)>,
}

impl<'a> Choice<'a> {
    fn from_first(game: &'a GameFacts, sample: &'a PositionSample) -> Self {
        Self {
            count: 1,
            loss: sample.ep_loss,
            san: &sample.san,
            examples: vec![(game, sample.ply)],
        }
    }

    fn record(&mut self, game: &'a GameFacts, sample: &'a PositionSample) {
        self.count += 1;
        self.loss += sample.ep_loss;
        self.san = &sample.san;
        if self.examples.len() < EXAMPLES_PER_CHOICE {
            self.examples.push((game, sample.ply));
        }
    }
}

/// Avoids heap allocations for the vast majority of positions seen only once (or always answered
/// with the same move), promoting to a `BTreeMap` only once two distinct moves appear.
enum Seen<'a> {
    One(&'a GameFacts, &'a PositionSample),
    SameMove(&'a str, Choice<'a>),
    Multi(BTreeMap<&'a str, Choice<'a>>),
}

pub(crate) fn recurring(games: &[GameFacts]) -> Vec<RecurringPosition> {
    let mut by_fen = HashMap::<&str, Seen<'_>>::new();
    for game in games {
        if let Some(analysis) = &game.analysis {
            for sample in &analysis.positions {
                match by_fen.entry(&sample.fen) {
                    std::collections::hash_map::Entry::Vacant(slot) => {
                        slot.insert(Seen::One(game, sample));
                    }
                    std::collections::hash_map::Entry::Occupied(mut slot) => {
                        let next = match slot.get_mut() {
                            Seen::Multi(choices) => {
                                choices.entry(&sample.uci).or_default().record(game, sample);
                                None
                            }
                            Seen::SameMove(uci, choice) if *uci == sample.uci.as_str() => {
                                choice.record(game, sample);
                                None
                            }
                            Seen::One(first_game, first_sample) => {
                                let (fg, fs) = (*first_game, *first_sample);
                                if fs.uci == sample.uci {
                                    let mut choice = Choice::from_first(fg, fs);
                                    choice.record(game, sample);
                                    Some(Seen::SameMove(&fs.uci, choice))
                                } else {
                                    let mut map = BTreeMap::new();
                                    map.insert(fs.uci.as_str(), Choice::from_first(fg, fs));
                                    map.insert(
                                        sample.uci.as_str(),
                                        Choice::from_first(game, sample),
                                    );
                                    Some(Seen::Multi(map))
                                }
                            }
                            Seen::SameMove(uci, choice) => {
                                let prev_uci = *uci;
                                let prev_choice = std::mem::take(choice);
                                let mut map = BTreeMap::new();
                                map.insert(prev_uci, prev_choice);
                                map.insert(sample.uci.as_str(), Choice::from_first(game, sample));
                                Some(Seen::Multi(map))
                            }
                        };
                        if let Some(state) = next {
                            slot.insert(state);
                        }
                    }
                }
            }
        }
    }

    let mut positions = by_fen
        .into_iter()
        .filter_map(|(fen, seen)| {
            let Seen::Multi(choices_map) = seen else {
                return None;
            };
            let mut choices: Vec<(&str, Choice<'_>, f64)> = choices_map
                .into_iter()
                .map(|(uci, choice)| {
                    let mean_ep_loss = choice.loss / f64::from(choice.count);
                    (uci, choice, mean_ep_loss)
                })
                .collect();
            choices.sort_by(|a, b| a.2.total_cmp(&b.2).then(a.0.cmp(b.0)));
            let spread = choices.last().unwrap().2 - choices[0].2;
            let total_games: u32 = choices.iter().map(|(_, c, _)| c.count).sum();
            Some((spread, total_games, fen, choices))
        })
        .collect::<Vec<_>>();
    positions.sort_by(|(sa, ga, fa, _), (sb, gb, fb, _)| {
        sb.total_cmp(sa).then(gb.cmp(ga)).then(fa.cmp(fb))
    });
    positions
        .into_iter()
        .take(MAX_POSITIONS)
        .map(|(_, total_games, fen, choices)| RecurringPosition {
            fen: format!("{fen} 0 1"),
            games: total_games,
            choices: choices
                .into_iter()
                .map(|(uci, choice, mean_ep_loss)| PositionChoice {
                    uci: uci.to_owned(),
                    san: choice.san.to_owned(),
                    games: choice.count,
                    mean_ep_loss,
                    examples: choice
                        .examples
                        .into_iter()
                        .map(|(game, ply)| PositionExample {
                            game_id: game.id.clone(),
                            ply,
                            opponent: game.opponent.clone(),
                        })
                        .collect(),
                })
                .collect(),
        })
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
