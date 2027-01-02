//! The coach (docs/review-spec.md section 4): deterministic, templated, specific. No LLM.
//!
//! FROZEN CONTRACT: public signatures are the integration surface.
//!
//! # What this crate promises
//!
//! * **Deterministic.** The same [`Game`] and [`GameAnalysis`] always produce the same notes, byte
//!   for byte, so a review never changes its wording between sessions. Template choice starts from
//!   a stable hash of the personality, the game id and the ply, and is then nudged so the same
//!   situation does not repeat the previous ply's sentence. Sentences about the board rotate through
//!   their own wordings (`copy::wording`): each game starts elsewhere in the rotation. A note's wording can therefore change when an *earlier*
//!   ply of the same game is re-graded into a different situation; the notes are always produced
//!   together, in ply order, from the whole analysis.
//! * **Specific.** Every sentence that can name a piece or a square does, from the engine's PV and
//!   from [`motifs`]. Generic filler is the fallback, not the default.
//! * **True under every voice.** A [`CoachPersona`] changes which facts come first and how they are
//!   phrased; [`CoachDetail`] changes how many are said. Neither changes a claim, and no
//!   personality insults the player.
//! * **Never punishing for good moves.** Positive classes are praised or described, never
//!   criticised; only the error classes carry loss wording.
//!
//! # Risks the consumers rely on
//!
//! * No network, no clock, no randomness, no system locale: the crate is pure.
//! * The coach speaks [`CoachVoice::language`]. The language is applied last, to finished sentences
//!   (`prose.rs`, `lang.rs`): it never changes what is said, only the words.
//! * Notes are produced for every ply of the analysis, in order, with `ply` matching
//!   [`PlyAnalysis::ply`].

pub mod grounding;
pub mod motifs;

mod actor;
mod brilliant;
mod copy;
mod dialogue;
mod explain;
mod helpers;
mod lang;
mod lesson;
mod lines;
mod mate;
mod mate_patterns;
mod panel;
mod persona;
mod ply;
mod position;
mod prose;
mod replies;
mod story;
mod summary;
mod talk;

pub use actor::CoachAddressing;
pub use lang::CoachLanguage;
pub use panel::{PanelFact, panel_sentence, panel_text};
pub use persona::{CoachDetail, CoachPersona, CoachVoice};
pub use position::{
    PositionMove, PositionQuestion, PositionReply, TriedMove, board_game, position_talk,
};
pub use replies::{CoachAbout, CoachQuestion, CoachReply};

#[cfg(test)]
mod corpus;
#[cfg(test)]
mod english_tests;
#[cfg(test)]
mod language_tests;
#[cfg(test)]
mod position_tests;
#[cfg(test)]
mod talk_tests;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod variety_tests;
#[cfg(test)]
mod voice_tests;

use openply_core::{Game, GameAnalysis, GameEvals, MoveClass};
use serde::{Deserialize, Serialize};

