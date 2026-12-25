//! Why a checkmate is checkmate, read straight off the final position.
//!
//! A mated king has three ways out of check, and a mate closes all of them: take the checking piece,
//! put something in the way, or step to another square. [`anatomy`] finds what closes each one
//! (the piece guarding the checker, the pin on a would-be defender, the piece covering each flight
//! square, the king's own pieces in the way), and [`render`] turns that into one or two sentences:
//! "The king on g1 cannot take the queen on h2, because the bishop on c7 protects it, and nothing
//! else can take it. The king has no way out: f1 is covered by the bishop on a6, and its own pawns
//! on f2 and g2 are in the way."
//!
//! Anything the position does not account for (an en passant subtlety, a defender that is neither
//! pinned nor stuck) makes [`anatomy`] return `None`, and the coach keeps its plain mate sentence
//! rather than say something untrue.

use shakmaty::attacks::{aligned, between, king_attacks};
use shakmaty::{Bitboard, Board, Chess, Color, EnPassantMode, Move, Position, Rank, Role, Square};

use crate::copy::Slots;
use crate::helpers::value;
pub(crate) use crate::mate_patterns::{LastMove, Pattern, Recent};
use crate::prose::{self, Part, Prose, square, word};

/// How the mating move itself delivered the mate, when that is worth a sentence of its own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mechanism {
    /// O-O# or O-O-O#: the rook gives the check from `rook`.
    Castling { rook: Square },
    /// An en passant capture onto `to`.
    EnPassant { to: Square },
    /// The pawn promoted to something other than a queen; `mates` when the new piece is the one
    /// and only checker.
    Underpromotion { role: Role, mates: bool },
    /// Two pieces give check at once.
    DoubleCheck,
    /// The moved piece unmasked the checker behind it.
    Discovered { moved: Placed, checker: Placed },
}

/// A mate, explained: its anatomy, the named pattern it fits and how the final move delivered it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Mate {
    pub anatomy: Anatomy,
    pub pattern: Option<Pattern>,
    /// How the move delivered it, in the order the sentences read (e.g. en passant, then the
    /// discovered check it opened).
    pub mechanisms: Vec<Mechanism>,
}

/// Explain the mate `mv` delivers from `before`. `recent` holds the two moves before it, for the
/// sequence patterns.
pub(crate) fn analyse(before: &Chess, mv: &Move, recent: &Recent) -> Option<Mate> {
    let mut after = before.clone();
    after.play_unchecked(*mv);
    let anatomy = anatomy(&after)?;
    let pattern = crate::mate_patterns::detect(&after, &anatomy, recent);
    let mechanisms = mechanisms(mv, &anatomy);
    Some(Mate {
        anatomy,
        pattern,
        mechanisms,
    })
}

fn mechanisms(mv: &Move, a: &Anatomy) -> Vec<Mechanism> {
    if let Move::Castle { king, rook } = *mv {
        let rook_to = Square::from_coords(
            if rook.file() > king.file() {
                shakmaty::File::F
            } else {
                shakmaty::File::D
            },
            king.rank(),
        );
        return vec![Mechanism::Castling { rook: rook_to }];
    }
    let mut out = Vec::new();
    if mv.is_en_passant() {
        out.push(Mechanism::EnPassant { to: mv.to() });
    }
    if let Some(role) = mv.promotion()
        && role != Role::Queen
    {
        out.push(Mechanism::Underpromotion {
            role,
            mates: a.checkers.as_slice() == [(role, mv.to())],
        });
    }
    if a.checkers.len() > 1 {
        out.push(Mechanism::DoubleCheck);
    } else if let (Some(checker), Some(from)) = (a.checkers.first(), mv.from())
        && checker.1 != mv.to()
    {
        // The piece that left `from` is the pawn even when it promoted on the way.
        out.push(Mechanism::Discovered {
            moved: (mv.role(), from),
            checker: *checker,
        });
    }
    out
}

/// A piece and where it stands.
pub(crate) type Placed = (Role, Square);

/// A defender that could have answered the check but is pinned to its own king.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pinned {
    pub piece: Placed,
    pub pinner: Placed,
}

