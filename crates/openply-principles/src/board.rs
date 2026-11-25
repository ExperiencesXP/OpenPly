//! Board facts the rules read: piece values, mobility, centre control, pawn structure, king
//! shelter and a static exchange evaluation. Everything is computed from the actual board.

use shakmaty::attacks::pawn_attacks;
use shakmaty::{Bitboard, Board, Chess, Color, File, Move, Piece, Position, Role, Square};

/// Piece value in pawn units (the grading scale).
pub(crate) fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 0,
    }
}

pub(crate) fn role_name(role: Role) -> &'static str {
    match role {
        Role::Pawn => "pawn",
        Role::Knight => "knight",
        Role::Bishop => "bishop",
        Role::Rook => "rook",
        Role::Queen => "queen",
        Role::King => "king",
    }
}

pub(crate) fn file_letter(sq: Square) -> char {
    (b'a' + u32::from(sq.file()) as u8) as char
}

/// 0 = own back rank .. 7 = the opponent's back rank.
pub(crate) fn relative_rank(color: Color, sq: Square) -> u32 {
    let rank = u32::from(sq.rank());
    if color == Color::White {
        rank
    } else {
        7 - rank
    }
}

pub(crate) fn pieces(board: &Board, color: Color, role: Role) -> Bitboard {
    board.by_piece(Piece { color, role })
}

// ---------------------------------------------------------------------------------------------
// Development
// ---------------------------------------------------------------------------------------------

fn home_squares(color: Color, role: Role) -> [Square; 2] {
    match (color, role) {
        (Color::White, Role::Knight) => [Square::B1, Square::G1],
        (Color::White, _) => [Square::C1, Square::F1],
        (Color::Black, Role::Knight) => [Square::B8, Square::G8],
        (Color::Black, _) => [Square::C8, Square::F8],
    }
}

/// Knights and bishops of `color` still on their starting squares, in a fixed order.
pub(crate) fn undeveloped(board: &Board, color: Color) -> Vec<(Square, Role)> {
    let mut out = Vec::new();
    for role in [Role::Knight, Role::Bishop] {
        for sq in home_squares(color, role) {
            if board.piece_at(sq) == Some(Piece { color, role }) {
                out.push((sq, role));
            }
        }
    }
    out
}

/// Whether `from` is a starting square of a knight or bishop of `color` (a development move).
pub(crate) fn is_home_square(color: Color, role: Role, from: Square) -> bool {
    matches!(role, Role::Knight | Role::Bishop) && home_squares(color, role).contains(&from)
}

// ---------------------------------------------------------------------------------------------
// Attacks, mobility, safety
// ---------------------------------------------------------------------------------------------

pub(crate) fn pawn_attack_set(board: &Board, color: Color) -> Bitboard {
    let mut set = Bitboard::EMPTY;
    for sq in pieces(board, color, Role::Pawn) {
        set |= pawn_attacks(color, sq);
    }
    set
}

/// Squares the piece on `sq` attacks that it could move to without being taken by a pawn:
/// not occupied by its own side and not covered by an enemy pawn.
pub(crate) fn mobility(board: &Board, sq: Square, color: Color) -> u32 {
    let reach = board.attacks_from(sq) & !board.by_color(color);
    let safe = reach & !pawn_attack_set(board, color.other());
    safe.count() as u32
}

/// Whether the piece of `color` on `sq` is under a real threat: attacked by a cheaper piece, or
/// attacked while nothing defends it.
pub(crate) fn threatened(board: &Board, sq: Square, color: Color) -> bool {
    let Some(piece) = board.piece_at(sq) else {
        return false;
    };
    let occupied = board.occupied();
    let attackers = board.attacks_to(sq, color.other(), occupied);
    if attackers.is_empty() {
        return false;
    }
    let cheapest = attackers
        .into_iter()
        .filter_map(|a| board.role_at(a))
        .map(value)
        .min()
        .unwrap_or(i32::MAX);
    let defended = board.attacks_to(sq, color, occupied).any();
    cheapest < value(piece.role) || !defended
}

pub(crate) fn material(board: &Board, color: Color) -> i32 {
    [
        Role::Pawn,
        Role::Knight,
        Role::Bishop,
        Role::Rook,
        Role::Queen,
    ]
    .into_iter()
    .map(|role| value(role) * pieces(board, color, role).count() as i32)
    .sum()
}

// ---------------------------------------------------------------------------------------------
// Centre
// ---------------------------------------------------------------------------------------------

pub(crate) const CENTRE: [Square; 4] = [Square::D4, Square::E4, Square::D5, Square::E5];

/// Attacks on the four central squares plus two points per own pawn standing on one: pieces that
/// aim at the centre count, so hypermodern setups are not penalised.
pub(crate) fn centre_control(board: &Board, color: Color) -> i32 {
    let occupied = board.occupied();
    CENTRE
        .iter()
        .map(|&sq| {
            let attacks = board.attacks_to(sq, color, occupied).count() as i32;
            let holds = i32::from(board.piece_at(sq) == Some(pawn(color)));
            attacks + 2 * holds
        })
        .sum()
}

fn pawn(color: Color) -> Piece {
    Piece {
        color,
        role: Role::Pawn,
    }
}

