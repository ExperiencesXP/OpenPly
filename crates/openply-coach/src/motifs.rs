//! Tactical motif detection on a position + line: fork, pin, skewer, discovered attack,
//! hanging piece, back-rank weakness, mate threat, trapped piece, overloaded defender,
//! promotion threat, and the patterns that need a look at the reply (`motifs/patterns.rs`). Returns
//! stable string ids used in `PlyAnalysis::motifs`.
//!
//! # Stable ids
//!
//! [`MOTIF_IDS`] lists every id this module emits. They are the durable contract: the coach, the
//! tactics collection and the JSON export key off these strings, so they never change without a
//! version bump.
//!
//! # Semantics
//!
//! [`detect`] describes the motifs *created by the moves of the line*: for every ply it examines
//! the position after the move and reports what the side that just moved now has — a fork its new
//! piece controls, an opponent piece left loose, a mate it threatens next move, and so on.
//! [`detect_threats`] describes what the side to move in a single position threatens, which is
//! what the coach needs for the opponent's reply after your move.
//!
//! Detection uses attack maps and short legal continuations. It
//! decides *what to talk about*, and the engine evaluation decides how much the move cost.
//! Over-calls are therefore possible and are confined by narrow rules, each documented on the
//! function that implements it.

use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{
    CastlingMode, Chess, Color, EnPassantMode, FromSetup, Piece, Position, Role, Square,
};

pub(crate) mod describe;
pub(crate) mod patterns;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Motif {
    pub id: &'static str,
    /// Squares involved (attacker first), for arrows.
    pub squares: Vec<String>,
}

/// Every id [`detect`] can emit, most forcing first (this is also the sort order).
pub const MOTIF_IDS: [&str; 22] = [
    "mate_threat",
    "back_rank_threat",
    "promotion_threat",
    "double_check",
    "discovered_check",
    "decoy",
    "deflection",
    "removed_defender",
    "interference",
    "zugzwang",
    "fork",
    "pin_absolute",
    "pin_relative",
    "skewer",
    "discovered_attack",
    "intermezzo",
    "battery",
    "x_ray",
    "desperado",
    "hanging_piece",
    "trapped_piece",
    "overloaded_defender",
];

/// Motifs created by playing `line` (UCI) from `fen`; looks at most `max_plies` deep.
///
/// Unparsable FENs and illegal moves stop the walk; whatever was found up to the legal prefix is
/// returned, so a truncated engine line never loses the motifs it did create.
pub fn detect(fen: &str, line: &[String], max_plies: usize) -> Vec<Motif> {
    let mut found: Vec<Motif> = Vec::new();
    let Some(mut pos) = parse_position(fen) else {
        return found;
    };
    for uci in line.iter().take(line.len().min(max_plies)) {
        let Some(mv) = crate::brilliant::move_in(&pos, uci) else {
            break;
        };
        let Some(after) = play(&pos, mv) else { break };
        let mut motifs: Vec<Motif> = Vec::new();
        created_by_move(&pos, &after, mv, &mut motifs);
        add(&mut found, motifs);
        pos = after;
    }
    found
}

/// What the side to move in `fen` threatens: mate in one (including a back-rank mate), a
/// promotion next move, and every opponent piece that is attacked and insufficiently defended.
///
/// No move is played, so this never claims a motif that a move created.
pub fn detect_threats(fen: &str) -> Vec<Motif> {
    let mut found: Vec<Motif> = Vec::new();
    let Some(pos) = parse_position(fen) else {
        return found;
    };
    let attacker = pos.turn();
    let mut motifs: Vec<Motif> = Vec::new();
    threats(&pos, attacker, &mut motifs);
    hanging_pieces(&pos, attacker, &mut motifs);
    add(&mut found, motifs);
    found
}

/// The first motif with `id`, which is what the coach's visual buttons key off.
pub fn contains<'a>(motifs: &'a [Motif], id: &str) -> Option<&'a Motif> {
    motifs.iter().find(|m| m.id == id)
}

// ---------------------------------------------------------------------------------------------
// Detection
// ---------------------------------------------------------------------------------------------