/// Everything that makes the final position mate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Anatomy {
    pub king: Square,
    /// One checker, or two for a double check.
    pub checkers: Vec<Placed>,
    /// The checker stands next to the king, and this piece protects it.
    pub guard: Option<Placed>,
    /// In a double check, each checker next to the king with the piece that protects it.
    pub checker_guards: Vec<(Placed, Placed)>,
    /// Defenders that attack the checker but are pinned.
    pub pinned_capturers: Vec<Pinned>,
    /// The check could be blocked in principle (a slider with a gap).
    pub blockable: bool,
    /// Defenders that could reach a blocking square but are pinned.
    pub pinned_blockers: Vec<Pinned>,
    /// Flight squares and the piece chosen to name as covering them.
    pub covered: Vec<(Placed, Vec<Square>)>,
    /// The king's own pieces on its flight squares.
    pub own: Vec<Placed>,
}

/// Why the side to move is mated, or `None` when the position is not mate or does not explain
/// itself with captures, blocks, pins and covered squares.
pub(crate) fn anatomy(pos: &Chess) -> Option<Anatomy> {
    if !pos.is_checkmate() {
        return None;
    }
    let board = pos.board();
    let mated = pos.turn();
    let mating = mated.other();
    let king = board.king_of(mated)?;
    let occupied = board.occupied();
    let without_king = occupied.without(king);
    let checker_squares = pos.checkers();
    let checkers: Vec<Placed> = checker_squares
        .into_iter()
        .filter_map(|sq| board.role_at(sq).map(|role| (role, sq)))
        .collect();
    if checkers.is_empty() {
        return None;
    }

    let mut guard = None;
    let mut checker_guards = Vec::new();
    let mut pinned_capturers = Vec::new();
    let mut blockable = false;
    let mut pinned_blockers = Vec::new();
    let mut flight_exclude = Bitboard::EMPTY;

    if let [(checker_role, checker)] = checkers.as_slice() {
        let (checker_role, checker) = (*checker_role, *checker);
        if king_attacks(king).contains(checker) {
            let guards = board.attacks_to(checker, mating, without_king);
            guard = Some(cheapest(board, guards)?);
            flight_exclude = Bitboard::from(checker);
        }
        let capturers = board.attacks_to(checker, mated, occupied) & !board.kings();
        for piece in capturers {
            pinned_capturers.push(Pinned {
                piece: (board.role_at(piece)?, piece),
                pinner: pinner(board, piece, king, mating)?,
            });
        }
        // A pawn that just advanced two squares can also be taken en passant; in a mate that
        // capture is illegal, so the capturing pawn must be pinned (possibly along the rank, where
        // both pawns leave it at once).
        if checker_role == Role::Pawn
            && let Some(ep) = pos.ep_square(EnPassantMode::PseudoLegal)
        {
            let ep_capturers = board.attacks_to(ep, mated, occupied) & board.pawns();
            for piece in ep_capturers {
                let pin = pinner(board, piece, king, mating)
                    .or_else(|| rank_pinner(board, piece, checker, king, mating))?;
                pinned_capturers.push(Pinned {
                    piece: (Role::Pawn, piece),
                    pinner: pin,
                });
            }
        }
        let gap = between(checker, king);
        if is_slider(checker_role) && gap.any() {
            blockable = true;
            let mut blockers = Bitboard::EMPTY;
            for sq in gap {
                blockers |= board.attacks_to(sq, mated, occupied) & !board.pawns() & !board.kings();
                blockers |= pawn_pushers(board, sq, mated);
            }
            for piece in blockers {
                pinned_blockers.push(Pinned {
                    piece: (board.role_at(piece)?, piece),
                    pinner: pinner(board, piece, king, mating)?,
                });
            }
        }
    }

    if checkers.len() > 1 {
        for checker in &checkers {
            if king_attacks(king).contains(checker.1) {
                let guards = board.attacks_to(checker.1, mating, without_king);
                checker_guards.push((*checker, cheapest(board, guards)?));
                flight_exclude.add(checker.1);
            }
        }
    }

    let neighbours = king_attacks(king);
    let own: Vec<Placed> = (neighbours & board.by_color(mated))
        .into_iter()
        .filter_map(|sq| board.role_at(sq).map(|role| (role, sq)))
        .collect();
    let mut flights: Vec<(Square, Bitboard)> = Vec::new();
    for sq in neighbours & !board.by_color(mated) & !flight_exclude {
        let attackers = board.attacks_to(sq, mating, without_king);
        if attackers.is_empty() {
            return None;
        }
        flights.push((sq, attackers));
    }
    let covered = cover(board, &flights, &checkers)?;

    Some(Anatomy {
        king,
        checkers,
        guard,
        checker_guards,
        pinned_capturers,
        blockable,
        pinned_blockers,
        covered,
        own,
    })
}

