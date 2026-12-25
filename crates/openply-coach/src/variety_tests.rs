//! How often a reader hears the same thing: within one game, and in the opening of the next one.

use std::collections::{HashMap, HashSet};

use openply_core::{Color, Game, GameAnalysis, GameId, MoveClass};

use crate::copy::tests::BAD_GRAMMAR;
use crate::testkit::{self, plain};
use crate::{
    CoachAddressing, CoachDetail, CoachNote, CoachPersona, CoachVoice, Span,
    coach_notes_with_addressing, coach_notes_with_voice,
};

const PIECES: [&str; 6] = ["pawn", "knight", "bishop", "rook", "queen", "king"];

/// The sentences the reader sees without opening "More".
fn sentences(note: &CoachNote) -> Vec<String> {
    [&note.why, &note.better, &note.time, &note.aside]
        .into_iter()
        .flat_map(|part| split(&plain(part)))
        .collect()
}

/// The same sentences with every square, move, piece and number blanked out: what is left is the
/// phrasing, so the same template on other squares counts as a repeat.
fn phrasings(note: &CoachNote) -> Vec<String> {
    [&note.why, &note.better, &note.time, &note.aside]
        .into_iter()
        .flat_map(|part| {
            let text: String = part
                .iter()
                .map(|span| match span {
                    Span::Text { text } => blank(text),
                    _ => "#".to_string(),
                })
                .collect();
            split(&text)
        })
        .collect()
}

fn blank(text: &str) -> String {
    text.split_inclusive(|c: char| !c.is_ascii_alphanumeric())
        .map(|word| {
            let bare = word.trim_end_matches(|c: char| !c.is_ascii_alphanumeric());
            if PIECES.contains(&bare) || bare.contains(|c: char| c.is_ascii_digit()) {
                word.replacen(bare, "#", 1)
            } else {
                word.to_string()
            }
        })
        .collect()
}

fn split(text: &str) -> Vec<String> {
    text.replace("! ", ". ")
        .split(". ")
        .map(|s| s.trim_end_matches(['.', '!']).to_lowercase())
        .filter(|s| !s.is_empty())
        .collect()
}

/// The share of `said` that was heard before, in percent.
fn repeats(said: &[String]) -> f64 {
    let distinct: HashSet<&String> = said.iter().collect();
    100.0 * (said.len() - distinct.len()) as f64 / said.len() as f64
}

fn games() -> Vec<(Game, GameAnalysis)> {
    let mut games: Vec<_> = (1..=3)
        .map(testkit::preview_game)
        .map(|(game, analysis, _)| (game, analysis))
        .collect();
    games.push(crate::voice_tests::eventful());
    games
}

fn voice(persona: CoachPersona) -> CoachVoice {
    CoachVoice {
        persona,
        ..CoachVoice::default()
    }
}

/// The same moves under another game id, as a second game with the same opening would be.
fn renamed(game: &Game, analysis: &GameAnalysis, n: usize) -> (Game, GameAnalysis) {
    let (mut game, mut analysis) = (game.clone(), analysis.clone());
    game.id = GameId(format!("chesscom:{}", 140_000_000 + n));
    analysis.game_id = game.id.clone();
    (game, analysis)
}