/// Motifs the move `before -> after` created for `mover`.
fn created_by_move(before: &Chess, after: &Chess, mv: shakmaty::Move, out: &mut Vec<Motif>) {
    let mover = before.turn();
    let mut previous = Vec::new();
    pins_and_skewers(before, mover, &mut previous);
    pins_and_skewers(after, mover, out);
    // Sliding along the same pin or playing elsewhere doesn't create it again, and a slider that
    // the opponent can immediately capture profitably (for example, on an exchange like 4.Bxc6 or
    // Qxg6) is not holding a piece in a pin or a skewer.
    let sound_pinner = |attacker: &str| -> bool {
        let Ok(attacker_sq) = Square::from_ascii(attacker.as_bytes()) else {
            return false;
        };
        !after.capture_moves().into_iter().any(|cap| {
            cap.to() == attacker_sq && openply_analysis::see::capture_gain(after, cap) > 0
        })
    };
    out.retain(|m| {
        !matches!(m.id, "pin_absolute" | "pin_relative" | "skewer")
            || (m.squares.first().is_some_and(|sq| sound_pinner(sq))
                && !previous
                    .iter()
                    .any(|old| old.id == m.id && old.squares[1..] == m.squares[1..]))
    });
    if let Some(fork) = fork(before, after, mv) {
        out.push(fork);
    }
    discovered_attack(before, after, mover, out);
    hanging_pieces(after, mover, out);
    trapped_pieces(after, mover, out);
    overloaded_defenders(after, mover, out);
    threats(after, mover, out);
    patterns::created(before, after, mv, out);
}

/// Mate in one and promotion threats for `attacker`, who is *not* the side to move.
///
/// When the defender is in check the "if the opponent did nothing" position does not exist (the
/// attacker cannot be to move while the defender's king is attacked), so the threat is read the
/// way a check actually plays: it counts only when it survives every legal answer to the check.
/// Checkmate and stalemate threaten nothing.
fn threats(pos: &Chess, attacker: Color, out: &mut Vec<Motif>) {
    if pos.is_game_over() {
        return;
    }
    if pos.turn() != attacker && pos.is_check() {
        let mut common: Option<Vec<Motif>> = None;
        for reply in pos.legal_moves() {
            let Some(next) = play(pos, reply) else {
                continue;
            };
            let mut found = Vec::new();
            direct_threats(&next, attacker, &mut found);
            let kept = match common {
                None => found,
                Some(previous) => previous
                    .into_iter()
                    .filter(|motif| found.contains(motif))
                    .collect(),
            };
            let empty = kept.is_empty();
            common = Some(kept);
            if empty {
                break;
            }
        }
        out.extend(common.unwrap_or_default());
        return;
    }
    direct_threats(pos, attacker, out);
}

/// [`threats`] for a position where the attacker could move next if it were its turn.
fn direct_threats(pos: &Chess, attacker: Color, out: &mut Vec<Motif>) {
    let Some(hypothetical) = with_turn(pos, attacker) else {
        return;
    };
    let defender = attacker.other();
    let mut mate_seen = false;
    let mut promotion_seen = false;
    for m in hypothetical.legal_moves() {
        if !promotion_seen && m.promotion().is_some() {
            promotion_seen = true;
            if let Some(from) = m.from() {
                out.push(Motif {
                    id: "promotion_threat",
                    squares: vec![sq(from), sq(m.to())],
                });
            }
        }
        if mate_seen {
            continue;
        }
        let Some(after) = play(&hypothetical, m) else {
            continue;
        };
        if after.is_checkmate() {
            mate_seen = true;
            let Some(from) = m.from() else {
                continue;
            };
            out.push(Motif {
                id: "mate_threat",
                squares: vec![sq(from), sq(m.to())],
            });
            if is_back_rank_mate(pos, m.to(), defender) {
                out.push(Motif {
                    id: "back_rank_threat",
                    squares: vec![sq(from), sq(m.to())],
                });
            }
        }
    }
}

