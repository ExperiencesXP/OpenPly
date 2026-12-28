//! The review bundle: everything the UI loads for one game in a single round trip, in exactly the
//! shape `apps/openply/ui/src/data/types.ts` declares (`ReviewBundle`).
//!
//! `game`, `analysis` and `coach` are the crates' own serde types passed through untouched. This
//! module adds the two things the UI needs that no crate stores: the one-sentence summary (coach
//! crate) and `positions`, the per-ply positions and engine alternatives the retry drill draws.

use openply_analysis::book::OpeningBook;
use openply_coach::{
    CoachNote, CoachReply, CoachVoice, Span, coach_notes_with_evals, game_summary_line_with_voice,
    game_talk_with_voice,
};
use openply_core::{Game, GameAnalysis, GameEvals, Opening, PositionEval, Score};
use openply_practice::repertoire::RepertoireDeviation;
use openply_principles::GamePrinciples;
use serde::Serialize;
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, Position};

use crate::error::AppError;

/// How many engine alternatives per position the UI can use (the retry drill compares them).
pub const MAX_ALTERNATIVES: usize = 3;

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ReviewBundle {
    pub game: Game,
    /// Filled from the current practice store when the desktop review is opened.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub repertoire_deviation: Option<RepertoireDeviation>,
    pub analysis: GameAnalysis,
    pub coach: Vec<CoachNote>,
    /// `summaryLine` is the one camelCase key the UI type declares.
    #[serde(rename = "summaryLine")]
    pub summary_line: Vec<Span>,
    /// Questions about the whole game with their answers, for the summary.
    #[serde(default)]
    pub talk: Vec<CoachReply>,
    pub positions: Vec<PlyPosition>,
    /// Opening at the initial position and after every ply, for the review's step-through header.
    pub openings: Vec<Option<Opening>>,
    /// The eight principles for both sides, with the exact plies that broke them.
    pub principles: GamePrinciples,
}

/// One position of the game, from the mover's side: the FEN before and after the move, and the
/// engine's best lines in the position before it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PlyPosition {
    pub ply: u16,
    pub fen_before: String,
    pub fen_after: String,
    pub lines: Vec<PositionLine>,
    /// The evaluation's real stored depth, not the configured pass depth; 0 when unavailable.
    pub depth: u16,
    /// Where this position's evaluation came from; absent for legacy/local evals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<openply_core::Backend>,
    pub legal_moves: u32,
    /// Two or more pawn units offered by the played move. The UI also checks
    /// the appropriate branch's Brilliant grade for smaller exchanges.
    pub sacrifice: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PositionLine {
    /// First move of the line, UCI.
    pub uci: String,
    /// Score from the side to move in `fen_before`.
    pub score: Score,
    /// The line as SAN, best first.
    pub pv_san: Vec<String>,
    /// The line as UCI, best first.
    pub pv: Vec<String>,
}

/// Build the bundle from the stored pieces. `evals` is optional: a game analysed earlier may have
/// lost its raw evals, and then the alternatives come from the analysis' own best line instead.
/// A game whose moves cannot be replayed is an error, not a review with empty boards.
pub fn build_bundle(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
) -> Result<ReviewBundle, AppError> {
    build_bundle_with_voice(game, analysis, evals, CoachVoice::default())
}

/// Build the bundle with the chosen coach speaking in the notes and the summary.
pub fn build_bundle_with_voice(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
    voice: CoachVoice,
) -> Result<ReviewBundle, AppError> {
    Ok(ReviewBundle {
        game: game.clone(),
        repertoire_deviation: None,
        analysis: analysis.clone(),
        coach: coach_notes_with_evals(game, analysis, evals, voice),
        summary_line: game_summary_line_with_voice(game, analysis, voice),
        talk: game_talk_with_voice(game, analysis, voice),
        positions: build_positions(game, analysis, evals)?,
        openings: opening_history(game),
        principles: openply_principles::evaluate(game, analysis),
    })
}

/// Opening at the start and after each ply, including unnamed positions in known lines.
/// Outside the book the UI keeps the last opening visible.
pub fn opening_history(game: &Game) -> Vec<Option<Opening>> {
    let book = OpeningBook::bundled();
    let mut openings = Vec::with_capacity(game.moves.len() + 1);
    openings.push(book.at(&game.initial_fen));
    openings.extend(game.moves.iter().map(|mv| book.at(&mv.fen_after)));
    openings
}

