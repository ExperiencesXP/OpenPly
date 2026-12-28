use super::*;
use crate::testkit::{self, Script, plain};
use openply_core::{Game, GameAnalysis};

/// Every context of a full game, as the notes see it.
fn contexts(game: &Game, analysis: &GameAnalysis) -> Vec<PlyCtx> {
    let perspective = Perspective::for_game(game, crate::CoachAddressing::You);
    (0..analysis.plies.len())
        .filter_map(|i| {
            crate::ply::context(
                game,
                &analysis.plies[i],
                i,
                analysis.plies.get(i + 1),
                None,
                &perspective,
                crate::CoachVoice::default(),
            )
        })
        .collect()
}

fn full_games() -> Vec<PlyCtx> {
    let opera = testkit::opera_game();
    let analysis = testkit::opera_analysis(&opera);
    let mut all = contexts(&opera, &analysis);
    for number in 1..=3 {
        let (game, analysis, _) = testkit::preview_game(number);
        all.extend(contexts(&game, &analysis));
    }
    all
}

/// Upper limit for good moves of the full games below that get no idea at all. It was 19 of 113
/// before this module existed.
const MOST_GENERIC_GOOD: usize = 2;
/// The same for errors that nothing tactical punishes, 21 of 26 before. What is left gave up
/// nothing the board can prove, and the note says no more than that. One of them, 26...Nxe3 of the
/// third game, takes a bishop for a knight: taking back there does not win material.
const MOST_GENERIC_ERRORS: usize = 16;

#[test]
fn few_moves_of_full_games_are_left_with_a_generic_line() {
    let (mut good, mut generic_good, mut errors, mut generic_errors) = (0, 0, 0, 0);
    let mut conceded = 0;
    for ctx in full_games() {
        // A miss names the chance it let go.
        if ctx.is_mate
            || matches!(
                ctx.class,
                MoveClass::Book | MoveClass::Forced | MoveClass::Miss
            )
        {
            continue;
        }
        let ideas = played(&ctx, None);
        if ctx.class.is_positive() {
            good += 1;
            generic_good += usize::from(ideas.is_empty());
        } else if ctx.punish.is_none() && ctx.mate_reply.is_none() && !ctx.mate_available {
            errors += 1;
            let change = PositionChange::played(&ctx).unwrap();
            conceded += usize::from(!error(&change, &ctx).is_empty());
            generic_errors += usize::from(
                ideas.is_empty()
                    && answered_attack(&ctx).is_none()
                    && structural_error_idea(&ctx).is_none(),
            );
        }
    }
    println!(
        "good: {generic_good} of {good} generic; quiet errors: {generic_errors} of {errors} generic, {conceded} name a concession"
    );
    assert!(good > 100, "{good}");
    assert!(
        generic_good <= MOST_GENERIC_GOOD,
        "{generic_good} of {good}"
    );
    assert!(
        generic_errors <= MOST_GENERIC_ERRORS,
        "{generic_errors} of {errors}"
    );
}

struct Case {
    concept: &'static str,
    fen: &'static str,
    san: &'static str,
    /// Squares every wording draws or names between them, and words the idea needs.
    names: &'static [&'static str],
    near_miss: (&'static str, &'static str),
}

const fn case(
    concept: &'static str,
    (fen, san): (&'static str, &'static str),
    names: &'static [&'static str],
    near_miss: (&'static str, &'static str),
) -> Case {
    Case {
        concept,
        fen,
        san,
        names,
        near_miss,
    }
}