/// A new double attack by the moved piece. Only call it a fork when every legal
/// reply leaves a profitable capture of one of the named targets by that piece.
fn fork(before: &Chess, after: &Chess, mv: shakmaty::Move) -> Option<Motif> {
    let from = mv.from()?;
    let to = mv.to();
    let board = after.board();
    let attacker = board.piece_at(to)?;
    if mv.is_castle() || attacker.role == Role::King {
        return None;
    }
    let enemy = after.turn();
    let mut targets: Vec<_> = (board.attacks_from(to) & board.by_color(enemy) & !board.pawns())
        .into_iter()
        .filter(|&sq| {
            board
                .role_at(sq)
                .is_some_and(|role| value(role) > value(attacker.role))
                || board.attacks_to(sq, enemy, board.occupied()).is_empty()
        })
        .collect();
    if targets.len() < 2 {
        return None;
    }
    // A pin to our own king can make a geometric target impossible to take.
    if !after.is_check() {
        let threat = after.clone().swap_turn().ok()?;
        let captures = threat.capture_moves();
        targets.retain(|sq| {
            captures.iter().any(|&capture| {
                capture.from() == Some(to)
                    && capture.to() == *sq
                    && openply_analysis::see::capture_gain(&threat, capture) > 0
            })
        });
    }
    targets.sort_by_key(|&sq| std::cmp::Reverse(board.role_at(sq).map(value)));
    targets.truncate(2);
    if targets.len() < 2
        || (mv.promotion().is_none()
            && targets
                .iter()
                .all(|&sq| before.board().attacks_from(from).contains(sq)))
    {
        return None;
    }
    let replies = after.legal_moves();
    if replies.is_empty()
        || !replies.into_iter().all(|reply| {
            let mut next = after.clone();
            next.play_unchecked(reply);
            next.capture_moves().into_iter().any(|capture| {
                capture.from() == Some(to)
                    && targets.contains(&capture.to())
                    && board.piece_at(capture.to()) == next.board().piece_at(capture.to())
                    && openply_analysis::see::capture_gain(&next, capture)
                        > reply.capture().map_or(0, value)
            })
        })
    {
        return None;
    }
    let mut squares = vec![sq(to)];
    squares.extend(targets.into_iter().map(sq));
    Some(Motif {
        id: "fork",
        squares,
    })
}

/// If the front piece stepped aside, could this slider really win material
/// on the rear square? The slider may itself be pinned to its king.
fn relative_pin(pos: &Chess, mover: Color, from: Square, front: Square, back: Square) -> bool {
    let mut setup = pos.to_setup(EnPassantMode::Legal);
    setup.board.discard_piece_at(front);
    setup.turn = mover;
    setup.ep_square = None;
    let Ok(open) = Chess::from_setup(setup, CastlingMode::Standard) else {
        return false;
    };
    let capture = UciMove::Normal {
        from,
        to: back,
        promotion: None,
    };
    capture
        .to_move(&open)
        .is_ok_and(|mv| openply_analysis::see::capture_gain(&open, mv) > 0)
}

/// Pins and skewers on the mover's own sliders.
///
/// Walking each ray out from a slider, the first two occupied squares decide the motif: a king
/// behind the front piece is an absolute pin, a more valuable piece behind it a relative pin, and
/// a more valuable piece *in front* a skewer.
fn pins_and_skewers(pos: &Chess, mover: Color, out: &mut Vec<Motif>) {
    let board = pos.board();
    for (from, piece) in board.iter() {
        if piece.color != mover {
            continue;
        }
        let Some(directions) = slider_directions(piece.role) else {
            continue;
        };
        for (df, dr) in directions {
            let mut front: Option<(Square, Piece)> = None;
            let mut current = from;
            while let Some(next) = step(current, *df, *dr) {
                current = next;
                let Some(occupant) = board.piece_at(next) else {
                    continue;
                };
                match front {
                    None => {
                        if occupant.color == mover {
                            break;
                        }
                        front = Some((next, occupant));
                    }
                    Some((front_sq, front_piece)) => {
                        // A pawn pinned to a queen is noise in the copy, so only pieces worth a
                        // real amount (or a pin to the king) are reported.
                        let worth_reporting =
                            front_piece.role != Role::Pawn || occupant.role == Role::King;
                        if occupant.color != mover && worth_reporting {
                            let id = if occupant.role == Role::King {
                                Some("pin_absolute")
                            } else if value(occupant.role) > value(front_piece.role)
                                && relative_pin(pos, mover, from, front_sq, next)
                            {
                                Some("pin_relative")
                            } else if value(front_piece.role) > value(occupant.role) {
                                Some("skewer")
                            } else {
                                None
                            };
                            if let Some(id) = id {
                                out.push(Motif {
                                    id,
                                    squares: vec![sq(from), sq(front_sq), sq(next)],
                                });
                            }
                        }
                        break;
                    }
                }
            }
        }
    }
}

