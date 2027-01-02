use openply_core::{BlunderCause, Color, MoveClass};

use crate::testkit::{Scenario, rule};
use crate::{
    GamePrinciples, PrincipleId, PrincipleStatus, Severity, evaluate, rule_score, status_for,
};

const W: Color = Color::White;
const B: Color = Color::Black;

fn plies(p: &GamePrinciples, color: Color, id: PrincipleId) -> Vec<u16> {
    rule(p, color, id)
        .violations
        .iter()
        .map(|v| v.ply)
        .collect()
}

// ---- develop ---------------------------------------------------------------------------------

#[test]
fn develop_flags_an_early_queen_sortie_with_the_pieces_still_at_home() {
    let p = Scenario::opening(&["e4", "e5", "Qh5"])
        .mark(3, MoveClass::Inaccuracy)
        .run();
    let r = rule(&p, W, PrincipleId::Develop);
    assert_eq!(plies(&p, W, PrincipleId::Develop), vec![3]);
    let v = &r.violations[0];
    assert_eq!(v.severity, Severity::Lesson);
    assert_eq!(v.san, "Qh5");
    assert!(
        v.explanation.contains("queen from d1 to h5"),
        "{}",
        v.explanation
    );
    assert!(v.explanation.contains("knight on b1"), "{}", v.explanation);
    assert_eq!(r.status, PrincipleStatus::Broken);
    assert_eq!(r.score, Some(-100));
}

#[test]
fn develop_does_not_flag_a_queen_move_the_grading_found_sound() {
    let p = Scenario::opening(&["e4", "e5", "Qh5"]).run();
    let r = rule(&p, W, PrincipleId::Develop);
    assert!(r.violations.is_empty());
    assert_eq!(r.status, PrincipleStatus::NotApplicable);
    assert_eq!(r.score, None);
}

#[test]
fn develop_does_not_call_a_queen_shuffle_on_the_back_ranks_a_sortie() {
    let p = Scenario::opening(&["e4", "e5", "Qe2"])
        .mark(3, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&p, W, PrincipleId::Develop).is_empty());
}

#[test]
fn develop_counts_minor_piece_moves_as_followed() {
    let p = Scenario::opening(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5"]).run();
    let r = rule(&p, W, PrincipleId::Develop);
    assert_eq!((r.kept, r.observations), (2, 2));
    assert_eq!(r.status, PrincipleStatus::Kept);
    assert_eq!(r.score, Some(100));
}

#[test]
fn develop_leaves_a_bishop_retreat_from_a_pawn_attack_alone() {
    // Spanish: Bb5-a4 is a second move with the bishop, but a6 attacks it.
    let p = Scenario::opening(&["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Ba4"])
        .mark(7, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&p, W, PrincipleId::Develop).is_empty());
}

#[test]
fn develop_flags_a_rim_pawn_that_attacks_nothing_but_not_one_that_does() {
    let p = Scenario::opening(&["e4", "e5", "h3"])
        .mark(3, MoveClass::Inaccuracy)
        .run();
    assert_eq!(plies(&p, W, PrincipleId::Develop), vec![3]);
    // h3 hits the knight on g4: a real reason to push.
    let p = Scenario::opening(&["e4", "Nf6", "d3", "Ng4", "h3"])
        .mark(5, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&p, W, PrincipleId::Develop).is_empty());
}

#[test]
fn develop_judges_the_rim_pawn_that_moved_not_another_pawn() {
    // The e5 pawn attacks the knight on f6; the pawn that moved attacks nothing.
    let p = Scenario::opening(&["e4", "Nf6", "e5", "Nc6", "h3"])
        .mark(5, MoveClass::Inaccuracy)
        .run();
    assert_eq!(plies(&p, W, PrincipleId::Develop), vec![5]);
}

