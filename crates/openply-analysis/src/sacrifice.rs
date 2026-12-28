//! The static sacrifice signal (docs/review-spec.md §3.6, rules `openply-grading-14`).
//!
//! A sacrifice risks a piece in a legal exchange now. A direct offer can eliminate
//! another threat, while a move that simply saves material and leaves a different
//! piece en prise cannot claim that piece. The opponent must have a profitable take,
//! and the engine evaluation establishes whether allowing it is sound.
//!
//! The exposure and desperado guards adapt WintrChess's `brilliant-move.ts`
//! (MIT-licensed ideas, reimplemented on shakmaty, research/R3 §4).

use shakmaty::{Chess, Move, Position, Role, Square};

use crate::see::{self, Offer};

/// What a sound-looking offer achieves, found from the position after the move.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Idea {
    /// The offered piece decoys a defender away from a square the mover then wins: the target is
    /// defended by the taker alone, and after the capture it is not defended at all.
    Decoy {
        /// The mover's piece that is offered.
        piece: Role,
        square: Square,
        /// The piece of the opponent that takes it.
        taker: Role,
        /// The square the taker leaves undefended, and the piece standing there.
        target: Square,
        target_piece: Role,
        /// The capture the mover plays once the offer is accepted, in UCI.
        capture: String,
    },
    /// Accepting the offer allows mate. `capture` is the mating move, UCI.
    Mate { capture: String },
    /// Accepting loses material to a follow-up capture, with no named decoy behind it.
    Material {
        capture: String,
        target: Square,
        target_piece: Role,
    },
    /// Nothing statically visible: the engine's evaluation is the whole story.
    Sound,
}

/// A piece the mover offers with the move, and what accepting it does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sacrifice {
    /// What the move gives up overall, in pawn units: the largest static gain the opponent can take
    /// less captures and promotion gains. A queen trade is 0, Bxf7+ (a pawn taken, a bishop
    /// offered) is 2. The classifier applies its threshold to this amount.
    pub material: u32,
    /// The value the move captured, in pawn units.
    pub captured: i32,
    /// The piece that is offered, and the cheapest capture of it.
    pub offer: Offer,
    /// The offer was already exposed before the move. A near-best non-capture
    /// can ignore it when the opponent's last move created the threat.
    pub preexisting: bool,
    /// The move gave check, so the capture is (also) a check evasion.
    pub check: bool,
    /// The mechanism found behind the offer.
    pub idea: Idea,
}

/// Whether a decoy fizzles when the opponent declines it. Accepting the offer is a real sacrifice
/// and is not refuted. When the engine declines, an immediate capture of the decoy's target ends
/// the idea with no further maneuver. An intervening move keeps it alive.
/// A declined deflection discounts the offer for Brilliant and also vetoes Great.
pub fn decoy_refuted(offered: &Sacrifice, pv: &[String]) -> bool {
    let capture = match &offered.idea {
        Idea::Decoy { capture, .. } | Idea::Material { capture, .. } => capture,
        Idea::Mate { .. } | Idea::Sound => return false,
    };
    let Some(reply) = pv.get(1) else {
        return false;
    };
    if reply.len() >= 4 && reply[2..4] == offered.offer.square.to_string() {
        return false;
    }
    pv.get(2).is_none_or(|next| next == capture)
}

/// The sacrifice the move `mv` offers, or `None` when it offers nothing (or offers something that
/// the guards above rule out).
pub fn offered_by(position: &Chess, mv: Move) -> Option<Sacrifice> {
    let (offer, offset) = offer_before_offset(position, mv)?;
    (!offset).then_some(offer)
}