/// A slider that already stood on its square now attacks a valuable target it did not reach
/// before the move, because the moved piece vacated the line.
fn discovered_attack(before: &Chess, after: &Chess, mover: Color, out: &mut Vec<Motif>) {
    let before_board = before.board();
    let after_board = after.board();
    let them = mover.other();
    for (square, piece) in after_board.iter() {
        if piece.color != mover || slider_directions(piece.role).is_none() {
            continue;
        }
        // Only a piece that did not move can uncover an attack.
        if before_board.piece_at(square) != Some(piece) {
            continue;
        }
        let opened = after_board.attacks_from(square) & !before_board.attacks_from(square);
        let fresh = opened & after_board.by_color(them);
        let Some(target) = fresh
            .into_iter()
            .filter(|t| {
                after_board
                    .role_at(*t)
                    .is_some_and(|r| r == Role::King || value(r) >= 3)
            })
            .max_by_key(|t| after_board.role_at(*t).map(value).unwrap_or(0))
        else {
            continue;
        };
        out.push(Motif {
            id: "discovered_attack",
            squares: vec![sq(square), sq(target)],
        });
    }
}

/// Opponent pieces the mover attacks and that are insufficiently defended.
///
/// Only knights and up count: a coach sentence about a loose pawn on every other move is noise, and
/// a pawn that can be picked off is already covered by the engine's evaluation. "Insufficiently
/// defended" is decided by static exchange ([`en_prise`]): the mover wins material by taking it,
/// which covers an undefended piece and a defended piece attacked by something cheaper.
fn hanging_pieces(pos: &Chess, mover: Color, out: &mut Vec<Motif>) {
    let board = pos.board();
    let occupied = board.occupied();
    for (target_sq, target) in board.iter() {
        // A king is never "hanging": an attack on it is a check, which has its own wording.
        if target.color == mover || target.role == Role::King || value(target.role) < 3 {
            continue;
        }
        let attackers = board.attacks_to(target_sq, mover, occupied);
        if attackers.is_empty() {
            continue;
        }
        let Some(cheapest_attacker) = attackers
            .into_iter()
            .min_by_key(|s| board.role_at(*s).map(value).unwrap_or(100))
        else {
            continue;
        };
        if en_prise(pos, mover, target_sq) {
            out.push(Motif {
                id: "hanging_piece",
                squares: vec![sq(cheapest_attacker), sq(target_sq)],
            });
        }
    }
}

/// An attacked opponent piece (knight or bigger) that is in danger where it stands and has no
/// square it can move to safely.
///
/// The destinations are the piece's own reach on the board, not the side's legal moves: a piece
/// that cannot move this turn only because its king is in check, or because it is pinned, is
/// stuck, not trapped. A destination is safe when the piece would not be en prise there (not
/// attacked, or defended and attacked only by pieces worth at least as much), or when it takes a
/// piece worth at least as much as itself. A piece with no attacker is merely blocked.
fn trapped_pieces(pos: &Chess, mover: Color, out: &mut Vec<Motif>) {
    let board = pos.board();
    let occupied = board.occupied();
    let them = mover.other();
    for (from, piece) in board.iter() {
        if piece.color != them || matches!(piece.role, Role::Pawn | Role::King) {
            continue;
        }
        let attackers = board.attacks_to(from, mover, occupied);
        if attackers.is_empty() || !statically_en_prise(board, from, piece, mover) {
            continue;
        }
        let destinations = board.attacks_from(from) & !board.by_color(them);
        if destinations
            .into_iter()
            .any(|to| safe_destination(board, from, to, piece, mover))
        {
            continue;
        }
        let mut squares = Vec::new();
        if let Some(cheapest) = attackers
            .into_iter()
            .min_by_key(|s| board.role_at(*s).map(value).unwrap_or(100))
        {
            squares.push(sq(cheapest));
        }
        squares.push(sq(from));
        out.push(Motif {
            id: "trapped_piece",
            squares,
        });
    }
}

/// Whether `piece` would be safe on `to` after moving there from `from`.
fn safe_destination(
    board: &shakmaty::Board,
    from: Square,
    to: Square,
    piece: Piece,
    attacker: Color,
) -> bool {
    if board
        .role_at(to)
        .is_some_and(|taken| taken != Role::King && value(taken) >= value(piece.role))
    {
        return true;
    }
    let mut moved = board.clone();
    moved.discard_piece_at(from);
    moved.set_piece_at(to, piece);
    !statically_en_prise(&moved, to, piece, attacker)
}