/// The largest share of repeats allowed within one game, and of equal opening notes between two
/// games with the same moves, is a little above what the wordings reach today: 4.0% of sentences,
/// 23.3% of phrasings, one phrasing 4 times and 16.7% of opening notes at most. Before the wordings
/// rotated it was 16.8%, 52.3%, 20 times and 72.1%.
#[test]
fn the_coach_does_not_say_the_same_thing_all_the_time() {
    const IDS: usize = 12;
    const OPENING: usize = 10;
    let games = games();
    for persona in CoachPersona::ALL {
        let (mut exact, mut phrased, mut top) = (0.0f64, 0.0f64, (0, String::new()));
        for (game, analysis) in &games {
            let notes = coach_notes_with_voice(game, analysis, voice(persona));
            let said: Vec<String> = notes.iter().flat_map(sentences).collect();
            let forms: Vec<String> = notes.iter().flat_map(phrasings).collect();
            exact = exact.max(repeats(&said));
            phrased = phrased.max(repeats(&forms));
            let mut counts: HashMap<&String, usize> = HashMap::new();
            for form in &forms {
                *counts.entry(form).or_default() += 1;
            }
            for (form, count) in counts {
                if (count, form) > (top.0, &top.1) {
                    top = (count, form.clone());
                }
            }
        }
        let (game, analysis) = &games[0];
        let openings: Vec<Vec<String>> = (0..IDS)
            .map(|n| {
                let (game, analysis) = renamed(game, analysis, n);
                coach_notes_with_voice(&game, &analysis, voice(persona))
                    .iter()
                    .take(OPENING)
                    .map(|note| plain(&note.why))
                    .collect()
            })
            .collect();
        let (mut same, mut pairs) = (0, 0);
        for a in 0..IDS {
            for b in a + 1..IDS {
                pairs += OPENING;
                same += openings[a]
                    .iter()
                    .zip(&openings[b])
                    .filter(|(x, y)| x == y)
                    .count();
            }
        }
        let shared = 100.0 * same as f64 / pairs as f64;
        // Printed with `--nocapture`, to compare before and after a change to the wording.
        println!(
            "{:<10} exact {exact:.1}%  phrasing {phrased:.1}%  most used {}x \"{}\"  same opening line {shared:.1}%",
            persona.name(),
            top.0,
            top.1
        );
        assert!(
            exact <= 6.0,
            "{persona:?} repeats {exact:.1}% of its sentences"
        );
        assert!(
            phrased <= 30.0,
            "{persona:?} reuses {phrased:.1}% of its phrasings"
        );
        assert!(top.0 <= 6, "{persona:?} says {}x: {}", top.0, top.1);
        assert!(
            shared <= 25.0,
            "{persona:?} opens {shared:.1}% of the time alike"
        );
    }
}

/// One position and move for each fact with its own group of wordings, and what every wording has to
/// name. The structure rows are not here: with only the board to go by, one position always gets the
/// same wording.
const FACTS: &[(&str, &str, &[&str])] = &[
    (
        "r3k3/ppp2ppp/8/8/8/8/5PPP/4K2R w K - 0 1",
        "O-O",
        &["g1", "f1"],
    ),
    (
        "4k3/p7/8/8/8/2r5/P7/B3K3 w - - 0 1",
        "Bxc3",
        &["bishop on a1", "rook on c3"],
    ),
    ("4k3/2p5/8/8/8/6b1/5N2/4K2R w - - 0 1", "Rg1", &["g1"]),
    (
        "4r1k1/8/8/8/8/8/3B4/4K3 w - - 0 1",
        "Be3",
        &["bishop", "e3"],
    ),
    ("4r1k1/8/8/8/8/8/8/4K3 w - - 0 1", "Kd2", &["king", "d2"]),
    (
        "4k1n1/p7/8/8/8/8/P3r3/4K3 w - - 0 1",
        "Kxe2",
        &["king", "rook on e2"],
    ),
    (
        "8/4P3/7k/8/8/8/8/4K3 w - - 0 1",
        "e8=Q",
        &["pawn", "queen", "e8"],
    ),
    (START, "g3", &["g2|fianchetto"]),
    (START, "Nf3", &["knight", "f3"]),
    (START, "Nc3", &["knight", "c3"]),
    (START, "e4", &["pawn", "e4", "d5"]),
    (START, "d4", &["pawn", "d4", "e5"]),
    (
        "4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1",
        "exd5",
        &["pawn on e4", "pawn on d5"],
    ),
    (
        "4k3/8/8/8/8/8/8/R3K3 w - - 0 1",
        "Ra8+",
        &["check", "rook on a8", "king on e8"],
    ),
    (
        "r3k3/p7/2n5/1B6/8/8/8/4K3 b - - 0 4",
        "a6",
        &["a6", "bishop on b5"],
    ),
    (
        "6k1/8/2r5/8/8/8/4B3/4K3 w - - 0 1",
        "Bb5",
        &["b5", "rook on c6"],
    ),
    ("7k/8/8/8/8/3R4/8/R3K3 w - - 0 1", "Rad1", &["d-file", "d3"]),
    ("7k/8/8/8/8/8/8/R3K3 w - - 0 1", "Rd1", &["rook", "d-file"]),
    (
        "8/3k4/8/8/3K4/3P4/8/8 w - - 0 1",
        "Kd5",
        &["d5", "opposition"],
    ),
    ("4r1k1/5ppp/8/8/8/8/P4PPP/6K1 w - - 0 1", "h3", &["Re1#"]),
    (
        "7k/8/8/8/4P3/2N5/8/4K3 w - - 0 1",
        "Nd5",
        &["knight", "outpost", "d5"],
    ),
];
const START: &str = openply_core::START_FEN;

