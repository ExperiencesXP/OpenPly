//! Named checkmate patterns, recognised from the final position and its anatomy.
//!
//! Each pattern is a geometric test on the mated king, the checking piece, what protects it, what
//! covers the king's squares and which of the king's own pieces are in the way. The tests run in a
//! fixed order, most specific first: the opening traps (which also need the move number), the basic
//! endgame mates (which need the material), then the middlegame patterns, with the broad shapes
//! (ladder, back rank) last. A position that matches none keeps the plain explanation.

use shakmaty::attacks::{aligned, king_attacks};
use shakmaty::{Bitboard, Board, Chess, Color, File, Position, Rank, Role, Square};

use crate::mate::{Anatomy, Placed};

/// A named mating pattern.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pattern {
    FoolsMate,
    ScholarsMate,
    LegalsMate,
    KingAndQueen,
    BoxMate,
    TwoBishops,
    BishopAndKnight,
    Stamma,
    TwoKnights,
    Rainbow,
    DavidAndGoliath,
    PhilidorsLegacy,
    Smothered,
    Corner,
    Suffocation,
    DoubleKnight,
    BlindSwine,
    Anderssen,
    Arabian,
    Hook,
    Vukovic,
    Mayet,
    Opera,
    KillBox,
    Anastasia,
    Greco,
    Pillsbury,
    Reti,
    Blackburne,
    Boden,
    DoubleBishop,
    Balestra,
    Morphy,
    Lolli,
    DamianoBishop,
    MaxLange,
    Damiano,
    Epaulette,
    SwallowsTail,
    Cozio,
    Dovetail,
    Triangle,
    Railroad,
    Ladder,
    BackRank,
    Support,
}

impl Pattern {
    /// Every pattern, for the coverage test.
    #[cfg(test)]
    pub(crate) const ALL: [Pattern; 46] = [
        Pattern::FoolsMate,
        Pattern::ScholarsMate,
        Pattern::LegalsMate,
        Pattern::KingAndQueen,
        Pattern::BoxMate,
        Pattern::TwoBishops,
        Pattern::BishopAndKnight,
        Pattern::Stamma,
        Pattern::TwoKnights,
        Pattern::Rainbow,
        Pattern::DavidAndGoliath,
        Pattern::PhilidorsLegacy,
        Pattern::Smothered,
        Pattern::Corner,
        Pattern::Suffocation,
        Pattern::DoubleKnight,
        Pattern::BlindSwine,
        Pattern::Anderssen,
        Pattern::Arabian,
        Pattern::Hook,
        Pattern::Vukovic,
        Pattern::Mayet,
        Pattern::Opera,
        Pattern::KillBox,
        Pattern::Anastasia,
        Pattern::Greco,
        Pattern::Pillsbury,
        Pattern::Reti,
        Pattern::Blackburne,
        Pattern::Boden,
        Pattern::DoubleBishop,
        Pattern::Balestra,
        Pattern::Morphy,
        Pattern::Lolli,
        Pattern::DamianoBishop,
        Pattern::MaxLange,
        Pattern::Damiano,
        Pattern::Epaulette,
        Pattern::SwallowsTail,
        Pattern::Cozio,
        Pattern::Dovetail,
        Pattern::Triangle,
        Pattern::Railroad,
        Pattern::Ladder,
        Pattern::BackRank,
        Pattern::Support,
    ];

