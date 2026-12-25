use crate::{
    CoachNote, VisualAction, coach_notes, motifs,
    testkit::{self, Script, analysis_for, game_from_fen_san, plain},
};
use openply_core::{BlunderCause, MoveClass::*};

fn note(fen: &str, sans: &[&str], scripts: &[Script]) -> CoachNote {
    let game = game_from_fen_san("test:ideas", fen, sans);
    let analysis = analysis_for(&game, scripts);
    let notes = coach_notes(&game, &analysis);
    assert_eq!(notes, coach_notes(&game, &analysis));
    for (i, n) in notes.iter().enumerate() {
        for button in &n.buttons {
            let at = i + usize::from(!button.from_before);
            let start = if at == 0 {
                fen
            } else {
                &game.moves[at - 1].fen_after
            };
            let mut board = motifs::parse_position(start).unwrap();
            assert!(!button.line.is_empty(), "{button:?}");
            for uci in &button.line {
                board =
                    motifs::play_uci(&board, uci).unwrap_or_else(|| panic!("{fen}: {button:?}"));
            }
        }
        assert!(!n.why.is_empty());
    }
    notes.into_iter().next().unwrap()
}

fn why(fen: &str, san: &str) -> String {
    plain(&note(fen, &[san], &[]).why)
}

#[test]
fn discovery_names_both_attackers_and_draws_their_paths() {
    let n = note("8/6q1/8/8/3N4/8/1B6/4K2k w - - 0 1", &["Ne6"], &[]);
    let s = plain(&n.why);
    for f in ["bishop on b2", "queen on g7", "knight on e6"] {
        assert!(s.contains(f), "{s}")
    }
    assert_eq!(n.arrows.iter().filter(|a| a.to == "g7").count(), 2);
    assert!(!n.deeper.contains(&n.why));
}

#[test]
fn overload_requires_a_new_duty_and_a_legal_followup() {
    let s = why("4k3/8/8/1b2r3/2B1n3/8/3P4/7K w - - 0 1", "d3");
    assert!(
        s.contains("rook on e5") && s.contains("b5") && s.contains("If the threat is ignored"),
        "{s}"
    );
    let old = why("4k3/8/8/1b2r3/2B1p3/3P4/8/4K3 w - - 0 1", "Kf1");
    assert!(!old.contains("rook on e5"), "{old}");
}

#[test]
fn opera_game_names_the_pin_and_the_mating_clearance() {
    let g = testkit::opera_game();
    let notes = coach_notes(&g, &testkit::opera_analysis(&g));
    let offer = plain(&notes[18].why);
    assert!(
        offer.contains("recaptures with check") && !offer.contains("away from b5"),
        "{offer}"
    );
    let castle = plain(&notes[22].why);
    assert!(
        castle.contains("rook to d1") && castle.contains("pinned knight on d7"),
        "{castle}"
    );
    let last = &notes[30];
    let s = plain(&last.why);
    assert!(
        s.contains("Nxb8") && s.contains("d7") && s.contains("Rd8#"),
        "{s}"
    );
    assert!(
        last.buttons
            .iter()
            .all(|b| b.action != VisualAction::ShowLostPiece)
    );
    assert_eq!(last.buttons[0].line, ["b3b8", "d7b8", "d1d8"]);
}

#[test]
fn decoy_shows_the_conditional_acceptance() {
    let n = note(
        "r1bqkb1r/2p2ppp/p1p2n2/1p6/2B1P3/2N5/PPP2PPP/R1BQK2R w KQkq - 0 8",
        &["Bxf7+"],
        &[Script::new(1, Brilliant, 0.7, 0.7)],
    );
    let s = plain(&n.why);
    assert!(s.contains("If Kxf7") && s.contains("queen on d8"), "{s}");
    assert_eq!(n.buttons[0].line, ["c4f7", "e8f7", "d1d8"]);
}

#[test]
fn prevention_is_recognized_on_the_played_move() {
    let n = note("4r1k1/5ppp/8/8/8/8/P4PPP/6K1 w - - 0 1", &["h3"], &[]);
    let s = plain(&n.why);
    assert!(s.contains("Re1#") && s.contains("Kh2"), "{s}");
    assert_eq!(n.buttons[0].line, ["h2h3", "e8e1", "g1h2"]);
}