/// The explanation of a final position alone, starting with a capital letter.
#[cfg(test)]
pub(crate) fn explain(pos: &Chess) -> Option<Vec<crate::Span>> {
    anatomy(pos).map(|a| join(render(&a)).english())
}

/// The whole explanation: the named pattern, how the move delivered it, then the anatomy.
pub(crate) fn render_mate(m: &Mate) -> Prose {
    let mut sentences = Vec::new();
    if let Some(pattern) = m.pattern {
        sentences.push(say(
            "This is {name}: {gloss}.",
            vec![
                ("name", word(pattern.name())),
                ("gloss", word(pattern.gloss())),
            ],
        ));
    }
    for mechanism in &m.mechanisms {
        sentences.push(match *mechanism {
            Mechanism::Castling { rook } => say(
                "It is delivered by castling: the rook lands on {sq} with check.",
                vec![("sq", square(rook).into())],
            ),
            Mechanism::EnPassant { to } => say(
                "It comes from an en passant capture on {sq}.",
                vec![("sq", square(to).into())],
            ),
            Mechanism::Underpromotion { role, mates } => say(
                if mates {
                    "The pawn promotes to a {p}, not a queen, and the {p} is what mates."
                } else {
                    "The pawn promotes to a {p}."
                },
                vec![("p", prose::piece(role))],
            ),
            Mechanism::Discovered { moved, checker } => say(
                "It is a discovered mate: the {p} leaves {sq} and uncovers {c}.",
                vec![
                    ("p", prose::piece(moved.0)),
                    ("sq", square(moved.1).into()),
                    ("c", piece(checker)),
                ],
            ),
            // The anatomy opens with the double check itself.
            Mechanism::DoubleCheck => continue,
        });
    }
    sentences.extend(render(&m.anatomy));
    join(sentences)
}

/// The pieces a board arrow should point from: the guard of the checker, and each piece that
/// covers flight squares, each as (from, to).
pub(crate) fn arrows(a: &Anatomy) -> Vec<(Square, Square)> {
    let mut out = Vec::new();
    if let (Some((_, guard)), Some((_, checker))) = (a.guard, a.checkers.first()) {
        out.push((guard, *checker));
    }
    for ((_, from), squares) in &a.covered {
        // The checker's own reach is already obvious from the check itself.
        if a.checkers.iter().any(|(_, sq)| sq == from) {
            continue;
        }
        if let Some(to) = squares.first() {
            out.push((*from, *to));
        }
    }
    out
}

fn is_slider(role: Role) -> bool {
    matches!(role, Role::Bishop | Role::Rook | Role::Queen)
}

/// The least valuable piece of a set (a king only when nothing else is there).
fn cheapest(board: &Board, pieces: Bitboard) -> Option<Placed> {
    pieces
        .into_iter()
        .filter_map(|sq| board.role_at(sq).map(|role| (role, sq)))
        .min_by_key(|(role, sq)| (value(*role), *sq))
}

/// The slider that pins `piece` to its king, if any.
fn pinner(board: &Board, piece: Square, king: Square, attacker: Color) -> Option<Placed> {
    let occupied = board.occupied();
    let revealed = board.attacks_to(king, attacker, occupied.without(piece))
        & !board.attacks_to(king, attacker, occupied);
    revealed
        .into_iter()
        .find(|sq| aligned(*sq, piece, king) && between(*sq, king).contains(piece))
        .and_then(|sq| board.role_at(sq).map(|role| (role, sq)))
}

/// The slider that would check the king along the rank if both `pawn` and the pawn it would take en
/// passant (`taken`) left it.
fn rank_pinner(
    board: &Board,
    pawn: Square,
    taken: Square,
    king: Square,
    attacker: Color,
) -> Option<Placed> {
    let occupied = board.occupied();
    let opened = occupied.without(pawn).without(taken);
    let revealed =
        board.attacks_to(king, attacker, opened) & !board.attacks_to(king, attacker, occupied);
    revealed
        .into_iter()
        .find(|sq| sq.rank() == king.rank())
        .and_then(|sq| board.role_at(sq).map(|role| (role, sq)))
}