#[test]
fn a_king_beside_a_defended_knight_is_no_threat() {
    use crate::board::threatened;
    use shakmaty::fen::Fen;
    let board = |fen: &str| fen.parse::<Fen>().unwrap().into_setup().board;
    let e5 = shakmaty::Square::E5;
    let guarded = board("8/8/3k4/4N3/5P2/8/8/4K3 w - - 0 1");
    assert!(!threatened(&guarded, e5, shakmaty::Color::White));
    // A pinned defender still guards: a king may not step onto a square it attacks.
    let pinned = board("4r3/8/8/3k4/4N3/8/4B3/4K3 w - - 0 1");
    assert!(!threatened(
        &pinned,
        shakmaty::Square::D3,
        shakmaty::Color::White
    ));
    let pinned = board("8/8/3k4/4N3/5P2/6K1/7b/8 w - - 0 1");
    assert!(!threatened(&pinned, e5, shakmaty::Color::White));
    let loose = board("8/8/3k4/4N3/8/8/8/4K3 w - - 0 1");
    assert!(threatened(&loose, e5, shakmaty::Color::White));
}

#[test]
fn an_empty_starting_position_means_the_normal_one() {
    let scenario = Scenario::opening(&["e4", "e5", "Qh5"]).mark(3, MoveClass::Inaccuracy);
    let mut game = scenario.game();
    let analysis = scenario.analysis(&game);
    let normal = evaluate(&game, &analysis);
    game.initial_fen = String::new();
    assert_eq!(evaluate(&game, &analysis), normal);
    assert!(!normal.all_violations().is_empty());
}

#[test]
fn develop_flags_a_second_move_with_a_free_knight() {
    let p = Scenario::opening(&["Nf3", "d5", "Ne5", "e6", "Nc6"])
        .mark(5, MoveClass::Mistake)
        .run();
    let v = &rule(&p, W, PrincipleId::Develop).violations;
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].severity, Severity::Serious);
    assert!(v[0].explanation.contains("knight from e5 to c6"));
}

#[test]
fn develop_flags_a_rook_move_with_the_real_home_piece_count() {
    let p = Scenario::opening(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5", "Rg1"])
        .mark(7, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Develop).violations;
    assert_eq!(v.len(), 1);
    assert_eq!(
        v[0].explanation,
        "4. Rg1 moves the rook from h1 to g1 while 2 of 4 minor pieces still stand at home (knight on b1 and bishop on c1)."
    );
}

// ---- centre ----------------------------------------------------------------------------------

#[test]
fn centre_flags_a_flank_move_while_the_opponent_holds_the_centre() {
    let p = Scenario::opening(&["a3", "e5", "h3", "d5"])
        .mark(3, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Centre).violations;
    assert_eq!(v.len(), 1, "{v:?}");
    assert_eq!(v[0].ply, 3);
    assert_eq!(
        v[0].explanation,
        "2. h3 moves h2-h3 away from the centre: you cover 0 of the four centre squares, they cover 2; their pawns hold e5, and none of your pawns stands on d4, e4, d5 or e5."
    );
    assert!(v[0].advice.contains("was available"), "{}", v[0].advice);
}

#[test]
fn centre_never_counts_more_squares_than_the_centre_has() {
    let p = Scenario::opening(&["Nf3", "d5", "d3", "e5", "h3"])
        .mark(5, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Centre).violations;
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(
        v[0].explanation.contains(
            "you cover 3 of the four centre squares, they cover 4; their pawns hold d5 and e5"
        ),
        "{}",
        v[0].explanation
    );
}

#[test]
fn centre_counts_pieces_aimed_at_the_centre_so_hypermodern_play_is_safe() {
    let p = Scenario::opening(&["Nf3", "e5", "h3"])
        .mark(3, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&p, W, PrincipleId::Centre).is_empty());
}

#[test]
fn centre_does_not_call_the_fianchetto_push_a_flank_move() {
    let fianchetto = Scenario::opening(&["a3", "e5", "g3", "d5"])
        .mark(3, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&fianchetto, W, PrincipleId::Centre).is_empty());
    let wing = Scenario::opening(&["a3", "e5", "g4", "d5"])
        .mark(3, MoveClass::Inaccuracy)
        .run();
    assert_eq!(plies(&wing, W, PrincipleId::Centre), vec![3]);
}

