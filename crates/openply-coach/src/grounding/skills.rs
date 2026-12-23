//! The named parts of the coach's guidance. Each question loads only the parts that fit its
//! position or view, and the app shows the user which ones while the model works.
use openply_analysis::{
    BISHOP_VALUE, ENDGAME_NON_PAWN_MATERIAL, KNIGHT_VALUE, MAX_OPENING_PLIES, QUEEN_VALUE,
    ROOK_VALUE,
};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::{Chess, Position, Role};

use super::{GroundingContext, PositionFacts, parse};

/// One part of the coach's guidance, in the order the prompt lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CoachSkill {
    OpeningTheory,
    MiddlegamePlans,
    EndgameTechnique,
    Tactics,
    /// The reviewed game as a whole: its moves, grades and key moments.
    GameReview,
    /// The player's archive: established patterns and game briefs.
    ArchivePatterns,
}

impl CoachSkill {
    /// What this skill adds to the system prompt.
    pub(super) fn guidance(self) -> &'static str {
        match self {
            CoachSkill::OpeningTheory => {
                "For opening theory, explain what a move achieves and what it costs in development, central control, tempo or king safety. Check which pieces still need their natural squares. A named opening or recorded book move is not an endorsement or a popularity ranking."
            }
            CoachSkill::MiddlegamePlans => {
                "For plans, connect a concrete feature to a goal and how to pursue it. Consider pawn breaks, piece activity and the opponent's resources."
            }
            CoachSkill::EndgameTechnique => {
                "This is an endgame. For plans, connect a concrete feature to a goal and how to pursue it. Consider king activity, passed pawns, pawn breaks and the opponent's resources."
            }
            CoachSkill::Tactics => {
                "For tactics, check forcing replies first. Geometric attacks and legal captures alone do not prove a material gain. Claim a forced outcome only with supporting evidence."
            }
            CoachSkill::GameReview => {
                "FACTS.game describes the whole game (without a position, FACTS itself does): every move with its grade, the key moments with the engine's best move, accuracy and the coach's summary. Use it for questions about the game as a whole. When you name a move from another moment of the game, put its move number in front, like 14...[[Qxb2]]."
            }
            CoachSkill::ArchivePatterns => {
                "Answer ONLY from the FACTS. If evidence is missing, say so. These FACTS describe the player's whole archive, not one position. Only established_claims are statistically established: present anything else as a count, not a pattern. Avoid naming specific moves; there is no board to check them against."
            }
        }
    }
}

/// The skills a question about `context` loads: exactly the parts [`super::system_prompt`] writes.
pub fn coach_skills(context: &GroundingContext) -> Vec<CoachSkill> {
    let facts = match context {
        GroundingContext::Position(facts) => facts,
        GroundingContext::Game(_) => return vec![CoachSkill::GameReview],
        GroundingContext::Archive(_) => return vec![CoachSkill::ArchivePatterns],
    };
    let mut skills = Vec::new();
    if parse(&facts.fen).is_ok_and(|position| is_endgame(&position)) {
        skills.push(CoachSkill::EndgameTechnique);
    } else {
        if in_opening(facts) {
            skills.push(CoachSkill::OpeningTheory);
        }
        skills.push(CoachSkill::MiddlegamePlans);
    }
    skills.push(CoachSkill::Tactics);
    if facts.game.is_some() {
        skills.push(CoachSkill::GameReview);
    }
    skills
}

/// The review's own endgame rule: little enough material left besides pawns.
fn is_endgame(position: &Chess) -> bool {
    let board = position.board();
    let material: u32 = [
        (Role::Knight, KNIGHT_VALUE),
        (Role::Bishop, BISHOP_VALUE),
        (Role::Rook, ROOK_VALUE),
        (Role::Queen, QUEEN_VALUE),
    ]
    .into_iter()
    .map(|(role, value)| board.by_role(role).count() as u32 * value)
    .sum();
    material <= ENDGAME_NON_PAWN_MATERIAL
}

/// Still in the book, or no later than the review lets an opening last.
fn in_opening(facts: &PositionFacts) -> bool {
    let early = facts.fen.parse::<Fen>().is_ok_and(|fen| {
        let setup = fen.as_setup();
        let played = (setup.fullmoves.get() - 1) * 2 + u32::from(setup.turn.is_black());
        played < u32::from(MAX_OPENING_PLIES)
    });
    early || facts.board.named_opening.is_some() || !facts.board.book_moves_san.is_empty()
}