/// Board-only danger test: `attacker` attacks the piece on `square` and it is either undefended or
/// attacked by something cheaper than itself.
fn statically_en_prise(
    board: &shakmaty::Board,
    square: Square,
    piece: Piece,
    attacker: Color,
) -> bool {
    let occupied = board.occupied();
    let Some(cheapest) = board
        .attacks_to(square, attacker, occupied)
        .into_iter()
        .filter_map(|s| board.role_at(s))
        .map(value)
        .min()
    else {
        return false;
    };
    let defended = board.attacks_to(square, piece.color, occupied).any();
    !defended || cheapest < value(piece.role)
}

/// Whether `attacker` wins material by taking the piece on `square`, by static exchange
/// evaluation when the position can be put with `attacker` to move, else by the board-only test
/// (the defender is in check, so the attacker cannot be to move in a legal position).
pub(crate) fn en_prise(pos: &Chess, attacker: Color, square: Square) -> bool {
    let board = pos.board();
    let Some(piece) = board.piece_at(square) else {
        return false;
    };
    if piece.color == attacker || piece.role == Role::King {
        return false;
    }
    match with_turn(pos, attacker) {
        Some(turned) => turned.capture_moves().into_iter().any(|capture| {
            capture.to() == square && openply_analysis::see::capture_gain(&turned, capture) > 0
        }),
        None => statically_en_prise(board, square, piece, attacker),
    }
}

/// An opponent piece that is the only defender of two or more of its own attacked pieces.
fn overloaded_defenders(pos: &Chess, mover: Color, out: &mut Vec<Motif>) {
    let board = pos.board();
    let occupied = board.occupied();
    let them = mover.other();
    for (defender_sq, defender) in board.iter() {
        if defender.color != them {
            continue;
        }
        let mut duties: Vec<Square> = Vec::new();
        for (guarded_sq, guarded) in board.iter() {
            // An attacked king is in check, not a duty another piece can be overloaded with.
            if guarded.color != them || guarded_sq == defender_sq || guarded.role == Role::King {
                continue;
            }
            if !board.attacks_to(guarded_sq, mover, occupied).any() {
                continue;
            }
            let defenders = board.attacks_to(guarded_sq, them, occupied);
            if defenders.count() == 1 && defenders.contains(defender_sq) {
                duties.push(guarded_sq);
            }
        }
        if duties.len() < 2 {
            continue;
        }
        let mut squares = vec![sq(defender_sq)];
        squares.extend(duties.iter().take(2).map(|s| sq(*s)));
        out.push(Motif {
            id: "overloaded_defender",
            squares,
        });
    }
}

// ---------------------------------------------------------------------------------------------
// Position helpers
// ---------------------------------------------------------------------------------------------

/// Parses a FEN into a legal standard-chess position.
pub(crate) fn parse_position(fen: &str) -> Option<Chess> {
    let fen = Fen::from_ascii(fen.as_bytes()).ok()?;
    fen.into_position(CastlingMode::Standard).ok()
}

/// Plays a UCI move, if it is legal in `pos`.
pub(crate) fn play_uci(pos: &Chess, uci: &str) -> Option<Chess> {
    let uci = UciMove::from_ascii(uci.as_bytes()).ok()?;
    let mv = uci.to_move(pos).ok()?;
    play(pos, mv)
}

fn play(pos: &Chess, mv: shakmaty::Move) -> Option<Chess> {
    pos.clone().play(mv).ok()
}

/// The same position with `turn` to move and no en-passant target: the "if the opponent did
/// nothing" position used for one-move threat detection.
fn with_turn(pos: &Chess, turn: Color) -> Option<Chess> {
    if pos.turn() == turn {
        return Some(pos.clone());
    }
    let mut setup = pos.to_setup(EnPassantMode::Legal);
    setup.turn = turn;
    setup.ep_square = None;
    Chess::from_setup(setup, CastlingMode::Standard).ok()
}

