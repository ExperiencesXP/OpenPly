//! Lichess's own server analysis, kept from the export and used as an analysis seed.
//!
//! `GET /api/games/user/{user}?evals=true` (and `/game/export/{id}?evals=true`) writes one
//! `[%eval …]` comment per move:
//!
//! ```text
//! 1. d4 { [%eval 0.15] [%clk 0:03:00] } 1... Nf6 { [%eval 0.15] [%clk 0:03:00] } …
//! … 63... Ka4 { [%eval #1] [%clk 0:00:05] } 64. Qc3 { [%eval #3] } 1-0
//! ```
//!
//! Verified on 2026-11-25 against the live API. Three conventions matter:
//!
//! * the comment is the eval of the position **after** the move it follows (a game where a blunder
//!   drops White from +0.36 to -6.43 shows -6.43 on the blunder itself);
//! * the value is from **White's** point of view, in pawns (`0.15` = +15 cp) or as `#N` / `#-N`;
//! * only games that Lichess itself analysed carry these comments, so their presence is the signal
//!   that there is something to keep.
//!
//! The seed they produce has a score per position but no best move or PV — the annotations carry
//! none — so an imported Lichess game gets whole-game grades immediately and the engine only has to
//! run the passes the annotation cannot satisfy (see [`SERVER_ANALYSIS_DEPTH`]).

use std::io::Cursor;
use std::ops::ControlFlow;

use openply_core::{Game, Line, Platform, PositionEval, Score};
use pgn_reader::{RawComment, Reader, SanPlus, Visitor};

/// Depth stamped on an imported server-analysis seed.
///
/// The PGN annotations carry no depth, so this is deliberately the harness's *standard* pass depth:
/// a seeded position skips the fast and standard passes, and the maximum pass still searches it
/// locally, so the stored final eval is always the local engine's.
pub const SERVER_ANALYSIS_DEPTH: u16 = 18;

/// One `[%eval …]` annotation, exactly as written (White's point of view).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EvalAnnotation {
    pub cp: Option<i32>,
    pub mate: Option<i32>,
}

impl EvalAnnotation {
    /// The annotation as a score from White's point of view.
    pub fn score(&self) -> Option<Score> {
        match (self.mate, self.cp) {
            (Some(mate), _) => Some(Score::Mate(mate)),
            (None, Some(cp)) => Some(Score::Cp(cp)),
            (None, None) => None,
        }
    }
}

/// One annotation per ply of the game's movetext, `None` where a move has none.
pub fn eval_annotations(pgn: &str) -> Vec<Option<EvalAnnotation>> {
    let start = movetext_start(pgn);
    let mut visitor = EvalVisitor::default();
    let mut reader = Reader::new(Cursor::new(&pgn.as_bytes()[start..]));
    // A movetext that does not read leaves whatever was collected: the seed is a bonus, never a
    // reason to fail the import.
    let _ = reader.read_game(&mut visitor);
    visitor.evals
}

/// The number of plies that carry a server-analysis eval.
pub fn server_analysis_plies(pgn: &str) -> usize {
    eval_annotations(pgn)
        .into_iter()
        .filter(|annotation| annotation.is_some())
        .count()
}

/// Seed evals for `game` from the analysis in its own PGN, one per annotated position.
///
/// Only a Lichess game is read: `[%eval …]` is also written by other tools (ChessBase, study
/// exports, any engine at any depth) and can be typed into a pasted PGN, and the seed is trusted as
/// a standard-depth search. Any other platform yields no seed.
pub fn server_evals(game: &Game, depth: u16) -> Vec<PositionEval> {
    if game.platform != Platform::Lichess {
        return Vec::new();
    }
    let annotations = eval_annotations(&game.pgn);
    let mut seeds = Vec::new();
    for (index, record) in game.moves.iter().enumerate() {
        let Some(Some(annotation)) = annotations.get(index) else {
            continue;
        };
        let Some(white_pov) = annotation.score() else {
            continue;
        };
        if record.fen_after.trim().is_empty() {
            continue;
        }
        let score = if white_to_move(&record.fen_after) == Some(false) {
            white_pov.negate()
        } else {
            white_pov
        };
        seeds.push(PositionEval {
            fen: record.fen_after.clone(),
            depth,
            lines: vec![Line {
                // Lichess's annotations name no best move; an empty first move is how the rest of
                // the app already reads "score only" (no arrow, no PV).
                uci: String::new(),
                score,
                pv: Vec::new(),
                depth,
                nodes: None,
            }],
            source: Some(openply_core::Backend::Cloud),
        });
    }
    seeds
}