const GOOD: &[Case] = &[
    case(
        "bishop pair",
        ("4k3/8/3b4/8/8/5b2/8/2B1KBN1 w - - 0 1", "Nxf3"),
        &["f3"],
        ("4k3/8/8/8/8/5b2/8/2B1KBN1 w - - 0 1", "Nxf3"),
    ),
    case(
        "bishop pair",
        ("4k3/8/3b4/8/8/5b2/8/4KBN1 w - - 0 1", "Nxf3"),
        &["f3"],
        // Bishop for bishop: the other side loses its pair, and so does the mover.
        ("4k3/6p1/3b1b2/8/8/8/1B6/4KB2 w - - 0 1", "Bxf6"),
    ),
    case(
        "opposite bishops",
        ("4k3/5p2/3b4/8/8/5n2/6P1/4KB2 w - - 0 1", "gxf3"),
        &["f3"],
        ("2b1k3/5p2/8/8/8/5n2/6P1/4KB2 w - - 0 1", "gxf3"),
    ),
    case(
        "named ending",
        ("4k3/5p2/8/8/8/5n2/6P1/4K3 w - - 0 1", "gxf3"),
        &["f3", "pawn ending"],
        ("r3k3/5p2/8/8/8/5n2/6P1/4K3 w - - 0 1", "gxf3"),
    ),
    case(
        "named ending",
        ("r3k3/5p2/8/8/8/5n2/6P1/R3K3 w - - 0 1", "gxf3"),
        &["f3", "rook ending"],
        // A rook ending before is no news after.
        ("r3k3/5p2/8/8/8/5p2/6P1/R3K3 w - - 0 1", "gxf3"),
    ),
    case(
        "queens off",
        ("r3k3/5p2/8/8/8/5q2/6P1/R3K3 w - - 0 1", "gxf3"),
        &["f3", "queen"],
        ("r3k3/5p2/8/8/8/5q2/6P1/Q3K3 w - - 0 1", "gxf3"),
    ),
    case(
        "queens off",
        ("3qk3/p7/8/8/8/8/P7/3QK3 w - - 0 1", "Qxd8+"),
        &["d8", "queen"],
        ("3qk3/p7/8/8/8/8/P2Q4/3QK3 w - - 0 1", "Qxd8+"),
    ),
    case(
        "queens off",
        ("3qk3/p7/8/8/8/8/P7/3QK3 w - - 0 1", "Qxd8+"),
        &["d8", "queen"],
        ("6k1/8/8/8/8/8/1p1Q4/2q4K w - - 0 1", "Qxc1"),
    ),
    case(
        "trade ahead",
        ("3rk3/p7/8/8/8/8/PPP5/3RK3 w - - 0 1", "Rxd8+"),
        &["2 points", "d8"],
        ("3rk3/ppp5/8/8/8/8/PPP5/3RK3 w - - 0 1", "Rxd8+"),
    ),
    case(
        "king cover",
        ("5rk1/5ppp/8/8/8/3Q4/8/B3K2R w - - 0 1", "Rxh7"),
        &["h7", "g8"],
        ("5rk1/p4pp1/8/8/8/3Q4/8/R3K2B w - - 0 1", "Rxa7"),
    ),
    case(
        "unpin",
        ("4k3/8/8/8/1b6/8/3N4/4K3 w - - 0 1", "Kf1"),
        &["d2", "b4"],
        ("4k3/8/8/8/1b6/2P5/3N4/4K3 w - - 0 1", "Kf1"),
    ),
    case(
        "connected rooks",
        ("4k3/8/8/8/8/8/8/R2Q1RK1 w - - 0 1", "Qd3"),
        &["a1", "f1"],
        ("4k3/8/8/8/8/8/8/R1BQ1RK1 w - - 0 1", "Qd3"),
    ),
    case(
        "connected rooks",
        ("4k3/8/8/8/8/8/8/R3K2R w KQ - 0 1", "O-O"),
        &["a1", "f1"],
        ("4k3/8/8/8/8/8/8/RN2K2R w KQ - 0 1", "O-O"),
    ),
    case(
        "castling path",
        ("4k3/8/8/8/8/8/4P3/4KB1R w K - 0 1", "Bg2"),
        &["bishop"],
        ("4k3/8/8/8/8/8/4P3/4KBNR w K - 0 1", "Bg2"),
    ),
    case(
        "trade offer",
        ("4k3/3b4/8/8/P7/8/8/4KB2 w - - 0 1", "Bb5"),
        &["b5", "d7"],
        ("4k3/3b4/8/8/8/P7/8/4KB2 w - - 0 1", "Bb5"),
    ),
    case(
        "protects",
        ("4k3/8/5n2/8/4P3/8/8/1N2K3 w - - 0 1", "Nc3"),
        &["e4", "pawn"],
        ("4k3/8/5n2/8/4P3/3P4/8/1N2K3 w - - 0 1", "Nc3"),
    ),
    case(
        "first defender",
        ("4k3/8/8/8/2B5/8/8/1N2K3 w - - 0 1", "Nd2"),
        &["c4", "d2"],
        ("4k3/8/8/8/2B5/1P6/8/1N2K3 w - - 0 1", "Nd2"),
    ),
    case(
        "reinforces",
        ("4k3/1b6/5n2/8/4P3/3P4/8/1N2K3 w - - 0 1", "Nc3"),
        &["e4", "twice"],
        ("4k3/8/8/8/4P3/3P4/8/1N2K3 w - - 0 1", "Nc3"),
    ),
    case(
        "pawn target",
        ("4k3/1p6/8/8/8/8/8/3QK3 w - - 0 1", "Qb3"),
        &["b7"],
        ("2b1k3/1p6/8/8/8/8/8/3QK3 w - - 0 1", "Qb3"),
    ),
    case(
        "pawn target",
        ("2b1k3/1p6/8/8/8/1Q6/8/4KB2 w - - 0 1", "Bg2"),
        &["b7", "twice", "once"],
        ("2b1k3/1p1n4/2p5/8/8/1Q6/8/4KB2 w - - 0 1", "Bg2"),
    ),
    case(
        "blockade",
        ("4k3/8/8/8/3p4/8/8/4KB2 w - - 0 1", "Bd3"),
        &["d3", "d4"],
        ("4k3/8/8/8/3p4/8/2P5/4KB2 w - - 0 1", "Bd3"),
    ),
    case(
        "battery",
        ("6k1/7p/8/8/8/8/2B5/3QK3 w - - 0 1", "Qd3"),
        &["c2", "d3", "h7"],
        ("6k1/8/8/8/8/8/2B5/3QK3 w - - 0 1", "Qd3"),
    ),
    case(
        "rook lift",
        ("6k1/5ppp/8/8/8/8/1P3PPP/R2Q2K1 w - - 0 1", "Ra3"),
        &["a3", "g3", "g8"],
        ("6k1/5ppp/8/8/8/1P6/5PPP/R2Q2K1 w - - 0 1", "Ra3"),
    ),
    case(
        "king pressure",
        ("6k1/5ppp/8/8/8/8/8/3QKB2 w - - 0 1", "Bd3"),
        &["d3", "h7", "g8"],
        ("6k1/5ppp/8/8/8/8/8/4KB2 w - - 0 1", "Bd3"),
    ),
    case(
        "centralised",
        ("4k3/p7/8/8/8/2N5/P7/4K3 w - - 0 1", "Nd5"),
        &["d5"],
        ("4k3/p7/4p3/8/8/2N5/P7/4K3 w - - 0 1", "Nd5"),
    ),
    case(
        "knight route",
        ("4k3/p7/8/8/8/8/P7/1N2K3 w - - 0 1", "Nd2"),
        &["d2", "e4", "c4"],
        ("4k3/p7/8/3p4/8/8/P7/1N2K3 w - - 0 1", "Nd2"),
    ),
    case(
        "new squares",
        ("4k3/p7/8/8/8/8/P7/3QK3 w - - 0 1", "Qg4"),
        &["g4"],
        ("4k3/p7/8/8/2N5/8/P7/4K3 w - - 0 1", "Na3"),
    ),
    case(
        "way cleared",
        ("4k3/p7/8/8/8/2N5/2P5/4K3 w - - 0 1", "Nb5"),
        &["c2"],
        ("4k3/p7/8/8/8/2N5/1P6/4K3 w - - 0 1", "Nb5"),
    ),
    case(
        "open diagonal",
        ("4k3/p7/8/8/8/8/3P4/2B1K3 w - - 0 1", "d3"),
        &["d2", "c1"],
        ("4k3/p7/8/8/8/8/3P4/4KB2 w - - 0 1", "d3"),
    ),
    case(
        "luft",
        ("6k1/5ppp/r7/8/8/8/5PPP/6K1 w - - 0 1", "h3"),
        &["h2"],
        ("6k1/5ppp/r7/8/8/7P/5PP1/6K1 w - - 0 1", "g3"),
    ),
    case(
        "pawn storm",
        ("5rk1/5ppp/8/8/6P1/8/8/2KQ3R w - - 0 1", "g5"),
        &["g5", "g8"],
        ("5rk1/5ppp/8/8/6P1/8/8/3Q1K1R w - - 0 1", "g5"),
    ),
    case(
        "denied square",
        ("4k3/p7/5n2/8/8/8/P6P/4K3 w - - 0 1", "h3"),
        &["h3", "g4", "f6"],
        ("4k3/p7/3n4/8/8/8/P6P/4K3 w - - 0 1", "h3"),
    ),
    case(
        "space",
        ("4k3/p7/8/8/3PP3/8/8/4K3 w - - 0 1", "e5"),
        &["e5"],
        ("4k3/p7/8/8/4P3/8/8/4K3 w - - 0 1", "e5"),
    ),
    case(
        "pawn support",
        ("4k3/p7/8/8/3P4/8/2P5/4K3 w - - 0 1", "c3"),
        &["c3", "d4"],
        ("4k3/p7/8/8/3P4/4P3/2P5/4K3 w - - 0 1", "c3"),
    ),
    case(
        "push support",
        ("4k3/p7/8/8/8/8/2PP4/4K3 w - - 0 1", "c3"),
        &["c3", "d2", "d4"],
        ("4k3/p7/8/8/8/4P3/2PP4/4K3 w - - 0 1", "c3"),
    ),
    case(
        "king activity",
        ("4k3/p7/8/8/8/8/P7/4K3 w - - 0 1", "Ke2"),
        &["e2", "centre"],
        ("q3k3/p7/8/8/8/8/P7/4K3 w - - 0 1", "Ke2"),
    ),
    case(
        "king escort",
        ("7k/8/8/3P4/8/2K5/8/8 w - - 0 1", "Kc4"),
        &["d5"],
        ("7k/3p4/8/3P4/8/2K5/8/8 w - - 0 1", "Kc4"),
    ),
];