#[test]
fn only_the_matching_legal_reply_line_can_explain_a_delayed_loss() {
    for (line, valid) in [
        (&["d5c7", "e8d7", "c7a8"][..], true),
        (&["d5c7", "e8a1", "c7a8"][..], false),
        (&["d5e7", "e8d7", "c7a8"][..], false),
    ] {
        let n = note(
            "r3k3/7p/8/3N4/8/8/8/4K3 b - - 0 1",
            &["h6", "Nc7+"],
            &[
                Script::new(1, Blunder, 0.5, 0.1).best("e8d7", &["e8d7"]),
                Script::new(2, Best, 0.9, 0.9).best("d5c7", line),
            ],
        );
        let s = plain(&n.why);
        assert_eq!(s.contains("Nc7+ Kd7 Nxa8"), valid, "{s}");
        if valid {
            assert_eq!(n.buttons[0].line, ["h7h6", "d5c7", "e8d7", "c7a8"])
        }
    }
}

#[test]
fn chess_features_outrank_generic_activity() {
    for (fen, san, expected) in [
        ("7k/8/8/8/4P3/2N5/8/4K3 w - - 0 1", "Nd5", "outpost on d5"),
        ("7k/8/8/8/8/8/8/R3K3 w - - 0 1", "Rd1", "open d-file"),
        ("8/3pk3/8/8/8/8/8/R3K3 w - - 0 1", "Rd1", "semi-open d-file"),
        // Nothing guards the pawn here, which says more than the file does.
        ("7k/3p4/8/8/8/8/8/R3K3 w - - 0 1", "Rd1", "pawn on d7"),
        ("7k/8/8/8/8/3R4/8/R3K3 w - - 0 1", "Rad1", "back each other"),
        (
            "7k/8/8/3P4/8/8/8/R3K3 w - - 0 1",
            "Rd1",
            "passed pawn on d5",
        ),
        (
            "7k/8/8/3p4/4p3/8/2P5/4K3 w - - 0 1",
            "c4",
            "supports the pawn on e4",
        ),
        ("8/3k4/8/8/3K4/3P4/8/8 w - - 0 1", "Kd5", "opposition"),
        ("7k/8/8/8/3K4/3P4/8/8 w - - 0 1", "Kd5", "key square"),
        ("k7/8/8/6P1/8/8/8/4K3 w - - 0 1", "g6", "outside"),
        ("8/8/8/8/6p1/8/8/K3k3 b - - 0 1", "g3", "outside"),
        (
            "8/k1P5/2K5/8/8/8/8/8 w - - 0 1",
            "c8=R",
            "queening would stalemate",
        ),
        (
            "8/k1P5/2K5/8/8/8/8/8 w - - 0 1",
            "c8=Q",
            "this is stalemate",
        ),
    ] {
        let s = why(fen, san);
        assert!(s.contains(expected), "{fen} {san}: {s}");
    }
    assert!(!why("7k/4p3/8/8/4P3/2N5/8/4K3 w - - 0 1", "Nd5").contains("outpost"));
    assert!(!why("4k3/8/8/4P3/8/8/8/4K3 w - - 0 1", "e6").contains("outside"));
}

#[test]
fn a_new_check_is_compared_to_the_alternative() {
    let n = note(
        "k2q4/8/8/8/8/8/5P2/4K3 w - - 0 1",
        &["f3", "Qh4+"],
        &[
            Script::new(1, Mistake, 0.5, 0.25).best("e1e2", &["e1e2"]),
            Script::new(2, Best, 0.75, 0.75).best("d8h4", &["d8h4"]),
        ],
    );
    assert!(plain(&n.why).contains("shield"), "{:?}", n.why);
    assert!(
        plain(&n.better).contains("prevents the check Qh4+"),
        "{:?}",
        n.better
    );
}

#[test]
fn a_defended_rook_can_still_lose_material() {
    let n = note(
        "4k3/8/3p4/2r5/1P6/8/8/4K3 b - - 0 1",
        &["Kf8"],
        &[Script::new(1, Blunder, 0.5, 0.1).cause(BlunderCause::HungPiece)],
    );
    let s = plain(&n.why);
    assert!(
        s.contains("defended by the pawn on d6") && s.contains("bxc5"),
        "{s}"
    );
}

#[test]
fn the_two_stored_lines_explain_what_is_saved() {
    let n = note(
        "r3k3/7p/8/3N4/8/8/8/4K3 b - - 0 1",
        &["h6", "Nc7+"],
        &[
            Script::new(1, Blunder, 0.5, 0.1).best("e8d7", &["e8d7", "d5e3", "d7e6", "e1d2"]),
            Script::new(2, Best, 0.9, 0.9).best("d5c7", &["d5c7", "e8d7", "c7a8"]),
        ],
    );
    assert!(
        plain(&n.why).contains("forks the king and the rook on a8"),
        "{:?}",
        n.why
    );
    let s = plain(&n.better);
    assert!(
        s.contains("rook on a8 stays") && s.contains("Ne3 Ke6 Kd2"),
        "{s}"
    );
}