/// Where the movetext starts: after the last header line.
fn movetext_start(pgn: &str) -> usize {
    let mut offset = 0;
    for line in pgn.split_inclusive('\n') {
        let body = line.trim_end_matches(['\n', '\r']);
        let trimmed = body.trim_start();
        if trimmed.is_empty() || trimmed.starts_with('[') {
            offset += line.len();
            continue;
        }
        return offset;
    }
    offset.min(pgn.len())
}

/// The side to move of a FEN (`None` when it is not even two fields long).
fn white_to_move(fen: &str) -> Option<bool> {
    match fen.split_whitespace().nth(1)? {
        "w" => Some(true),
        "b" => Some(false),
        _ => None,
    }
}

/// The value of `[%eval …]` inside a comment, e.g. `0.15` or `#-3`.
fn eval_value(comment: &str) -> Option<&str> {
    let lower = comment.to_ascii_lowercase();
    let needle = "[%eval";
    let start = lower.find(needle)? + needle.len();
    let rest = comment.get(start..)?.trim_start();
    let end = rest.find(']')?;
    let value = rest[..end].trim();
    (!value.is_empty()).then_some(value)
}

/// `0.15` (pawns, White's view) or `#-3` (mate in 3 for Black) as an [`EvalAnnotation`].
fn parse_annotation(value: &str) -> Option<EvalAnnotation> {
    let value = value.trim();
    if let Some(mate) = value.strip_prefix('#') {
        let mate: i32 = mate.trim().parse().ok()?;
        return Some(EvalAnnotation {
            cp: None,
            mate: Some(mate),
        });
    }
    let pawns: f64 = value.parse().ok()?;
    if !pawns.is_finite() {
        return None;
    }
    // Lichess writes pawns with two decimals, so this loses at most half a centipawn.
    let cp = (pawns * 100.0).round();
    if !(-100_000.0..=100_000.0).contains(&cp) {
        return None;
    }
    Some(EvalAnnotation {
        cp: Some(cp as i32),
        mate: None,
    })
}

#[derive(Default)]
struct EvalVisitor {
    evals: Vec<Option<EvalAnnotation>>,
    pending: Vec<String>,
}

impl EvalVisitor {
    /// Attach the comments seen since the last move to that move.
    fn flush(&mut self) {
        let comments = std::mem::take(&mut self.pending);
        let Some(slot) = self.evals.last_mut() else {
            return;
        };
        for comment in comments {
            if let Some(annotation) = eval_value(&comment).and_then(parse_annotation) {
                *slot = Some(annotation);
                return;
            }
        }
    }
}

impl Visitor for EvalVisitor {
    type Tags = ();
    type Movetext = ();
    type Output = ();

    fn begin_tags(&mut self) -> ControlFlow<Self::Output, Self::Tags> {
        ControlFlow::Continue(())
    }

    fn begin_movetext(&mut self, _tags: Self::Tags) -> ControlFlow<Self::Output, Self::Movetext> {
        ControlFlow::Continue(())
    }

    fn san(&mut self, _movetext: &mut Self::Movetext, _san: SanPlus) -> ControlFlow<Self::Output> {
        self.flush();
        self.evals.push(None);
        ControlFlow::Continue(())
    }