/// Return the legal offer and whether an immediate material gain disqualifies it.
/// Used by parity diagnostics to distinguish a rejected offer from no offer.
/// Consumers awarding credit should use [`offered_by`].
pub fn offer_before_offset(position: &Chess, mv: Move) -> Option<(Sacrifice, bool)> {
    let mover = position.turn();
    let after = position.clone().play(mv).ok()?;
    // A move that ends the game offers nothing: there is no reply to punish it with.
    if after.is_game_over() {
        return None;
    }
    let after_exposure = see::exposure(&after, mover);
    if after_exposure.is_empty() {
        return None;
    }
    // In check there is no "before" exposure to measure: the opponent cannot be to move while the
    // mover's king is attacked, so the position cannot be turned around. The move is forced to
    // answer the check, so only the piece it moves can be a new offer (an interposition or a
    // capture of the checker that is left en prise); pieces that stay loose behind a forced
    // evasion (a king stepping out of a fork) are not offered by this move.
    let before_exposure = if position.is_check() {
        None
    } else {
        let before = see::with_turn(position, mover.other())?;
        Some(see::exposure(&before, mover))
    };
    let offer = match &before_exposure {
        Some(_) => *after_exposure.best()?,
        // A check evasion is different: pieces left loose behind it are not offered by the evasion.
        None => *after_exposure
            .offers
            .iter()
            .find(|offer| offer.square == mv.to())?,
    };
    // A pawn push, including one that promotes and is immediately taken, risks only a pawn.
    // A later swing in a truncated PV cannot turn this into a piece offer.
    if offer.role == Role::Pawn || offer.gain - see::promotion_gain(mv) < 2 {
        return None;
    }
    let direct = offer.square == mv.to();
    // A direct sacrifice can remove an attacker or save another piece. With an
    // indirect offer, reduced exposure instead suggests a routine rescue.
    if !direct
        && before_exposure
            .as_ref()
            .is_some_and(|before| after_exposure.total() < before.total())
    {
        return None;
    }
    let origin = if direct { mv.from()? } else { offer.square };
    if see::is_trapped(position, origin) {
        return None;
    }
    // A capture that offers back the same value is a trade, not a sacrifice.
    let captured = mv.capture().map(see::role_value).unwrap_or(0);
    let net = offer.gain - captured - see::promotion_gain(mv);
    if net <= 0 {
        return None;
    }
    let (idea, counter_gain) = idea(&after, &offer);
    // Recaptures on the offer square are already in SEE. Elsewhere, immediately
    // collecting a more valuable piece is a material win unless accepting the
    // sacrifice actually deflected its defender. For a stationary piece even
    // breaking even on another square is usually a mutual attack.
    let offset = (direct
        && counter_gain > see::role_value(offer.role)
        && !matches!(idea, Idea::Decoy { .. }))
        || (!direct && counter_gain >= net);
    let material = u32::try_from(net).unwrap_or(0);
    let sacrifice = Sacrifice {
        material,
        captured,
        offer,
        preexisting: before_exposure
            .as_ref()
            .is_some_and(|before| before.on(offer.square).is_some()),
        check: after.is_check(),
        idea,
    };
    Some((sacrifice, offset))
}