/// A span of coach text. Spans that name a square or piece carry the arrow/highlight the UI draws
/// on hover.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Span {
    Text {
        text: String,
    },
    /// A move in SAN; `uci` lets the UI draw it.
    Move {
        san: String,
        uci: String,
    },
    /// A square or piece reference, e.g. "the knight on f3".
    Square {
        text: String,
        square: String,
    },
    /// An evaluation such as "+1.4" or "M3".
    Eval {
        text: String,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArrowColor {
    /// Better / good option.
    Green,
    /// Threat or loss.
    Red,
    /// Main idea / forced line.
    Orange,
    /// Opponent's plan.
    Blue,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Arrow {
    pub from: String,
    pub to: String,
    pub color: ArrowColor,
}

/// Named visual action buttons shown in the coach card (spec 2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum VisualAction {
    ShowFork,
    ShowLostPiece,
    ShowMate,
    ShowThreat,
    ShowIdea,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualButton {
    pub action: VisualAction,
    pub label: String,
    /// Moves (UCI) to play on the board when pressed, from the position before or after the move
    /// as `from_before` says.
    pub line: Vec<String>,
    pub from_before: bool,
    pub arrows: Vec<Arrow>,
}

/// Everything the coach card shows for one ply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoachNote {
    pub ply: u16,
    pub class: MoveClass,
    /// "Nf3 is a mistake" (label substituted by the UI from the user's class labels).
    pub headline: Vec<Span>,
    /// Why: 1 sentence.
    pub why: Vec<Span>,
    /// Better: what the better move was and what it achieved (empty for best/positive moves).
    pub better: Vec<Span>,
    /// Missed opportunity: the engine's move would have been Great (rules `openply-grading-4`).
    /// Names the move and the score it kept, and replaces `better` when present.
    #[serde(default)]
    pub missed: Vec<Span>,
    /// Time clause when relevant.
    pub time: Vec<Span>,
    /// What the coach adds beside the reason: how this move relates to earlier ones, or a board fact
    /// this personality looks at. Shown as its own paragraph; only makes sense within the game.
    #[serde(default)]
    pub aside: Vec<Span>,
    /// Collapsed "deeper" rows: threats, plan, piece activity, concepts.
    pub deeper: Vec<Vec<Span>>,
    pub arrows: Vec<Arrow>,
    pub buttons: Vec<VisualButton>,
    pub retry_available: bool,
    /// Two or three questions the reader can ask back, with their answers. Empty when fewer fit.
    #[serde(default)]
    pub replies: Vec<CoachReply>,
}

/// Summary of the game for the top of the summary screen, in the Classic voice.
///
/// The first sentence covers who was better and when, where the game turned (the largest expected-points
/// swing, preferring a key move) and how it ended. Termination wording follows the stored
/// `Game::termination` string; a draw and an unfinished game get their own phrasing. A second sentence names
/// one thing that stood out, such as a comeback or a repeated error, when there is one.
pub fn game_summary_line(game: &Game, analysis: &GameAnalysis) -> Vec<Span> {
    game_summary_line_with_addressing(game, analysis, CoachAddressing::You)
}

/// The game summary using the requested player-addressing style.
pub fn game_summary_line_with_addressing(
    game: &Game,
    analysis: &GameAnalysis,
    addressing: CoachAddressing,
) -> Vec<Span> {
    summary::summary_line(game, analysis, addressing)
}

/// The game summary in the requested voice.
pub fn game_summary_line_with_voice(
    game: &Game,
    analysis: &GameAnalysis,
    voice: CoachVoice,
) -> Vec<Span> {
    summary::summary_line(game, analysis, voice)
}

/// A talk about the whole game for the summary screen: two or three questions with their answers and
/// follow-ups. Every answer names its moves with their move numbers, and [`CoachReply::about`] is the
/// one to jump to. Empty for a game too short to summarise.
pub fn game_talk_with_voice(
    game: &Game,
    analysis: &GameAnalysis,
    voice: CoachVoice,
) -> Vec<CoachReply> {
    talk::build(game, analysis, voice)
}

/// Coach notes for every ply. Deterministic: the same inputs always give the same text. Template
/// choice starts from a hash of (game id, ply) and skips the sentence the same situation used on
/// the previous ply, so it also depends on the notes before it (see the crate docs).
///
/// # Headline convention
///
/// The headline ends with `" is "` and deliberately **does not contain the class label**: spans are
/// `[Move { san, uci }, Text { " is " }]` and the UI appends the user's own label for
/// `note.class` ("mistake", "Sigma", whatever they renamed it to). This keeps custom class labels
/// working and keeps the class word out of the stored text, and it lets the UI pick the right
/// article ("is a"/"is an") for the label it shows.
///
/// # Arrows
///
/// Colour contract (spec 2.2, R1 §4): green = the better move, red = the threat or the piece lost,
/// orange = the main idea of the move played, blue = the opponent's plan (the punishing reply).
///
/// # Buttons
///
/// `Show fork`, `Show lost piece`, `Show mate`, `Show threat` and `Show idea` appear only when the
/// motif behind them actually exists in the position; their `line` is a concrete line to replay.
pub fn coach_notes(game: &Game, analysis: &GameAnalysis) -> Vec<CoachNote> {
    coach_notes_with_addressing(game, analysis, CoachAddressing::You)
}

/// Coach notes for every ply using the requested player-addressing style.
pub fn coach_notes_with_addressing(
    game: &Game,
    analysis: &GameAnalysis,
    addressing: CoachAddressing,
) -> Vec<CoachNote> {
    coach_notes_with_voice(game, analysis, addressing.into())
}

/// Coach notes for every ply in the requested voice: addressing, personality and length.
pub fn coach_notes_with_voice(
    game: &Game,
    analysis: &GameAnalysis,
    voice: CoachVoice,
) -> Vec<CoachNote> {
    coach_notes_with_evals(game, analysis, None, voice)
}

/// [`coach_notes_with_voice`], with the stored evaluations when they are at hand. They only add
/// answers to [`CoachNote::replies`] about moves the analysis does not name; the note itself is the
/// same with and without them.
pub fn coach_notes_with_evals(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
    voice: CoachVoice,
) -> Vec<CoachNote> {
    let perspective = actor::Perspective::for_game(game, voice.addressing);
    let story = story::Story::new(game, analysis);
    let mut varier = copy::Varier::default();
    analysis
        .plies
        .iter()
        .enumerate()
        .map(|(index, ply)| {
            match ply::context(
                game,
                ply,
                index,
                analysis.plies.get(index + 1),
                evals.and_then(|evals| evals.positions.get(index)),
                &perspective,
                voice,
            ) {
                Some(context) => ply::build(
                    &context,
                    story.earlier(index),
                    &mut varier,
                    |has_time_clause, varier| {
                        story.sentence(index, &context, has_time_clause, varier)
                    },
                ),
                None => fallback_note(ply, voice.language),
            }
        })
        .collect()
}

/// A note for a ply whose surrounding positions could not be reconstructed. It still carries the
/// move and the class, so the review never drops a step.
fn fallback_note(ply: &openply_core::PlyAnalysis, language: CoachLanguage) -> CoachNote {
    CoachNote {
        ply: ply.ply,
        class: ply.class,
        headline: vec![
            Span::Move {
                san: ply.san.clone(),
                uci: ply.uci.clone(),
            },
            Span::Text {
                text: " is ".to_string(),
            },
        ],
        why: prose::word(
            "the position around this move could not be rebuilt, so there is nothing more to say about it.",
        )
        .spans(language),
        better: Vec::new(),
        missed: Vec::new(),
        time: Vec::new(),
        aside: Vec::new(),
        deeper: Vec::new(),
        arrows: Vec::new(),
        buttons: Vec::new(),
        retry_available: false,
        replies: Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit;
    use openply_core::{BlunderCause, MoveClass};

    #[test]
    fn one_note_per_ply_in_order() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        let notes = coach_notes(&game, &analysis);
        assert_eq!(notes.len(), analysis.plies.len());
        for (note, ply) in notes.iter().zip(&analysis.plies) {
            assert_eq!(note.ply, ply.ply);
            assert_eq!(note.class, ply.class);
        }
    }

    #[test]
    fn the_headline_carries_the_move_and_no_hardcoded_label() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        let notes = coach_notes(&game, &analysis);
        let note = notes.first().expect("first note");
        assert!(matches!(note.headline[0], Span::Move { .. }));
        let headline = testkit::plain(&note.headline);
        assert_eq!(headline, format!("{} is ", analysis.plies[0].san));
        for class in MoveClass::ALL {
            assert!(
                !headline.to_lowercase().contains(class.id()),
                "headline must not embed the class label: {headline}"
            );
        }
    }

    #[test]
    fn notes_are_deterministic() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        assert_eq!(coach_notes(&game, &analysis), coach_notes(&game, &analysis));
    }

    #[test]
    fn no_two_consecutive_notes_share_a_why_sentence() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        let notes = coach_notes(&game, &analysis);
        for pair in notes.windows(2) {
            let first = testkit::plain(&pair[0].why);
            let second = testkit::plain(&pair[1].why);
            assert_ne!(
                first, second,
                "ply {} and {} repeat the same why",
                pair[0].ply, pair[1].ply
            );
        }
    }

    #[test]
    fn every_note_is_readable_and_free_of_formatting_slips() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        for note in coach_notes(&game, &analysis) {
            let text = testkit::note_text(&note);
            assert!(
                !text.contains('{'),
                "unrendered slot in ply {}: {text}",
                note.ply
            );
            assert!(
                !text.contains("  "),
                "double space in ply {}: {text}",
                note.ply
            );
            assert!(!text.contains("!!"), "ply {}", note.ply);
            assert!(
                !testkit::plain(&note.why).contains('%'),
                "the why sentence quotes a percentage in ply {}: {text}",
                note.ply
            );
            assert!(!note.why.is_empty(), "ply {} has no why", note.ply);
            assert!(
                !text.contains("  the "),
                "doubled article in ply {}: {text}",
                note.ply
            );
        }
    }

    /// The reported game up to the missed brilliant: 8.Qxd8+ was played, Bxf7+ was the move.
    fn bxf7_game() -> Game {
        testkit::game_from_san(
            "chesscom:bxf7",
            &[
                "e4", "e5", "Nf3", "Nc6", "Nc3", "Nf6", "Bc4", "a6", "d4", "exd4", "Nxd4", "b5",
                "Nxc6", "dxc6", "Qxd8+",
            ],
        )
    }

    #[test]
    fn a_missed_brilliant_shares_the_best_move_without_claiming_it_was_brilliant() {
        let game = bxf7_game();
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(15, MoveClass::Mistake, 0.85, 0.77)
                .best("c4f7", &["c4f7"])
                .best_class(MoveClass::Brilliant)],
        );
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|note| note.ply == 15)
            .expect("note for the mistake");
        assert!(
            note.missed.is_empty(),
            "missed brilliant must not be emitted"
        );
        let text = testkit::plain(&note.better);
        assert!(text.starts_with("Bxf7+ "), "{text}");
        assert!(!text.to_lowercase().contains("was brilliant"), "{text}");
        assert!(
            !note.why.is_empty(),
            "the played move still explains itself"
        );
    }

    #[test]
    fn best_move_is_shared_for_good_moves_but_not_for_excellent_or_best() {
        let game = bxf7_game();
        let good_analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(15, MoveClass::Good, 0.85, 0.80)
                .best("c4f7", &["c4f7"])
                .best_class(MoveClass::Brilliant)],
        );
        let good_note = coach_notes(&game, &good_analysis)
            .into_iter()
            .find(|note| note.ply == 15)
            .expect("good note");
        assert!(good_note.missed.is_empty());
        assert!(
            testkit::plain(&good_note.better).starts_with("Bxf7+ "),
            "{}",
            testkit::plain(&good_note.better)
        );
        assert!(
            good_note
                .arrows
                .iter()
                .any(|a| a.color == ArrowColor::Green && a.from == "c4" && a.to == "f7")
        );

        for cls in [MoveClass::Excellent, MoveClass::Best] {
            let analysis = testkit::analysis_for(
                &game,
                &[testkit::Script::new(15, cls, 0.85, 0.84)
                    .best("c4f7", &["c4f7"])
                    .best_class(MoveClass::Brilliant)],
            );
            let note = coach_notes(&game, &analysis)
                .into_iter()
                .find(|note| note.ply == 15)
                .expect("note");
            assert!(note.missed.is_empty(), "no missed clause for {cls:?}");
            assert!(note.better.is_empty(), "no better clause for {cls:?}");
            assert!(
                !note.arrows.iter().any(|a| a.color == ArrowColor::Green),
                "no green best-move arrow for {cls:?}"
            );
        }
    }

    #[test]
    fn a_missed_great_says_it_was_the_move_the_position_needed() {
        let game = bxf7_game();
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(15, MoveClass::Good, 0.70, 0.66)
                .best("c4f7", &["c4f7"])
                .best_class(MoveClass::Great)],
        );
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|note| note.ply == 15)
            .expect("note");
        let text = testkit::plain(&note.missed);
        assert!(text.contains("Bxf7+ was great"), "{text}");
    }

    #[test]
    fn a_best_check_evasion_is_coached_as_a_defence() {
        let game = testkit::game_from_fen_san(
            "chesscom:check-best",
            "k3r3/8/8/8/8/8/8/4K3 w - - 0 1",
            &["Kd1"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.50, 0.50).best("e1d1", &["e1d1"])],
        );
        let note = coach_notes(&game, &analysis).first().expect("note").clone();
        let text = testkit::plain(&note.why);
        assert!(
            text.contains("check"),
            "the defence is named honestly: {text}"
        );
        assert!(
            !text.contains("Great"),
            "the Best label is not contradicted: {text}"
        );
    }

    /// The chessigma game up to the failed lure: 15.Bxf6+ instead of 15.exf6+.
    fn failed_lure_game() -> Game {
        testkit::game_from_san(
            "chesscom:failed-lure",
            &[
                "e4", "b6", "d4", "Bb7", "Nc3", "g6", "Nf3", "Bg7", "Bf4", "d6", "e5", "dxe5",
                "Bxe5", "f6", "Bg3", "e5", "Bb5+", "c6", "Bc4", "b5", "Bb3", "c5", "dxe5", "f5",
                "Bf7+", "Ke7", "Bh4+", "Bf6", "Bxf6+",
            ],
        )
    }

    #[test]
    fn a_failed_lure_says_which_piece_recaptures_and_which_still_guards() {
        let game = failed_lure_game();
        let analysis = testkit::analysis_for(
            &game,
            &[
                testkit::Script::new(29, MoveClass::Inaccuracy, 0.975, 0.915)
                    .best("e5f6", &["e5f6"]),
            ],
        );
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|note| note.ply == 29)
            .expect("note for the failed lure");
        let text = testkit::plain(&note.why);
        assert!(text.contains("Nxf6"), "{text}");
        assert!(text.contains("rook on h8"), "{text}");
        assert!(
            testkit::says(&text, &["king on e7", "guard|keep", "d8", "Qxd8"]),
            "{text}"
        );
    }

    #[test]
    fn an_ordinary_trade_is_not_called_a_sacrifice() {
        // The rooks face each other on the a-file, which has nothing to do with the knights.
        let game = testkit::game_from_fen_san(
            "test:plain-trade",
            "r4rk1/1pp2ppp/4p3/3n4/8/2N5/1PP2PPP/R4RK1 w - - 0 1",
            &["Nxd5"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Inaccuracy, 0.55, 0.45)],
        );
        let text = testkit::note_text(&coach_notes(&game, &analysis)[0]);
        assert!(
            !testkit::says(&text, &["sacrifice|The idea would|aims at"]),
            "{text}"
        );
        assert!(!text.contains("Rxa8"), "{text}");
    }

    /// The note for the last move of `sans`, an inaccuracy answered by the engine's `reply`.
    fn answered(sans: &[&str], reply: (&str, &'static str)) -> CoachNote {
        let mut all = sans.to_vec();
        all.push(reply.0);
        let game = testkit::game_from_san("test:exchange", &all);
        let ply = sans.len() as u16;
        let analysis = testkit::analysis_for(
            &game,
            &[
                testkit::Script::new(ply, MoveClass::Inaccuracy, 0.55, 0.45),
                testkit::Script::new(ply + 1, MoveClass::Best, 0.55, 0.55).best(reply.1, &[]),
            ],
        );
        coach_notes(&game, &analysis).swap_remove(sans.len() - 1)
    }

    #[test]
    fn taking_back_after_an_equal_trade_wins_nothing() {
        for (sans, reply) in [
            (
                &["e4", "e5", "Nf3", "Nc6", "Bb5", "a6", "Bxc6"][..],
                ("dxc6", "d7c6"),
            ),
            // En passant is a capture as well.
            (&["e4", "a6", "e5", "d5", "exd6"][..], ("cxd6", "c7d6")),
            // Queens and then rooks: the last capture only evens the exchange.
            (
                &[
                    "d4", "d5", "c4", "dxc4", "e4", "e5", "dxe5", "Qxd1+", "Kxd1",
                ][..],
                ("Nc6", "b8c6"),
            ),
        ] {
            let note = answered(sans, reply);
            assert!(
                !note
                    .buttons
                    .iter()
                    .any(|b| b.action == VisualAction::ShowThreat),
                "{sans:?}: {}",
                testkit::note_text(&note)
            );
        }
    }

    #[test]
    fn a_queen_lost_earlier_does_not_make_an_equal_trade_a_loss() {
        let fen = "6k1/8/2n5/4p3/3Q4/4B3/8/6K1 b - - 0 1";
        let game = testkit::game_from_fen_san("test:old-loss", fen, &["Nxd4", "Bxd4", "exd4"]);
        let analysis = testkit::analysis_for(
            &game,
            &[
                testkit::Script::new(2, MoveClass::Inaccuracy, 0.10, 0.05),
                testkit::Script::new(3, MoveClass::Best, 0.95, 0.95).best("e5d4", &[]),
            ],
        );
        let note = &coach_notes(&game, &analysis)[1];
        assert!(
            !note
                .buttons
                .iter()
                .any(|b| b.action == VisualAction::ShowThreat),
            "{}",
            testkit::note_text(note)
        );
    }

    #[test]
    fn a_recapture_that_wins_the_exchange_is_still_a_threat() {
        // A knight for a pawn, and a third capture on the square that leaves Black a pawn up.
        for (sans, reply) in [
            (&["e4", "e5", "Nf3", "Nc6", "Nxe5"][..], ("Nxe5", "c6e5")),
            (
                &["e4", "d5", "Nc3", "Nf6", "a3", "dxe4", "Nxe4"][..],
                ("Nxe4", "f6e4"),
            ),
        ] {
            let note = answered(sans, reply);
            assert!(
                note.buttons
                    .iter()
                    .any(|b| b.action == VisualAction::ShowThreat),
                "{sans:?}: {}",
                testkit::note_text(&note)
            );
        }
    }

    #[test]
    fn a_skewer_that_wins_nothing_is_not_mentioned() {
        // Behind the bishop is only a pawn that the king guards.
        let game = testkit::game_from_fen_san(
            "test:no-skewer",
            "6k1/4bpp1/8/8/8/8/8/2R3K1 w - - 0 1",
            &["Rc7"],
        );
        let note = &coach_notes(&game, &testkit::analysis_for(&game, &[]))[0];
        let deeper: Vec<String> = note.deeper.iter().map(testkit::plain).collect();
        assert!(
            !deeper.iter().any(|row| row.contains("pawn on f7")),
            "{deeper:?}"
        );
        let real = testkit::game_from_fen_san(
            "test:skewer",
            "8/3q4/8/3k4/8/8/4K3/7R w - - 0 1",
            &["Rd1+"],
        );
        let note = &coach_notes(&real, &testkit::analysis_for(&real, &[]))[0];
        assert!(testkit::note_text(note).contains("queen on d7"));
    }

    #[test]
    fn buttons_keep_a_better_move_the_note_does_not_name() {
        for (class, shown) in [
            (MoveClass::Excellent, false),
            (MoveClass::Best, false),
            (MoveClass::Good, true),
            (MoveClass::Mistake, true),
        ] {
            let game = testkit::game_from_fen_san(
                "test:hidden",
                "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1",
                &["Kf1"],
            );
            let analysis = testkit::analysis_for(
                &game,
                &[testkit::Script::new(1, class, 0.8, 0.8).best("d5c7", &["d5c7", "e8f8"])],
            );
            let note = &coach_notes(&game, &analysis)[0];
            assert_eq!(
                note.buttons
                    .iter()
                    .any(|b| b.line.first().is_some_and(|uci| uci == "d5c7")),
                shown,
                "{class:?}: {:?}",
                note.buttons
            );
        }
    }

    #[test]
    fn the_failed_lure_sentence_stays_out_of_quiet_errors() {
        let game = failed_lure_game();
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(3, MoveClass::Inaccuracy, 0.55, 0.50)],
        );
        for note in coach_notes(&game, &analysis) {
            let text = testkit::plain(&note.why);
            assert!(
                !testkit::says(&text, &["sacrifice|recapture|The idea would|aims at"]),
                "ply {}: {text}",
                note.ply
            );
        }
    }

    #[test]
    fn the_summary_does_not_claim_missed_brilliants() {
        let game = bxf7_game();
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(15, MoveClass::Mistake, 0.85, 0.77)
                .best("c4f7", &["c4f7"])
                .best_class(MoveClass::Brilliant)],
        );
        let text = testkit::plain(&game_summary_line(&game, &analysis));
        assert!(!text.contains("in hand"), "{text}");
        assert!(!text.to_lowercase().contains("brilliant"), "{text}");
    }

    #[test]
    fn a_ply_without_a_missed_class_has_no_missed_clause() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        for note in coach_notes(&game, &analysis) {
            assert!(
                note.missed.is_empty(),
                "ply {} had nothing missed",
                note.ply
            );
        }
    }

    #[test]
    fn a_broken_game_falls_back_instead_of_panicking() {
        let game = testkit::game_from_san("chesscom:broken", &["e4", "e5"]);
        let mut analysis = testkit::analysis_for(&game, &[]);
        analysis.plies[1].uci = "z9z9".to_string();
        let notes = coach_notes(&game, &analysis);
        assert_eq!(notes.len(), 2);
        assert!(!notes[1].why.is_empty());
        assert!(notes[1].buttons.is_empty());
    }

    #[test]
    fn consecutive_notes_distinguish_a_sound_defence_from_a_poisoned_pawn() {
        let game = testkit::game_from_fen_san(
            "test:queen-under-attack",
            "r1bqkb1r/pp3ppp/2n5/3nP3/2B5/8/PPP2PPP/RNBQK1NR w KQkq - 0 8",
            &["Bg5", "Nxe5", "Bxd8"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[
                testkit::Script::new(1, MoveClass::Inaccuracy, 0.62, 0.5).best("c4d5", &["c4d5"]),
                testkit::Script::new(2, MoveClass::Miss, 0.5, 0.08).best("d8c7", &["d8c7"]),
                testkit::Script::new(3, MoveClass::Excellent, 0.92, 0.91).best("c4d5", &["c4d5"]),
            ],
        );
        let notes = coach_notes(&game, &analysis);
        assert!(testkit::plain(&notes[0].why).contains("Qc7"));
        assert!(!testkit::note_text(&notes[0]).contains("Nxe5"));
        let why = testkit::plain(&notes[1].why);
        assert!(testkit::says(&why, &["Bxd8", "the queen on d8"]), "{why}");
        let better = testkit::plain(&notes[1].better);
        assert!(
            testkit::says(&better, &["queen", "bishop", "d8", "c7"]),
            "{better}"
        );
        let why = testkit::plain(&notes[2].why);
        assert!(
            testkit::says(&why, &["the bishop on g5", "the queen on d8"]),
            "{why}"
        );
        assert!(
            notes[2]
                .deeper
                .iter()
                .any(|r| testkit::says(&testkit::plain(r), &["the engine", "Bxd5"]))
        );
    }

    #[test]
    fn an_inaccuracy_leads_with_a_pawn_the_best_reply_simply_takes() {
        let game = testkit::game_from_san(
            "chesscom:187357701396",
            &[
                "d4", "d5", "Nf3", "Nc6", "c4", "dxc4", "Nc3", "Nf6", "e3", "b5", "Nxb5",
            ],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[
                testkit::Script::new(10, MoveClass::Inaccuracy, 0.481369, 0.382449)
                    .best("e7e5", &["e7e5"]),
            ],
        );
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|n| n.ply == 10)
            .expect("b5 note");
        let why = testkit::plain(&note.why);
        assert!(testkit::says(&why, &["the pawn on b5", "Nxb5"]), "{why}");
        // Level before, worse after: the balance tips, and no percentages in the sentence.
        let slots = crate::copy::Slots {
            mover: crate::actor::Actor::opponent(),
            other: crate::actor::Actor::you(),
            ..Default::default()
        };
        assert!(
            crate::copy::STAKES_TIPS
                .iter()
                .filter_map(|t| crate::copy::render(t, &slots))
                .any(|spans| why.contains(&testkit::plain(&spans))),
            "{why}"
        );
        assert!(!why.contains('%'), "{why}");
    }

    #[test]
    fn a_hung_piece_is_named_and_offered_as_a_visualisation() {
        let game = testkit::opera_game();
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(25, MoveClass::Blunder, 0.55, 0.20)
                .cause(BlunderCause::HungPiece)
                .best("d1d2", &[])],
        );
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|n| n.ply == 25)
            .expect("note");
        let why = testkit::plain(&note.why);
        assert!(why.contains("rook on "), "{why}");
        assert!(why.contains("d7"), "{why}");
        assert!(
            note.buttons
                .iter()
                .any(|b| b.action == VisualAction::ShowLostPiece),
            "buttons: {:?}",
            note.buttons
        );
        assert!(note.arrows.iter().any(|a| a.color == ArrowColor::Red));
        assert!(note.retry_available);
    }

    #[test]
    fn a_missed_mate_names_the_move_that_forced_it() {
        let game = testkit::game_from_fen_san(
            "chesscom:miss",
            "6k1/5ppp/8/8/8/8/8/R6K w - - 0 1",
            &["Rc1"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Miss, 0.95, 0.55)
                .best("a1a8", &[])
                .mate(1)],
        );
        let mut notes = coach_notes(&game, &analysis);
        let note = notes.remove(0);
        let why = testkit::plain(&note.why);
        assert!(why.contains("Ra8"), "{why}");
        assert!(why.contains("mate"), "{why}");
        assert!(
            note.buttons
                .iter()
                .any(|b| b.action == VisualAction::ShowMate),
            "buttons: {:?}",
            note.buttons
        );
    }

    #[test]
    fn a_forced_move_says_there_was_no_choice() {
        let game = testkit::game_from_fen_san(
            "chesscom:forced",
            "4k3/8/8/8/8/8/4q3/4K3 w - - 0 1",
            &["Kxe2"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Forced, 0.4, 0.4)],
        );
        let mut notes = coach_notes(&game, &analysis);
        let note = notes.remove(0);
        let why = testkit::plain(&note.why);
        assert!(
            testkit::says(
                &why,
                &["forced|only|one legal move|no choice|nothing to choose"]
            ),
            "{why}"
        );
        assert!(!note.retry_available);
    }

    #[test]
    fn positive_notes_praise_and_never_punish() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        for note in coach_notes(&game, &analysis) {
            if !note.class.is_positive() {
                continue;
            }
            if note.class != MoveClass::Good {
                assert!(
                    note.better.is_empty(),
                    "ply {} ({:?}) has a better clause",
                    note.ply,
                    note.class
                );
            }
            let text = testkit::note_text(&note).to_lowercase();
            for word in ["hanging", "blunder", "lost", "punish", "mistake"] {
                assert!(!text.contains(word), "ply {} says {word}: {text}", note.ply);
            }
        }
    }

    #[test]
    fn retry_is_offered_only_for_errors_with_a_better_move() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        let notes = coach_notes(&game, &analysis);
        let blunder = notes.iter().find(|n| n.ply == 18).expect("blunder");
        assert!(blunder.retry_available);
        let brilliant = notes.iter().find(|n| n.ply == 19).expect("brilliant");
        assert!(!brilliant.retry_available);
    }

    #[test]
    fn a_fork_gets_a_show_fork_button_with_its_line() {
        let game =
            testkit::game_from_fen_san("test:fork", "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1", &["Nc7+"]);
        let analysis = testkit::analysis_for(&game, &[]);
        let note = &coach_notes(&game, &analysis)[0];
        let button = note
            .buttons
            .iter()
            .find(|b| b.action == VisualAction::ShowFork)
            .expect("show fork");
        assert_eq!(button.line, vec!["d5c7".to_string()]);
        assert!(button.from_before);
        assert!(
            button
                .arrows
                .iter()
                .all(|a| a.color == ArrowColor::Orange && a.from == "c7")
        );
        let why = testkit::plain(&note.why);
        assert!(
            ["knight on c7", "king on e8", "rook on a8"]
                .iter()
                .all(|name| why.contains(name)),
            "{why}"
        );
        assert!(!note.deeper.contains(&note.why));
        assert!(
            !note
                .deeper
                .iter()
                .any(|row| testkit::plain(row).contains("rook on a8"))
        );
    }

    #[test]
    fn a_pawn_can_fork_two_rooks_without_check() {
        let game = testkit::game_from_fen_san(
            "test:rook-fork",
            "7k/8/2r1r3/8/3P4/8/5PPP/5RK1 w - - 0 1",
            &["d5"],
        );
        let note = &coach_notes(&game, &testkit::analysis_for(&game, &[]))[0];
        let why = testkit::plain(&note.why);
        assert!(
            ["pawn on d5", "rook on c6", "rook on e6"]
                .iter()
                .all(|name| why.contains(name)),
            "{why}"
        );
        assert!(
            note.buttons
                .iter()
                .any(|b| b.action == VisualAction::ShowFork)
        );
    }

    #[test]
    fn refuted_and_poorly_graded_forks_get_no_copy_or_visuals() {
        for (fen, san, class, uci) in [
            // The bishop on e6 can take the would-be forking pawn.
            (
                "4k3/8/2n1b3/8/3P4/8/8/4K3 w - - 0 1",
                "d5",
                MoveClass::Best,
                "d4d5",
            ),
            (
                "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1",
                "Nc7+",
                MoveClass::Mistake,
                "d5c7",
            ),
            // Black's ...Nc2+ in the PV is not a fork by White's recommended move.
            (
                "4k3/8/8/8/8/1n6/7P/R3K3 w - - 0 1",
                "h3",
                MoveClass::Good,
                "h2h4",
            ),
        ] {
            let game = testkit::game_from_fen_san("test:no-fork", fen, &[san]);
            let pv: &[_] = if san == "h3" { &["h2h4", "b3c2"] } else { &[] };
            let analysis = testkit::analysis_for(
                &game,
                &[testkit::Script::new(1, class, 0.5, 0.5).best(uci, pv)],
            );
            let note = &coach_notes(&game, &analysis)[0];
            assert!(!testkit::note_text(note).contains("fork"));
            assert!(
                !note
                    .buttons
                    .iter()
                    .any(|b| b.action == VisualAction::ShowFork)
            );
            assert!(!note.arrows.iter().any(|a| a.color == ArrowColor::Orange));
        }
    }

    #[test]
    fn an_engine_alternative_can_have_its_own_fork() {
        let game = testkit::game_from_fen_san(
            "test:missed-fork",
            "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1",
            &["Kf1"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Mistake, 0.8, 0.5)
                .best("d5c7", &["d5c7", "e8f8"])],
        );
        let note = &coach_notes(&game, &analysis)[0];
        let better = testkit::plain(&note.better);
        assert!(
            ["knight on c7", "king on e8", "rook on a8"]
                .iter()
                .all(|name| better.contains(name)),
            "{better}"
        );
        let button = note
            .buttons
            .iter()
            .find(|b| b.action == VisualAction::ShowFork)
            .unwrap();
        assert_eq!(button.line, ["d5c7"]);
    }

    #[test]
    fn pin_explanations_name_the_piece_behind() {
        for (fen, san, expected) in [
            (
                "4k3/8/2n5/8/8/8/4B3/4K3 w - - 0 1",
                "Bb5",
                ["bishop on b5", "knight on c6", "king on e8"],
            ),
            (
                "3qk3/8/5n2/8/8/8/8/2B1K3 w - - 0 1",
                "Bg5",
                ["bishop on g5", "knight on f6", "queen on d8"],
            ),
            (
                "3rk3/8/5n2/8/8/8/8/2B1K3 w - - 0 1",
                "Bg5",
                ["bishop on g5", "knight on f6", "rook on d8"],
            ),
        ] {
            let game = testkit::game_from_fen_san("test:pin", fen, &[san]);
            let analysis = testkit::analysis_for(&game, &[]);
            let why = testkit::plain(&coach_notes(&game, &analysis)[0].why);
            assert!(expected.iter().all(|name| why.contains(name)), "{why}");
        }
    }

    #[test]
    fn the_clock_clause_appears_only_when_it_matters() {
        let game = testkit::opera_game();

        // Scramble: eight seconds left on a bad move.
        let script = testkit::Script::new(18, MoveClass::Blunder, 0.42, 0.16).clock(2_000, 8_000);
        let mut game = game.clone();
        testkit::apply_clocks(&mut game, std::slice::from_ref(&script));
        let analysis = testkit::analysis_for(&game, std::slice::from_ref(&script));
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|n| n.ply == 18)
            .expect("ply 18");
        let time = testkit::plain(&note.time);
        assert!(time.contains('8'), "{time}");

        // A long think on a routine best move.
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(33, MoveClass::Best, 1.0, 1.0).clock(40_000, 300_000)],
        );
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|n| n.ply == 33)
            .expect("ply 33");
        let time = testkit::plain(&note.time);
        assert!(time.contains("40"), "{time}");

        // Nothing notable: no clause at all.
        let analysis = testkit::opera_analysis(&game);
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|n| n.ply == 1)
            .expect("ply 1");
        assert!(note.time.is_empty());
    }

    /// Prints the whole review of a real miniature, so the copy can be read in the test output.
    #[test]
    fn opera_game_review_reads_like_coaching() {
        let game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);
        let mut printed = String::new();
        printed.push_str(&format!(
            "summary: {}\n",
            testkit::plain(&game_summary_line(&game, &analysis))
        ));
        for note in coach_notes(&game, &analysis) {
            printed.push_str(&format!(
                "ply {:>2} [{}]\n  headline: {}\n  why:     {}\n  better:  {}\n  time:    {}\n",
                note.ply,
                note.class.id(),
                testkit::plain(&note.headline),
                testkit::plain(&note.why),
                testkit::plain(&note.better),
                testkit::plain(&note.time)
            ));
            for row in &note.deeper {
                printed.push_str(&format!("  deeper:  {}\n", testkit::plain(row)));
            }
            if !note.buttons.is_empty() {
                printed.push_str(&format!(
                    "  buttons: {}\n",
                    note.buttons
                        .iter()
                        .map(|b| format!("{} [{:?}]", b.label, b.line))
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            }
        }
        println!("{printed}");
        assert!(printed.contains("ply  1 [best]"));
        assert!(printed.contains("ply 18 [blunder]"));
        assert!(printed.contains("ply 19 [brilliant]"));
    }

    #[test]
    fn coach_addressing_distinguishes_you_from_opponent_and_supports_colors_and_names() {
        let mut game = testkit::opera_game();
        let analysis = testkit::opera_analysis(&game);

        // User is White: ply 18 is Black's blunder; better clause must say "Your opponent's score", not "Your score".
        game.user_color = Some(openply_core::Color::White);
        let you_notes = coach_notes_with_addressing(&game, &analysis, CoachAddressing::You);
        let opp_blunder = you_notes.iter().find(|n| n.ply == 18).unwrap();
        let better_opp = testkit::plain(&opp_blunder.better);
        assert!(
            testkit::says(&better_opp, &["our opponent's score|for your opponent."]),
            "{better_opp}"
        );
        assert!(
            !testkit::says(&better_opp, &["Your score|your score|for you."]),
            "{better_opp}"
        );

        // User is Black: ply 18 is now the user's blunder -> "Your score would have been".
        game.user_color = Some(openply_core::Color::Black);
        let as_black = coach_notes_with_addressing(&game, &analysis, CoachAddressing::You);
        let my_blunder = as_black.iter().find(|n| n.ply == 18).unwrap();
        assert!(
            testkit::says(
                &testkit::plain(&my_blunder.better),
                &["Your score|your score|for you"]
            ),
            "{}",
            testkit::plain(&my_blunder.better)
        );

        // Neutral Colors mode never uses "you", "your", or "opponent".
        let color_notes = coach_notes_with_addressing(&game, &analysis, CoachAddressing::Colors);
        for note in &color_notes {
            let text = testkit::note_text(note).to_ascii_lowercase();
            for forbidden in ["you", "your", "yours", "opponent"] {
                assert!(
                    !text
                        .split(|c: char| !c.is_ascii_alphabetic())
                        .any(|w| w == forbidden),
                    "Colors mode leaked {forbidden} on ply {}: {text}",
                    note.ply
                );
            }
        }
        let color_blunder = color_notes.iter().find(|n| n.ply == 18).unwrap();
        assert!(
            testkit::says(
                &testkit::plain(&color_blunder.better),
                &["Black's score|for Black"]
            ),
            "{}",
            testkit::plain(&color_blunder.better)
        );

        // Usernames mode uses the players' names ("Morphy" and "Allies").
        let name_notes = coach_notes_with_addressing(&game, &analysis, CoachAddressing::Names);
        let name_blunder = name_notes.iter().find(|n| n.ply == 18).unwrap();
        assert!(
            testkit::says(
                &testkit::plain(&name_blunder.better),
                &["Allies's score|for Allies"]
            ),
            "{}",
            testkit::plain(&name_blunder.better)
        );

        // You mode with user_color == None falls back to neutral White / Black.
        game.user_color = None;
        let fallback_notes = coach_notes_with_addressing(&game, &analysis, CoachAddressing::You);
        assert_eq!(fallback_notes, color_notes);
    }
}