const CONCEDED: &[Case] = &[
    case(
        "undefends",
        ("4k3/p7/2n5/4P3/8/5N2/8/4K3 w - - 0 1", "Nd2"),
        &["e5", "Nxe5"],
        ("4k3/p7/2n5/4P3/5B2/5N2/8/4K3 w - - 0 1", "Nd2"),
    ),
    case(
        "blockade left",
        ("4k3/8/8/8/3p4/3B4/8/4K3 w - - 0 1", "Be2"),
        &["d3", "d4"],
        ("4k3/8/8/8/3p4/3B4/2P5/4K3 w - - 0 1", "Be2"),
    ),
    case(
        "pair given",
        ("4k3/4p1p1/5n2/6B1/8/8/8/4KB2 w - - 0 1", "Bxf6"),
        &["bishop"],
        ("4k3/4p1p1/5n2/6B1/8/8/8/4KN2 w - - 0 1", "Bxf6"),
    ),
    case(
        "king squares",
        ("3qk3/8/8/8/8/8/5PPP/6K1 w - - 0 1", "g4"),
        &["f3", "h3", "g1"],
        ("4k3/p7/8/8/8/8/5PPP/6K1 w - - 0 1", "g4"),
    ),
    case(
        "king squares",
        ("3qk3/8/8/8/8/8/4PPPP/6K1 w - - 0 1", "g4"),
        &["h3", "g1"],
        ("3qk3/8/8/8/8/8/5PPP/6K1 w - - 0 1", "h3"),
    ),
    case(
        "weak square",
        ("4k3/p7/5n2/8/8/8/2PP4/4K3 w - - 0 1", "c4"),
        &["c2", "d3"],
        ("4k3/p7/5n2/8/8/8/2PPP3/4K3 w - - 0 1", "c4"),
    ),
    case(
        "blocked bishop",
        ("4k3/p7/8/8/8/8/4P3/2B1K3 w - - 0 1", "e3"),
        &["e3", "c1"],
        ("4k3/p7/8/8/8/8/4P3/2B1K3 w - - 0 1", "e4"),
    ),
    case(
        "moves again",
        (
            "rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 0 3",
            "Ng5",
        ),
        &["three minor pieces", "knight"],
        (
            "rnbqkbnr/pppppppp/8/8/8/5N2/PPPPPPPP/RNBQKB1R w KQkq - 0 3",
            "Nc3",
        ),
    ),
    case(
        "knight on the rim",
        ("4k3/p7/8/8/8/5N2/P7/4K3 w - - 0 1", "Nh4"),
        &["d4", "e5"],
        ("4k3/p7/8/8/8/5N2/P7/4K3 w - - 0 1", "Nd2"),
    ),
    case(
        "rooks cut",
        ("4k3/p7/8/8/8/8/3Q4/R4RK1 w - - 0 1", "Qc1"),
        &["c1", "a1", "f1"],
        ("4k3/p7/8/8/8/8/3Q4/R4RK1 w - - 0 1", "Rac1"),
    ),
    case(
        "cover given up",
        ("4k3/p7/8/8/8/2N5/P7/4K3 w - - 0 1", "Nb1"),
        &["c3", "d5", "e4"],
        ("4k3/p7/8/8/8/2N5/P7/4K3 w - - 0 1", "Ne4"),
    ),
];