    fn comment(
        &mut self,
        _movetext: &mut Self::Movetext,
        comment: RawComment<'_>,
    ) -> ControlFlow<Self::Output> {
        self.pending
            .push(String::from_utf8_lossy(comment.as_bytes()).into_owned());
        ControlFlow::Continue(())
    }

    fn end_game(&mut self, _movetext: Self::Movetext) {
        self.flush();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openply_core::START_FEN;

    /// The tail of a real export (`DrNykterstein`, lichess.org/HqjDTU4A), mate distances included.
    const REAL_MOVETEXT: &str = "1. d4 { [%eval 0.15] [%clk 0:03:00] } 1... Nf6 { [%eval 0.15] [%clk 0:03:00] } \
2. c4 { [%eval 0.16] [%clk 0:02:58] } 2... b6 { [%eval 0.41] [%clk 0:02:59] } 1-0";

    #[test]
    fn the_annotation_is_read_from_the_comment_directives() {
        assert_eq!(eval_value("[%eval 0.15] [%clk 0:03:00]"), Some("0.15"));
        assert_eq!(eval_value(" [%eval  -0.9 ] "), Some("-0.9"));
        assert_eq!(
            eval_value("[%eval]"),
            None,
            "an empty directive is not a score"
        );
        assert_eq!(eval_value("[%eval #-3]"), Some("#-3"));
        assert_eq!(eval_value("[%clk 0:03:00]"), None);
    }

    #[test]
    fn pawns_and_mates_are_converted() {
        assert_eq!(
            parse_annotation("0.15"),
            Some(EvalAnnotation {
                cp: Some(15),
                mate: None
            })
        );
        assert_eq!(
            parse_annotation("-1.11"),
            Some(EvalAnnotation {
                cp: Some(-111),
                mate: None
            })
        );
        assert_eq!(
            parse_annotation("4.0"),
            Some(EvalAnnotation {
                cp: Some(400),
                mate: None
            })
        );
        assert_eq!(
            parse_annotation("#12"),
            Some(EvalAnnotation {
                cp: None,
                mate: Some(12)
            })
        );
        assert_eq!(
            parse_annotation("#-3"),
            Some(EvalAnnotation {
                cp: None,
                mate: Some(-3)
            })
        );
        assert_eq!(parse_annotation("\u{2212}0.3"), None, "not a number");
        assert_eq!(parse_annotation("inf"), None);
    }

    #[test]
    fn every_ply_gets_its_slot_in_order() {
        let annotations = eval_annotations(REAL_MOVETEXT);
        assert_eq!(annotations.len(), 4);
        assert_eq!(annotations[0].unwrap().cp, Some(15));
        assert_eq!(annotations[1].unwrap().cp, Some(15));
        assert_eq!(annotations[2].unwrap().cp, Some(16));
        assert_eq!(annotations[3].unwrap().cp, Some(41));
    }

    #[test]
    fn a_movetext_without_evals_yields_nothing() {
        let annotations = eval_annotations("1. e4 e5 2. Nf3 1-0");
        assert_eq!(annotations.len(), 3, "the plies are still counted");
        assert!(annotations.iter().all(Option::is_none));
        assert_eq!(server_analysis_plies("1. e4 e5 2. Nf3 1-0"), 0);
    }

    #[test]
    fn a_move_without_an_annotation_keeps_its_empty_slot() {
        let movetext = "1. e4 { [%eval 0.24] } 1... e5 2. Nf3 { [%eval 0.21] } *";
        let annotations = eval_annotations(movetext);
        assert_eq!(annotations.len(), 3);
        assert!(annotations[0].is_some());
        assert!(annotations[1].is_none(), "1...e5 has no comment");
        assert!(annotations[2].is_some());
    }

    #[test]
    fn the_movetext_starts_after_the_headers() {
        let pgn = "[Event \"x\"]\n[White \"a\"]\n\n1. e4 *\n";
        assert_eq!(pgn[movetext_start(pgn)..].trim(), "1. e4 *");
        assert_eq!(movetext_start("1. e4 *"), 0);
    }

    fn game_with_pgn(pgn: &str) -> Game {
        let parsed = crate::pgn::parse_pgn(pgn, Some(openply_core::Platform::Lichess), 0);
        assert_eq!(parsed.len(), 1);
        parsed.into_iter().next().unwrap().expect("the PGN parses")
    }

    #[test]
    fn the_seed_is_one_eval_per_annotated_position_from_the_movers_view() {
        let pgn = "[Event \"t\"]\n[Site \"https://lichess.org/abcd1234\"]\n[White \"a\"]\n[Black \"b\"]\n[Result \"1-0\"]\n\n1. e4 { [%eval 0.24] } 1... e5 { [%eval 0.22] } 2. Nf3 { [%eval #3] } 1-0\n";
        let game = game_with_pgn(pgn);
        assert_eq!(game.moves.len(), 3);
        let seeds = server_evals(&game, SERVER_ANALYSIS_DEPTH);
        assert_eq!(seeds.len(), 3);
        // After 1.e4 it is Black to move: White's +0.24 is Black's -24.
        assert_eq!(seeds[0].fen, game.moves[0].fen_after);
        assert_eq!(seeds[0].best().unwrap().score, Score::Cp(-24));
        // After 1...e5 White is to move: the score is already White's.
        assert_eq!(seeds[1].best().unwrap().score, Score::Cp(22));
        // After 2.Nf3 Black is to move and White mates in 3.
        assert_eq!(seeds[2].best().unwrap().score, Score::Mate(-3));
        assert_eq!(seeds[2].depth, SERVER_ANALYSIS_DEPTH);
        assert!(seeds[2].best().unwrap().pv.is_empty());
        assert!(seeds[2].best().unwrap().uci.is_empty());
    }

    #[test]
    fn the_start_position_is_not_annotated_and_is_not_seeded() {
        let pgn = "[Event \"t\"]\n[White \"a\"]\n[Black \"b\"]\n[Result \"*\"]\n\n1. e4 { [%eval 0.24] } *\n";
        let game = game_with_pgn(pgn);
        assert_ne!(game.initial_fen, game.moves[0].fen_after);
        let seeds = server_evals(&game, SERVER_ANALYSIS_DEPTH);
        assert_eq!(seeds.len(), 1);
        assert!(!seeds.iter().any(|seed| seed.fen == START_FEN));
    }

    #[test]
    fn evals_in_a_game_from_another_platform_are_not_trusted() {
        let pgn = "[Event \"t\"]\n[White \"a\"]\n[Black \"b\"]\n[Result \"*\"]\n\n1. e4 { [%eval 9.99] } *\n";
        for platform in [
            openply_core::Platform::Unknown,
            openply_core::Platform::ChessCom,
            openply_core::Platform::Otb,
        ] {
            let parsed = crate::pgn::parse_pgn(pgn, Some(platform), 0);
            let game = parsed.into_iter().next().unwrap().expect("the PGN parses");
            assert!(server_evals(&game, SERVER_ANALYSIS_DEPTH).is_empty());
        }
    }

    #[test]
    fn an_extreme_mate_annotation_does_not_overflow() {
        let pgn = "[Event \"t\"]\n[White \"a\"]\n[Black \"b\"]\n[Result \"*\"]\n\n1. e4 { [%eval #-2147483648] } *\n";
        let game = game_with_pgn(pgn);
        let seeds = server_evals(&game, SERVER_ANALYSIS_DEPTH);
        assert_eq!(seeds[0].best().unwrap().score, Score::Mate(i32::MAX));
    }

    #[test]
    fn a_game_without_annotations_seeds_nothing() {
        let pgn = "[Event \"t\"]\n[White \"a\"]\n[Black \"b\"]\n[Result \"*\"]\n\n1. e4 e5 *\n";
        let game = game_with_pgn(pgn);
        assert!(server_evals(&game, SERVER_ANALYSIS_DEPTH).is_empty());
    }
}
