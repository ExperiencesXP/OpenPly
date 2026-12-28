//! Static exchange evaluation (SEE) over `shakmaty` positions.
//!
//! SEE answers one question about a capture: if both sides recapture on the same square with their
//! least valuable attacker until one of them stands pat, what does the side making the first
//! capture win or lose, in pawn units? It is the standard "swap algorithm" (chessprogramming.org,
//! *Static exchange evaluation*), with three deliberate choices:
//!
//! * **Legality, not pseudo-legality.** Recaptures are generated from [`Position::legal_moves`], so
//!   a piece that is pinned, or that cannot capture because its king is in check, never defends or
//!   attacks anything here. A piece "hanging" only to an illegal capture is not hanging.
//! * **X-rays are real.** Every recapture is computed on the position as it stands after the
//!   previous one, so a rook behind the piece that just left the square becomes an attacker exactly
//!   when it should. Nothing is memoised across the exchange.
//! * **Values are the grading scale** ([`crate::PAWN_VALUE`] …), so a gain of 2 is exactly the
//!   two pawns the Brilliant rule talks about.
//!
//! En passant is a normal capture for value purposes; it is not offered by [`exposure`], because
//! the captured pawn never stands on the target square (the only loss there is a pawn offer, which
//! no rule here depends on).

use shakmaty::{
    CastlingMode, Chess, Color, EnPassantMode, FromSetup, Move, Position, Role, Square,
};

use crate::{BISHOP_VALUE, KNIGHT_VALUE, PAWN_VALUE, QUEEN_VALUE, ROOK_VALUE};

/// Hard cap on the length of an exchange. A legal position cannot offer more than 16 captures on
/// one square (two of each piece plus promotions); the cap only guards against a pathological loop.
pub const SEE_MAX_CAPTURES: usize = 16;

/// A piece's value in pawn units, on the grading scale.
pub fn role_value(role: Role) -> i32 {
    let value = match role {
        Role::Pawn => PAWN_VALUE,
        Role::Knight => KNIGHT_VALUE,
        Role::Bishop => BISHOP_VALUE,
        Role::Rook => ROOK_VALUE,
        Role::Queen => QUEEN_VALUE,
        Role::King => 0,
    };
    i32::try_from(value).unwrap_or(0)
}

/// Material created by replacing a pawn, before any recapture on the promotion square.
pub(crate) fn promotion_gain(mv: Move) -> i32 {
    mv.promotion()
        .map_or(0, |piece| role_value(piece) - role_value(Role::Pawn))
}

/// Net material, in pawn units, that the side to move wins by playing the capture `mv` and then
/// both sides recapturing with their least valuable attacker. Negative when the capture loses
/// material; a non-capture scores 0.
pub fn capture_gain(position: &Chess, mv: Move) -> i32 {
    if mv.capture().is_none() {
        return 0;
    }
    let target = mv.to();
    let mut position = position.clone();
    let mut sequence: Vec<i32> = Vec::new();
    let mut pending = Some(mv);
    while sequence.len() < SEE_MAX_CAPTURES {
        let capture = match pending.take() {
            Some(mv) => mv,
            None => match least_valuable_capture(&position, target) {
                Some(mv) => mv,
                None => break,
            },
        };
        sequence.push(capture.capture().map(role_value).unwrap_or(0) + promotion_gain(capture));
        let Ok(next) = position.clone().play(capture) else {
            break;
        };
        position = next;
    }
    fold(&sequence)
}

/// The value of a whole exchange: `captured - max(0, rest)`, folded backwards so each side stops
/// recapturing as soon as continuing would cost it material.
fn fold(sequence: &[i32]) -> i32 {
    let mut gain = 0i32;
    for value in sequence.iter().rev() {
        gain = value - gain.max(0);
    }
    gain
}