/// The word after every "you", so a verb in the wrong form shows up whichever verb it is.
fn you_forms(text: &str) -> Vec<String> {
    let words: Vec<String> = text
        .to_lowercase()
        .split(' ')
        .map(|word| {
            word.trim_matches(|c: char| !c.is_ascii_alphabetic())
                .to_string()
        })
        .collect();
    words
        .windows(2)
        .filter(|pair| pair[0] == "you" && pair[1].ends_with('s') && !pair[1].ends_with("ss"))
        .map(|pair| pair[1].clone())
        .filter(|word| !matches!(word.as_str(), "as" | "always" | "this"))
        .collect()
}

#[test]
fn every_fact_has_several_wordings_that_agree_with_every_kind_of_player() {
    const IDS: usize = 16;
    for (fen, san, facts) in FACTS {
        for (addressing, side) in [
            (CoachAddressing::You, Color::White),
            (CoachAddressing::You, Color::Black),
            (CoachAddressing::Colors, Color::White),
            (CoachAddressing::Names, Color::White),
        ] {
            let mut wordings = HashSet::new();
            for id in 0..IDS {
                let mut game = testkit::game_from_fen_san(&format!("test:{id}"), fen, &[san]);
                game.user_color = Some(side);
                game.white.name = "Morphy".to_string();
                game.black.name = "Allies".to_string();
                let script = testkit::Script::new(1, MoveClass::Best, 0.5, 0.5);
                let analysis = testkit::analysis_for(&game, &[script]);
                let note = coach_notes_with_addressing(&game, &analysis, addressing).remove(0);
                let why = plain(&note.why);
                let at = format!("{fen} {san} {addressing:?}: {why}");
                assert!(testkit::says(&why, facts), "{facts:?} missing, {at}");
                assert!(
                    why.ends_with('.') && !why.starts_with(char::is_whitespace),
                    "{at}"
                );
                let detailed = CoachVoice {
                    addressing,
                    detail: CoachDetail::Detailed,
                    ..CoachVoice::default()
                };
                let mut rows = coach_notes_with_voice(&game, &analysis, detailed)
                    .remove(0)
                    .deeper;
                rows.push(note.why.clone());
                for row in &rows {
                    let row = plain(row);
                    assert!(
                        !row.contains(['{', '}']) && !row.contains(" ."),
                        "{at} / {row}"
                    );
                    assert!(
                        you_forms(&row).is_empty(),
                        "{:?}, {at} / {row}",
                        you_forms(&row)
                    );
                    for bad in BAD_GRAMMAR {
                        assert!(!row.contains(bad), "{bad}, {at} / {row}");
                    }
                }
                wordings.insert(why);
            }
            assert!(wordings.len() >= 4, "{fen} {san}: only {wordings:?}");
        }
    }
}