#[test]
fn centre_does_not_blame_the_flank_when_the_best_reply_simply_takes_material() {
    // chesscom:187357701396: 5...b5 leaves the b-pawn to 6.Nxb5. The concrete tactic, not the
    // centre principle, is the explanation; the stored class stays Inaccuracy and its loss 0.0989.
    let scenario = Scenario::opening(&[
        "d4", "d5", "Nf3", "Nc6", "c4", "dxc4", "Nc3", "Nf6", "e3", "b5", "Nxb5",
    ])
    .mark(10, MoveClass::Inaccuracy);
    let game = scenario.game();
    let mut analysis = scenario.analysis(&game);
    analysis.plies[9].best_uci = Some("e7e5".to_string());
    analysis.plies[9].sacrificed_material = 2;
    analysis.plies[10].best_uci = Some("c3b5".to_string());
    let p = evaluate(&game, &analysis);
    assert!(
        p.all_violations().iter().all(|v| v.ply != 10),
        "{:?}",
        p.all_violations()
    );
}

#[test]
fn centre_counts_a_central_pawn_move_as_followed() {
    let p = Scenario::opening(&["e4", "e5", "d4"]).run();
    let r = rule(&p, W, PrincipleId::Centre);
    assert_eq!(r.kept, 2);
    assert_eq!(r.status, PrincipleStatus::Kept);
}

// ---- castle ----------------------------------------------------------------------------------

#[test]
fn castle_counts_castling_as_followed() {
    let p = Scenario::opening(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5", "O-O"]).run();
    let r = rule(&p, W, PrincipleId::Castle);
    assert_eq!((r.kept, r.observations), (1, 1));
    assert_eq!(r.status, PrincipleStatus::Kept);
}

#[test]
fn castle_flags_a_king_move_that_gives_up_castling() {
    let p = Scenario::opening(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5", "Ke2"])
        .mark(7, MoveClass::Mistake)
        .run();
    let v = &rule(&p, W, PrincipleId::Castle).violations;
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].title, "King move gives up castling");
    assert!(v[0].explanation.contains("e1 to e2"));
    // The same move graded sound is a legal choice.
    let sound = Scenario::opening(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5", "Ke2"]).run();
    assert!(plies(&sound, W, PrincipleId::Castle).is_empty());
}

#[test]
fn castle_flags_a_king_that_stays_when_castling_was_legal_and_the_e_file_is_open() {
    let line = [
        "e4", "e5", "Nf3", "Nc6", "d4", "exd4", "Bc4", "Nf6", "e5", "d5", "exf6", "dxc4", "fxg7",
        "Bxg7", "Nc3",
    ];
    let p = Scenario::opening(&line)
        .mark(15, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Castle).violations;
    assert_eq!(v.len(), 1, "{v:?}");
    assert!(v[0].explanation.contains("O-O"), "{}", v[0].explanation);
    assert!(v[0].explanation.contains("e-file"));
    let sound = Scenario::opening(&line).run();
    assert!(plies(&sound, W, PrincipleId::Castle).is_empty());
}

#[test]
fn castle_leaves_a_king_with_a_pawn_on_the_e_file_alone() {
    let p = Scenario::opening(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5", "Nc3"])
        .mark(7, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&p, W, PrincipleId::Castle).is_empty());
}

// ---- activity --------------------------------------------------------------------------------

const KNIGHT_D5: &str = "4k3/pppp1ppp/8/3N4/8/8/PPP2PPP/4K3 w - - 0 1";

#[test]
fn activity_flags_a_knight_that_walks_from_a_great_square_to_a_cramped_one() {
    let p = Scenario::middlegame(KNIGHT_D5, &["Nb4"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Activity).violations;
    assert_eq!(v.len(), 1);
    assert!(v[0].explanation.contains("d5") && v[0].explanation.contains("b4"));
    assert!(
        v[0].explanation.contains("6 safe squares"),
        "{}",
        v[0].explanation
    );
}

#[test]
fn activity_leaves_a_knight_that_was_attacked_alone() {
    let p = Scenario::middlegame("4k3/pppp1ppp/4p3/3N4/8/8/PPP2PPP/4K3 w - - 0 1", &["Nb4"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&p, W, PrincipleId::Activity).is_empty());
}

#[test]
fn activity_needs_the_grading_to_object() {
    let p = Scenario::middlegame(KNIGHT_D5, &["Nb4"]).run();
    assert!(rule(&p, W, PrincipleId::Activity).violations.is_empty());
}

#[test]
fn activity_counts_a_move_to_a_more_active_square_as_followed() {
    let p = Scenario::middlegame("4k3/pppp1ppp/8/8/1N6/8/PPP2PPP/4K3 w - - 0 1", &["Nd5"]).run();
    let r = rule(&p, W, PrincipleId::Activity);
    assert_eq!((r.kept, r.observations), (1, 1));
}

#[test]
fn activity_leaves_a_tactical_loss_to_the_tactic() {
    let p = Scenario::middlegame(KNIGHT_D5, &["Nb4"])
        .mark(1, MoveClass::Blunder)
        .cause(1, BlunderCause::HungPiece)
        .run();
    assert!(plies(&p, W, PrincipleId::Activity).is_empty());
}

// ---- king safety -----------------------------------------------------------------------------

const KING_UNDER_FIRE: &str = "r4rk1/ppp2ppp/8/8/6nq/2N5/PPP2PPP/R2Q1RK1 w - - 0 1";

#[test]
fn king_safety_flags_a_shield_pawn_advance_while_pieces_aim_at_the_king() {
    let p = Scenario::middlegame(KING_UNDER_FIRE, &["f4"])
        .mark(1, MoveClass::Mistake)
        .run();
    let v = &rule(&p, W, PrincipleId::KingSafety).violations;
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].severity, Severity::Serious);
    assert!(
        v[0].explanation.contains("queen on h4"),
        "{}",
        v[0].explanation
    );
    assert!(
        v[0].explanation.contains("knight on g4"),
        "{}",
        v[0].explanation
    );
}