/// The cheapest legal capture on `square`, the move SEE assumes each side plays.
fn least_valuable_capture(position: &Chess, square: Square) -> Option<Move> {
    let board = position.board();
    position
        .legal_moves()
        .into_iter()
        .filter(|mv| mv.to() == square && mv.capture().is_some())
        .min_by_key(|mv| {
            mv.from()
                .and_then(|from| board.piece_at(from))
                .map_or(i32::MAX, |piece| role_value(piece.role))
        })
}

/// One piece of one side that the other side can win material by taking, statically.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Offer {
    /// The piece that would be lost.
    pub role: Role,
    /// Where it stands.
    pub square: Square,
    /// What the taker wins by the exchange, in pawn units (>= 1).
    pub gain: i32,
    /// The least valuable piece that can take it and the square it takes from.
    pub taker: Role,
    pub from: Square,
}

/// Everything one side has en prise, largest gain first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Exposure {
    pub offers: Vec<Offer>,
}

impl Exposure {
    /// The best single capture available, if any.
    pub fn best(&self) -> Option<&Offer> {
        self.offers.first()
    }

    /// The largest gain available, 0 when nothing can be won.
    pub fn best_gain(&self) -> i32 {
        self.best().map_or(0, |offer| offer.gain)
    }

    /// The sum of every gain, the "how much material is en prise" figure.
    pub fn total(&self) -> i32 {
        self.offers.iter().map(|offer| offer.gain).sum()
    }

    /// The offer on a particular square, if that square is the one exposed.
    pub fn on(&self, square: Square) -> Option<&Offer> {
        self.offers.iter().find(|offer| offer.square == square)
    }

    pub fn is_empty(&self) -> bool {
        self.offers.is_empty()
    }
}

/// Material of `victim` that the side to move can win by capturing, one entry per exposed piece
/// with its best capture, sorted by gain.
///
/// The side to move must be the opponent of `victim` — after a move that is exactly the situation
/// the sacrifice test needs. For the position *before* a move, flip the turn first
/// ([`with_turn`]).
pub fn exposure(position: &Chess, victim: Color) -> Exposure {
    if position.turn() == victim {
        return Exposure::default();
    }
    let board = position.board();
    let mut offers: Vec<Offer> = Vec::new();
    for mv in position.legal_moves() {
        if mv.capture().is_none() {
            continue;
        }
        let to = mv.to();
        // En passant leaves the target square empty; a pawn offer is below every threshold here.
        let Some(piece) = board.piece_at(to) else {
            continue;
        };
        if piece.color != victim || piece.role == Role::King {
            continue;
        }
        let Some(from) = mv.from() else {
            continue;
        };
        let Some(taker) = board.piece_at(from) else {
            continue;
        };
        let gain = capture_gain(position, mv);
        if gain <= 0 {
            continue;
        }
        match offers.iter_mut().find(|offer| offer.square == to) {
            Some(existing) if gain > existing.gain => {
                existing.gain = gain;
                existing.taker = taker.role;
                existing.from = from;
            }
            Some(_) => {}
            None => offers.push(Offer {
                role: piece.role,
                square: to,
                gain,
                taker: taker.role,
                from,
            }),
        }
    }
    offers.sort_by(|left, right| {
        right
            .gain
            .cmp(&left.gain)
            .then_with(|| left.square.cmp(&right.square))
    });
    Exposure { offers }
}

/// The same position with the other side to move, for measuring exposure in a position where the
/// side that owns the pieces still had the move.
///
/// `None` when the side to move is in check: flipping the turn would leave the side *not* to move
/// in check, which no legal position allows (shakmaty rejects it as an opposite check). Callers
/// must handle that case themselves rather than treat `None` as "nothing to measure".
pub fn with_turn(position: &Chess, turn: Color) -> Option<Chess> {
    if position.turn() == turn {
        return Some(position.clone());
    }
    let mut setup = position.to_setup(EnPassantMode::Legal);
    setup.turn = turn;
    // En passant belongs only to the side whose turn we have just skipped.
    setup.ep_square = None;
    Chess::from_setup(setup, CastlingMode::Standard).ok()
}