/// Pawns of `color` that could push onto the empty square `sq`.
fn pawn_pushers(board: &Board, sq: Square, color: Color) -> Bitboard {
    let pawns = board.pawns() & board.by_color(color);
    let back = |s: Square| match color {
        Color::White => s.offset(-8),
        Color::Black => s.offset(8),
    };
    let mut out = Bitboard::EMPTY;
    let Some(one) = back(sq) else {
        return out;
    };
    if pawns.contains(one) {
        out.add(one);
    }
    let double_rank = match color {
        Color::White => Rank::Fourth,
        Color::Black => Rank::Fifth,
    };
    if sq.rank() == double_rank
        && !board.occupied().contains(one)
        && let Some(two) = back(one)
        && pawns.contains(two)
    {
        out.add(two);
    }
    out
}

/// Name as few covering pieces as possible: repeatedly take the piece that covers the most
/// flight squares still unexplained, preferring the checker, then the cheaper piece.
fn cover(
    board: &Board,
    flights: &[(Square, Bitboard)],
    checkers: &[Placed],
) -> Option<Vec<(Placed, Vec<Square>)>> {
    let mut left: Vec<(Square, Bitboard)> = flights.to_vec();
    let mut out: Vec<(Placed, Vec<Square>)> = Vec::new();
    while !left.is_empty() {
        let candidates = left
            .iter()
            .fold(Bitboard::EMPTY, |acc, (_, attackers)| acc | *attackers);
        let best = candidates
            .into_iter()
            .filter_map(|sq| board.role_at(sq).map(|role| (role, sq)))
            .max_by_key(|(role, sq)| {
                let count = left.iter().filter(|(_, a)| a.contains(*sq)).count();
                let is_checker = checkers.iter().any(|(_, c)| c == sq);
                (
                    count,
                    is_checker,
                    std::cmp::Reverse(value(*role)),
                    std::cmp::Reverse(*sq),
                )
            })?;
        let mut squares: Vec<Square> = left
            .iter()
            .filter(|(_, a)| a.contains(best.1))
            .map(|(sq, _)| *sq)
            .collect();
        squares.sort();
        left.retain(|(_, a)| !a.contains(best.1));
        out.push((best, squares));
    }
    Some(out)
}

// ---------------------------------------------------------------------------------------------
// Wording
// ---------------------------------------------------------------------------------------------

fn say(template: &'static str, parts: Vec<Part>) -> Prose {
    prose::say(template, &Slots::default(), parts)
}

/// "the bishop on c7"
fn piece((role, sq): Placed) -> Prose {
    prose::the(role, sq)
}

fn squares(list: impl IntoIterator<Item = Square>) -> Prose {
    prose::list(
        list.into_iter().map(|sq| square(sq).into()).collect(),
        false,
    )
}

/// The sentences with a space between them.
fn join(sentences: Vec<Prose>) -> Prose {
    let mut all = Prose::new();
    for sentence in sentences {
        crate::copy::push_sentence(&mut all, sentence);
    }
    all
}

/// One sentence per pinned defender: "The knight on f6 could take the rook on e8 or block the
/// check, but the bishop on d4 pins it to the king."
fn pinned_sentences(sentences: &mut Vec<Prose>, a: &Anatomy, checker: Placed) {
    let mut defenders: Vec<(Pinned, bool, bool)> = Vec::new();
    for p in &a.pinned_capturers {
        defenders.push((p.clone(), true, false));
    }
    for p in &a.pinned_blockers {
        match defenders.iter_mut().find(|(d, _, _)| d.piece == p.piece) {
            Some(entry) => entry.2 = true,
            None => defenders.push((p.clone(), false, true)),
        }
    }
    for (pinned, takes, blocks) in defenders {
        // With a guard the sentence before has named the checking piece.
        let template = match (takes, blocks, a.guard.is_some()) {
            (true, true, true) => {
                "{d} could take it or block the check, but {p} pins it to the king."
            }
            (true, false, true) => "{d} could take it, but {p} pins it to the king.",
            (true, true, false) => {
                "{d} could take {c} or block the check, but {p} pins it to the king."
            }
            (true, false, false) => "{d} could take {c}, but {p} pins it to the king.",
            (false, ..) => "{d} could block the check, but {p} pins it to the king.",
        };
        sentences.push(say(
            template,
            vec![
                ("d", piece(pinned.piece)),
                ("p", piece(pinned.pinner)),
                ("c", piece(checker)),
            ],
        ));
    }
}