    /// The name as it reads after "This is ".
    pub(crate) fn name(self) -> &'static str {
        match self {
            Pattern::FoolsMate => "Fool's Mate",
            Pattern::ScholarsMate => "Scholar's Mate",
            Pattern::LegalsMate => "Légal's mate",
            Pattern::KingAndQueen => "the king-and-queen mate",
            Pattern::BoxMate => "the box mate with king and rook",
            Pattern::TwoBishops => "the two-bishops mate",
            Pattern::BishopAndKnight => "the bishop-and-knight mate",
            Pattern::Stamma => "Stamma's mate",
            Pattern::TwoKnights => "the king-and-two-knights mate",
            Pattern::Rainbow => "a rainbow mate",
            Pattern::DavidAndGoliath => "a David and Goliath mate",
            Pattern::PhilidorsLegacy => "Philidor's Legacy",
            Pattern::DoubleKnight => "a double knight mate",
            Pattern::DoubleBishop => "a double bishop mate",
            Pattern::MaxLange => "Max Lange's mate",
            Pattern::Railroad => "a railroad mate",
            Pattern::Support => "a support mate, the kiss of death",
            Pattern::Smothered => "a smothered mate",
            Pattern::Corner => "a corner mate",
            Pattern::Suffocation => "a suffocation mate",
            Pattern::BlindSwine => "a blind swine mate",
            Pattern::Anderssen => "Anderssen's mate",
            Pattern::Arabian => "an Arabian mate",
            Pattern::Hook => "a hook mate",
            Pattern::Vukovic => "Vuković's mate",
            Pattern::Mayet => "Mayet's mate",
            Pattern::Opera => "an Opera mate",
            Pattern::KillBox => "a kill box mate",
            Pattern::Anastasia => "Anastasia's mate",
            Pattern::Greco => "Greco's mate",
            Pattern::Pillsbury => "Pillsbury's mate",
            Pattern::Reti => "Réti's mate",
            Pattern::Blackburne => "Blackburne's mate",
            Pattern::Boden => "Boden's mate",
            Pattern::Balestra => "a Balestra mate",
            Pattern::Morphy => "Morphy's mate",
            Pattern::Lolli => "Lolli's mate",
            Pattern::DamianoBishop => "Damiano's bishop mate",
            Pattern::Damiano => "Damiano's mate",
            Pattern::Epaulette => "an epaulette mate",
            Pattern::SwallowsTail => "a swallow's tail mate",
            Pattern::Cozio => "Cozio's mate",
            Pattern::Dovetail => "a dovetail mate",
            Pattern::Triangle => "a triangle mate",
            Pattern::Ladder => "a ladder mate",
            Pattern::BackRank => "a back-rank mate",
        }
    }

    /// One clause on what makes the pattern, after "This is <name>: ".
    pub(crate) fn gloss(self) -> &'static str {
        match self {
            Pattern::FoolsMate => {
                "the fastest mate there is, a queen check down the diagonal the f- and g-pawns opened"
            }
            Pattern::ScholarsMate => "queen and bishop combine on the weak square next to the king",
            Pattern::LegalsMate => {
                "the queen was given up, and two knights and a bishop mate the king in the centre"
            }
            Pattern::KingAndQueen => {
                "the queen pushed the king to the edge and the king came up to support the mate"
            }
            Pattern::BoxMate => "the rook cut the king off and the king took the opposition",
            Pattern::TwoBishops => {
                "the bishops on neighbouring diagonals and the king drove the lone king into a corner"
            }
            Pattern::BishopAndKnight => {
                "the hardest basic mate, forcing the king into a corner of the bishop's colour"
            }
            Pattern::Stamma => {
                "the king's own rook pawn blocks its corner, and the knight gives the mate"
            }
            Pattern::TwoKnights => {
                "two knights and the king close the net; a bare king can always avoid this, but a \
                 spare defending pawn can make it forceable (the Troitzky line)"
            }
            Pattern::Rainbow => "both bishops and both knights form an arc around the king",
            Pattern::DavidAndGoliath => "a pawn gives the final check",
            Pattern::PhilidorsLegacy => {
                "the queen was given up next to the king, and the rook that took it now walls the king in for the knight"
            }
            Pattern::DoubleKnight => {
                "one knight gives check while the other seals the escape squares"
            }
            Pattern::DoubleBishop => "two bishops on neighbouring parallel diagonals",
            Pattern::MaxLange => {
                "the queen mates, protected by a bishop that also covers one of the king's squares"
            }
            Pattern::Railroad => {
                "rook and queen marched together with checks until the king ran out of room"
            }
            Pattern::Support => {
                "the queen checks from right next to the king, protected by another piece"
            }
            Pattern::Smothered => "a knight gives check to a king boxed in by its own pieces",
            Pattern::Corner => {
                "a knight mates the cornered king while a heavy piece holds the edge"
            }
            Pattern::Suffocation => {
                "a knight gives check, a bishop takes the remaining squares, and the king's own pieces do the rest"
            }
            Pattern::BlindSwine => "two rooks on the seventh rank close in on the king",
            Pattern::Anderssen => {
                "a rook mates on the back rank, backed by a pawn that is itself protected"
            }
            Pattern::Arabian => "a rook and a knight trap the king in the corner",
            Pattern::Hook => "rook, knight and pawn protect one another around the king",
            Pattern::Vukovic => {
                "a protected rook mates on the edge while a knight covers the escape squares"
            }
            Pattern::Mayet => {
                "a rook mates next to the king, backed by a bishop from afar, and the king's own pieces block its sides"
            }
            Pattern::Opera => "a rook mates on the back rank, backed by a bishop",
            Pattern::KillBox => {
                "a rook mates next to the king, and the queen behind it closes the rest of the box"
            }
            Pattern::Anastasia => {
                "a knight cuts the king off and a heavy piece mates along the edge"
            }
            Pattern::Greco => {
                "a bishop takes the escape square and a heavy piece mates along the edge"
            }
            Pattern::Pillsbury => {
                "a rook mates on the file next to the corner while a bishop covers the corner"
            }
            Pattern::Reti => "a protected bishop mates a king boxed in by its own pieces",
            Pattern::Blackburne => "two bishops and a knight combine against the king",
            Pattern::Boden => "two bishops on crossing diagonals",
            Pattern::Balestra => {
                "a bishop gives check from a distance while the queen covers the king's squares"
            }
            Pattern::Morphy => {
                "a bishop mates the cornered king while a rook holds the file next to it"
            }
            Pattern::Lolli => "the queen lands next to the castled king, backed by a pawn",
            Pattern::DamianoBishop => {
                "the queen lands next to the castled king, backed by a bishop"
            }
            Pattern::Damiano => "the queen mates from the edge of the board, backed by a pawn",
            Pattern::Epaulette => {
                "the queen checks from in front, and the king's own pieces on either side wall it in"
            }
            Pattern::SwallowsTail => {
                "the queen checks from in front, and the king's own pieces block the squares behind it"
            }
            Pattern::Cozio => {
                "the queen mates from a diagonal, and the king's own queen is one of the pieces in the way"
            }
            Pattern::Dovetail => {
                "the queen mates from a diagonal, and the king's own pieces block the squares behind it"
            }
            Pattern::Triangle => {
                "queen and rook form a triangle with the king, and a piece of its own blocks the retreat"
            }
            Pattern::Ladder => "two heavy pieces on neighbouring lines pin the king to the edge",
            Pattern::BackRank => "the king is trapped on its back rank behind its own pawns",
        }
    }
}

/// Everything the tests read, gathered once.
struct Scene<'a> {
    board: &'a Board,
    mated: Color,
    mating: Color,
    king: Square,
    /// The checking piece, for a single check.
    checker: Placed,
    /// Every square next to the king that is not the king's own piece and not the checker.
    flights: Vec<Square>,
    /// Plies played before the position (from the move counter).
    plies: u32,
}

/// The two moves before the mate, for the patterns that are a sequence.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Recent {
    /// The defender's move just before the mate.
    pub defender_last: Option<LastMove>,
    /// The mating side's move before that.
    pub mover_previous: Option<LastMove>,
}

/// One earlier move, as much of it as the sequence patterns read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct LastMove {
    pub role: Role,
    pub captured: Option<Role>,
    pub to: Square,
    pub gave_check: bool,
}

fn xy(sq: Square) -> (i32, i32) {
    (sq.file() as i32, sq.rank() as i32)
}

fn at(sq: Square, df: i32, dr: i32) -> Option<Square> {
    let (f, r) = xy(sq);
    let (f, r) = (f + df, r + dr);
    ((0..8).contains(&f) && (0..8).contains(&r))
        .then(|| Square::from_coords(File::new(f as u32), Rank::new(r as u32)))
}