/// Whether the piece on `square` is trapped: taking it wins material, and every legal move it has
/// lands on a square where the opponent still wins material from it. A move that frees such a piece
/// is a desperado or an escape, never a sacrifice.
///
/// In check the turn cannot be passed to price the capture, so there an attack on the piece is enough.
///
/// The piece's own side must be to move. A trade that gets the piece off for equal value counts as
/// an escape: it is not trapped, it is exchanging.
pub fn is_trapped(position: &Chess, square: Square) -> bool {
    let board = position.board();
    let Some(piece) = board.piece_at(square) else {
        return false;
    };
    if piece.role == Role::King || position.turn() != piece.color {
        return false;
    }
    let opponent = piece.color.other();
    if !board.attacks_to(square, opponent, board.occupied()).any() {
        return false;
    }
    if with_turn(position, opponent)
        .is_some_and(|passed| best_gain_on(&passed, piece.color, square) <= 0)
    {
        return false;
    }
    safe_destinations(position, square).next().is_none()
}

/// The played move is the only way to move a hanging piece (including a pawn)
/// without losing material to a capture. In check we cannot pass
/// the turn to establish that the piece hangs, so leave evasions to their own rule.
pub(crate) fn only_safe_escape(position: &Chess, played: Move) -> bool {
    let Some(from) = played.from() else {
        return false;
    };
    let board = position.board();
    let opponent = position.turn().other();
    if played.role() == Role::King
        || !board.attacks_to(from, opponent, board.occupied()).any()
        || !with_turn(position, opponent)
            .is_some_and(|passed| best_gain_on(&passed, position.turn(), from) > 0)
    {
        return false;
    }
    // A double push can lose the pawn off its destination square. Check every
    // alternative too, so a losing double push cannot hide a real escape.
    let mut exits = safe_destinations(position, from).filter_map(|(mv, after)| {
        let lost_en_passant = after.maybe_ep_square().is_some()
            && after
                .en_passant_moves()
                .into_iter()
                .any(|ep| capture_gain(&after, ep) > 0);
        (!lost_en_passant).then_some(mv)
    });
    exits.next() == Some(played) && exits.next().is_none()
}

/// The destination-square test used by `is_trapped`. Count a trade as an
/// escape when the capture covers the cost of the recapture.
fn safe_destinations(position: &Chess, square: Square) -> impl Iterator<Item = (Move, Chess)> + '_ {
    position.legal_moves().into_iter().filter_map(move |mv| {
        if mv.from() != Some(square) {
            return None;
        }
        let after = position.clone().play(mv).ok()?;
        let credit = mv.capture().map(role_value).unwrap_or(0) + promotion_gain(mv);
        (after.is_game_over() || best_gain_on(&after, position.turn(), mv.to()) <= credit)
            .then_some((mv, after))
    })
}