/// Per-ply positions, one per move of `game`, in ply order.
pub fn build_positions(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
) -> Result<Vec<PlyPosition>, AppError> {
    let fens = openply_engine::analyze::game_positions(game)?;
    let positions: &[PositionEval] = evals
        .map(|stored| stored.positions.as_slice())
        .filter(|stored| !stored.is_empty())
        .unwrap_or(&[]);

    Ok(game
        .moves
        .iter()
        .enumerate()
        .map(|(index, record)| {
            let ply = record.ply.max(index as u16 + 1);
            // One position before every move, plus the final one.
            let fen_before = fens[index].clone();
            let fen_after = if record.fen_after.trim().is_empty() {
                fens[index + 1].clone()
            } else {
                record.fen_after.clone()
            };
            let candidate_sacrifice = analysis
                .plies
                .iter()
                .find(|candidate| candidate.ply == ply)
                .is_some_and(|candidate| candidate.sacrificed_material >= 2);
            let lines = match positions.get(index) {
                Some(position) if !position.lines.is_empty() => position
                    .lines
                    .iter()
                    .take(MAX_ALTERNATIVES)
                    .map(|line| PositionLine {
                        uci: line.uci.clone(),
                        score: line.score,
                        pv_san: san_line(&fen_before, &line.pv),
                        pv: line.pv.clone(),
                    })
                    .collect(),
                _ => analysis
                    .plies
                    .iter()
                    .find(|candidate| candidate.ply == ply)
                    .filter(|candidate| candidate.best_uci.is_some())
                    .map(|candidate| {
                        let best = candidate.best_uci.clone().unwrap_or_default();
                        let pv = if candidate.best_pv.is_empty() {
                            vec![best.clone()]
                        } else {
                            candidate.best_pv.clone()
                        };
                        vec![PositionLine {
                            uci: best,
                            score: candidate.score_before,
                            pv_san: san_line(&fen_before, &pv),
                            pv,
                        }]
                    })
                    .unwrap_or_default(),
            };
            PlyPosition {
                ply,
                legal_moves: legal_move_count(&fen_before),
                fen_before,
                fen_after,
                lines,
                depth: positions.get(index).map_or(0, |position| position.depth),
                source: positions.get(index).and_then(|position| position.source),
                sacrifice: candidate_sacrifice,
            }
        })
        .collect())
}

/// The UCI line as SAN from `fen`. Stops at the first move the position cannot play.
pub fn san_line(fen: &str, line: &[String]) -> Vec<String> {
    let Some(mut position) = position_from_fen(fen) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(line.len());
    for uci in line {
        let Some((san, next)) = play(&position, uci) else {
            break;
        };
        out.push(san);
        position = next;
    }
    out
}

/// Number of legal moves in `fen`, or 0 when the FEN cannot be read.
pub fn legal_move_count(fen: &str) -> u32 {
    position_from_fen(fen)
        .map(|position| u32::try_from(position.legal_moves().len()).unwrap_or(u32::MAX))
        .unwrap_or(0)
}

fn position_from_fen(fen: &str) -> Option<Chess> {
    let parsed = Fen::from_ascii(fen.trim().as_bytes()).ok()?;
    parsed.into_position(CastlingMode::Standard).ok()
}