#[test]
fn king_safety_is_quiet_when_the_enemy_queen_is_gone_or_the_move_is_sound() {
    let no_queen = Scenario::middlegame(
        "r4rk1/ppp2ppp/8/8/6n1/2N5/PPP2PPP/R2Q1RK1 w - - 0 1",
        &["f4"],
    )
    .mark(1, MoveClass::Mistake)
    .run();
    assert!(plies(&no_queen, W, PrincipleId::KingSafety).is_empty());
    let sound = Scenario::middlegame(KING_UNDER_FIRE, &["f4"]).run();
    assert!(plies(&sound, W, PrincipleId::KingSafety).is_empty());
}

#[test]
fn king_safety_ignores_a_pawn_move_far_from_the_king() {
    let p = Scenario::middlegame(KING_UNDER_FIRE, &["a3"])
        .mark(1, MoveClass::Mistake)
        .run();
    assert!(plies(&p, W, PrincipleId::KingSafety).is_empty());
}

// ---- trades ----------------------------------------------------------------------------------

const BXF7: &str = "r1bqk2r/pppp1ppp/2n2n2/2b1p3/2B1P3/5N2/PPPP1PPP/RNBQK2R w KQkq - 0 1";

#[test]
fn trades_flags_a_capture_the_exchange_makes_lose_material() {
    let p = Scenario::middlegame(BXF7, &["Bxf7+"])
        .mark(1, MoveClass::Mistake)
        .run();
    let v = &rule(&p, W, PrincipleId::Trades).violations;
    assert_eq!(v.len(), 1);
    assert!(
        v[0].explanation.contains("loses 2 points"),
        "{}",
        v[0].explanation
    );
    let sound = Scenario::middlegame(BXF7, &["Bxf7+"]).run();
    let r = rule(&sound, W, PrincipleId::Trades);
    assert_eq!((r.kept, r.violations.len()), (1, 0));
}

#[test]
fn trades_never_flags_a_recapture() {
    let p = Scenario::middlegame("4k3/8/2p3b1/3p4/4P3/2N5/8/4K3 b - - 0 1", &["dxe4", "Nxe4"])
        .mark(2, MoveClass::Mistake)
        .run();
    assert!(plies(&p, W, PrincipleId::Trades).is_empty());
}

#[test]
fn trades_never_flags_a_pawn_capture() {
    let p = Scenario::middlegame("4k3/8/2p3b1/3p4/4P3/2N5/8/4K3 b - - 0 1", &["dxe4"])
        .mark(1, MoveClass::Mistake)
        .run();
    assert!(plies(&p, B, PrincipleId::Trades).is_empty());
}