/// True when the mating move lands on the defender's own back rank while its king sits there.
fn is_back_rank_mate(pos: &Chess, mating_move_to: Square, defender: Color) -> bool {
    let back_rank = match defender {
        Color::White => shakmaty::Rank::First,
        Color::Black => shakmaty::Rank::Eighth,
    };
    if mating_move_to.rank() != back_rank {
        return false;
    }
    pos.board()
        .by_color(defender)
        .into_iter()
        .filter(|s| pos.board().role_at(*s) == Some(Role::King))
        .any(|s| s.rank() == back_rank)
}

const ORTHOGONAL: [(i32, i32); 4] = [(1, 0), (-1, 0), (0, 1), (0, -1)];
const DIAGONAL: [(i32, i32); 4] = [(1, 1), (1, -1), (-1, 1), (-1, -1)];
const ALL_DIRECTIONS: [(i32, i32); 8] = [
    (1, 0),
    (-1, 0),
    (0, 1),
    (0, -1),
    (1, 1),
    (1, -1),
    (-1, 1),
    (-1, -1),
];

fn slider_directions(role: Role) -> Option<&'static [(i32, i32)]> {
    match role {
        Role::Rook => Some(&ORTHOGONAL),
        Role::Bishop => Some(&DIAGONAL),
        Role::Queen => Some(&ALL_DIRECTIONS),
        _ => None,
    }
}

fn step(from: Square, df: i32, dr: i32) -> Option<Square> {
    let file = from.file().to_u32() as i32 + df;
    let rank = from.rank().to_u32() as i32 + dr;
    if !(0..8).contains(&file) || !(0..8).contains(&rank) {
        return None;
    }
    Some(Square::from_coords(
        shakmaty::File::new(file as u32),
        shakmaty::Rank::new(rank as u32),
    ))
}

pub(crate) fn value(role: Role) -> i32 {
    match role {
        Role::Pawn => 1,
        Role::Knight | Role::Bishop => 3,
        Role::Rook => 5,
        Role::Queen => 9,
        Role::King => 100,
    }
}

fn sq(square: Square) -> String {
    square.to_string()
}