/// Tactical payoff and largest immediate SEE gain away from the exchange square.
fn idea(after: &Chess, offer: &Offer) -> (Idea, i32) {
    let Some(capture) = after
        .legal_moves()
        .into_iter()
        .find(|mv| mv.to() == offer.square && mv.from() == Some(offer.from))
    else {
        return (Idea::Sound, 0);
    };
    let Ok(accepted) = after.clone().play(capture) else {
        return (Idea::Sound, 0);
    };
    // The mover is to move again: mate first, then material.
    if let Some(mate) = mate_in_one(&accepted) {
        return (Idea::Mate { capture: mate }, 0);
    }
    let taker_color = accepted.turn().other(); // the piece that just captured
    let mut counter_gain = 0;
    let mut best: Option<(i32, Move, Role)> = None;
    for mv in accepted.legal_moves() {
        let Some(role) = mv.capture() else {
            continue;
        };
        let gain = see::capture_gain(&accepted, mv);
        if gain <= 0 {
            continue;
        }
        if mv.to() != offer.square {
            counter_gain = counter_gain.max(gain);
        }
        if best.is_none_or(|(top, ..)| gain > top) {
            best = Some((gain, mv, role));
        }
    }
    let Some((_, mv, target_piece)) = best else {
        return (Idea::Sound, 0);
    };
    let target = mv.to();
    // Was the square the mover now wins defended by the taker alone? Then the capture pulled the
    // defender away, which is what makes this a decoy rather than a plain material win.
    let board = after.board();
    let defenders = board.attacks_to(target, taker_color, board.occupied());
    if target != offer.square
        && defenders == shakmaty::Bitboard::from(offer.from)
        && !accepted
            .board()
            .attacks_to(target, taker_color, accepted.board().occupied())
            .any()
    {
        return (
            Idea::Decoy {
                piece: offer.role,
                square: offer.square,
                taker: offer.taker,
                target,
                target_piece,
                capture: mv.to_uci(shakmaty::CastlingMode::Standard).to_string(),
            },
            counter_gain,
        );
    }
    (
        Idea::Material {
            capture: mv.to_uci(shakmaty::CastlingMode::Standard).to_string(),
            target,
            target_piece,
        },
        counter_gain,
    )
}

