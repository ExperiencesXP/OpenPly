//! Replays the played game into per-ply steps: the position before and after each move together
//! with the stored grading of that move.

use std::collections::HashMap;

use openply_core::{Game, GameAnalysis, MoveClass, Phase, PlyAnalysis};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Color, Move, Position};

use crate::{Severity, severity_of};

/// The first eight moves of each side always count as the opening for develop, centre and castle,
/// even when the grading's opening phase ends earlier; the other five rules start after them.
pub const OPENING_WINDOW_PLIES: u16 = 16;

pub(crate) struct Step<'a> {
    pub ply: u16,
    pub side: Color,
    pub mv: Move,
    pub san: String,
    pub before: Chess,
    pub after: Chess,
    pub grade: Option<&'a PlyAnalysis>,
    /// The engine's best reply on the next ply, used to keep concrete tactics out of principle text.
    pub opponent_best_uci: Option<&'a str>,
    /// Plies always counted as the opening for develop, centre and castle.
    pub window: u16,
}

impl Step<'_> {
    pub fn class(&self) -> Option<MoveClass> {
        self.grade.map(|g| g.class)
    }

    /// Severity when the grading marks this move an inaccuracy or worse.
    pub fn lossy(&self) -> Option<Severity> {
        self.class().and_then(severity_of)
    }

    /// Graded and not an inaccuracy or worse (book and forced moves included).
    pub fn sound(&self) -> bool {
        self.grade.is_some() && self.lossy().is_none()
    }

    pub fn ep_loss(&self) -> f64 {
        self.grade.map_or(0.0, |g| g.ep_loss.max(0.0))
    }

    /// Opening window of develop, centre and castle.
    pub fn in_opening(&self) -> bool {
        self.grade
            .is_some_and(|g| g.phase == Phase::Opening || self.ply <= self.window)
    }

    /// Everything after the opening window: the five middlegame rules.
    pub fn in_rest(&self) -> bool {
        self.grade
            .is_some_and(|g| g.phase != Phase::Opening && self.ply > self.window)
    }

    /// The opponent's engine-preferred reply wins material by static exchange evaluation.
    pub fn best_reply_wins_material(&self) -> bool {
        let Some(uci) = self.opponent_best_uci else {
            return false;
        };
        let Ok(uci) = UciMove::from_ascii(uci.as_bytes()) else {
            return false;
        };
        let Ok(mv) = uci.to_move(&self.after) else {
            return false;
        };
        mv.is_capture() && openply_analysis::see::capture_gain(&self.after, mv) > 0
    }

    /// `12. Qh5` / `12... Qh5`. The number is the position's own fullmove counter, so a game set
    /// up from a FEN (Black to move, or a later move number) is numbered as its moves were played.
    pub fn label(&self) -> String {
        let n = self.before.fullmoves();
        if self.side == Color::White {
            format!("{n}. {}", self.san)
        } else {
            format!("{n}... {}", self.san)
        }
    }

    /// The engine's first choice as SAN, when it is stored and differs from the move played.
    pub fn best_san(&self) -> Option<String> {
        let grade = self.grade?;
        let best = grade.best_uci.as_deref()?;
        if best == grade.uci {
            return None;
        }
        san_of(&self.before, best)
    }
}

/// SAN of a UCI move in `pos`.
pub(crate) fn san_of(pos: &Chess, uci: &str) -> Option<String> {
    let mv = UciMove::from_ascii(uci.as_bytes())
        .ok()?
        .to_move(pos)
        .ok()?;
    Some(SanPlus::from_move(pos.clone(), mv).to_string())
}

pub(crate) fn replay<'a>(game: &Game, analysis: &'a GameAnalysis, window: u16) -> Vec<Step<'a>> {
    let fen = game.initial_fen.trim();
    let start = if fen.is_empty() {
        Some(Chess::default())
    } else {
        Fen::from_ascii(fen.as_bytes())
            .ok()
            .and_then(|fen| fen.into_position::<Chess>(CastlingMode::Standard).ok())
    };
    let Some(mut pos) = start else {
        return Vec::new();
    };
    let by_ply: HashMap<u16, &PlyAnalysis> = analysis.plies.iter().map(|p| (p.ply, p)).collect();
    let mut steps = Vec::with_capacity(game.moves.len());
    for (index, record) in game.moves.iter().enumerate() {
        let ply = index as u16 + 1;
        let Some(mv) = UciMove::from_ascii(record.uci.as_bytes())
            .ok()
            .and_then(|uci| uci.to_move(&pos).ok())
        else {
            break;
        };
        let Ok(next) = pos.clone().play(mv) else {
            break;
        };
        steps.push(Step {
            ply,
            side: pos.turn(),
            san: record.san.clone(),
            mv,
            before: pos,
            after: next.clone(),
            grade: by_ply.get(&ply).copied(),
            opponent_best_uci: by_ply
                .get(&(ply + 1))
                .and_then(|grade| grade.best_uci.as_deref()),
            window,
        });
        pos = next;
    }
    steps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn step_from(fen: &str, uci: &str, san: &str, ply: u16) -> Step<'static> {
        let before: Chess = Fen::from_ascii(fen.as_bytes())
            .expect("fen")
            .into_position(CastlingMode::Standard)
            .expect("legal");
        let mv = UciMove::from_ascii(uci.as_bytes())
            .expect("uci")
            .to_move(&before)
            .expect("legal move");
        let after = before.clone().play(mv).expect("plays");
        Step {
            ply,
            side: before.turn(),
            mv,
            san: san.to_string(),
            before,
            after,
            grade: None,
            opponent_best_uci: None,
            window: OPENING_WINDOW_PLIES,
        }
    }

    #[test]
    fn labels_use_the_positions_own_move_number() {
        // A game set up with Black to move at move 12: its first ply is 12..., its second 13.
        let first = step_from("4k3/8/8/8/8/8/8/4K3 b - - 0 12", "e8d8", "Kd8", 1);
        assert_eq!(first.label(), "12... Kd8");
        let second = step_from("3k4/8/8/8/8/8/8/4K3 w - - 1 13", "e1d1", "Kd1", 2);
        assert_eq!(second.label(), "13. Kd1");
        // From the standard start the numbering is unchanged.
        let start = step_from(
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "e2e4",
            "e4",
            1,
        );
        assert_eq!(start.label(), "1. e4");
    }
}