impl Scene<'_> {
    fn back_rank(&self) -> i32 {
        match self.mated {
            Color::White => 0,
            Color::Black => 7,
        }
    }

    /// The direction the mated side's pawns move.
    fn forward(&self) -> i32 {
        match self.mated {
            Color::White => 1,
            Color::Black => -1,
        }
    }

    fn mine(&self) -> Bitboard {
        self.board.by_color(self.mating)
    }

    fn theirs(&self) -> Bitboard {
        self.board.by_color(self.mated)
    }

    /// Mating pieces attacking `sq` with the mated king lifted off the board.
    fn covers(&self, sq: Square) -> Bitboard {
        self.board
            .attacks_to(sq, self.mating, self.board.occupied().without(self.king))
    }

    fn covered_by(&self, sq: Square, role: Role) -> bool {
        (self.covers(sq) & self.board.by_role(role)).any()
    }

    fn role(&self, sq: Square) -> Option<Role> {
        self.board.role_at(sq)
    }

    fn own_at(&self, df: i32, dr: i32) -> bool {
        at(self.king, df, dr).is_some_and(|sq| self.theirs().contains(sq))
    }

    fn own_neighbours(&self) -> Bitboard {
        king_attacks(self.king) & self.theirs()
    }

    fn own_pawn_next_to_king(&self) -> bool {
        (self.own_neighbours() & self.board.pawns()).any()
    }

    fn delta(&self) -> (i32, i32) {
        let (kf, kr) = xy(self.king);
        let (cf, cr) = xy(self.checker.1);
        (cf - kf, cr - kr)
    }

    fn adjacent(&self) -> bool {
        king_attacks(self.king).contains(self.checker.1)
    }

    fn orth_adjacent(&self) -> bool {
        let (dx, dy) = self.delta();
        self.adjacent() && (dx == 0 || dy == 0)
    }

    fn along_file(&self) -> bool {
        self.delta().0 == 0
    }

    fn along_rank(&self) -> bool {
        self.delta().1 == 0
    }

    fn king_on_edge_file(&self) -> bool {
        matches!(xy(self.king).0, 0 | 7)
    }

    fn king_on_edge_rank(&self) -> bool {
        matches!(xy(self.king).1, 0 | 7)
    }

    fn king_in_corner(&self) -> bool {
        self.king_on_edge_file() && self.king_on_edge_rank()
    }

    fn king_on_back_rank(&self) -> bool {
        xy(self.king).1 == self.back_rank()
    }

    /// Step from the king's edge file towards the centre.
    fn inward_file(&self) -> i32 {
        if xy(self.king).0 == 0 { 1 } else { -1 }
    }

    fn inward_rank(&self) -> i32 {
        if xy(self.king).1 == 0 { 1 } else { -1 }
    }

    fn checker_is(&self, roles: &[Role]) -> bool {
        roles.contains(&self.checker.0)
    }

    /// The checker is protected by a mating piece of this kind.
    fn guarded_by(&self, role: Role) -> bool {
        self.covered_by(self.checker.1, role)
    }

    fn flights_all(&self, test: impl Fn(Square) -> bool) -> bool {
        self.flights.iter().all(|sq| test(*sq))
    }

    fn flights_any(&self, test: impl Fn(Square) -> bool) -> bool {
        self.flights.iter().any(|sq| test(*sq))
    }

    /// Mating pieces taking part: the checker, its guards when it stands next to the king, and every
    /// piece covering a square the king could otherwise run to. A piece that only attacks the
    /// king's own pawns plays no part.
    fn participants(&self) -> Bitboard {
        let mut acc = Bitboard::from(self.checker.1);
        if self.adjacent() {
            acc |= self.covers(self.checker.1);
        }
        self.flights
            .iter()
            .fold(acc, |acc, sq| acc | self.covers(*sq))
    }

    fn count(&self, set: Bitboard, role: Role) -> usize {
        (set & self.board.by_role(role)).count()
    }

    /// The mating side has exactly these pieces besides its king, and the mated side a bare king.
    fn material_is(&self, roles: &[Role]) -> bool {
        self.theirs().count() == 1 && self.mating_material_is(roles)
    }

    /// The mating side has exactly these pieces besides its king.
    fn mating_material_is(&self, roles: &[Role]) -> bool {
        let mut have: Vec<Role> = (self.mine() & !self.board.kings())
            .into_iter()
            .filter_map(|sq| self.role(sq))
            .collect();
        let mut want = roles.to_vec();
        have.sort();
        want.sort();
        have == want
    }
}

/// The pattern the mate fits, if any. `recent` names the sequence patterns (Philidor's Legacy, the
/// railroad mate) that a final position alone cannot tell apart from their shapes.
pub(crate) fn detect(pos: &Chess, anatomy: &Anatomy, recent: &Recent) -> Option<Pattern> {
    let shape = detect_shape(pos, anatomy)?;
    let checker_role = anatomy.checkers.first().map(|(role, _)| *role);
    let next_to_king = |sq: Square| king_attacks(anatomy.king).contains(sq);
    Some(match shape {
        Pattern::Smothered
            if recent.defender_last.is_some_and(|m| {
                m.role == Role::Rook && m.captured == Some(Role::Queen) && next_to_king(m.to)
            }) =>
        {
            Pattern::PhilidorsLegacy
        }
        // Rook and queen take turns: the previous check came from the other of the two.
        Pattern::KillBox | Pattern::Triangle
            if recent.mover_previous.is_some_and(|m| {
                m.gave_check
                    && matches!(m.role, Role::Rook | Role::Queen)
                    && Some(m.role) != checker_role
            }) =>
        {
            Pattern::Railroad
        }
        other => other,
    })
}

fn detect_shape(pos: &Chess, anatomy: &Anatomy) -> Option<Pattern> {
    let board = pos.board();
    let mated = pos.turn();
    let king = anatomy.king;
    let flights: Vec<Square> = (king_attacks(king) & !board.by_color(mated))
        .into_iter()
        .filter(|sq| !anatomy.checkers.iter().any(|(_, c)| c == sq))
        .collect();
    let plies = 2 * (pos.fullmoves().get() - 1) + u32::from(mated == Color::Black);
    let scene = |checker: Placed| Scene {
        board,
        mated,
        mating: mated.other(),
        king,
        checker,
        flights: flights.clone(),
        plies,
    };
    match anatomy.checkers.as_slice() {
        [checker] => {
            let s = scene(*checker);
            TESTS
                .iter()
                .find(|(_, test)| test(&s))
                .map(|(pattern, _)| *pattern)
        }
        // A double check still has a shape when one of the two checkers draws it.
        checkers => DOUBLE_CHECK_TESTS.iter().find_map(|(pattern, test)| {
            checkers
                .iter()
                .any(|checker| test(&scene(*checker)))
                .then_some(*pattern)
        }),
    }
}

/// The shapes that still read naturally when a second piece also gives check.
const DOUBLE_CHECK_TESTS: &[(Pattern, Test)] = &[
    (Pattern::Smothered, |s| {
        s.checker_is(&[Role::Knight]) && s.flights.is_empty()
    }),
    (Pattern::BackRank, back_rank),
];