#[test]
fn trades_flags_an_even_trade_of_pieces_when_behind_but_not_when_ahead() {
    let behind = Scenario::middlegame("3rk3/ppp5/8/3b4/8/2N5/8/R3K3 w - - 0 1", &["Nxd5"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&behind, W, PrincipleId::Trades).violations;
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].title, "Trading down while behind");
    assert!(
        v[0].explanation.contains("3 points behind"),
        "{}",
        v[0].explanation
    );
    let ahead = Scenario::middlegame("3rk3/8/8/3b4/8/2N5/PPP5/R3K3 w - - 0 1", &["Nxd5"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&ahead, W, PrincipleId::Trades).is_empty());
}

#[test]
fn trades_counts_a_recapture_that_promotes() {
    // Nxa1 bxa1=Q trades knights and gives Black a queen.
    let p = Scenario::middlegame("6k1/8/8/8/8/1N6/1p4K1/n7 w - - 0 1", &["Nxa1"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Trades).violations;
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].title, "Capture that loses material");
}

// ---- rooks -----------------------------------------------------------------------------------

const ROOK_FILES: &str = "6k1/pp3ppp/8/3p4/3P4/8/PP3PPP/R5K1 w - - 0 1";

#[test]
fn rooks_flags_a_rook_on_a_closed_file_when_an_open_file_was_available() {
    let p = Scenario::middlegame(ROOK_FILES, &["Rd1"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Rooks).violations;
    assert_eq!(v.len(), 1);
    assert!(
        v[0].explanation.contains("pawn on d4"),
        "{}",
        v[0].explanation
    );
    assert!(v[0].explanation.contains("c-file"), "{}", v[0].explanation);
}

#[test]
fn rooks_counts_a_move_to_an_open_file_and_stays_quiet_when_sound() {
    let sound_closed = Scenario::middlegame(ROOK_FILES, &["Rd1"]).run();
    assert!(plies(&sound_closed, W, PrincipleId::Rooks).is_empty());
    let open = Scenario::middlegame(ROOK_FILES, &["Rc1"]).run();
    let r = rule(&open, W, PrincipleId::Rooks);
    assert_eq!((r.kept, r.violations.len()), (1, 0));
}

#[test]
fn rooks_leaves_a_tactical_loss_to_the_tactic() {
    let p = Scenario::middlegame(ROOK_FILES, &["Rd1"])
        .mark(1, MoveClass::Blunder)
        .cause(1, BlunderCause::OneMoveTactic)
        .run();
    assert!(plies(&p, W, PrincipleId::Rooks).is_empty());
}

#[test]
fn every_named_tactic_leaves_the_move_to_the_tactic_but_mate_does_not() {
    let flagged = |cause| {
        let p = Scenario::middlegame(ROOK_FILES, &["Rd1"])
            .mark(1, MoveClass::Blunder)
            .cause(1, cause)
            .run();
        !plies(&p, W, PrincipleId::Rooks).is_empty()
    };
    for cause in [
        BlunderCause::MiscountedExchange,
        BlunderCause::AllowedFork,
        BlunderCause::PinOrSkewer,
        BlunderCause::DiscoveredAttack,
        BlunderCause::TrappedPiece,
        BlunderCause::RemovedDefender,
        BlunderCause::Combination,
        BlunderCause::AllowedPromotion,
    ] {
        assert!(!flagged(cause), "{cause:?}");
    }
    for cause in [
        BlunderCause::Mate,
        BlunderCause::LostPawn,
        BlunderCause::EndgameTechnique,
        BlunderCause::Other,
    ] {
        assert!(flagged(cause), "{cause:?}");
    }
}

// ---- pawns -----------------------------------------------------------------------------------

#[test]
fn pawns_flags_a_capture_that_leaves_two_isolated_pawns() {
    let p = Scenario::middlegame("4k3/8/8/8/3p4/2P5/1P3PPP/4K3 w - - 0 1", &["cxd4"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Pawns).violations;
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].title, "Isolated pawn");
    assert!(v[0].explanation.contains("b2") && v[0].explanation.contains("d4"));
    let sound = Scenario::middlegame("4k3/8/8/8/3p4/2P5/1P3PPP/4K3 w - - 0 1", &["cxd4"]).run();
    assert!(plies(&sound, W, PrincipleId::Pawns).is_empty());
}