#[test]
fn straight_race_and_checking_underpromotion() {
    let n = note("7k/8/8/P7/7p/8/8/K7 w - - 0 1", &["a6"], &[]);
    assert!(
        plain(&n.why).contains("queens first with check"),
        "{:?}",
        n.why
    );
    assert_eq!(n.buttons[0].line, ["a5a6", "h4h3", "a6a7", "h3h2", "a7a8q"]);
    assert!(why("8/2P1k3/8/8/8/8/8/4K3 w - - 0 1", "c8=N+").contains("insufficient material"));
    let s = why("8/r1P1k3/8/8/8/8/8/4K3 w - - 0 1", "c8=N+");
    assert!(s.contains("queen would miss the check"), "{s}");
}

#[test]
fn book_name_cannot_leak_backwards() {
    let mut game = testkit::game_from_san("test:book", &["e4", "c5"]);
    game.opening.as_mut().unwrap().name = "Later position".to_owned();
    let a = analysis_for(&game, &[Script::new(1, Book, 0.5, 0.5)]);
    let perspective = crate::actor::Perspective::for_game(&game, crate::CoachAddressing::You);
    let first = crate::ply::context(
        &game,
        &a.plies[0],
        0,
        None,
        None,
        &perspective,
        crate::CoachVoice::default(),
    )
    .unwrap();
    assert_ne!(first.opening, "Later position");
}

// Exercise every legal first move in a cross-section of tactical, positional
// and ending positions. The shared helper replays each visual from its own
// starting board and checks deterministic output.
#[test]
fn legal_neighbours_do_not_break_commentary_or_replay() {
    use shakmaty::Position;
    let mut count = 0;
    for fen in [
        openply_core::START_FEN,
        "r1bqkb1r/2p2ppp/p1p2n2/1p6/2B1P3/2N5/PPP2PPP/R1BQK2R w KQkq - 0 8",
        "8/6q1/8/8/3N4/8/1B6/4K2k w - - 0 1",
        "8/k1P5/2K5/8/8/8/8/8 w - - 0 1",
        "4k3/8/8/1b2r3/2B1n3/8/3P4/7K w - - 0 1",
        "4r1k1/5ppp/8/8/8/8/P4PPP/6K1 w - - 0 1",
        "r3k2r/ppp2ppp/2n5/3pp3/3PP3/2N5/PPP2PPP/R3K2R b KQkq - 0 1",
        "r3k2r/ppp2ppp/2n5/3pp3/3PP3/2N5/PPP2PPP/R3K2R w KQkq - 0 1",
        "4k3/8/8/3pP3/8/8/8/4K3 w - d6 0 1",
        "3K4/3P1k2/8/8/8/8/2r5/3R4 w - - 0 1",
        "6k1/R7/1r6/4P1K1/8/8/8/8 b - - 0 1",
    ] {
        let at = motifs::parse_position(fen).unwrap();
        for m in at.legal_moves() {
            let san = crate::helpers::san_of(&at, &crate::helpers::uci_of(m))
                .unwrap()
                .0;
            let n = note(fen, &[&san], &[]);
            assert!(!n.deeper.contains(&n.why), "{fen} {san}");
            count += 1;
        }
    }
    assert!(count >= 150, "{count}");
}

#[test]
fn stops_promotion_and_a_checking_fork() {
    let s = why("7k/8/8/8/8/8/1p1K4/8 w - - 0 1", "Kc2");
    assert!(s.contains("new queen"), "{s}");
    let n = note("r3k3/3q4/8/3N4/8/8/8/4K3 b - - 0 1", &["Qd8"], &[]);
    assert!(
        !plain(&n.why).contains("stops the knight fork"),
        "the queen already guarded c7"
    );
    let n = note("r3k3/8/8/3N4/8/8/5q2/7K b - - 0 1", &["Qf4"], &[]);
    let s = plain(&n.why);
    assert!(
        s.contains("stops the knight fork") && s.contains("Qxc7"),
        "{s}"
    );
}

#[test]
fn the_offer_is_visible_even_without_a_verified_follow_up() {
    for (line, check) in [
        (&["d3h7", "g8h7", "f3g5"][..], true),
        (&["d3h7", "g8h7"][..], false),
        (&["d3h7", "g8h7", "f3g8"][..], false),
    ] {
        let n = note(
            "r1bq1rk1/ppp2ppp/2n1p3/3pP3/1b1P4/3B1N2/PPP2PPP/R1BQ1RK1 w - - 0 1",
            &["Bxh7+"],
            &[Script::new(1, Brilliant, 0.7, 0.7).best("d3h7", line)],
        );
        let s = plain(&n.why);
        assert!(s.contains("bishop on h7 can be taken with Kxh7"), "{s}");
        assert!(!s.contains("draw the") && !s.contains("mate"), "{s}");
        assert_eq!(n.buttons[0].line, ["d3h7", "g8h7"]);
        assert_eq!(
            n.deeper
                .iter()
                .any(|row| plain(row).contains("Ng5+ gives check")),
            check,
            "{:?}",
            n.deeper
        );
    }
}