/// The mover's mate in one in `position`, if there is one, in UCI.
fn mate_in_one(position: &Chess) -> Option<String> {
    for mv in position.legal_moves() {
        let Ok(after) = position.clone().play(mv) else {
            continue;
        };
        if after.is_checkmate() {
            return Some(mv.to_uci(shakmaty::CastlingMode::Standard).to_string());
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::fen::Fen;
    use shakmaty::uci::UciMove;
    use shakmaty::{CastlingMode, FromSetup};

    fn pos(fen: &str) -> Chess {
        let fen = Fen::from_ascii(fen.as_bytes()).expect("test FEN parses");
        Chess::from_setup(fen.into_setup(), CastlingMode::Standard).expect("test FEN is legal")
    }

    fn mv(position: &Chess, uci: &str) -> Move {
        let uci = UciMove::from_ascii(uci.as_bytes()).expect("test move parses");
        uci.to_move(position).expect("test move is legal")
    }

    #[test]
    fn an_interposition_while_in_check_can_offer_material() {
        // White is in check from the rook on e8 and blocks with Ne4, leaving the knight to fxe4.
        let position = pos("4r1k1/8/8/5p2/8/2N5/8/4K3 w - - 0 1");
        assert!(position.is_check());
        let sacrifice =
            offered_by(&position, mv(&position, "c3e4")).expect("the blocking knight is offered");
        assert_eq!(sacrifice.material, 3);
        assert_eq!(sacrifice.offer.square, Square::E4);
        // The same offer without the check was always seen.
        let quiet = pos("3r2k1/8/8/5p2/8/2N5/8/4K3 w - - 0 1");
        assert_eq!(
            offered_by(&quiet, mv(&quiet, "c3e4")).map(|s| s.material),
            Some(3)
        );
    }

    #[test]
    fn a_king_stepping_out_of_a_fork_offers_nothing() {
        // The knight on f3 checks the king on e1 and forks the rook on h2: the rook is lost
        // whatever the king does, which is not a sacrifice by the king move.
        let position = pos("4k3/8/8/8/8/5n2/7R/4K3 w - - 0 1");
        assert!(position.is_check());
        assert!(offered_by(&position, mv(&position, "e1e2")).is_none());
    }

    /// The reported game: position after 7...b5, white plays Bxf7+.
    const BXF7: &str = "r1bqkb1r/2p2ppp/p1p2n2/1p6/2B1P3/2N5/PPP2PPP/R1BQK2R w KQkq - 0 8";

    #[test]
    fn the_bxf7_decoy_offers_a_bishop_and_names_the_decoy() {
        let position = pos(BXF7);
        let sacrifice = offered_by(&position, mv(&position, "c4f7")).expect("a sacrifice");
        assert_eq!(
            sacrifice.material, 2,
            "a pawn taken, a bishop offered: two pawns given up"
        );
        assert_eq!(sacrifice.captured, 1);
        assert_eq!(sacrifice.offer.role, Role::Bishop);
        assert_eq!(sacrifice.offer.square, Square::F7);
        assert_eq!(sacrifice.offer.taker, Role::King);
        assert!(sacrifice.check, "Bxf7+ is a check");
        assert!(
            decoy_refuted(&sacrifice, &["c4f7".into(), "e8e7".into(), "d1d8".into()]),
            "Ke7 declines and Qxd8 follows immediately: no follow-up"
        );
        assert!(
            !decoy_refuted(&sacrifice, &["c4f7".into(), "e8f7".into(), "d1d8".into()]),
            "Kxf7 accepts the bishop, a real offer"
        );
        assert_eq!(
            sacrifice.idea,
            Idea::Decoy {
                piece: Role::Bishop,
                square: Square::F7,
                taker: Role::King,
                target: Square::D8,
                target_piece: Role::Queen,
                capture: "d1d8".to_string(),
            },
            "the king is pulled off d8, so Qxd8 wins the queen"
        );
    }

    #[test]
    fn a_defender_that_still_guards_the_target_has_not_been_drawn_away() {
        // Bxf3 Rxf3 Rxf7 Rxf7. The rook still guards f7 along the file.
        let position = pos("7k/R4q2/8/8/5r2/5p2/4B3/R6K w - - 0 1");
        let after = position.clone().play(mv(&position, "e2f3")).unwrap();
        let exposure = see::exposure(&after, position.turn());
        let (payoff, _) = idea(&after, exposure.on(Square::F3).unwrap());
        assert!(matches!(
            payoff,
            Idea::Material {
                target: Square::F7,
                ..
            }
        ));
    }

    #[test]
    fn the_berkcan_bf7_decoy_is_live_with_the_bh4_followup() {
        // Test a possible continuation. In the stored PV, Bd5 and Nc6 precede Bh4+.
        let position = pos("rn1qk1nr/pb4bp/6p1/1pp1Pp2/8/1BN2NB1/PPP2PPP/R2QK2R w KQkq - 0 13");
        let offered = offered_by(&position, mv(&position, "b3f7")).expect("a sacrifice");
        assert!(matches!(offered.idea, Idea::Decoy { .. }));
        assert!(
            !decoy_refuted(
                &offered,
                &[
                    "b3f7".into(),
                    "e8e7".into(),
                    "g3h4".into(),
                    "g8f6".into(),
                    "f7d5".into(),
                ]
            ),
            "Bh4+ is a follow-up, not an immediate queen trade"
        );
    }

    #[test]
    fn a_quiet_developing_move_offers_nothing() {
        // Nothing is attacked before or after 1.Nf3.
        let position = pos("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1");
        assert_eq!(offered_by(&position, mv(&position, "g1f3")), None);
    }

    #[test]
    fn ignoring_the_danger_to_an_already_exposed_piece_can_be_a_sacrifice() {
        // Coni35 vs ExperiencePoint, before 17...Bg5. The f5 bishop is exposed to Rxf5 before
        // the move; chess.com calls Bg5 Brilliant for ignoring that danger at an equal eval.
        let position = pos("r4rk1/4qppp/p1p2b2/2Pp1b2/1P1P4/P1N1P3/3QB1PP/R4RK1 b - - 0 17");
        let before =
            see::with_turn(&position, shakmaty::Color::White).expect("White can be to move");
        assert_eq!(
            see::exposure(&before, shakmaty::Color::Black)
                .on(Square::F5)
                .map(|offer| offer.gain),
            Some(3)
        );
        let after = position
            .clone()
            .play(mv(&position, "f6g5"))
            .expect("Bg5 is legal");
        assert_eq!(see::capture_gain(&after, mv(&after, "f1f5")), 3);
        assert_eq!(
            see::exposure(&after, shakmaty::Color::Black)
                .on(Square::F5)
                .map(|offer| offer.gain),
            Some(3)
        );
        let sacrifice = offered_by(&position, mv(&position, "f6g5"))
            .expect("the ignored danger to the f5 bishop is a sacrifice");
        assert_eq!(sacrifice.material, 3);
        assert_eq!(sacrifice.offer.square, Square::F5);
    }

    #[test]
    fn another_piece_can_ignore_an_existing_threat() {
        // The bishop on c4 was already hanging to b5 and remains offered after Be3. The engine's
        // best-move and soundness gates decide whether that is Brilliant; the static signal must
        // not discard the offer merely because it predates the move.
        let position = pos(BXF7);
        let sacrifice =
            offered_by(&position, mv(&position, "c1e3")).expect("the old offer remains");
        assert_eq!(sacrifice.offer.square, Square::C4);
        assert_eq!(sacrifice.material, 3);
    }

    #[test]
    fn a_move_that_ends_the_game_offers_nothing() {
        // 1.e4 e5 2.Qh5 Nc6 3.Bc4 Nf6?? 4.Qxf7#
        let position = pos("r1bqkb1r/pppp1ppp/2n2n2/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4");
        assert_eq!(offered_by(&position, mv(&position, "h5f7")), None);
    }

    #[test]
    fn moving_a_piece_out_of_danger_is_not_a_sacrifice() {
        // The white bishop is attacked on c4 by the b5 pawn and moves to a safe square.
        let position = pos("4k3/8/8/1p6/2B5/8/8/4K3 w - - 0 1");
        assert_eq!(offered_by(&position, mv(&position, "c4d3")), None);
    }

    #[test]
    fn an_exchange_can_remove_a_threat_to_the_queen() {
        // The knight attacks Qf5. Rxd4 cxd4 saves the queen but offers the exchange.
        let p = pos("6k1/8/8/2p2Q2/3n4/8/8/3R3K w - - 0 1");
        assert_eq!(offered_by(&p, mv(&p, "d1d4")).unwrap().material, 2);
        // Moving the queen to safety and leaving an unrelated bishop loose does not.
        let p = pos("k7/8/8/1pp2Q2/2Bn4/8/8/3R3K w - - 0 1");
        assert!(offered_by(&p, mv(&p, "f5f4")).is_none());
    }

    #[test]
    fn a_rook_already_hanging_elsewhere_offsets_a_direct_bishop_offer() {
        // Bxd5 cxd5 costs a bishop for a pawn. With Ra6 present, Nxa6
        // collects a rook that was available even before the offer.
        let offer = pos("1N3k2/8/2p5/3p4/8/8/6B1/6K1 w - - 0 1");
        assert_eq!(offered_by(&offer, mv(&offer, "g2d5")).unwrap().material, 2);
        let offset = pos("1N3k2/8/r1p5/3p4/8/8/6B1/6K1 w - - 0 1");
        assert_eq!(see::capture_gain(&offset, mv(&offset, "b8a6")), 5);
        assert!(offer_before_offset(&offset, mv(&offset, "g2d5")).unwrap().1);
        assert!(offered_by(&offset, mv(&offset, "g2d5")).is_none());
    }

    #[test]
    fn a_mutual_attack_is_not_an_indirect_sacrifice() {
        // Rh3 attacks the bishop on a3. After ...bxc4, Rxa3 simply trades bishops.
        let mutual = pos("k7/8/8/1p6/2B5/b7/8/4K2R w - - 0 1");
        assert!(offered_by(&mutual, mv(&mutual, "h1h3")).is_none());
        let quiet = pos("k7/8/8/1p6/2B5/8/8/4K2R w - - 0 1");
        assert!(offered_by(&quiet, mv(&quiet, "h1h3")).is_some());
    }

    #[test]
    fn a_trapped_piece_that_hops_away_is_a_desperado() {
        // The knight on a1 is lost wherever it goes (see `see::is_trapped`); a1-b3 is no offer.
        let position = pos("7k/8/8/8/8/r2b4/8/N3K3 w - - 0 1");
        assert_eq!(offered_by(&position, mv(&position, "a1b3")), None);
        // With the bishop on f6 guarding it, the knight could stay: now the same hop gives it up.
        let guarded = pos("6k1/8/5B2/8/8/r2b4/8/N3K3 w - - 0 1");
        let offer = offered_by(&guarded, mv(&guarded, "a1b3")).expect("a knight offer");
        assert_eq!(offer.material, 3);
    }

    #[test]
    fn an_equal_trade_is_not_a_sacrifice() {
        // Qxd8+ Kxd8 is a queen trade, not an offer.
        let position = pos("3qk3/8/8/8/8/8/8/3QK3 w - - 0 1");
        assert_eq!(offered_by(&position, mv(&position, "d1d8")), None);
    }

    #[test]
    fn taking_a_knight_for_a_rook_is_an_exchange_offer_even_without_a_payoff_in_one() {
        // After Rxe5 dxe5 the missing exchange is real, whether or not a PV accepts it.
        let exchange = pos("6k1/8/3p4/4n3/8/8/8/4R1K1 w - - 0 1");
        let offer = offered_by(&exchange, mv(&exchange, "e1e5")).expect("exchange");
        assert_eq!(
            (offer.offer.gain, offer.captured, offer.material),
            (5, 3, 2)
        );
        assert_eq!(offer.idea, Idea::Sound);

        // With the defender gone, Rxe5 simply wins the knight.
        let free = pos("6k1/8/8/4n3/8/8/8/4R1K1 w - - 0 1");
        assert_eq!(offered_by(&free, mv(&free, "e1e5")), None);
    }

    #[test]
    fn a_piece_offer_can_cost_one_pawn_after_both_captures() {
        // Rxe5 Bxe5 Nxe5 trades the rook for a bishop and a pawn.
        let position = pos("6k1/8/3b4/4p3/8/5N2/8/4R1K1 w - - 0 1");
        let offer = offered_by(&position, mv(&position, "e1e5")).expect("exchange");
        assert_eq!(
            (offer.offer.gain, offer.captured, offer.material),
            (2, 1, 1)
        );
        // An ordinary pawn push can have the same net cost without risking a piece.
        let pawn = pos("6k1/8/3b4/8/4P3/8/8/6K1 w - - 0 1");
        let after = pawn.clone().play(mv(&pawn, "e4e5")).unwrap();
        assert_eq!(see::exposure(&after, pawn.turn()).best_gain(), 1);
        assert_eq!(offered_by(&pawn, mv(&pawn, "e4e5")), None);
    }

    #[test]
    fn promoting_into_a_capture_does_not_offer_a_queen() {
        let position = pos("4k2r/6P1/8/8/8/8/8/4K3 w - - 0 1");
        for uci in ["g7g8q", "g7g8n"] {
            assert_eq!(offered_by(&position, mv(&position, uci)), None);
        }
        // A queen that was already on the board really does cost nine pawns.
        let queen = pos("4k2r/6Q1/8/8/8/8/8/4K3 w - - 0 1");
        assert_eq!(offered_by(&queen, mv(&queen, "g7g8")).unwrap().material, 9);
    }

    #[test]
    fn an_offer_with_no_static_follow_up_is_still_an_offer() {
        // The knight steps from e2 to d4, where the c5 pawn takes it for free.
        let position = pos("4k3/8/8/2p5/8/8/4N3/4K3 w - - 0 1");
        let sacrifice = offered_by(&position, mv(&position, "e2d4")).expect("d4 is covered");
        assert_eq!(sacrifice.material, 3);
        assert_eq!(sacrifice.captured, 0);
        assert_eq!(sacrifice.offer.role, Role::Knight);
        assert!(!sacrifice.check, "Nd4 is not a check");
        assert_eq!(sacrifice.idea, Idea::Sound);
    }
}