/// The sentence and arrows of `concept` for a move, if it is there.
fn find(
    fen: &str,
    san: &str,
    concept: &str,
    errors: bool,
    perspective: &Perspective,
    turn: u64,
) -> Option<Candidate> {
    let before = crate::motifs::parse_position(fen).unwrap_or_else(|| panic!("{fen}"));
    let mv = shakmaty::san::SanPlus::from_ascii(san.as_bytes())
        .unwrap()
        .san
        .to_move(&before)
        .unwrap_or_else(|_| panic!("{fen} {san}"));
    let after = before.clone().play(mv).unwrap();
    let phase = if concept == "moves again" {
        Phase::Opening
    } else {
        Phase::Middlegame
    };
    let c = PositionChange::new(&before, &after, mv, phase, perspective, turn).unwrap();
    let list = if errors {
        errors::concessions(&c)
    } else {
        recognize(&c)
    };
    list.into_iter().find(|idea| idea.concept == concept)
}

/// The same position with the colours swapped.
fn mirror(fen: &str) -> String {
    let swap = |s: &str| -> String {
        s.chars()
            .map(|c| {
                if c.is_ascii_uppercase() {
                    c.to_ascii_lowercase()
                } else {
                    c.to_ascii_uppercase()
                }
            })
            .collect()
    };
    let fields: Vec<&str> = fen.split(' ').collect();
    let ranks: Vec<String> = fields[0].split('/').rev().map(swap).collect();
    let mut castling: Vec<char> = swap(fields[2]).chars().collect();
    castling.sort_unstable();
    format!(
        "{} {} {} {} {} {}",
        ranks.join("/"),
        if fields[1] == "w" { "b" } else { "w" },
        castling.into_iter().collect::<String>(),
        fields[3],
        fields[4],
        fields[5]
    )
}