type Test = fn(&Scene<'_>) -> bool;

/// Most specific first.
const TESTS: &[(Pattern, Test)] = &[
    (Pattern::FoolsMate, fools),
    (Pattern::ScholarsMate, scholars),
    (Pattern::LegalsMate, legals),
    (Pattern::KingAndQueen, |s| s.material_is(&[Role::Queen])),
    (Pattern::BoxMate, |s| s.material_is(&[Role::Rook])),
    (Pattern::TwoBishops, |s| {
        s.material_is(&[Role::Bishop, Role::Bishop])
    }),
    (Pattern::BishopAndKnight, |s| {
        s.material_is(&[Role::Bishop, Role::Knight])
    }),
    (Pattern::Stamma, |s| {
        let pawns: Vec<Square> = (s.theirs() & s.board.pawns()).into_iter().collect();
        s.mating_material_is(&[Role::Knight])
            && s.theirs().count() == 2
            && matches!(pawns.as_slice(), [p] if matches!(xy(*p).0, 0 | 7))
    }),
    (Pattern::TwoKnights, |s| {
        s.mating_material_is(&[Role::Knight, Role::Knight])
            && (s.theirs() & !s.board.kings() & !s.board.pawns()).is_empty()
    }),
    (Pattern::Rainbow, |s| {
        let p = s.participants();
        s.checker_is(&[Role::Bishop, Role::Knight])
            && s.count(p, Role::Bishop) >= 2
            && s.count(p, Role::Knight) >= 2
    }),
    (Pattern::DavidAndGoliath, |s| s.checker_is(&[Role::Pawn])),
    (Pattern::Smothered, |s| {
        s.checker_is(&[Role::Knight]) && s.flights.is_empty()
    }),
    (Pattern::Corner, corner),
    (Pattern::Suffocation, suffocation),
    (Pattern::DoubleKnight, |s| {
        s.checker_is(&[Role::Knight])
            && s.flights_any(|sq| {
                (s.covers(sq) & s.board.knights())
                    .without(s.checker.1)
                    .any()
            })
    }),
    (Pattern::BlindSwine, blind_swine),
    (Pattern::Anderssen, anderssen),
    (Pattern::Arabian, |s| {
        s.king_in_corner()
            && s.checker_is(&[Role::Rook])
            && s.orth_adjacent()
            // The knight that guards the rook also covers the king's remaining square.
            && (s.covers(s.checker.1) & s.board.knights())
                .into_iter()
                .any(|knight| s.flights_any(|sq| s.covers(sq).contains(knight)))
    }),
    (Pattern::Hook, hook),
    (Pattern::Vukovic, vukovic),
    (Pattern::Mayet, mayet),
    (Pattern::Opera, |s| {
        s.king_on_back_rank()
            && s.checker_is(&[Role::Rook])
            && s.orth_adjacent()
            && s.along_rank()
            && s.guarded_by(Role::Bishop)
            && s.own_neighbours().any()
    }),
    (Pattern::KillBox, |s| {
        s.checker_is(&[Role::Rook])
            && s.orth_adjacent()
            && s.guarded_by(Role::Queen)
            && s.flights_any(|sq| s.covered_by(sq, Role::Queen))
            && s.flights_all(|sq| s.covered_by(sq, Role::Queen) || s.covered_by(sq, Role::Rook))
    }),
    (Pattern::Anastasia, |s| edge_file_mate(s, Role::Knight)),
    (Pattern::Greco, |s| edge_file_mate(s, Role::Bishop)),
    (Pattern::Pillsbury, pillsbury),
    (Pattern::Reti, |s| {
        s.checker_is(&[Role::Bishop])
            && s.adjacent()
            && (s.guarded_by(Role::Rook) || s.guarded_by(Role::Queen))
            && s.own_neighbours().count() >= 4
    }),
    (Pattern::Blackburne, |s| {
        let p = s.participants();
        s.checker_is(&[Role::Bishop])
            && s.count(p, Role::Bishop) >= 2
            && s.count(p, Role::Knight) >= 1
    }),
    (Pattern::Boden, |s| two_bishops(s, false)),
    (Pattern::DoubleBishop, |s| two_bishops(s, true)),
    (Pattern::Balestra, |s| {
        s.checker_is(&[Role::Bishop])
            && !s.adjacent()
            && !s.flights.is_empty()
            && s.flights_all(|sq| s.covered_by(sq, Role::Queen))
    }),
    (Pattern::Morphy, |s| {
        s.checker_is(&[Role::Bishop])
            && s.king_in_corner()
            && s.flights_any(|sq| s.covered_by(sq, Role::Rook))
            && s.own_pawn_next_to_king()
    }),
    (Pattern::Lolli, |s| castled_queen_landing(s, Role::Pawn)),
    (Pattern::DamianoBishop, |s| {
        castled_queen_landing(s, Role::Bishop)
    }),
    (Pattern::MaxLange, |s| {
        s.checker_is(&[Role::Queen])
            && s.adjacent()
            && (s.covers(s.checker.1) & s.board.bishops())
                .into_iter()
                .any(|b| s.flights_any(|sq| s.covers(sq).contains(b)))
    }),
    (Pattern::Damiano, |s| {
        let (cf, cr) = xy(s.checker.1);
        s.checker_is(&[Role::Queen])
            && s.adjacent()
            && (matches!(cf, 0 | 7) || matches!(cr, 0 | 7))
            && s.guarded_by(Role::Pawn)
    }),
    (Pattern::Epaulette, |s| {
        s.checker_is(&[Role::Queen])
            && s.king.distance(s.checker.1) <= 2
            && s.flights_all(|sq| s.covers(sq).contains(s.checker.1))
            && ((s.own_at(-1, 0) && s.own_at(1, 0) && s.along_file())
                || (s.own_at(0, -1) && s.own_at(0, 1) && s.along_rank()))
    }),
    (Pattern::SwallowsTail, |s| {
        let (dx, dy) = s.delta();
        s.checker_is(&[Role::Queen])
            && s.orth_adjacent()
            && if dx == 0 {
                s.own_at(-1, -dy) && s.own_at(1, -dy)
            } else {
                s.own_at(-dx, -1) && s.own_at(-dx, 1)
            }
    }),
    (Pattern::Cozio, |s| {
        dovetail_blockers(s)
            .is_some_and(|blockers| blockers.iter().any(|sq| s.role(*sq) == Some(Role::Queen)))
    }),
    (Pattern::Dovetail, |s| dovetail_blockers(s).is_some()),
    (Pattern::Triangle, |s| {
        s.checker_is(&[Role::Queen])
            && s.adjacent()
            && s.own_neighbours().any()
            // Queen, rook and king form a small triangle: the rook backs the queen from the next
            // square, off the line through queen and king. A rook backing from afar is a support
            // mate.
            && (s.covers(s.checker.1) & s.board.rooks())
                .into_iter()
                .any(|rook| {
                    king_attacks(s.checker.1).contains(rook) && !aligned(rook, s.checker.1, s.king)
                })
    }),
    (Pattern::Ladder, ladder),
    (Pattern::BackRank, back_rank),
    (Pattern::Support, |s| {
        s.checker_is(&[Role::Queen]) && s.adjacent() && s.covers(s.checker.1).any()
    }),
];

/// Whether two squares lie on an a1-h8-type diagonal (as opposed to an a8-h1-type one).
fn rising(a: Square, b: Square) -> bool {
    let (af, ar) = xy(a);
    let (bf, br) = xy(b);
    (bf - af).signum() == (br - ar).signum()
}

/// Boden's (`parallel` false: the second bishop's diagonal crosses the checker's) and the double
/// bishop mate (`parallel` true: the two diagonals run side by side).
fn two_bishops(s: &Scene<'_>, parallel: bool) -> bool {
    if !(s.checker_is(&[Role::Bishop]) && !s.flights.is_empty()) {
        return false;
    }
    let checker_rising = rising(s.checker.1, s.king);
    let others = (s.participants() & s.board.bishops()).without(s.checker.1);
    let fits = others.into_iter().any(|b| {
        s.flights
            .iter()
            .any(|sq| s.covers(*sq).contains(b) && (rising(b, *sq) == checker_rising) == parallel)
    });
    fits && s.flights_all(|sq| s.covered_by(sq, Role::Bishop))
        && (parallel || s.own_neighbours().any())
}

fn home_square(s: &Scene<'_>) -> Square {
    match s.mated {
        Color::White => Square::E1,
        Color::Black => Square::E8,
    }
}

fn fools(s: &Scene<'_>) -> bool {
    let target = match s.mated {
        Color::White => Square::H4,
        Color::Black => Square::H5,
    };
    s.plies <= 6
        && s.board.occupied().count() >= 28
        && s.checker_is(&[Role::Queen])
        && s.king == home_square(s)
        && s.checker.1 == target
}

fn scholars(s: &Scene<'_>) -> bool {
    let target = match s.mated {
        Color::White => Square::F2,
        Color::Black => Square::F7,
    };
    s.plies <= 9
        && s.board.occupied().count() >= 26
        && s.checker_is(&[Role::Queen])
        && s.king == home_square(s)
        && s.checker.1 == target
        && s.guarded_by(Role::Bishop)
}

fn legals(s: &Scene<'_>) -> bool {
    let p = s.participants();
    s.plies <= 24
        && s.checker_is(&[Role::Knight])
        // The queen was given up, not traded: the defender still has theirs.
        && (s.mine() & s.board.queens()).is_empty()
        && (s.theirs() & s.board.queens()).any()
        && s.count(p, Role::Knight) >= 2
        && s.count(p, Role::Bishop) >= 1
        && (2..=5).contains(&xy(s.king).0)
}

fn corner(s: &Scene<'_>) -> bool {
    s.checker_is(&[Role::Knight])
        && s.king_in_corner()
        && s.flights_any(|sq| s.covered_by(sq, Role::Rook) || s.covered_by(sq, Role::Queen))
}

fn suffocation(s: &Scene<'_>) -> bool {
    s.checker_is(&[Role::Knight])
        && !s.flights.is_empty()
        && s.flights_all(|sq| s.covered_by(sq, Role::Bishop))
        && s.own_neighbours().any()
}

fn blind_swine(s: &Scene<'_>) -> bool {
    let seventh = s.back_rank() + s.forward();
    let rooks_on_seventh = (s.mine() & s.board.rooks())
        .into_iter()
        .filter(|sq| xy(*sq).1 == seventh)
        .count();
    // The second rook on the seventh takes part: it backs the checker or covers an escape square.
    let partner = (s.mine() & s.board.rooks())
        .without(s.checker.1)
        .into_iter()
        .filter(|sq| xy(*sq).1 == seventh)
        .any(|rook| {
            s.covers(s.checker.1).contains(rook) || s.flights_any(|sq| s.covers(sq).contains(rook))
        });
    s.king_on_back_rank()
        && s.checker_is(&[Role::Rook])
        && xy(s.checker.1).1 == seventh
        && rooks_on_seventh >= 2
        && partner
}

fn anderssen(s: &Scene<'_>) -> bool {
    if !(s.king_on_back_rank()
        && s.checker_is(&[Role::Rook])
        && s.orth_adjacent()
        && s.along_rank())
    {
        return false;
    }
    let seventh = s.back_rank() + s.forward();
    (s.covers(s.checker.1) & s.board.pawns())
        .into_iter()
        .any(|pawn| xy(pawn).1 == seventh && s.covers(pawn).any())
}

fn hook(s: &Scene<'_>) -> bool {
    s.checker_is(&[Role::Rook])
        && s.orth_adjacent()
        && s.own_pawn_next_to_king()
        && (s.covers(s.checker.1) & s.board.knights())
            .into_iter()
            .any(|knight| s.covered_by(knight, Role::Pawn))
}

fn vukovic(s: &Scene<'_>) -> bool {
    let (cf, cr) = xy(s.checker.1);
    s.checker_is(&[Role::Rook])
        && s.orth_adjacent()
        && (matches!(cf, 0 | 7) || matches!(cr, 0 | 7))
        && !s.guarded_by(Role::Knight)
        && s.covers(s.checker.1).any()
        && s.flights_any(|sq| s.covered_by(sq, Role::Knight))
}

fn mayet(s: &Scene<'_>) -> bool {
    let (dx, _) = s.delta();
    let sides_blocked = if dx == 0 {
        s.own_at(-1, 0) && s.own_at(1, 0)
    } else {
        s.own_at(0, -1) && s.own_at(0, 1)
    };
    let distant_bishop = (s.covers(s.checker.1) & s.board.bishops())
        .into_iter()
        .any(|b| b.distance(s.checker.1) > 1);
    s.checker_is(&[Role::Rook]) && s.orth_adjacent() && sides_blocked && distant_bishop
}

/// Anastasia's (a knight) and Greco's (a bishop): a heavy piece checks along the king's edge file
/// while `helper` covers a square on the next file, where an own pawn stands next to the king.
fn edge_file_mate(s: &Scene<'_>, helper: Role) -> bool {
    let inner = xy(s.king).0 + s.inward_file();
    s.king_on_edge_file()
        && s.checker_is(&[Role::Rook, Role::Queen])
        && s.along_file()
        && s.flights_any(|sq| xy(sq).0 == inner && s.covered_by(sq, helper))
        && (s.own_neighbours() & s.board.pawns())
            .into_iter()
            .any(|sq| xy(sq).0 == inner)
}

fn pillsbury(s: &Scene<'_>) -> bool {
    let (kf, _) = xy(s.king);
    if !(s.king_on_back_rank()
        && matches!(kf, 1 | 6)
        && s.checker_is(&[Role::Rook])
        && s.along_file())
    {
        return false;
    }
    let toward_corner = if kf == 1 { -1 } else { 1 };
    at(s.king, toward_corner, 0)
        .is_some_and(|corner| s.flights.contains(&corner) && s.covered_by(corner, Role::Bishop))
}

/// Lolli's (pawn) and Damiano's bishop mate (bishop): the queen lands on g7/b7 (g2/b2) next to the
/// king on its back rank, protected by `support`.
fn castled_queen_landing(s: &Scene<'_>, support: Role) -> bool {
    let (cf, cr) = xy(s.checker.1);
    s.checker_is(&[Role::Queen])
        && s.adjacent()
        && s.king_on_back_rank()
        && cr == s.back_rank() + s.forward()
        && matches!(cf, 1 | 6)
        && s.guarded_by(support)
}

/// The two squares a diagonal queen check leaves open, when the king's own pieces fill both.
fn dovetail_blockers(s: &Scene<'_>) -> Option<[Square; 2]> {
    let (dx, dy) = s.delta();
    if !(s.checker_is(&[Role::Queen]) && s.adjacent() && dx != 0 && dy != 0) {
        return None;
    }
    let a = at(s.king, -dx, 0)?;
    let b = at(s.king, 0, -dy)?;
    (s.theirs().contains(a) && s.theirs().contains(b)).then_some([a, b])
}

fn ladder(s: &Scene<'_>) -> bool {
    if !s.checker_is(&[Role::Rook, Role::Queen]) {
        return false;
    }
    let (kf, kr) = xy(s.king);
    let heavies = (s.mine() & (s.board.rooks() | s.board.queens())).without(s.checker.1);
    let line = |inner_on: &dyn Fn(Square) -> bool| {
        let inner: Vec<Square> = king_attacks(s.king)
            .into_iter()
            .filter(|sq| inner_on(*sq))
            .collect();
        !inner.is_empty()
            && inner.iter().all(|sq| !s.theirs().contains(*sq))
            && heavies
                .into_iter()
                .any(|h| inner_on(h) && inner.iter().all(|sq| s.covers(*sq).contains(h)))
    };
    (s.king_on_edge_rank()
        && s.along_rank()
        && line(&|sq: Square| xy(sq).1 == kr + s.inward_rank()))
        || (s.king_on_edge_file()
            && s.along_file()
            && line(&|sq: Square| xy(sq).0 == kf + s.inward_file()))
}

fn back_rank(s: &Scene<'_>) -> bool {
    let ahead = s.back_rank() + s.forward();
    let pawns_ahead = (s.own_neighbours() & s.board.pawns())
        .into_iter()
        .filter(|sq| xy(*sq).1 == ahead)
        .count();
    s.king_on_back_rank()
        && s.checker_is(&[Role::Rook, Role::Queen])
        && s.along_rank()
        && pawns_ahead >= 2
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mate;
    use shakmaty::CastlingMode;
    use shakmaty::fen::Fen;
    use shakmaty::san::SanPlus;

    fn pos(fen: &str) -> Chess {
        fen.parse::<Fen>()
            .unwrap_or_else(|e| panic!("{fen}: {e}"))
            .into_position(CastlingMode::Standard)
            .unwrap_or_else(|e| panic!("{fen}: {e}"))
    }

    fn pattern_of(fen: &str) -> Option<Pattern> {
        let p = pos(fen);
        let anatomy = mate::anatomy(&p).unwrap_or_else(|| panic!("not an explained mate: {fen}"));
        detect(&p, &anatomy, &Recent::default())
    }

    fn expand(rank: &str) -> Vec<char> {
        rank.chars()
            .flat_map(|c| match c.to_digit(10) {
                Some(n) => vec!['1'; n as usize],
                None => vec![c],
            })
            .collect()
    }

    fn compress(cells: &[char]) -> String {
        let mut out = String::new();
        let mut empty = 0;
        for c in cells {
            if *c == '1' {
                empty += 1;
            } else {
                if empty > 0 {
                    out.push_str(&empty.to_string());
                    empty = 0;
                }
                out.push(*c);
            }
        }
        if empty > 0 {
            out.push_str(&empty.to_string());
        }
        out
    }

    fn with_board(fen: &str, board: Vec<String>, swap_turn: bool) -> String {
        let fields: Vec<&str> = fen.split(' ').collect();
        let turn = match (fields[1], swap_turn) {
            ("w", true) => "b",
            ("b", true) => "w",
            (t, _) => t,
        };
        format!("{} {turn} - - {} {}", board.join("/"), fields[4], fields[5])
    }

    /// The same position with the colours swapped and the board turned upside down.
    fn swap_sides(fen: &str) -> String {
        let board: Vec<String> = fen
            .split(' ')
            .next()
            .unwrap()
            .split('/')
            .rev()
            .map(|rank| {
                rank.chars()
                    .map(|c| {
                        if c.is_ascii_uppercase() {
                            c.to_ascii_lowercase()
                        } else {
                            c.to_ascii_uppercase()
                        }
                    })
                    .collect()
            })
            .collect();
        with_board(fen, board, true)
    }

    /// The same position mirrored from the a-file to the h-file.
    fn mirror_files(fen: &str) -> String {
        let board: Vec<String> = fen
            .split(' ')
            .next()
            .unwrap()
            .split('/')
            .map(|rank| {
                let mut cells = expand(rank);
                cells.reverse();
                compress(&cells)
            })
            .collect();
        with_board(fen, board, false)
    }

    const SHAPES: &[(Pattern, &str)] = &[
        (Pattern::BackRank, "3R2k1/5ppp/8/8/8/8/5PPP/6K1 b - - 0 30"),
        (Pattern::Ladder, "R3k3/1R6/8/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::Opera, "3Rkb2/5p2/8/6B1/8/8/8/6K1 b - - 0 30"),
        (Pattern::Epaulette, "3rkr2/8/4Q3/8/8/8/8/6K1 b - - 0 30"),
        (
            Pattern::SwallowsTail,
            "3r1r2/4k3/4Q3/3P4/8/8/8/6K1 b - - 0 30",
        ),
        (Pattern::Dovetail, "8/8/4p3/3pk3/5Q2/6P1/8/6K1 b - - 0 30"),
        (Pattern::Cozio, "8/8/4p3/3qk3/5Q2/6P1/8/6K1 b - - 0 30"),
        (Pattern::Damiano, "5rk1/5p1Q/6P1/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::Lolli, "5rk1/5pQp/5P2/8/8/8/8/6K1 b - - 0 30"),
        (
            Pattern::DamianoBishop,
            "5rk1/5pQp/8/8/8/8/1B6/6K1 b - - 0 30",
        ),
        (Pattern::MaxLange, "5rk1/6pQ/6B1/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::Smothered, "6rk/5Npp/8/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::Arabian, "7k/7R/5N2/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::Anastasia, "8/4N1pk/8/7R/8/8/8/6K1 b - - 0 30"),
        (Pattern::Hook, "7R/5Npk/4P1p1/8/8/8/8/6K1 b - - 0 30"),
        (
            Pattern::Suffocation,
            "5rk1/4Np1p/8/8/8/8/1B6/6K1 b - - 0 30",
        ),
        (Pattern::Boden, "2kr4/3p4/B7/8/5B2/8/8/6K1 b - - 0 30"),
        (Pattern::DoubleBishop, "7k/7p/5B2/3B4/8/8/8/6K1 b - - 0 30"),
        (Pattern::Greco, "7k/6p1/8/7Q/2B5/8/8/6K1 b - - 0 30"),
        (Pattern::Morphy, "7k/7p/5B2/8/8/8/8/6RK b - - 0 30"),
        (Pattern::Pillsbury, "5rk1/5p1p/8/8/8/8/1B6/6RK b - - 0 30"),
        (Pattern::Blackburne, "5rk1/7B/8/6N1/8/8/1B6/6K1 b - - 0 30"),
        (Pattern::Balestra, "7k/5Q2/8/8/8/8/1B6/6K1 b - - 0 30"),
        (Pattern::Anderssen, "6kR/5pP1/7B/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::BlindSwine, "5rk1/6RR/8/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::KillBox, "3Rk3/2Q5/8/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::Triangle, "4k3/3RQp2/8/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::Mayet, "5rkn/6R1/8/8/8/8/1B6/6K1 b - - 0 30"),
        (Pattern::Corner, "7k/5N1p/8/8/8/8/8/6RK b - - 0 30"),
        (Pattern::Vukovic, "7k/4N2R/6K1/8/8/8/8/8 b - - 0 50"),
        (Pattern::Reti, "1bkn4/1ppB4/8/8/8/8/8/3R2K1 b - - 0 30"),
        (Pattern::DoubleKnight, "r6k/4NNpp/8/8/8/8/8/6K1 b - - 0 30"),
        (Pattern::Rainbow, "7k/4NN2/7B/8/8/3B4/8/6K1 b - - 0 30"),
        (Pattern::DavidAndGoliath, "8/8/6pp/7k/5KPp/8/8/8 b - - 0 50"),
        (Pattern::Support, "4k3/4Q3/8/3N4/8/8/8/6K1 b - - 0 30"),
        (Pattern::KingAndQueen, "7k/6Q1/6K1/8/8/8/8/8 b - - 0 60"),
        (Pattern::BoxMate, "R6k/8/6K1/8/8/8/8/8 b - - 0 60"),
        (Pattern::TwoBishops, "7k/8/4BBK1/8/8/8/8/8 b - - 0 60"),
        (Pattern::BishopAndKnight, "7k/4N3/5BK1/8/8/8/8/8 b - - 0 60"),
        (Pattern::Stamma, "k1K5/p1N5/8/8/8/8/8/8 b - - 0 60"),
        (Pattern::TwoKnights, "7k/4NN2/6K1/8/8/8/8/8 b - - 0 60"),
    ];

    #[test]
    fn every_shape_is_recognised_for_both_colours_and_both_wings() {
        let mut failures = Vec::new();
        for (expected, fen) in SHAPES {
            for (variant, fen) in [
                ("as given", fen.to_string()),
                ("colours swapped", swap_sides(fen)),
                ("files mirrored", mirror_files(fen)),
                ("both", mirror_files(&swap_sides(fen))),
            ] {
                let got = pattern_of(&fen);
                if got != Some(*expected) {
                    failures.push(format!("{expected:?} ({variant}): got {got:?} for {fen}"));
                }
            }
        }
        assert!(failures.is_empty(), "\n{}", failures.join("\n"));
    }

    /// Play `sans` from `fen` and explain the mate the last move delivers.
    pub(crate) fn mate_after(fen: &str, sans: &[&str]) -> mate::Mate {
        let mut position = pos(fen);
        let mut played: Vec<LastMove> = Vec::new();
        let (last, rest) = sans.split_last().expect("at least one move");
        for san in rest {
            let mv = san
                .parse::<SanPlus>()
                .expect("san")
                .san
                .to_move(&position)
                .unwrap_or_else(|e| panic!("{san}: {e}"));
            let mut after = position.clone();
            after.play_unchecked(mv);
            played.push(LastMove {
                role: mv.promotion().unwrap_or(mv.role()),
                captured: mv.capture(),
                to: mv.to(),
                gave_check: after.is_check(),
            });
            position = after;
        }
        let mv = last
            .parse::<SanPlus>()
            .expect("san")
            .san
            .to_move(&position)
            .unwrap_or_else(|e| panic!("{last}: {e}"));
        let recent = Recent {
            defender_last: played.last().copied(),
            mover_previous: played.len().checked_sub(2).map(|i| played[i]),
        };
        mate::analyse(&position, &mv, &recent).expect("the last move mates")
    }

    #[test]
    fn every_pattern_has_a_position_that_proves_it() {
        // Recognised from move sequences in the tests below.
        let by_sequence = [
            Pattern::FoolsMate,
            Pattern::ScholarsMate,
            Pattern::LegalsMate,
            Pattern::PhilidorsLegacy,
            Pattern::Railroad,
        ];
        for pattern in Pattern::ALL {
            assert!(
                SHAPES.iter().any(|(p, _)| *p == pattern) || by_sequence.contains(&pattern),
                "{pattern:?} has no test position"
            );
            assert!(!pattern.name().is_empty() && !pattern.gloss().is_empty());
        }
    }

    const START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

    #[test]
    fn the_opening_traps_are_named() {
        let fools = mate_after(START, &["f3", "e5", "g4", "Qh4#"]);
        assert_eq!(fools.pattern, Some(Pattern::FoolsMate));
        let scholars = mate_after(START, &["e4", "e5", "Bc4", "Nc6", "Qh5", "Nf6", "Qxf7#"]);
        assert_eq!(scholars.pattern, Some(Pattern::ScholarsMate));
        let legal = mate_after(
            START,
            &[
                "e4", "e5", "Nf3", "d6", "Bc4", "Bg4", "Nc3", "g6", "Nxe5", "Bxd1", "Bxf7+", "Ke7",
                "Nd5#",
            ],
        );
        assert_eq!(legal.pattern, Some(Pattern::LegalsMate));
    }

    #[test]
    fn philidors_legacy_is_the_smothered_mate_after_the_queen_sacrifice() {
        let m = mate_after(
            "r6k/6pp/7N/3Q4/8/8/8/6K1 w - - 0 30",
            &["Qg8+", "Rxg8", "Nf7#"],
        );
        assert_eq!(m.pattern, Some(Pattern::PhilidorsLegacy));
        // The same final position without the sacrifice is a plain smothered mate.
        assert_eq!(
            pattern_of("6rk/5Npp/8/8/8/8/8/6K1 b - - 0 30"),
            Some(Pattern::Smothered)
        );
    }

    #[test]
    fn a_kill_box_reached_by_marching_checks_is_a_railroad_mate() {
        let m = mate_after(
            "8/4k3/8/8/2Q5/8/8/3R2K1 w - - 0 30",
            &["Qc7+", "Ke8", "Rd8#"],
        );
        assert_eq!(m.pattern, Some(Pattern::Railroad));
    }

    fn said(m: &mate::Mate) -> String {
        mate::render_mate(m)
            .english()
            .iter()
            .map(|span| match span {
                crate::Span::Text { text }
                | crate::Span::Square { text, .. }
                | crate::Span::Eval { text }
                | crate::Span::Move { san: text, .. } => text.as_str(),
            })
            .collect()
    }

    #[test]
    fn castling_mate_names_the_rook() {
        let m = mate_after("8/8/8/8/2ppp3/2pkp1N1/8/R3K3 w Q - 0 30", &["O-O-O#"]);
        assert_eq!(
            m.mechanisms,
            vec![mate::Mechanism::Castling { rook: Square::D1 }]
        );
        assert!(said(&m).contains("It is delivered by castling: the rook lands on d1 with check."));
    }

    #[test]
    fn en_passant_mate_names_the_capture() {
        let m = mate_after(
            "2B5/1p1N4/8/k1P4R/1p6/2N5/8/7K b - - 0 30",
            &["b5", "cxb6#"],
        );
        // The capture also opens the fifth rank for the rook: both are said.
        assert_eq!(
            m.mechanisms,
            vec![
                mate::Mechanism::EnPassant { to: Square::B6 },
                mate::Mechanism::Discovered {
                    moved: (Role::Pawn, Square::C5),
                    checker: (Role::Rook, Square::H5),
                },
            ]
        );
        assert!(
            said(&m).contains(
                "It comes from an en passant capture on b6. It is a discovered mate: the pawn \
                 leaves c5 and uncovers the rook on h5."
            ),
            "{}",
            said(&m)
        );
        assert!(
            said(&m).contains("It comes from an en passant capture on b6."),
            "{}",
            said(&m)
        );
    }

    #[test]
    fn underpromotion_mate_names_the_piece() {
        let m = mate_after("6bn/5Ppk/6pp/8/8/8/8/6K1 w - - 0 30", &["f8=N#"]);
        assert_eq!(
            m.mechanisms,
            vec![mate::Mechanism::Underpromotion {
                role: Role::Knight,
                mates: true
            }]
        );
        assert_eq!(m.pattern, Some(Pattern::Smothered));
        let text = said(&m);
        assert!(text.starts_with("This is a smothered mate: "), "{text}");
        assert!(
            text.contains(
                "The pawn promotes to a knight, not a queen, and the knight is what mates."
            ),
            "{text}"
        );
    }

    #[test]
    fn double_check_mate_says_so() {
        let m = mate_after("3qkb2/5p2/8/8/8/8/4B3/4R1K1 w - - 0 30", &["Bb5#"]);
        assert_eq!(m.mechanisms, vec![mate::Mechanism::DoubleCheck]);
        assert!(
            said(&m)
                .starts_with("It is a double-check mate from the rook on e1 and the bishop on b5")
        );
    }

    #[test]
    fn discovered_mate_names_the_piece_that_moved_and_the_checker() {
        let m = mate_after("RB4k1/5ppp/8/8/8/8/8/6K1 w - - 0 30", &["Be5#"]);
        assert_eq!(m.pattern, Some(Pattern::BackRank));
        let text = said(&m);
        assert!(
            text.starts_with(
                "This is a back-rank mate: the king is trapped on its back rank behind its own \
                 pawns. It is a discovered mate: the bishop leaves b8 and uncovers the rook on a8."
            ),
            "{text}"
        );
    }

    #[test]
    fn an_underpromotion_that_uncovers_the_check_does_not_claim_the_new_piece_mates() {
        // e8=N: the knight does not give check; the rook on a7 does, along the opened rank.
        let m = mate_after("7r/R3P2k/6pp/8/2B5/8/8/6K1 w - - 0 30", &["e8=N#"]);
        assert_eq!(
            m.mechanisms,
            vec![
                mate::Mechanism::Underpromotion {
                    role: Role::Knight,
                    mates: false
                },
                mate::Mechanism::Discovered {
                    moved: (Role::Pawn, Square::E7),
                    checker: (Role::Rook, Square::A7),
                },
            ]
        );
        let text = said(&m);
        assert!(
            text.contains(
                "The pawn promotes to a knight. It is a discovered mate: the pawn leaves e7 and \
                 uncovers the rook on a7."
            ),
            "{text}"
        );
        assert!(!text.contains("is what mates"), "{text}");
    }

    #[test]
    fn a_pinned_en_passant_capture_is_named() {
        // g4#: the pawn on h4 could take en passant on g3, but leaving the h-file opens the rook
        // on h1 onto the king.
        let m = mate_after("5B2/4N3/8/7k/5K1p/8/6P1/7R w - - 0 30", &["g4#"]);
        assert_eq!(
            m.anatomy.pinned_capturers,
            vec![mate::Pinned {
                piece: (Role::Pawn, Square::H4),
                pinner: (Role::Rook, Square::H1),
            }]
        );
        assert!(
            said(&m)
                .contains("The pawn on h4 could take it, but the rook on h1 pins it to the king."),
            "{}",
            said(&m)
        );
    }

    #[test]
    fn review_regressions_do_not_misname_the_pattern() {
        // Knights and bishops that only hit the king's own pawns play no part: a back-rank mate.
        assert_eq!(
            pattern_of("4R1k1/5ppp/8/4N1N1/2B5/8/1B6/6K1 b - - 0 20"),
            Some(Pattern::BackRank)
        );
        // Boden's mate with a knight hitting an own pawn is still Boden's, not Blackburne's.
        assert_eq!(
            pattern_of("2kr4/3p4/B4N2/8/5B2/8/8/6K1 b - - 0 30"),
            Some(Pattern::Boden)
        );
        // The knight guards the rook but the bishop covers g8: not an Arabian mate.
        assert_ne!(
            pattern_of("7k/7R/8/6N1/2B5/8/8/6K1 b - - 0 30"),
            Some(Pattern::Arabian)
        );
        // Queen, rook and king on one file: a support mate, not a triangle.
        assert_eq!(
            pattern_of("4k3/3pQ3/8/8/8/8/8/4R1K1 b - - 0 30"),
            Some(Pattern::Support)
        );
        assert_eq!(
            pattern_of("5rk1/5p1Q/8/8/8/8/8/6KR b - - 0 30"),
            Some(Pattern::Support)
        );
        // A distant bishop check is not Réti's mate, whatever boxes the king in.
        assert_ne!(
            pattern_of("1bkb4/1pp5/8/5B2/8/8/8/5RK1 b - - 0 30"),
            Some(Pattern::Reti)
        );
        // A second rook on the seventh that takes no part makes no blind swine.
        assert_eq!(
            pattern_of("5rkn/Rp4R1/8/8/8/8/1B6/6K1 b - - 0 30"),
            Some(Pattern::Mayet)
        );
        // A queen checking from afar down the file is no epaulette mate.
        assert_ne!(
            pattern_of("3rkr2/8/7N/1B6/8/4Q3/8/6K1 b - - 0 30"),
            Some(Pattern::Epaulette)
        );
        // A double check keeps its back-rank shape.
        assert_eq!(
            pattern_of("4R1k1/5ppp/7N/8/8/8/8/6K1 b - - 0 30"),
            Some(Pattern::BackRank)
        );
    }

    #[test]
    fn two_queen_checks_with_a_rook_standing_by_are_not_a_railroad() {
        let m = mate_after(
            "5k2/3R1p2/8/8/8/8/8/1Q4K1 w - - 0 30",
            &["Qb4+", "Ke8", "Qe7#"],
        );
        assert_eq!(m.pattern, Some(Pattern::Triangle));
    }

    #[test]
    fn legals_mate_needs_the_queen_given_up_not_traded() {
        let line = [
            "e4", "e5", "Nf3", "d6", "Bc4", "Bg4", "Nc3", "g6", "Nxe5", "Bxd1", "Bxf7+", "Ke7",
            "Nd5#",
        ];
        let mut position = pos(START);
        for san in line {
            let mv = san
                .parse::<SanPlus>()
                .unwrap()
                .san
                .to_move(&position)
                .unwrap();
            position.play_unchecked(mv);
        }
        let fen = shakmaty::fen::Fen::from_position(&position, shakmaty::EnPassantMode::Legal)
            .to_string();
        // Swap Black's queen on d8 for a rook: the same mate, but no queen of Black's is left.
        let traded = fen.replacen("rn1q1bnr", "rn1r1bnr", 1);
        assert_ne!(traded, fen, "{fen}");
        assert_ne!(pattern_of(&traded), Some(Pattern::LegalsMate));
    }
}