/// [`Anatomy`] in words: one sentence on taking or blocking the checker, one on the flight squares.
pub(crate) fn render(a: &Anatomy) -> Vec<Prose> {
    let mut sentences = Vec::new();
    match a.checkers.as_slice() {
        [first, second] => {
            sentences.push(say(
                "It is a double-check mate from {a} and {b}, so the king has to move.",
                vec![("a", piece(*first)), ("b", piece(*second))],
            ));
            for (checker, guard) in &a.checker_guards {
                sentences.push(say(
                    "It cannot take {c}, because {g} protects it.",
                    vec![("c", piece(*checker)), ("g", piece(*guard))],
                ));
            }
        }
        [checker] => {
            let checker = *checker;
            if let Some(guard) = a.guard {
                sentences.push(say(
                    if a.pinned_capturers.is_empty() {
                        "The king on {k} cannot take {c}, because {g} protects it, and nothing else can take it."
                    } else {
                        "The king on {k} cannot take {c}, because {g} protects it."
                    },
                    vec![
                        ("k", square(a.king).into()),
                        ("c", piece(checker)),
                        ("g", piece(guard)),
                    ],
                ));
            } else if a.pinned_capturers.is_empty() {
                sentences.push(say(
                    if a.blockable && a.pinned_blockers.is_empty() {
                        "Nothing can take {c} or block the check."
                    } else {
                        "Nothing can take {c}."
                    },
                    vec![("c", piece(checker))],
                ));
            }
            pinned_sentences(&mut sentences, a, checker);
            let block_said = a.guard.is_none() && a.pinned_capturers.is_empty();
            if a.blockable && a.pinned_blockers.is_empty() && !block_said {
                sentences.push(word("Nothing can block the check."));
            }
        }
        _ => return Vec::new(),
    }
    sentences.extend(escape_sentence(a));
    sentences
}

/// The king's own pieces: "pawns on f2 and g2", or "pawn on f2 and rook on f1".
fn own_pieces(a: &Anatomy) -> Prose {
    let first = a.own.first().map(|(role, _)| *role);
    if a.own.len() > 1 && a.own.iter().all(|(role, _)| Some(*role) == first) {
        let template = match first {
            Some(Role::Knight) => "knights on {x}",
            Some(Role::Bishop) => "bishops on {x}",
            Some(Role::Rook) => "rooks on {x}",
            Some(Role::Queen) => "queens on {x}",
            _ => "pawns on {x}",
        };
        return say(
            template,
            vec![("x", squares(a.own.iter().map(|(_, sq)| *sq)))],
        );
    }
    let items = a.own.iter().map(|(role, sq)| prose::on(*role, *sq));
    say(
        "{items}",
        vec![("items", prose::list(items.collect(), false))],
    )
}

