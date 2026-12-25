use std::collections::BTreeMap;

use shakmaty::Position;

use super::wins_one_of;
use crate::motifs::{Motif, describe, detect, parse_position, play_uci};
use crate::testkit;

/// The same position with colours and ranks swapped.
fn mirrored(fen: &str) -> String {
    let parts: Vec<&str> = fen.split(' ').collect();
    let swap = |c: char| {
        if c.is_ascii_uppercase() {
            c.to_ascii_lowercase()
        } else {
            c.to_ascii_uppercase()
        }
    };
    let board: Vec<String> = parts[0]
        .split('/')
        .rev()
        .map(|rank| rank.chars().map(swap).collect())
        .collect();
    let turn = if parts[1] == "w" { "b" } else { "w" };
    format!("{} {turn} - - 0 1", board.join("/"))
}

/// A square name, or both of a move, on the other side of the board.
fn flipped(squares: &str) -> String {
    squares
        .chars()
        .map(|c| match c {
            '1'..='8' => char::from(b'1' + b'8' - c as u8),
            other => other,
        })
        .collect()
}

fn found(fen: &str, uci: &str, id: &str) -> Option<Vec<String>> {
    assert!(parse_position(fen).is_some(), "{fen}");
    assert!(
        play_uci(&parse_position(fen).unwrap(), uci).is_some(),
        "{fen} {uci}"
    );
    detect(fen, &[uci.to_string()], 1)
        .into_iter()
        .find(|m| m.id == id)
        .map(|m| m.squares)
}