/// Appends `incoming` to `acc`, skipping duplicates, keeping at most twelve motifs in the order of
/// [`MOTIF_IDS`] so the most forcing one is always first.
fn add(acc: &mut Vec<Motif>, incoming: Vec<Motif>) {
    for motif in incoming {
        if acc
            .iter()
            .any(|m| m.id == motif.id && m.squares == motif.squares)
        {
            continue;
        }
        acc.push(motif);
    }
    acc.sort_by_key(|m| {
        MOTIF_IDS
            .iter()
            .position(|id| *id == m.id)
            .unwrap_or(MOTIF_IDS.len())
    });
    acc.truncate(12);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ids(motifs: &[Motif]) -> Vec<&'static str> {
        motifs.iter().map(|m| m.id).collect()
    }

    fn detect_line(fen: &str, line: &[&str]) -> Vec<Motif> {
        let line: Vec<String> = line.iter().map(|s| s.to_string()).collect();
        detect(fen, &line, line.len())
    }

    #[test]
    fn knight_fork_hits_the_king_and_the_rook() {
        let fen = "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1";
        let motifs = detect_line(fen, &["d5c7"]);
        let fork = contains(&motifs, "fork").expect("fork");
        assert_eq!(fork.squares[0], "c7");
        assert_eq!(fork.squares.len(), 3);
    }

    #[test]
    fn one_target_is_not_a_fork() {
        let fen = "r6k/8/8/3N4/8/8/8/4K3 w - - 0 1";
        let motifs = detect_line(fen, &["d5c7"]);
        assert!(!ids(&motifs).contains(&"fork"), "{motifs:?}");
    }

    #[test]
    fn pawn_fork_is_detected() {
        let fen = "4k3/8/2n1n3/8/3P4/8/8/7K w - - 0 1";
        let motifs = detect_line(fen, &["d4d5"]);
        assert!(ids(&motifs).contains(&"fork"), "{motifs:?}");
    }

    #[test]
    fn a_countercheck_can_save_both_fork_targets() {
        // After d5, ...Nd4+ from e6 forces White to answer the check.
        let fen = "4k3/8/2n1n3/8/3P4/5K2/8/8 w - - 0 1";
        assert!(contains(&detect_line(fen, &["d4d5"]), "fork").is_none());
    }

    #[test]
    fn a_move_along_an_existing_pin_does_not_create_it() {
        let fen = "4k3/8/2n5/8/B7/8/8/4K3 w - - 0 1";
        assert!(contains(&detect_line(fen, &["a4b5"]), "pin_absolute").is_none());
    }

    #[test]
    fn absolute_pin_against_the_king() {
        let fen = "4k3/8/2n5/8/8/8/4B3/4K3 w - - 0 1";
        let motifs = detect_line(fen, &["e2b5"]);
        let pin = contains(&motifs, "pin_absolute").expect("absolute pin");
        assert_eq!(pin.squares, vec!["b5", "c6", "e8"]);
    }

    #[test]
    fn recapturable_exchange_is_not_reported_as_a_pin() {
        // Ruy Lopez Exchange 4.Bxc6: d7 and b7 both recapture the bishop immediately.
        let fen = "r1bqkbnr/1ppp1ppp/p1n5/1B2p3/4P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 4";
        assert!(contains(&detect_line(fen, &["b5c6"]), "pin_absolute").is_none());
    }

    #[test]
    fn pinned_slider_cannot_threaten_the_queen_behind_a_knight() {
        let fen = "4r2k/8/6q1/3B1n2/8/8/8/4K3 w - - 0 1";
        assert!(contains(&detect_line(fen, &["d5e4"]), "pin_relative").is_none());
    }

    #[test]
    fn relative_pin_against_the_queen() {
        let fen = "3qk3/8/5n2/8/8/8/8/2B1K3 w - - 0 1";
        let motifs = detect_line(fen, &["c1g5"]);
        let pin = contains(&motifs, "pin_relative").expect("relative pin");
        assert_eq!(pin.squares, vec!["g5", "f6", "d8"]);
    }

    #[test]
    fn skewer_when_the_king_is_in_front() {
        let fen = "8/3q4/8/3k4/8/8/4K3/7R w - - 0 1";
        let motifs = detect_line(fen, &["h1d1"]);
        let skewer = contains(&motifs, "skewer").expect("skewer");
        assert_eq!(skewer.squares, vec!["d1", "d5", "d7"]);
    }

    #[test]
    fn discovered_attack_by_a_stationary_bishop() {
        let fen = "8/6q1/8/8/3N4/8/1B6/4K2k w - - 0 1";
        let motifs = detect_line(fen, &["d4e6"]);
        let discovered = contains(&motifs, "discovered_attack").expect("discovered attack");
        assert_eq!(discovered.squares, vec!["b2", "g7"]);
    }

    #[test]
    fn hanging_piece_when_the_target_has_no_defender() {
        let fen = "4k3/8/8/8/4n3/8/8/K6R w - - 0 1";
        let motifs = detect_line(fen, &["h1e1", "e8d8", "e1e2"]);
        let hanging = contains(&motifs, "hanging_piece").expect("hanging piece");
        assert_eq!(hanging.squares, vec!["e1", "e4"]);
    }

    #[test]
    fn defended_piece_is_not_hanging() {
        let fen = "4k3/8/8/3p4/2n5/1B6/8/4K3 w - - 0 1";
        let motifs = detect_line(fen, &["e1e2"]);
        assert!(!ids(&motifs).contains(&"hanging_piece"), "{motifs:?}");
    }

    #[test]
    fn mate_threat_is_reported() {
        let fen = "6k1/8/6K1/8/8/8/8/R7 w - - 0 1";
        let motifs = detect_line(fen, &["a1a7"]);
        assert!(ids(&motifs).contains(&"mate_threat"), "{motifs:?}");
    }

    #[test]
    fn back_rank_threat_is_reported() {
        let fen = "6k1/5ppp/8/8/8/8/8/R6K w - - 0 1";
        let motifs = detect_line(fen, &["a1a7"]);
        assert!(ids(&motifs).contains(&"back_rank_threat"), "{motifs:?}");
    }

    #[test]
    fn trapped_piece_has_no_safe_square() {
        let fen = "1n2k3/P7/2P5/1P6/8/8/8/4K3 w - - 0 1";
        let motifs = detect_line(fen, &["e1e2"]);
        let trapped = contains(&motifs, "trapped_piece").expect("trapped piece");
        assert_eq!(trapped.squares.last().map(String::as_str), Some("b8"));
    }

    #[test]
    fn a_check_never_calls_the_king_hanging() {
        let fen = "4k3/8/8/8/8/8/8/3QK3 w - - 0 1";
        let motifs = detect_line(fen, &["d1a4"]);
        assert!(!ids(&motifs).contains(&"hanging_piece"), "{motifs:?}");
    }

    #[test]
    fn a_piece_that_cannot_move_only_because_of_check_is_not_trapped() {
        // Re8+ leaves the rook on a5 without a legal move, but it is defended by b6, attacked only
        // by the queen, and has plenty of squares once the check is answered.
        let fen = "6k1/5pp1/1p5p/r7/8/8/3Q4/4R1K1 w - - 0 1";
        let motifs = detect_line(fen, &["e1e8"]);
        assert!(!ids(&motifs).contains(&"trapped_piece"), "{motifs:?}");
        assert!(!ids(&motifs).contains(&"hanging_piece"), "{motifs:?}");
    }

    #[test]
    fn a_pinned_piece_is_not_trapped_by_the_pin_alone() {
        // Ba4 pins the knight on d7 to the king and attacks it, but the knight is defended by the
        // king and cannot move only because of the pin.
        let fen = "4k3/3n4/8/8/8/1B6/8/4K3 w - - 0 1";
        let motifs = detect_line(fen, &["b3a4"]);
        assert!(!ids(&motifs).contains(&"trapped_piece"), "{motifs:?}");
    }

    #[test]
    fn a_defended_rook_attacked_by_a_pawn_is_hanging() {
        let fen = "4k3/8/3p4/2r5/8/1P6/8/4K3 w - - 0 1";
        let motifs = detect_line(fen, &["b3b4"]);
        let hanging = contains(&motifs, "hanging_piece").expect("rook en prise to a pawn");
        assert_eq!(hanging.squares, vec!["b4", "c5"]);
    }

    #[test]
    fn a_mate_threat_that_survives_the_answer_to_a_check_is_reported() {
        // Nf7+ forces Kg8, and then Ra8 is mate.
        let fen = "7k/8/3N2K1/8/8/8/8/R7 w - - 0 1";
        let motifs = detect_line(fen, &["d6f7"]);
        assert!(ids(&motifs).contains(&"mate_threat"), "{motifs:?}");
    }

    #[test]
    fn overloaded_defender_guards_two_pieces() {
        let fen = "4k3/8/8/1b2r3/2B1p3/3P4/8/4K3 w - - 0 1";
        let motifs = detect_line(fen, &["e1f1"]);
        let overloaded = contains(&motifs, "overloaded_defender").expect("overloaded defender");
        assert_eq!(overloaded.squares[0], "e5");
        assert_eq!(overloaded.squares.len(), 3);
    }

    #[test]
    fn promotion_threat_is_reported() {
        let fen = "8/6P1/8/8/8/8/8/4K2k w - - 0 1";
        let motifs = detect_line(fen, &["e1f1"]);
        assert!(ids(&motifs).contains(&"promotion_threat"), "{motifs:?}");
    }

    #[test]
    fn a_quiet_opening_move_reports_nothing() {
        let fen = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";
        let motifs = detect_line(fen, &["e2e4"]);
        assert!(motifs.is_empty(), "{motifs:?}");
    }

    #[test]
    fn invalid_fen_and_illegal_moves_are_tolerated() {
        assert!(detect("not a fen", &[], 4).is_empty());
        let fen = "4k3/8/8/8/8/8/8/4K3 w - - 0 1";
        assert!(detect_line(fen, &["e1e5"]).is_empty());
    }

    #[test]
    fn max_plies_bounds_the_walk() {
        let fen = "4k3/8/2n5/8/8/8/4B3/4K3 w - - 0 1";
        let line = vec!["e2b5".to_string(), "e8d8".to_string()];
        assert!(detect(fen, &line, 0).is_empty());
        assert!(contains(&detect(fen, &line, 1), "pin_absolute").is_some());
    }

    #[test]
    fn detect_threats_reports_the_side_to_moves_threats() {
        let fen = "6k1/5ppp/8/8/8/8/8/R6K w - - 0 1";
        let threats = detect_threats(fen);
        assert!(ids(&threats).contains(&"mate_threat"), "{threats:?}");
        assert!(ids(&threats).contains(&"back_rank_threat"), "{threats:?}");
    }
}
