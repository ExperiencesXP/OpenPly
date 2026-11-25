//! Curated positions with a single, explicit training objective.
//!
//! The expected game-theoretic result of every position is recorded in
//! `fixtures/lessons.json` from Lichess's Syzygy tablebase. The integrity test replays that record
//! offline and checks FEN legality, piece count and goal agreement.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "moves", rename_all = "snake_case")]
pub enum Goal {
    Win,
    Draw,
    MateIn(u8),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lesson {
    pub id: &'static str,
    pub category: &'static str,
    pub title: &'static str,
    pub fen: &'static str,
    pub goal: Goal,
    pub lesson: &'static str,
    pub success_check: &'static str,
}

macro_rules! lesson {
    ($id:literal, $category:literal, $title:literal, $fen:literal, $goal:expr, $lesson:literal, $success:literal) => {
        Lesson {
            id: $id,
            category: $category,
            title: $title,
            fen: $fen,
            goal: $goal,
            lesson: $lesson,
            success_check: $success,
        }
    };
}

const LESSONS: &[Lesson] = &[
    lesson!(
        "mate-in-one",
        "basic_mates",
        "Mate in one",
        "7k/8/5KQ1/8/8/8/8/8 w - - 0 1",
        Goal::MateIn(1),
        "The queen needs help from her king. Cover g7 while keeping the black king boxed in; checks that let it escape do not solve the lesson.",
        "Checkmate on White's first move."
    ),
    lesson!(
        "king-queen-mate",
        "basic_mates",
        "King and queen mate",
        "8/8/8/8/8/5k2/8/Q5K1 w - - 0 1",
        Goal::Win,
        "Use the queen to cut off ranks and files, then bring your king closer. Deliver mate only when the kings support each other; stalemate is not a win.",
        "Checkmate Black without stalemating."
    ),
    lesson!(
        "king-rook-mate",
        "basic_mates",
        "King and rook mate",
        "8/8/8/8/8/5k2/8/R5K1 w - - 0 1",
        Goal::Win,
        "Build a box with the rook and shrink it only when the black king cannot escape. Your king must approach to force mate at the edge.",
        "Checkmate Black without stalemating."
    ),
    lesson!(
        "two-bishops-mate",
        "basic_mates",
        "Two bishops mate",
        "8/8/8/8/8/5k2/8/BB5K w - - 0 1",
        Goal::Win,
        "Keep the bishops on adjacent diagonals to make a moving wall. Walk your king up behind them and drive the enemy king into a corner.",
        "Checkmate Black with both bishops retained until the final position."
    ),
    lesson!(
        "bishop-knight-mate",
        "basic_mates",
        "Bishop and knight mate",
        "8/8/8/8/8/5k2/8/BN5K w - - 0 1",
        Goal::Win,
        "The knight and bishop must control the escape squares together. Drive the king toward a corner of the same colour as your bishop, then use waiting moves to finish.",
        "Checkmate Black without losing the bishop or knight."
    ),
    lesson!(
        "opposition",
        "pawn_endings",
        "Hold the opposition",
        "8/8/8/3k4/8/3K4/3P4/8 w - - 0 1",
        Goal::Draw,
        "Opposition means the kings face each other with one square between them and the defender does not have to move. Use lateral waiting moves and avoid advancing the pawn into a lost race.",
        "Reach a drawn tablebase position without allowing Black to win."
    ),
    lesson!(
        "key-squares",
        "pawn_endings",
        "Take the key squares",
        "8/3k4/8/3K4/8/3P4/8/8 w - - 0 1",
        Goal::Win,
        "A king in front of its pawn controls the key squares that escort it to promotion. Advance the king before pushing the pawn and take the opposition when Black blocks you.",
        "Promote or reach a position where promotion is forced."
    ),
    lesson!(
        "outside-passed-pawn",
        "pawn_endings",
        "Outside passed pawn",
        "8/8/8/3k4/8/3K1P2/6P1/8 w - - 0 1",
        Goal::Win,
        "The distant passed pawn is a decoy. Force the enemy king to deal with it, then use your king's route on the other side to decide the pawn ending.",
        "Win by using the outside passer as a decoy or promoting it."
    ),
    lesson!(
        "square-of-the-pawn",
        "pawn_endings",
        "Square of the pawn",
        "k7/8/8/8/8/8/3KP3/8 w - - 0 1",
        Goal::Win,
        "Draw a square from the pawn to its promotion rank. If the enemy king cannot step into that square after your move, the pawn can run without king help.",
        "Promote the pawn without allowing it to be captured."
    ),
    lesson!(
        "pawn-breakthrough",
        "pawn_endings",
        "Pawn breakthrough",
        "8/pp6/8/PPP5/8/5k2/8/6K1 w - - 0 1",
        Goal::Win,
        "A pawn sacrifice can split connected defenders. Strike with b6 at the right moment: after the captures, one of your remaining pawns gains a clear path.",
        "Create and promote an unstoppable passed pawn."
    ),
    lesson!(
        "lucena",
        "rook_endings",
        "Lucena: build a bridge",
        "3K4/3P1k2/8/8/8/8/2r5/3R4 w - - 0 1",
        Goal::Win,
        "With your king on the promotion square, checks alone are not enough. Move the rook to the fourth rank, then interpose it against checks to build a bridge for the king and pawn.",
        "Promote the pawn and win the rook ending."
    ),
    lesson!(
        "philidor",
        "rook_endings",
        "Philidor: the sixth-rank defence",
        "6k1/R7/1r6/4P1K1/8/8/8/8 b - - 0 1",
        Goal::Draw,
        "Keep the rook on the sixth rank to stop the enemy king advancing. When the pawn reaches the sixth, switch to checks from behind; do not trade into a lost king-and-pawn ending.",
        "Hold a drawn tablebase position with Black."
    ),
    lesson!(
        "vancura",
        "rook_endings",
        "Vancura: side checks",
        "8/8/8/R6k/8/6P1/6K1/1r6 b - - 0 1",
        Goal::Draw,
        "Attack a far-advanced rook pawn from the side. Keep checking from a distance and attack the pawn when the enemy king hides in front of it.",
        "Hold a drawn tablebase position with Black."
    ),
    lesson!(
        "cutting-king-off",
        "rook_endings",
        "Cut the king off",
        "8/8/8/8/8/4k3/8/R3K2R w - - 0 1",
        Goal::Win,
        "A rook can imprison the enemy king behind a rank or file. Make the cut first, bring your own king up, and use the second rook to tighten the net.",
        "Win by keeping the enemy king cut off from the action."
    ),
    lesson!(
        "wrong-coloured-bishop",
        "minor_piece_endings",
        "Wrong-coloured bishop",
        "7k/7P/8/8/8/8/3B4/6K1 w - - 0 1",
        Goal::Draw,
        "The bishop cannot control the promotion square of a rook pawn on the opposite-coloured diagonal. The defender can sit in the corner; avoid stalemate tricks that throw away the draw.",
        "Keep the position drawn; promotion is not required."
    ),
    lesson!(
        "knight-against-pawn",
        "minor_piece_endings",
        "Knight against a pawn",
        "8/8/8/8/3k4/8/3p4/3K1N2 w - - 0 1",
        Goal::Draw,
        "A knight can sacrifice itself for the last pawn to make a draw. Calculate the promotion race and remember that king and knight alone cannot checkmate.",
        "Eliminate the last pawn or otherwise hold the draw."
    ),
    lesson!(
        "queen-against-pawn",
        "queen_endings",
        "Queen against a seventh-rank pawn",
        "8/8/8/8/8/3k4/3p4/Q5K1 w - - 0 1",
        Goal::Win,
        "Approach with checks until the enemy king is forced in front of its pawn. Use that lost tempo to bring your king closer; a central pawn gives fewer stalemate resources than a rook or bishop pawn.",
        "Stop the pawn and win with the queen."
    ),
];

pub fn lessons() -> &'static [Lesson] {
    LESSONS
}

pub fn lesson(id: &str) -> Option<&'static Lesson> {
    LESSONS.iter().find(|lesson| lesson.id == id)
}