/// Each row: the motif, a position without castling rights, a move, and the squares it must name;
/// no squares means the motif must not be reported. Both colours are checked.
const CASES: &[(&str, &str, &str, &[&str])] = &[
    // Nf6 checks and opens the e-file.
    (
        "double_check",
        "4k3/8/8/8/4N3/8/8/K3R3 w - - 0 1",
        "e4f6",
        &["f6", "e1", "e8"],
    ),
    // The knight opens the file without checking.
    (
        "double_check",
        "4k3/8/8/8/4N3/8/8/K3R3 w - - 0 1",
        "e4c5",
        &[],
    ),
    (
        "discovered_check",
        "4k3/8/8/8/4N3/8/8/K3R3 w - - 0 1",
        "e4c5",
        &["e1", "e8", "c5"],
    ),
    // The bishop on a4 cannot block, so the check costs it.
    (
        "discovered_check",
        "4k3/8/8/8/b3N3/8/8/K3R3 w - - 0 1",
        "e4c5",
        &["e1", "e8", "c5", "a4"],
    ),
    // A plain check from the piece that moved.
    (
        "discovered_check",
        "4k3/8/8/8/8/4N3/8/K2R4 w - - 0 1",
        "d1e1",
        &[],
    ),
    // The bishop takes the only defender of a bishop; b7 takes back and the bishop on d4 falls.
    (
        "removed_defender",
        "6k1/1p6/2n5/8/B2b4/8/8/3R3K w - - 0 1",
        "a4c6",
        &["c6", "c6", "d4"],
    ),
    // The pawn on e5 guards it as well.
    (
        "removed_defender",
        "6k1/1p6/2n5/4p3/B2b4/8/8/3R3K w - - 0 1",
        "a4c6",
        &[],
    ),
    // The pawn hits the knight, which is all that protects the bishop on d4.
    (
        "removed_defender",
        "6k1/8/2n5/8/1P1b4/8/8/3R3K w - - 0 1",
        "b4b5",
        &["b5", "c6", "d4"],
    ),
    // With a pawn on e5 the knight is free to go.
    (
        "removed_defender",
        "6k1/8/2n5/4p3/1P1b4/8/8/3R3K w - - 0 1",
        "b4b5",
        &[],
    ),
    // Rh8 draws the king off the queen.
    (
        "deflection",
        "4R3/1pp3pk/6qp/p2P4/2P2r2/1P1Q4/7P/7K w - - 0 1",
        "e8h8",
        &["h8", "h7", "g6"],
    ),
    // A pawn on f7 guards the queen too.
    (
        "deflection",
        "4R3/1pp2ppk/6qp/p2P4/2P2r2/1P1Q4/7P/7K w - - 0 1",
        "e8h8",
        &[],
    ),
    // Qxh7 lures the king to the h-file, where the rook mates.
    (
        "decoy",
        "1r4rk/5p1p/pp2pPpQ/3pP3/1P1R4/2q5/P5PP/1n4K1 w - - 0 1",
        "h6h7",
        &["h7", "h8", "h4", "d4"],
    ),
    // With a bishop to block on h5 or h6 nothing comes of it.
    (
        "decoy",
        "1r3brk/5p1p/pp2pPpQ/3pP3/1P1R4/2q5/P5PP/1n4K1 w - - 0 1",
        "h6h7",
        &[],
    ),
    // Rh8 lures the king into a knight fork with the queen.
    (
        "decoy",
        "5R2/pp1b2pk/2p4p/3pq3/4pN2/8/PPP3P1/5RK1 w - - 0 1",
        "f8h8",
        &["h8", "h7", "g6", "f4", "e5"],
    ),
    // Be6 checks and cuts the queen on e7 off from the bishop on e5.
    (
        "interference",
        "2kr3r/p1p1q3/1p5n/1P2b2p/2BpP3/PQ3N1P/6P1/R3K2R w - - 0 1",
        "c4e6",
        &["e6", "e7", "e5"],
    ),
    // A pawn on d6 protects the bishop as well.
    (
        "interference",
        "2kr3r/p1p1q3/1p1p3n/1P2b2p/2BpP3/PQ3N1P/6P1/R3K2R w - - 0 1",
        "c4e6",
        &[],
    ),
    // fxg6 takes a pawn with check, and the rook on f2 is still there.
    (
        "intermezzo",
        "8/5k2/ppp3p1/5PK1/3r3P/P7/1P3r2/5R2 w - - 0 1",
        "f5g6",
        &["g6", "f2"],
    ),
    // Taking the rook at once is not an in-between move.
    (
        "intermezzo",
        "8/5k2/ppp3p1/5PK1/3r3P/P7/1P3r2/5R2 w - - 0 1",
        "f1f2",
        &[],
    ),
    // The knight in the corner is lost, so it takes the pawn.
    (
        "desperado",
        "Nr1k4/2p5/1p6/8/8/8/8/6K1 w - - 0 1",
        "a8b6",
        &["b6"],
    ),
    // Here c7 is a safe square for the knight.
    (
        "desperado",
        "Nr2k3/8/1p6/8/8/8/8/6K1 w - - 0 1",
        "a8b6",
        &[],
    ),
    // The rook on d1 protects d8 through the rook on d5.
    (
        "x_ray",
        "6k1/5ppp/8/3r4/8/8/5PPP/3RR1K1 w - - 0 1",
        "e1e8",
        &[],
    ),
    (
        "x_ray",
        "6k1/6pp/8/3r4/6B1/8/5PPP/3R2K1 w - - 0 1",
        "g4d7",
        &["d1", "d5", "d7"],
    ),
    // Without the rook behind it the bishop is simply lost.
    (
        "x_ray",
        "6k1/6pp/8/3r4/6B1/8/5PPP/2R3K1 w - - 0 1",
        "g4d7",
        &[],
    ),
    // Queen and bishop on the b1-h7 diagonal, with mate on h7.
    (
        "battery",
        "5rk1/5ppp/8/8/8/8/2B2PPP/3Q2K1 w - - 0 1",
        "d1d3",
        &["d3", "c2", "h7", "h7"],
    ),
    // A knight on f6 guards h7.
    (
        "battery",
        "5rk1/5ppp/5n2/8/8/8/2B2PPP/3Q2K1 w - - 0 1",
        "d1d3",
        &[],
    ),
    // Every square of the knight is covered, and the king can only step into Ra4 mate.
    (
        "zugzwang",
        "8/2p5/2P5/8/3R4/k7/2K2n2/8 w - - 0 1",
        "d4h4",
        &["a3"],
    ),
    // Without the white pawn Black has a pawn move to spare.
    (
        "zugzwang",
        "8/2p5/8/8/3R4/k7/2K2n2/8 w - - 0 1",
        "d4h4",
        &[],
    ),
];