/// Every "e4" in a text becomes "e5" and so on.
fn flip(text: &str) -> String {
    let mut out: Vec<char> = text.chars().collect();
    for i in 1..out.len() {
        if ('a'..='h').contains(&out[i - 1])
            && let Some(rank @ 1..=8) = out[i].to_digit(10)
        {
            out[i] = char::from_digit(9 - rank, 10).unwrap();
        }
    }
    out.into_iter().collect()
}

fn check(cases: &[Case], errors: bool) {
    let colors = Perspective::colors();
    let mut named = colors.clone();
    named.white = crate::actor::Actor::named("Morphy");
    named.black = crate::actor::Actor::named("Allies");
    let mut you = colors.clone();
    you.white = crate::actor::Actor::you();
    you.black = crate::actor::Actor::opponent();
    let mut swapped = colors.clone();
    std::mem::swap(&mut swapped.white, &mut swapped.black);
    for case in cases {
        let mut heard = std::collections::BTreeSet::new();
        for turn in 0..24 {
            let at = format!("{} in {} {}", case.concept, case.fen, case.san);
            let idea = find(case.fen, case.san, case.concept, errors, &colors, turn)
                .unwrap_or_else(|| panic!("no {at}"));
            let said = plain(&idea.spans);
            assert!(
                said.ends_with('.') && !said.contains(['{', '}', '!']),
                "{at}: {said}"
            );
            assert!(!said.contains("  ") && !said.contains(".."), "{at}: {said}");
            // Black in the mirrored position hears the same about the mirrored squares.
            let other = find(
                &mirror(case.fen),
                &flip(case.san),
                case.concept,
                errors,
                &swapped,
                turn,
            )
            .unwrap_or_else(|| panic!("no mirrored {at}"));
            assert_eq!(plain(&other.spans), flip(&said), "{at}");
            assert_eq!(other.rank, idea.rank, "{at}");
            let ends = |v: &Candidate| -> Vec<(String, String)> {
                v.arrows
                    .iter()
                    .map(|a| (a.from.clone(), a.to.clone()))
                    .collect()
            };
            let flipped: Vec<_> = ends(&idea)
                .into_iter()
                .map(|(f, t)| (flip(&f), flip(&t)))
                .collect();
            assert_eq!(ends(&other), flipped, "{at}");
            for perspective in [&you, &named, &colors] {
                let idea =
                    find(case.fen, case.san, case.concept, errors, perspective, turn).unwrap();
                let said = plain(&idea.spans);
                for bad in crate::copy::tests::BAD_GRAMMAR {
                    assert!(!said.contains(bad), "{bad}: {said}");
                }
            }
            heard.insert(said);
        }
        assert!(heard.len() >= 4, "{}: {heard:?}", case.concept);
        let all = heard.iter().cloned().collect::<Vec<_>>().join(" ");
        for name in case.names {
            assert!(all.contains(name), "{name} in {all}");
        }
        let (fen, san) = case.near_miss;
        assert!(
            find(fen, san, case.concept, errors, &colors, 0).is_none(),
            "{} in {fen} {san}: {}",
            case.concept,
            plain(
                &find(fen, san, case.concept, errors, &colors, 0)
                    .unwrap()
                    .spans
            )
        );
    }
}