/// The opponent's best static gain on `square` in `after`, where the side to move is the opponent.
fn best_gain_on(after: &Chess, victim: Color, square: Square) -> i32 {
    if after.turn() == victim {
        return 0;
    }
    after
        .legal_moves()
        .into_iter()
        .filter(|mv| mv.to() == square && mv.capture().is_some())
        .map(|mv| capture_gain(after, mv))
        .max()
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::fen::Fen;
    use shakmaty::uci::UciMove;

    fn pos(fen: &str) -> Chess {
        let fen = Fen::from_ascii(fen.as_bytes()).expect("test FEN parses");
        Chess::from_setup(fen.into_setup(), CastlingMode::Standard).expect("test FEN is legal")
    }

    fn mv(position: &Chess, uci: &str) -> Move {
        let uci = UciMove::from_ascii(uci.as_bytes()).expect("test move parses");
        uci.to_move(position).expect("test move is legal")
    }

    #[test]
    fn a_hanging_knight_can_have_one_escape_including_an_equal_trade() {
        let only = pos("7k/8/8/8/8/r7/8/N3K3 w - - 0 1");
        assert!(only_safe_escape(&only, mv(&only, "a1c2")));
        assert!(!only_safe_escape(&only, mv(&only, "a1b3")));
        let trade = pos("7k/8/8/8/8/r2b4/2b5/N3K3 w - - 0 1");
        assert!(only_safe_escape(&trade, mv(&trade, "a1c2")));
        // A pawn attacks the knight but leaves both destinations safe.
        let two = pos("7k/8/8/8/8/8/1p6/N3K3 w - - 0 1");
        assert!(!only_safe_escape(&two, mv(&two, "a1c2")));
        // The rook covers b3 but the knight is no longer attacked.
        let safe = pos("7k/8/8/8/8/1r6/8/N3K3 w - - 0 1");
        assert!(!only_safe_escape(&safe, mv(&safe, "a1c2")));
    }

    #[test]
    fn a_pawn_lost_en_passant_has_not_escaped() {
        // The bishop threatens e2, and the d4 pawn can take either push.
        let loose = pos("k7/8/8/7b/3p4/8/4P3/K7 w - - 0 1");
        assert!(!only_safe_escape(&loose, mv(&loose, "e2e4")));
        // The d-pawn is pinned. The knight still covers e3, leaving e4 safe.
        let pinned = pos("3k4/8/8/7b/2np4/8/4P3/K2R4 w - - 0 1");
        assert!(only_safe_escape(&pinned, mv(&pinned, "e2e4")));
        // ...h5 loses to gxh6 e.p., so ...hxg6 is the only safe move.
        let trade = pos("r6r/2qkbp1p/p1p1p1P1/1p1pP1P1/1PnP1P2/P3PN2/R3K3/2BQ3R b - - 0 24");
        assert!(only_safe_escape(&trade, mv(&trade, "h7g6")));
    }

    #[test]
    fn a_free_piece_is_worth_its_value() {
        // Black queen on d5 can be taken by the white pawn on c4, undefended.
        let position = pos("4k3/8/8/3q4/2P5/8/8/4K3 w - - 0 1");
        assert_eq!(capture_gain(&position, mv(&position, "c4d5")), 9);
    }

    #[test]
    fn a_capture_promotion_credits_the_upgrade_until_the_new_piece_is_taken() {
        let free = pos("4k2r/6P1/8/8/8/8/8/4K3 w - - 0 1");
        assert_eq!(capture_gain(&free, mv(&free, "g7h8q")), 5 + 8);
        assert_eq!(capture_gain(&free, mv(&free, "g7h8n")), 5 + 2);
        let defended = pos("6kr/6P1/8/8/8/8/8/4K3 w - - 0 1");
        assert_eq!(capture_gain(&defended, mv(&defended, "g7h8q")), 5 - 1);
    }

    #[test]
    fn a_defended_piece_is_worth_the_difference() {
        // Rxe5 wins a pawn but the rook is taken by the pawn... and the pawn is recaptured.
        // White rook e1 takes a pawn on e5, defended by the d6 pawn, undefended itself.
        let position = pos("4k3/8/3p4/4p3/8/8/8/4R1K1 w - - 0 1");
        assert_eq!(capture_gain(&position, mv(&position, "e1e5")), 1 - 5);
        // A queen taking a queen defended by the king is an equal trade.
        let position = pos("3qk3/8/8/8/8/8/8/3QK3 w - - 0 1");
        assert_eq!(capture_gain(&position, mv(&position, "d1d8")), 0);
    }

    #[test]
    fn x_rays_are_seen_through_the_captured_piece() {
        // Qxd5: the black queen is defended by the rook behind it on d8 through an empty file, so
        // the queen trade on d5 is equal, not a queen win.
        let position = pos("3r2k1/8/8/3q4/8/8/8/3Q2K1 w - - 0 1");
        assert_eq!(capture_gain(&position, mv(&position, "d1d5")), 0);
    }

    #[test]
    fn a_pinned_defender_does_not_defend() {
        // The knight on g7 is the only defender of the black queen on f5, and it is pinned to the
        // king on h8 by the bishop on c3, so Qxf5 wins the queen outright.
        let position = pos("7k/6n1/8/5q2/8/2B5/8/5R1K w - - 0 1");
        assert_eq!(capture_gain(&position, mv(&position, "f1f5")), 9);
    }

    #[test]
    fn exposure_lists_what_the_side_to_move_can_win() {
        // Black to move: the white knight on c3 is loose, the white rook on e1 is defended.
        let position = pos("4k3/8/8/8/1p6/2N5/8/6K1 b - - 0 1");
        let exposure = exposure(&position, Color::White);
        let offer = exposure.best().expect("the knight is exposed");
        assert_eq!(offer.role, Role::Knight);
        assert_eq!(offer.square, Square::C3);
        assert_eq!(offer.gain, 3);
        assert_eq!(offer.taker, Role::Pawn);
        assert_eq!(exposure.total(), 3);
    }

    #[test]
    fn exposure_is_empty_when_the_owner_is_to_move() {
        let position = pos("4k3/8/8/8/8/2N5/8/4K3 w - - 0 1");
        assert!(exposure(&position, Color::White).is_empty());
    }

    #[test]
    fn a_trapped_piece_has_no_safe_square() {
        // The knight on a1 can only go to b3 (covered by the rook on a3) or c2 (covered by the
        // bishop on d3), and it has nothing to capture: anywhere it goes it is lost.
        let position = pos("7k/8/8/8/8/r2b4/8/N3K3 w - - 0 1");
        assert!(is_trapped(&position, Square::A1));
        // Nxc2 Bxc2 exchanges the knight for a bishop even though neither exit is safe.
        let trade = pos("7k/8/8/8/8/r2b4/2b5/N3K3 w - - 0 1");
        assert!(!is_trapped(&trade, Square::A1));
        // The same position without the bishop: c2 is safe, so the knight is not trapped.
        let position = pos("7k/8/8/8/8/r7/8/N3K3 w - - 0 1");
        assert!(!is_trapped(&position, Square::A1));
    }

    #[test]
    fn a_piece_that_cannot_be_won_is_not_trapped() {
        // The knight on d2 is pinned to the king and has no move, but the bishop on c1 guards it.
        let pinned = pos("4k3/8/8/8/1b6/8/3N4/2B1K3 w - - 0 1");
        assert!(!is_trapped(&pinned, Square::D2));
        // The rook attacks the knight on a1, which the bishop on f6 guards; both exits are covered.
        let guarded = pos("6k1/8/5B2/8/8/r2b4/8/N3K3 w - - 0 1");
        assert!(!is_trapped(&guarded, Square::A1));
        // A pawn that attacks the same knight and cuts off its guard does win something.
        let loose = pos("6k1/8/5B2/8/8/r2b4/1p6/N3K3 w - - 0 1");
        assert!(is_trapped(&loose, Square::A1));
    }

    #[test]
    fn with_turn_refuses_a_position_whose_side_to_move_is_in_check() {
        let position = pos("4r1k1/8/8/8/8/8/8/4K3 w - - 0 1");
        assert!(position.is_check());
        assert!(with_turn(&position, Color::Black).is_none());
    }

    #[test]
    fn switching_sides_clears_an_en_passant_right() {
        let p = pos("4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1");
        let flipped = with_turn(&p, Color::Black).unwrap();
        assert_eq!(flipped.legal_ep_square(), None);
    }

    #[test]
    fn with_turn_flips_between_the_sides() {
        let position = pos("4k3/8/8/8/8/8/8/4K2R w K - 0 1");
        let flipped = with_turn(&position, Color::Black).expect("flip");
        assert_eq!(flipped.turn(), Color::Black);
        assert_eq!(
            with_turn(&flipped, Color::White).expect("flip back").turn(),
            Color::White
        );
    }
}