fn play(position: &Chess, uci: &str) -> Option<(String, Chess)> {
    let parsed = UciMove::from_ascii(uci.as_bytes()).ok()?;
    let mv = parsed.to_move(position).ok()?;
    let san = SanPlus::from_move(position.clone(), mv).to_string();
    let next = position.clone().play(mv).ok()?;
    Some((san, next))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;

    #[test]
    fn the_bundle_has_exactly_the_keys_the_ui_type_declares() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        let json = serde_json::to_value(&bundle).unwrap();
        let mut keys: Vec<&String> = json.as_object().unwrap().keys().collect();
        keys.sort();
        // apps/openply/ui/src/data/types.ts, interface ReviewBundle
        assert_eq!(
            keys,
            vec![
                "analysis",
                "coach",
                "game",
                "openings",
                "positions",
                "principles",
                "summaryLine",
                "talk"
            ]
        );

        let position = &json["positions"][0];
        let mut position_keys: Vec<&String> = position.as_object().unwrap().keys().collect();
        position_keys.sort();
        // types.ts, interface PlyPosition
        assert_eq!(
            position_keys,
            vec![
                "depth",
                "fen_after",
                "fen_before",
                "legal_moves",
                "lines",
                "ply",
                "sacrifice"
            ]
        );
        let line = &position["lines"][0];
        let mut line_keys: Vec<&String> = line.as_object().unwrap().keys().collect();
        line_keys.sort();
        assert_eq!(line_keys, vec!["pv", "pv_san", "score", "uci"]);
    }

    /// The talk travels with every review, so it has to stay a small part of it.
    #[test]
    fn the_conversations_take_less_than_a_third_of_the_bundle() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let mut bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        let whole = serde_json::to_string(&bundle).unwrap().len();
        bundle.talk.clear();
        for note in &mut bundle.coach {
            note.replies.clear();
        }
        let without = serde_json::to_string(&bundle).unwrap().len();
        assert!(whole * 2 < without * 3, "{whole} bytes against {without}");
    }

    #[test]
    fn the_bundle_principles_have_the_shape_the_ui_type_declares() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        let json = serde_json::to_value(&bundle).unwrap();
        let principles = &json["principles"];
        let mut keys: Vec<&String> = principles.as_object().unwrap().keys().collect();
        keys.sort();
        // types.ts, interface GamePrinciples
        assert_eq!(keys, vec!["black", "rules_version", "white"]);
        let rows = principles["white"].as_array().unwrap();
        let ids: Vec<&str> = rows.iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(
            ids,
            vec![
                "develop",
                "centre",
                "castle",
                "activity",
                "king_safety",
                "trades",
                "rooks",
                "pawns"
            ]
        );
        let mut row_keys: Vec<&String> = rows[0].as_object().unwrap().keys().collect();
        row_keys.sort();
        // types.ts, interface PrincipleResult
        assert_eq!(
            row_keys,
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
        assert_eq!(
            bundle.principles,
            openply_principles::evaluate(&game, &analysis)
        );
    }

    #[test]
    fn a_violation_has_the_keys_the_ui_type_declares() {
        use openply_core::{Color, MoveClass};
        let (game, evals) = testing::analysed_fixture();
        let mut analysis = testing::grade(&game, &evals);
        // Fool's mate: 2.g4 is a flank move that lets Black keep the centre, and a blunder.
        let blunder = &mut analysis.plies[2];
        blunder.class = MoveClass::Blunder;
        blunder.ep_loss = 0.5;
        blunder.phase = openply_core::Phase::Opening;
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        let json = serde_json::to_value(&bundle).unwrap();
        let violations: Vec<&serde_json::Value> = json["principles"]["white"]
            .as_array()
            .unwrap()
            .iter()
            .flat_map(|r| r["violations"].as_array().unwrap().iter())
            .collect();
        {
            let v = violations
                .first()
                .expect("2.g4 breaks the centre principle");
            let mut keys: Vec<&String> = v.as_object().unwrap().keys().collect();
            keys.sort();
            // types.ts, interface PrincipleViolation
            assert_eq!(
                keys,
                vec![
                    "advice",
                    "color",
                    "ep_loss",
                    "explanation",
                    "ply",
                    "principle",
                    "san",
                    "severity",
                    "title"
                ]
            );
            assert_eq!(v["color"], serde_json::to_value(Color::White).unwrap());
        }
    }

    #[test]
    fn the_game_and_analysis_pass_through_unchanged() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        assert_eq!(bundle.game, game);
        assert_eq!(bundle.analysis, analysis);
        assert_eq!(
            serde_json::to_value(&bundle.game).unwrap(),
            serde_json::to_value(&game).unwrap()
        );
    }

    #[test]
    fn the_bundle_names_each_position_from_the_opening_book() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        assert_eq!(bundle.openings.len(), game.moves.len() + 1);
        assert_eq!(bundle.openings[0], None);
        let first = bundle.openings[1].as_ref().expect("1.f3 is Barnes Opening");
        assert_eq!(first.eco.as_deref(), Some("A00"));
        assert_eq!(first.name, "Barnes Opening");
        assert_eq!(first.family, "Barnes Opening");
        assert_eq!(first.book_plies, Some(1));
        // 1...e5 is unnamed but lies on book lines (e.g. Hammerschlag, 1.f3 e5 2.Kf2), so it keeps
        // its named ancestor. 2.g4 is only on the Fool's Mate line, which the book skips because
        // it ends the game, so the last two positions are out of book.
        assert_eq!(bundle.openings[2].as_ref(), Some(first));
        assert!(bundle.openings[3..].iter().all(Option::is_none));
    }

    #[test]
    fn one_position_per_ply_with_the_position_before_and_after() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        assert_eq!(bundle.positions.len(), game.moves.len());
        for (position, record) in bundle.positions.iter().zip(game.moves.iter()) {
            assert_eq!(position.ply, record.ply);
            assert!(!position.fen_before.is_empty());
            assert!(!position.fen_after.is_empty());
            assert_eq!(position.fen_after, record.fen_after);
        }
        // The first position's `fen_before` is the starting position.
        assert!(
            bundle.positions[0]
                .fen_before
                .starts_with("rnbqkbnr/pppppppp")
        );
        // Each I/O is the previous FEN after: the walk is continuous.
        for pair in bundle.positions.windows(2) {
            assert_eq!(pair[0].fen_after, pair[1].fen_before);
        }
    }

    #[test]
    fn positions_carry_engine_alternatives_with_san() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        let first = &bundle.positions[0];
        assert!(!first.lines.is_empty());
        assert!(first.lines.len() <= MAX_ALTERNATIVES);
        let line = &first.lines[0];
        assert!(!line.uci.is_empty());
        assert_eq!(line.pv.first(), Some(&line.uci));
        assert_eq!(line.pv_san.len(), line.pv.len(), "every UCI has a SAN");
        assert!(
            first.legal_moves >= 20,
            "20 legal moves in the start position"
        );
    }

    #[test]
    fn positions_carry_the_source_of_their_eval() {
        let (game, mut evals) = testing::analysed_fixture();
        evals.positions[0].source = Some(openply_core::Backend::Lichess);
        evals.positions[0].depth = 60;
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        assert_eq!(
            bundle.positions[0].source,
            Some(openply_core::Backend::Lichess)
        );
        assert_eq!(bundle.positions[0].depth, 60);
        assert_eq!(bundle.positions[1].source, None);
    }

    #[test]
    fn without_evals_the_best_line_falls_back_to_the_analysis() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, None).unwrap();
        let with_evals = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        assert_eq!(bundle.positions.len(), with_evals.positions.len());
        assert!(
            !bundle.positions[0].lines.is_empty(),
            "the best line survives"
        );
        assert_eq!(
            bundle.positions[0].lines.len(),
            1,
            "only the analysis' own line"
        );
        assert_eq!(
            bundle.positions[0].lines[0].uci,
            analysis.plies[0].best_uci.clone().unwrap()
        );
    }

    #[test]
    fn a_game_that_cannot_be_replayed_is_an_error_not_empty_boards() {
        let (mut game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        game.moves[1].uci = "e7e2".into();
        assert!(matches!(
            build_bundle(&game, &analysis, Some(&evals)),
            Err(AppError::Engine(_))
        ));
    }

    #[test]
    fn the_summary_line_is_a_span_list() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        assert!(!bundle.summary_line.is_empty());
        let json = serde_json::to_value(&bundle.summary_line).unwrap();
        assert!(json.is_array());
        assert!(json[0].get("kind").is_some(), "spans are tagged");
    }

    #[test]
    fn coach_notes_cover_every_ply() {
        let (game, evals) = testing::analysed_fixture();
        let analysis = testing::grade(&game, &evals);
        let bundle = build_bundle(&game, &analysis, Some(&evals)).unwrap();
        assert_eq!(bundle.coach.len(), game.moves.len());
        for (note, record) in bundle.coach.iter().zip(game.moves.iter()) {
            assert_eq!(note.ply, record.ply);
        }
    }

    #[test]
    fn san_line_stops_at_an_illegal_move() {
        let line = san_line(
            openply_core::START_FEN,
            &["e2e4".to_string(), "e7e5".to_string(), "zzzz".to_string()],
        );
        assert_eq!(line, vec!["e4".to_string(), "e5".to_string()]);
        assert!(san_line("not a fen", &["e2e4".to_string()]).is_empty());
        assert_eq!(legal_move_count("not a fen"), 0);
    }

    #[test]
    fn a_mate_line_is_rendered_with_the_hash() {
        // Fool's mate is on the board after 1.f3 e5 2.g4; Qd8h4 is mate.
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2";
        assert_eq!(
            san_line(fen, &["d8h4".to_string()]),
            vec!["Qh4#".to_string()]
        );
    }
}