#[test]
fn ignored_danger_names_the_piece_that_stayed_behind() {
    let n = note(
        "r4rk1/4qppp/p1p2b2/2Pp1b2/1P1P4/P1N1P3/3QB1PP/R4RK1 b - - 0 17",
        &["Bg5"],
        &[Script::new(1, Brilliant, 0.5, 0.5)],
    );
    let s = plain(&n.why);
    assert!(s.contains("bishop on f5 is left under attack"), "{s}");
    assert!(s.contains("If Rxf5, Bxe3+"), "{s}");
    assert_eq!(n.buttons[0].line, ["f6g5", "f1f5", "g5e3"]);
}

#[test]
fn an_exchange_recapture_does_not_draw_a_defender_away() {
    let n = note(
        "7k/8/3b4/4p3/8/2B5/4R3/6K1 w - - 0 1",
        &["Rxe5"],
        &[Script::new(1, Brilliant, 0.6, 0.6)],
    );
    let s = plain(&n.why);
    assert!(
        s.contains("rook on e5") && s.contains("If Bxe5, Bxe5+ recaptures"),
        "{s}"
    );
    assert!(!s.contains("draw the"), "{s}");
    assert_eq!(n.buttons[0].line, ["e2e5", "d6e5", "c3e5"]);
}

/// The lead idea is the pattern itself, in the same words as the deeper row, so it is said once.
#[test]
fn tactical_patterns_lead_the_note_and_are_not_repeated() {
    for (fen, san, names) in [
        (
            "4k3/8/8/8/4N3/8/8/K3R3 w - - 0 1",
            "Nf6+",
            &["knight on f6", "rook on e1"][..],
        ),
        (
            "6k1/1p6/2n5/8/B2b4/8/8/3R3K w - - 0 1",
            "Bxc6",
            &["bishop on d4"],
        ),
        (
            "4r1k1/6pp/4n3/8/8/8/R4PPP/4R1K1 w - - 0 1",
            "Rae2",
            &["rook on e2", "rook on e1", "knight on e6"],
        ),
        (
            "8/3q4/8/3k4/8/8/4K3/7R w - - 0 1",
            "Rd1+",
            &["rook on d1", "king on d5", "queen on d7"],
        ),
        (
            "6k1/6pp/8/3r4/6B1/8/5PPP/3R2K1 w - - 0 1",
            "Bd7",
            &["rook on d1", "rook on d5", "bishop on d7"],
        ),
    ] {
        let n = note(fen, &[san], &[]);
        let s = plain(&n.why).to_lowercase();
        assert!(
            names.iter().all(|name| s.contains(name)),
            "{fen} {san}: {s}"
        );
        assert!(!n.deeper.contains(&n.why), "{fen} {san}: {:?}", n.deeper);
    }
}

#[test]
fn a_skewer_or_a_trapped_piece_leads_only_when_it_is_new_and_wins() {
    let traps = |fen: &str, san: &str| {
        let s = why(fen, san);
        ["no safe", "trapped", "nowhere safe"]
            .iter()
            .any(|phrase| s.contains(phrase))
            && s.contains("bishop on b3")
    };
    // The bishop on b3 can only give itself up for a pawn.
    assert!(traps("4k3/8/p7/1pp5/8/1B6/P1P5/4K3 b - - 0 1", "c4"));
    // It is still trapped a move later, but that is not what this move does.
    assert!(!traps("4k3/8/p7/1p6/2p5/1B6/P1P5/4K3 b - - 0 1", "Kf8"));
    // Without the pawn on c2 the bishop drops back.
    assert!(!traps("4k3/8/p7/1pp5/8/1B6/P7/4K3 b - - 0 1", "c4"));
    // Only a pawn stands behind the king.
    let s = why("8/3p4/8/3k4/8/8/4K3/7R w - - 0 1", "Rd1+");
    assert!(!s.contains("pawn on d7"), "{s}");
    // The queen on d6 is not behind the king on this file.
    let s = why("8/8/3q4/2k5/8/8/4K3/7R w - - 0 1", "Rc1+");
    assert!(!s.contains("queen on d6"), "{s}");
}