#[test]
fn pawns_flags_a_capture_that_doubles_pawns() {
    let p = Scenario::middlegame("4k3/8/8/8/8/2p5/1PP5/4K3 w - - 0 1", &["bxc3"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    let v = &rule(&p, W, PrincipleId::Pawns).violations;
    assert_eq!(v.len(), 1);
    assert_eq!(v[0].title, "Doubled pawns");
    assert!(v[0].explanation.contains("c-file"), "{}", v[0].explanation);
}

#[test]
fn pawns_leaves_a_neutral_move_alone_and_counts_a_supporting_pawn_move() {
    let neutral = Scenario::middlegame("4k3/8/2p5/1p6/8/1P6/P1P5/4K3 w - - 0 1", &["c4"])
        .mark(1, MoveClass::Inaccuracy)
        .run();
    assert!(plies(&neutral, W, PrincipleId::Pawns).is_empty());
    let supported = Scenario::middlegame("4k3/8/8/8/3P4/8/2P2P2/4K3 w - - 0 1", &["c3"]).run();
    let r = rule(&supported, W, PrincipleId::Pawns);
    assert_eq!((r.kept, r.violations.len()), (1, 0));
}

// ---- engine-wide invariants -------------------------------------------------------------------

fn all_scenarios() -> Vec<Scenario> {
    vec![
        Scenario::opening(&["e4", "e5", "Qh5"]).mark(3, MoveClass::Inaccuracy),
        Scenario::opening(&["a3", "e5", "h3", "d5"]).mark(3, MoveClass::Mistake),
        Scenario::opening(&["e4", "e5", "Nf3", "Nc6", "Bc4", "Bc5", "Ke2"])
            .mark(7, MoveClass::Mistake),
        Scenario::middlegame(KNIGHT_D5, &["Nb4"]).mark(1, MoveClass::Blunder),
        Scenario::middlegame(KING_UNDER_FIRE, &["f4"]).mark(1, MoveClass::Mistake),
        Scenario::middlegame(BXF7, &["Bxf7+"]).mark(1, MoveClass::Mistake),
        Scenario::middlegame(ROOK_FILES, &["Rd1"]).mark(1, MoveClass::Inaccuracy),
        Scenario::middlegame("4k3/8/8/8/3p4/2P5/1P3PPP/4K3 w - - 0 1", &["cxd4"])
            .mark(1, MoveClass::Inaccuracy),
    ]
}

#[test]
fn every_violation_points_at_a_played_ply_of_the_right_colour() {
    for scenario in all_scenarios() {
        let game = scenario.game();
        let p = scenario.run();
        assert!(!p.all_violations().is_empty());
        for v in p.all_violations() {
            let record = &game.moves[usize::from(v.ply) - 1];
            assert_eq!(record.san, v.san);
            assert_eq!(game.mover_of(v.ply), v.color);
            assert!((0.0..=1.0).contains(&v.ep_loss));
            assert!(!v.title.is_empty() && !v.explanation.is_empty() && !v.advice.is_empty());
        }
    }
}

#[test]
fn scores_stay_in_bounds_and_observations_add_up() {
    for scenario in all_scenarios() {
        let p = scenario.run();
        for r in p.white.iter().chain(p.black.iter()) {
            assert_eq!(r.observations, r.kept + r.violations.len() as u32);
            match r.score {
                Some(s) => assert!((-100..=100).contains(&s), "{s}"),
                None => assert_eq!(r.status, PrincipleStatus::NotApplicable),
            }
            assert_eq!(r.score.is_none(), r.observations == 0);
        }
    }
}

#[test]
fn both_sides_carry_all_eight_principles_in_order() {
    let p = Scenario::opening(&["e4", "e5"]).run();
    for side in [&p.white, &p.black] {
        let ids: Vec<PrincipleId> = side.iter().map(|r| r.id).collect();
        assert_eq!(ids, PrincipleId::ALL.to_vec());
    }
    assert_eq!(rule(&p, W, PrincipleId::Develop).label, "Develop pieces");
    assert_eq!(
        rule(&p, B, PrincipleId::Pawns).phase,
        openply_core::Phase::Middlegame
    );
}

#[test]
fn evaluation_is_deterministic() {
    for scenario in all_scenarios() {
        let game = scenario.game();
        let analysis = scenario.analysis(&game);
        let a = evaluate(&game, &analysis);
        let b = evaluate(&game, &analysis);
        assert_eq!(a, b);
        assert_eq!(
            serde_json::to_string(&a).unwrap(),
            serde_json::to_string(&b).unwrap()
        );
    }
}

#[test]
fn a_game_without_grading_is_not_applicable_everywhere() {
    let scenario = Scenario::opening(&["e4", "e5", "Qh5"]);
    let game = scenario.game();
    let mut analysis = scenario.analysis(&game);
    analysis.plies.clear();
    let p = evaluate(&game, &analysis);
    for r in p.white.iter().chain(p.black.iter()) {
        assert_eq!(r.status, PrincipleStatus::NotApplicable);
        assert_eq!(r.score, None);
    }
}

#[test]
fn replay_stops_at_the_first_illegal_move() {
    let scenario = Scenario::opening(&["e4", "e5", "Qh5"]).mark(3, MoveClass::Inaccuracy);
    let mut game = scenario.game();
    let analysis = scenario.analysis(&game);
    game.moves[2].uci = "d1d8".into();
    let p = evaluate(&game, &analysis);
    assert!(p.all_violations().is_empty());
}

#[test]
fn the_json_uses_snake_case_ids_and_statuses() {
    let p = Scenario::opening(&["e4", "e5", "Qh5"])
        .mark(3, MoveClass::Inaccuracy)
        .run();
    let json = serde_json::to_value(&p).unwrap();
    assert_eq!(json["rules_version"], crate::RULES_VERSION);
    let king = &json["white"][4];
    assert_eq!(king["id"], "king_safety");
    assert_eq!(king["status"], "not_applicable");
    assert_eq!(king["phase"], "middlegame");
    let develop = &json["white"][0];
    assert_eq!(develop["violations"][0]["severity"], "lesson");
    assert_eq!(develop["violations"][0]["principle"], "develop");
    assert_eq!(develop["violations"][0]["color"], "w");
    let mut keys: Vec<&String> = develop.as_object().unwrap().keys().collect();
    keys.sort();
    assert_eq!(
        keys,
        vec![
            "id",
            "kept",
            "label",
            "observations",
            "phase",
            "rule",
            "score",
            "status",
            "violations"
        ]
    );
}

#[test]
fn the_score_formula_is_pinned() {
    assert_eq!(rule_score(0, 0, 0), None);
    assert_eq!(rule_score(5, 0, 0), Some(100));
    assert_eq!(rule_score(3, 1, 0), Some(50));
    assert_eq!(rule_score(3, 0, 1), Some(25));
    assert_eq!(rule_score(1, 1, 0), Some(0));
    assert_eq!(rule_score(0, 0, 1), Some(-100));
    assert_eq!(rule_score(0, 0, 7), Some(-100));
    assert_eq!(rule_score(0, 3, 0), Some(-100));
    assert_eq!(rule_score(1, 0, 1), Some(-50));
}

#[test]
fn the_status_follows_the_score() {
    assert_eq!(status_for(0, 0, None), PrincipleStatus::NotApplicable);
    assert_eq!(status_for(4, 0, Some(100)), PrincipleStatus::Kept);
    assert_eq!(status_for(4, 1, Some(50)), PrincipleStatus::Mixed);
    assert_eq!(status_for(2, 1, Some(0)), PrincipleStatus::Mixed);
    assert_eq!(status_for(2, 2, Some(-50)), PrincipleStatus::Broken);
}

#[test]
fn ids_round_trip() {
    for id in PrincipleId::ALL {
        assert_eq!(PrincipleId::from_id(id.id()), Some(id));
        assert_eq!(
            serde_json::to_value(id).unwrap(),
            serde_json::Value::String(id.id().to_string())
        );
    }
    assert_eq!(PrincipleId::from_id("nope"), None);
}