#[test]
fn every_good_idea_needs_its_position() {
    check(GOOD, false);
}

#[test]
fn every_concession_needs_its_position() {
    check(CONCEDED, true);
}

fn why(fen: &str, san: &str, script: Script) -> String {
    let game = testkit::game_from_fen_san("test:board", fen, &[san]);
    let analysis = testkit::analysis_for(&game, &[script]);
    plain(&crate::coach_notes(&game, &analysis)[0].why)
}

#[test]
fn an_error_names_what_only_the_played_move_gave_up() {
    let fen = "4k3/4p1p1/5n2/6B1/8/8/8/4KB2 w - - 0 1";
    let script = || Script::new(1, MoveClass::Inaccuracy, 0.55, 0.47);
    let said = why(fen, "Bxf6", script().best("g5e3", &["g5e3"]));
    assert!(
        said.contains("bishop on f1") || said.contains("bishop pair"),
        "{said}"
    );

    // The better move leaves the same holes, so they are not what was wrong.
    let fen = "3qk3/8/8/8/8/8/5PPP/6K1 w - - 0 1";
    let said = why(fen, "g4", script().best("g1f1", &["g1f1"]));
    assert!(said.contains("f3") && said.contains("h3"), "{said}");
    let said = why(fen, "g4", script().best("g2g3", &["g2g3"]));
    assert!(!said.contains("f3"), "{said}");
}