/// "The king has no way out: f1 is covered by the rook on f8, and its own pawns on f2 and g2 are
/// in the way."
fn escape_sentence(a: &Anatomy) -> Option<Prose> {
    let several = a.own.len() > 1;
    let last = a.covered.len().saturating_sub(1);
    let mut covered = Prose::new();
    for (index, (placed, taken)) in a.covered.iter().enumerate() {
        if index > 0 && index == last && a.own.is_empty() {
            covered.extend(word(" and "));
        } else if index > 0 {
            covered.push(prose::text(", "));
        }
        covered.extend(say(
            if taken.len() > 1 {
                "{x} are covered by {p}"
            } else {
                "{x} is covered by {p}"
            },
            vec![("x", squares(taken.iter().copied())), ("p", piece(*placed))],
        ));
    }
    let template = match (a.covered.is_empty(), a.own.is_empty(), several) {
        (true, true, _) => return None,
        (true, false, true) => "Its own {own} leave the king no square.",
        (true, false, false) => "Its own {own} leaves the king no square.",
        (false, true, _) => "The king has no way out: {covered}.",
        (false, false, true) => {
            "The king has no way out: {covered}, and its own {own} are in the way."
        }
        (false, false, false) => {
            "The king has no way out: {covered}, and its own {own} is in the way."
        }
    };
    Some(say(
        template,
        vec![("covered", covered), ("own", own_pieces(a))],
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Span;
    use shakmaty::fen::Fen;
    use shakmaty::{CastlingMode, Square};

    fn pos(fen: &str) -> Chess {
        fen.parse::<Fen>()
            .expect("fen")
            .into_position(CastlingMode::Standard)
            .expect("legal")
    }

    fn plain(spans: &[Span]) -> String {
        spans
            .iter()
            .map(|span| match span {
                Span::Text { text }
                | Span::Square { text, .. }
                | Span::Eval { text }
                | Span::Move { san: text, .. } => text.as_str(),
            })
            .collect()
    }

    fn said(fen: &str) -> String {
        plain(&explain(&pos(fen)).expect("explains the mate"))
    }

    #[test]
    fn a_protected_queen_next_to_the_king_names_its_guard() {
        // ...Qh2#: the bishop on c7 guards h2 down the diagonal, the bishop on a6 covers f1, and
        // f2 and g2 are White's own pawns.
        let fen = "6k1/2b2ppp/b7/8/8/8/5PPq/6K1 w - - 0 1";
        let a = anatomy(&pos(fen)).expect("mate");
        assert_eq!(a.guard, Some((Role::Bishop, Square::C7)));
        let why = said(fen);
        assert!(
            why.starts_with(
                "The king on g1 cannot take the queen on h2, because the bishop on c7 protects it, \
                 and nothing else can take it."
            ),
            "{why}"
        );
        assert_eq!(
            why,
            "The king on g1 cannot take the queen on h2, because the bishop on c7 protects it, and \
             nothing else can take it. The king has no way out: h1 is covered by the queen on h2, \
             f1 is covered by the bishop on a6, and its own pawns on f2 and g2 are in the way."
        );
    }

    #[test]
    fn a_back_rank_mate_blames_the_kings_own_pawns() {
        let why = said("3R2k1/5ppp/8/8/8/8/5PPP/6K1 b - - 0 1");
        assert_eq!(
            why,
            "Nothing can take the rook on d8 or block the check. The king has no way out: f8 and \
             h8 are covered by the rook on d8, and its own pawns on f7, g7 and h7 are in the way."
        );
    }

    #[test]
    fn a_pinned_defender_is_named_with_its_pinner() {
        // Re8#: the knight on f6 could take the rook or block on g8, but the bishop on d4 pins it
        // to the king on h8; the pawn on h6 covers g7.
        let why = said("4R2k/7p/5n1P/8/3B4/8/8/6K1 b - - 0 1");
        assert_eq!(
            why,
            "The knight on f6 could take the rook on e8 or block the check, but the bishop on d4 \
             pins it to the king. The king has no way out: g8 is covered by the rook on e8, g7 \
             is covered by the pawn on h6, and its own pawn on h7 is in the way."
        );
    }

    #[test]
    fn a_smothered_mate_has_only_own_pieces_around_the_king() {
        let why = said("6rk/5Npp/8/8/8/8/8/6K1 b - - 0 1");
        assert_eq!(
            why,
            "Nothing can take the knight on f7. \
             Its own pawn on g7, pawn on h7 and rook on g8 leave the king no square."
        );
    }

    #[test]
    fn a_double_check_says_the_king_has_to_move() {
        // The rook on e1 and the bishop on b5 both give check; the queen, bishop and pawn box the
        // king in.
        let fen = "3qkb2/5p2/8/1B6/8/8/8/4R1K1 b - - 0 1";
        assert_eq!(pos(fen).checkers().count(), 2);
        let why = said(fen);
        assert_eq!(
            why,
            "It is a double-check mate from the rook on e1 and the bishop on b5, so the king has to \
             move. The king has no way out: d7 is covered by the bishop on b5, e7 is covered by \
             the rook on e1, and its own pawn on f7, queen on d8 and bishop on f8 are in the way."
        );
    }

    #[test]
    fn not_mate_explains_nothing() {
        assert!(explain(&Chess::default()).is_none());
    }

    #[test]
    fn arrows_point_from_the_guard_to_the_checker() {
        let a = anatomy(&pos("6k1/2b2ppp/b7/8/8/8/5PPq/6K1 w - - 0 1")).expect("mate");
        let arrows = arrows(&a);
        assert!(arrows.contains(&(Square::C7, Square::H2)), "{arrows:?}");
        assert!(arrows.contains(&(Square::A6, Square::F1)), "{arrows:?}");
    }
}