#[test]
fn each_pattern_is_found_for_both_colours_and_near_misses_are_not() {
    let mut wrong = Vec::new();
    for (id, fen, uci, squares) in CASES {
        let expected = (!squares.is_empty()).then(|| squares.to_vec());
        for (fen, uci, expected) in [
            (
                fen.to_string(),
                uci.to_string(),
                expected.clone().map(|v| v.join(" ")),
            ),
            (
                mirrored(fen),
                flipped(uci),
                expected.map(|v| flipped(&v.join(" "))),
            ),
        ] {
            let got = found(&fen, &uci, id).map(|v| v.join(" "));
            if got != expected {
                wrong.push(format!("{id} {fen} {uci}: {got:?}, not {expected:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// Every wording of every pattern that can be reached: it names only what is on the board, and
/// reads like the rest of the coach.
#[test]
fn every_wording_is_true_to_the_board_and_well_formed() {
    let more: &[(&str, &str, &str)] = &[
        ("fork", "7k/8/2r1r3/8/3P4/8/5PPP/5RK1 w - - 0 1", "d4d5"),
        ("fork", "2k1q3/8/8/4P3/2N5/8/8/6K1 w - - 0 1", "c4d6"),
        ("fork", "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1", "d5c7"),
        ("pin_absolute", "4k3/8/2n5/8/8/8/4B3/4K3 w - - 0 1", "e2b5"),
        ("pin_relative", "3qk3/8/5n2/8/8/8/8/2B1K3 w - - 0 1", "c1g5"),
        ("skewer", "8/3q4/8/3k4/8/8/4K3/7R w - - 0 1", "h1d1"),
        (
            "trapped_piece",
            "1n2k3/P7/2P5/1P6/8/8/8/4K3 w - - 0 1",
            "e1e2",
        ),
    ];
    let rows = CASES
        .iter()
        .filter(|(_, _, _, squares)| !squares.is_empty())
        .map(|&(id, fen, uci, _)| (id, fen, uci))
        .chain(more.iter().copied());
    for (id, fen, uci) in rows {
        let Some(squares) = found(fen, uci, id) else {
            panic!("{id} {fen} {uci}")
        };
        let after = play_uci(&parse_position(fen).unwrap(), uci).unwrap();
        let motif = Motif { id, squares };
        let mut wordings = std::collections::BTreeSet::new();
        for turn in 0..40 {
            let spans = describe::sentence(&after, &motif, turn)
                .unwrap_or_else(|| panic!("{id} {fen}: no sentence"));
            assert_eq!(
                Some(&spans),
                describe::sentence(&after, &motif, turn).as_ref()
            );
            let said = testkit::plain(&spans);
            assert!(
                said.ends_with('.') && !said.contains(['{', '}', '!']),
                "{said}"
            );
            assert!(said.starts_with(|c: char| c.is_lowercase()), "{said}");
            assert!(!said.contains("  ") && !said.contains(". the "), "{said}");
            // "the knight on f3" is checked against the board.
            let words: Vec<&str> = said.split(' ').collect();
            for (at, word) in words.iter().enumerate().filter(|(_, w)| **w == "on") {
                let square = words[at + 1].trim_matches(['.', ',', ':']);
                let role = ["pawn", "knight", "bishop", "rook", "queen", "king"]
                    .into_iter()
                    .find(|name| words[at - 1] == *name);
                if let (Some(role), Ok(square)) = (role, square.parse()) {
                    assert_eq!(
                        after
                            .board()
                            .role_at(square)
                            .map(crate::helpers::piece_name),
                        Some(role),
                        "{word} {said}"
                    );
                }
            }
            wordings.insert(said);
        }
        assert!(wordings.len() >= 3, "{id}: {wordings:?}");
    }
}

/// Whole games, played moves and every legal alternative: nothing panics, every reported pattern has
/// a sentence, and none of them is said on every other move.
#[test]
fn real_games_do_not_drown_in_patterns() {
    let mut games = vec![testkit::opera_game()];
    games.extend((1..=3).map(|number| testkit::preview_game(number).0));
    let mut tried = 0;
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for game in &games {
        let mut fen = openply_core::START_FEN.to_string();
        for record in &game.moves {
            let pos = parse_position(&fen).unwrap();
            for mv in pos.legal_moves() {
                let uci = crate::helpers::uci_of(mv);
                let after = play_uci(&pos, &uci).unwrap();
                tried += 1;
                for motif in detect(&fen, std::slice::from_ref(&uci), 1) {
                    if !super::is_pattern(motif.id) {
                        continue;
                    }
                    *counts.entry(motif.id).or_default() += 1;
                    assert!(
                        describe::sentence(&after, &motif, 0).is_some(),
                        "{fen} {uci} {motif:?}"
                    );
                }
            }
            fen = record.fen_after.clone();
        }
    }
    assert!(tried > 4_000, "{tried}");
    for (id, count) in counts {
        assert!(count * 50 < tried, "{id}: {count} of {tried}");
    }
}

#[test]
fn a_piece_that_can_run_is_not_won() {
    let trapped = parse_position("4k3/8/8/8/8/1P6/P1P5/b2K4 b - - 0 1").unwrap();
    assert!(!wins_one_of(&trapped, &[shakmaty::Square::A1]));
    let skewered = parse_position("8/3q4/8/3k4/8/8/4K3/3R4 b - - 0 1").unwrap();
    assert!(wins_one_of(
        &skewered,
        &[shakmaty::Square::D5, shakmaty::Square::D7]
    ));
}
