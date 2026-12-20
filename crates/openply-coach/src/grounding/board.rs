//! Compact observations for teaching. Describe geometry, never infer history or a forced win.
use openply_analysis::book::OpeningBook;
use serde::{Deserialize, Serialize};
use shakmaty::{Bitboard, Chess, Color, File, Position, Rank, Role, Square};

use super::{color_name, epd};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BoardFacts {
    pub same_material_by_piece_type: bool,
    pub pieces: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub named_opening: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub book_moves_san: Vec<String>,
    pub central_pawn_contacts: Vec<String>,
    pub blocked_knight_development: Vec<String>,
}

impl BoardFacts {
    pub(super) fn new(position: &Chess) -> Self {
        let board = position.board();
        let key = epd(position);
        let book = OpeningBook::bundled();
        let mut pieces = Vec::new();
        let mut contacts = Vec::new();
        let mut blocked = Vec::new();
        for color in [Color::White, Color::Black] {
            let side = color_name(color);
            let describe = |sq| format!("{}{}", board.role_at(sq).unwrap().upper_char(), sq);
            let list = board
                .by_color(color)
                .into_iter()
                .map(describe)
                .collect::<Vec<_>>();
            pieces.push(format!("{side}: {}", list.join(" ")));
            // The two conventional development squares for knights still on their home squares.
            for (home, target) in [(File::B, File::C), (File::G, File::F)] {
                let knight = Square::from_coords(home, color.backrank());
                let square = Square::from_coords(target, color.relative_rank(Rank::Third));
                if board.piece_at(knight) == Some(Role::Knight.of(color))
                    && board.color_at(square) == Some(color)
                {
                    blocked.push(format!(
                        "{side} knight on {knight}: {} occupies {square}",
                        describe(square)
                    ));
                }
            }
            for sq in board.pawns() & Bitboard::CENTER {
                let relation = if board.color_at(sq) == Some(color) {
                    "supports"
                } else {
                    "attacks"
                };
                for from in board.attacks_to(sq, color, board.occupied()) {
                    contacts.push(format!("{side} {} {relation} {sq}", describe(from)));
                }
            }
        }
        Self {
            same_material_by_piece_type: Role::ALL.into_iter().all(|role| {
                board.by_piece(role.of(Color::White)).count()
                    == board.by_piece(role.of(Color::Black)).count()
            }),
            pieces,
            named_opening: book.lookup(&key).map(|opening| opening.name.clone()),
            // A sample of recorded continuations, in book order, never engine rankings.
            book_moves_san: book
                .continuations(&key)
                .iter()
                .take(8)
                .map(|m| m.san.clone())
                .collect(),
            central_pawn_contacts: contacts,
            blocked_knight_development: blocked,
        }
    }
}

/// Highlight geometric targets, including empty central squares. A pinned piece can still
/// attack a square in this sense. This says nothing about whether a capture would be sound.
pub(super) fn first_move_targets(position: &Chess, uci: &str) -> Vec<String> {
    let Some(mv) = super::uci_move(position, uci) else {
        return Vec::new();
    };
    if mv.is_castle() {
        // Castling moves two pieces and mv.to() denotes the rook's original square.
        return Vec::new();
    }
    let next = super::after(position, mv);
    let board = next.board();
    let targets = board.attacks_from(mv.to()) & (Bitboard::CENTER | board.by_color(next.turn()));
    targets.into_iter().map(|sq| sq.to_string()).collect()
}