#[test]
fn an_error_that_loses_the_right_to_castle_says_so_once() {
    let fen = "rnbqkbnr/pppp1ppp/8/4p3/4P3/8/PPPP1PPP/RNBQKBNR w KQkq - 0 2";
    let game = testkit::game_from_fen_san("test:board", fen, &["Ke2"]);
    let script = Script::new(1, MoveClass::Mistake, 0.55, 0.40).best("g1f3", &["g1f3"]);
    let analysis = testkit::analysis_for(&game, &[script]);
    for persona in crate::CoachPersona::ALL {
        let voice = crate::CoachVoice {
            persona,
            ..Default::default()
        };
        let notes = crate::coach_notes_with_voice(&game, &analysis, voice);
        let mut said = plain(&notes[0].why) + &plain(&notes[0].aside);
        for row in &notes[0].deeper {
            said += &plain(row);
        }
        assert_eq!(said.matches("castl").count(), 1, "{persona:?}: {said}");
    }
}

#[test]
fn a_tactical_cause_comes_before_a_concession() {
    // The knight goes to the rim, but what matters is that it is taken there.
    let fen = "4k3/p7/8/6p1/8/5N2/P7/4K3 w - - 0 1";
    let game = testkit::game_from_fen_san("test:board", fen, &["Nh4", "gxh4"]);
    let analysis = testkit::analysis_for(
        &game,
        &[
            Script::new(1, MoveClass::Blunder, 0.7, 0.3).best("f3g5", &["f3g5"]),
            Script::new(2, MoveClass::Best, 0.7, 0.7).best("g5h4", &["g5h4"]),
        ],
    );
    let said = plain(&crate::coach_notes(&game, &analysis)[0].why);
    assert!(said.contains("gxh4"), "{said}");
    assert!(!said.contains("edge"), "{said}");
}

/// The first sentence for an error with the engine's better move and its reply.
fn answered(fen: &str, san: &str, best: &'static str, reply: &'static str) -> String {
    let before = crate::motifs::parse_position(fen).unwrap();
    let uci = |pos: &Chess, san: &str| {
        let san = shakmaty::san::SanPlus::from_ascii(san.as_bytes()).unwrap();
        uci_of(san.san.to_move(pos).unwrap())
    };
    let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
    let after = crate::motifs::play_uci(&before, &uci(&before, san)).unwrap();
    let best = leak(uci(&before, best));
    let answer = leak(uci(&after, reply));
    let game = testkit::game_from_fen_san("test:reply", fen, &[san, reply]);
    let analysis = testkit::analysis_for(
        &game,
        &[
            Script::new(1, MoveClass::Inaccuracy, 0.55, 0.47).best(best, Vec::leak(vec![best])),
            Script::new(2, MoveClass::Best, 0.53, 0.53).best(answer, Vec::leak(vec![answer])),
        ],
    );
    plain(&crate::coach_notes(&game, &analysis)[0].why)
}

