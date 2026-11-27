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
        mv.is_capture() && crate::board::capture_gain(&self.after, mv) > 0
    }

    /// `12. Qh5` / `12... Qh5`.
    pub fn label(&self) -> String {
        let n = self.ply.div_ceil(2);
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
    let Some(mut pos) = Fen::from_ascii(game.initial_fen.trim().as_bytes())
        .ok()
        .and_then(|fen| fen.into_position::<Chess>(CastlingMode::Standard).ok())
    else {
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