pub(crate) fn centre_pawns(board: &Board, color: Color) -> Vec<Square> {
    CENTRE
        .iter()
        .copied()
        .filter(|&sq| board.piece_at(sq) == Some(pawn(color)))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Pawn structure
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Structure {
    /// Pawns with no friendly pawn on an adjacent file.
    pub isolated: Vec<Square>,
    /// Extra pawns beyond the first on a file (squares of the rear pawns).
    pub doubled: Vec<Square>,
    pub islands: u32,
    /// Pawns defended by another pawn.
    pub supported: u32,
}

pub(crate) fn structure(board: &Board, color: Color) -> Structure {
    let pawns = pieces(board, color, Role::Pawn);
    let mut per_file = [0u32; 8];
    for sq in pawns {
        per_file[u32::from(sq.file()) as usize] += 1;
    }
    let has = |f: i32| (0..8).contains(&f) && per_file[f as usize] > 0;
    let mut isolated = Vec::new();
    let mut doubled = Vec::new();
    let mut supported = 0;
    let own_attacks = pawn_attack_set(board, color);
    for sq in pawns {
        let f = u32::from(sq.file()) as i32;
        if !has(f - 1) && !has(f + 1) {
            isolated.push(sq);
        }
        if own_attacks.contains(sq) {
            supported += 1;
        }
    }
    for (f, &count) in per_file.iter().enumerate() {
        if count > 1 {
            // The rear pawns of the file are the doubled ones.
            let mut on_file: Vec<Square> = pawns
                .into_iter()
                .filter(|s| u32::from(s.file()) as usize == f)
                .collect();
            on_file.sort_by_key(|&s| relative_rank(color, s));
            doubled.extend(on_file.into_iter().take(count as usize - 1));
        }
    }
    let mut islands = 0;
    let mut in_island = false;
    for count in per_file {
        if count > 0 && !in_island {
            islands += 1;
        }
        in_island = count > 0;
    }
    Structure {
        isolated,
        doubled,
        islands,
        supported,
    }
}

/// A file without a pawn of `color`.
pub(crate) fn no_own_pawn(board: &Board, color: Color, file: File) -> bool {
    (pieces(board, color, Role::Pawn) & Bitboard::from_file(file)).is_empty()
}

/// A file without any pawn.
pub(crate) fn fully_open(board: &Board, file: File) -> bool {
    (board.pawns() & Bitboard::from_file(file)).is_empty()
}

// ---------------------------------------------------------------------------------------------
// King shelter
// ---------------------------------------------------------------------------------------------

/// Own pawns on the king's file and the two neighbouring files, one or two ranks in front of it.
pub(crate) fn shield(board: &Board, color: Color) -> Vec<Square> {
    let Some(king) = board.king_of(color) else {
        return Vec::new();
    };
    let kf = u32::from(king.file()) as i32;
    let kr = relative_rank(color, king);
    pieces(board, color, Role::Pawn)
        .into_iter()
        .filter(|&p| {
            let pf = u32::from(p.file()) as i32;
            let pr = relative_rank(color, p);
            (pf - kf).abs() <= 1 && (pr == kr + 1 || pr == kr + 2)
        })
        .collect()
}

/// Enemy knights, bishops, rooks and queens that attack the king's square or a square next to it.
pub(crate) fn king_attackers(board: &Board, color: Color) -> Vec<(Square, Role)> {
    let Some(king) = board.king_of(color) else {
        return Vec::new();
    };
    let zone = shakmaty::attacks::king_attacks(king) | Bitboard::from_square(king);
    let enemy = color.other();
    let mut out = Vec::new();
    for role in [Role::Queen, Role::Rook, Role::Bishop, Role::Knight] {
        for sq in pieces(board, enemy, role) {
            if (board.attacks_from(sq) & zone).any() {
                out.push((sq, role));
            }
        }
    }
    out
}

// ---------------------------------------------------------------------------------------------
// Static exchange evaluation
// ---------------------------------------------------------------------------------------------

/// Net material (pawn units) the side to move wins by playing the capture `mv` and then both
/// sides recapturing with their cheapest legal attacker until one stands pat. Negative when the
/// capture loses material, 0 for a non-capture. Recaptures are legal moves, so a pinned piece
/// never defends and an x-ray attacker appears exactly when it should.
pub(crate) fn capture_gain(position: &Chess, mv: Move) -> i32 {
    if mv.capture().is_none() {
        return 0;
    }
    let target = mv.to();
    let mut position = position.clone();
    let mut sequence: Vec<i32> = Vec::new();
    let mut pending = Some(mv);
    while sequence.len() < 16 {
        let capture = match pending.take() {
            Some(mv) => mv,
            None => match cheapest_capture(&position, target) {
                Some(mv) => mv,
                None => break,
            },
        };
        sequence.push(capture.capture().map(value).unwrap_or(0));
        let Ok(next) = position.clone().play(capture) else {
            break;
        };
        position = next;
    }
    let mut gain = 0i32;
    for taken in sequence.iter().rev() {
        gain = taken - gain.max(0);
    }
    gain
}

fn cheapest_capture(position: &Chess, square: Square) -> Option<Move> {
    let board = position.board();
    position
        .legal_moves()
        .into_iter()
        .filter(|mv| mv.to() == square && mv.capture().is_some())
        .min_by_key(|mv| {
            mv.from()
                .and_then(|from| board.piece_at(from))
                .map_or(i32::MAX, |piece| value(piece.role))
        })
}

/// Squares on the back rank of `color`'s opponent are rank 7 relative; used to exempt 7th-rank
/// rook invasions.
pub(crate) fn on_seventh(color: Color, sq: Square) -> bool {
    relative_rank(color, sq) == 6
}