#[test]
fn an_error_names_what_the_reply_gains() {
    for (fen, san, best, reply, expected) in [
        // The rook steps onto a square that the knight can attack.
        (
            "4k3/p7/2n5/8/8/8/P4P2/4KR2 w - - 0 1",
            "Rg1",
            "Ke2",
            "Nb4",
            None,
        ),
        // The knight hits the rook after the better move too.
        (
            "6k1/p7/2n5/8/8/5R2/P4P2/4K3 w - - 0 1",
            "a3",
            "a4",
            "Nd4",
            None,
        ),
        (
            "6k1/p7/2n5/8/8/2R5/P4P2/4K3 w - - 0 1",
            "Rf3",
            "Ke2",
            "Nd4",
            Some("rook on f3"),
        ),
        // After Kd1 the same check-free pin is not there.
        (
            "6k1/p4b2/8/8/8/P1N5/8/3K4 w - - 0 1",
            "Ne2",
            "Kd2",
            "Bh5",
            Some("knight on e2"),
        ),
        (
            "6k1/p7/8/1p6/2r5/8/1P1P4/R3K3 w - - 0 1",
            "d4",
            "Kd1",
            "Rc2",
            None,
        ),
        // From d3 the pawn covered e4.
        (
            "6k1/p6r/8/8/7P/3P1K2/8/8 w - - 0 1",
            "d4",
            "h5",
            "Re7",
            None,
        ),
        (
            "6k1/p7/8/6n1/8/3P4/P2K4/8 w - - 0 1",
            "d4",
            "a3",
            "Ne4+",
            Some("e4"),
        ),
        (
            "6k1/p7/8/6n1/8/3P4/P1K5/8 w - - 0 1",
            "d4",
            "a3",
            "Ne4",
            Some("e4"),
        ),
    ] {
        let said = answered(fen, san, best, reply);
        let names_reply = said.contains(reply);
        match expected {
            Some(square) => assert!(names_reply && said.contains(square), "{fen} {san}: {said}"),
            None => assert!(
                !names_reply || said.contains("check"),
                "{fen} {san}: {said}"
            ),
        }
        // The other colour hears the same.
        let flipped = answered(
            &mirror(fen),
            &flip(san),
            Box::leak(flip(best).into_boxed_str()),
            Box::leak(flip(reply).into_boxed_str()),
        );
        assert_eq!(
            flipped.contains(&flip(reply)),
            names_reply,
            "{flipped} / {said}"
        );
    }
}

/// Every "the knight on f3" and "the rooks on a1 and f1" in a text.
fn named_pieces(said: &str) -> Vec<(Role, Square)> {
    let words: Vec<&str> = said
        .split(' ')
        .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric()))
        .collect();
    let role = |w: &str| {
        Some(match w.trim_end_matches('s') {
            "pawn" => Role::Pawn,
            "knight" => Role::Knight,
            "bishop" => Role::Bishop,
            "rook" => Role::Rook,
            "queen" => Role::Queen,
            "king" => Role::King,
            _ => return None,
        })
    };
    let mut found = Vec::new();
    for i in 0..words.len().saturating_sub(2) {
        if let (Some(piece), "on", Ok(sq)) = (role(words[i]), words[i + 1], words[i + 2].parse()) {
            found.push((piece, sq));
            if words[i].ends_with('s')
                && words.get(i + 3) == Some(&"and")
                && let Some(Ok(other)) = words.get(i + 4).map(|w| w.parse())
            {
                found.push((piece, other));
            }
        }
    }
    found
}

/// Plays every legal move of a cross-section of real positions: whatever a sentence names stands
/// there after the move, or is what was just taken, or left the square it names.
#[test]
fn every_named_piece_is_on_the_board() {
    let perspective = Perspective::colors();
    let (mut moves, mut sentences) = (0, 0);
    let mut concepts = std::collections::BTreeSet::new();
    for ctx in full_games().iter().step_by(4) {
        for mv in ctx.before.legal_moves() {
            let after = ctx.before.clone().play(mv).unwrap();
            let c = PositionChange::new(&ctx.before, &after, mv, ctx.phase, &perspective, moves)
                .unwrap();
            moves += 1;
            for idea in recognize(&c).into_iter().chain(errors::concessions(&c)) {
                sentences += 1;
                concepts.insert(idea.concept);
                let said = plain(&idea.spans);
                for (role, sq) in named_pieces(&said) {
                    let gone = sq == c.to || sq == c.from;
                    assert!(
                        after.board().role_at(sq) == Some(role)
                            || gone && ctx.before.board().role_at(sq) == Some(role),
                        "{} {}: {said}",
                        shakmaty::fen::Fen::from_position(
                            &ctx.before,
                            shakmaty::EnPassantMode::Legal
                        ),
                        uci_of(mv)
                    );
                }
            }
        }
    }
    println!("{moves} moves, {sentences} sentences, {concepts:?}");
    assert!(moves > 1000 && concepts.len() > 30, "{moves} {concepts:?}");
}
