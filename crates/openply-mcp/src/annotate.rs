//! From a game and its analysis to the answer an agent reads: the PGN exactly as the app exports
//! it, and the same facts as data.

use openply_coach::{CoachVoice, coach_notes_with_voice, game_summary_line_with_voice};
use openply_core::{AccuracyMethod, Color, Game, GameAnalysis, MoveClass, Player, SideAccuracy};
use openply_import::annotate::{
    ExportPgnOptions, coach_note_text, render_annotated_pgn, spans_text, white_eval_text,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess};

/// Which moves get their details and comments in the answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Moves {
    #[default]
    All,
    /// Brilliant and great moves, mistakes, misses and blunders: the app's "key moves".
    Key,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AnnotatedGame {
    pub white: PlayerFacts,
    pub black: PlayerFacts,
    /// 1-0, 0-1 or 1/2-1/2.
    pub result: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub opening: Option<String>,
    pub analysis: AnalysisFacts,
    /// The coach's summary of the game.
    pub summary: String,
    /// The moves in order; with moves "key" only the key moves.
    pub moves: Vec<MoveFacts>,
    /// The annotated PGN: grades as ?!, ?, ??, ! and !!, evaluations as [%eval], coach comments.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pgn: Option<String>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct PlayerFacts {
    pub name: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rating: Option<u16>,
    /// 0 to 100.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accuracy: Option<f64>,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct AnalysisFacts {
    pub engine: String,
    /// Search depth every position reached.
    pub depth: u16,
    /// "lichess" or "chess_com_style".
    pub accuracy_method: String,
}

#[derive(Debug, Serialize, JsonSchema)]
pub struct MoveFacts {
    /// Move number and SAN, such as "12. Nf3" or "12... Nf6".
    #[serde(rename = "move")]
    pub played: String,
    pub grade: String,
    /// After the move, in pawns from White's side; "#3" is mate in three for White, "#-3" for
    /// Black.
    pub eval: String,
    /// The engine's move in SAN, when it is not the one played.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub best: Option<String>,
    /// What the coach says about the move.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub comment: String,
}

pub fn annotate(
    game: &Game,
    analysis: &GameAnalysis,
    voice: CoachVoice,
    moves: Moves,
    include_pgn: bool,
) -> AnnotatedGame {
    let notes = coach_notes_with_voice(game, analysis, voice);
    let pgn = include_pgn.then(|| {
        let selected = MoveClass::ALL.into_iter().filter(|class| class.is_key());
        let options = ExportPgnOptions {
            game_id: game.id.as_str().to_string(),
            include_grades: true,
            selected_classes: match moves {
                Moves::All => Vec::new(),
                Moves::Key => selected.map(|class| class.id().to_string()).collect(),
            },
            include_evals: true,
            include_clocks: true,
            include_coach_notes: true,
            variations: Vec::new(),
            notes: Vec::new(),
        };
        render_annotated_pgn(game, Some(analysis), Some(&notes), &options).pgn
    });

    let mut before: Option<Chess> = position(&game.initial_fen);
    let mut facts = Vec::new();
    for ((record, ply), note) in game.moves.iter().zip(&analysis.plies).zip(&notes) {
        let start = std::mem::replace(&mut before, position(&record.fen_after));
        if moves == Moves::Key && !ply.class.is_key() {
            continue;
        }
        let number = start
            .as_ref()
            .map_or(1, |p| shakmaty::Position::fullmoves(p).get());
        let dots = if ply.color == Color::White {
            "."
        } else {
            "..."
        };
        facts.push(MoveFacts {
            played: format!("{number}{dots} {}", record.san),
            grade: ply.class.id().to_string(),
            eval: white_eval_text(ply),
            best: ply
                .best_uci
                .as_deref()
                .filter(|best| *best != record.uci)
                .and_then(|best| san(start?, best)),
            comment: coach_note_text(note),
        });
    }

    let accuracy = &analysis.accuracy;
    AnnotatedGame {
        white: player(&game.white, &accuracy.white),
        black: player(&game.black, &accuracy.black),
        result: game.result.as_pgn().to_string(),
        opening: game.opening.as_ref().map(opening_text),
        analysis: AnalysisFacts {
            engine: format!("{} {}", analysis.profile.id, analysis.profile.version),
            depth: analysis.depth,
            accuracy_method: match accuracy.method {
                AccuracyMethod::Lichess => "lichess",
                AccuracyMethod::ChessComStyle => "chess_com_style",
            }
            .to_string(),
        },
        summary: spans_text(&game_summary_line_with_voice(game, analysis, voice)),
        moves: facts,
        pgn,
    }
}

pub fn opening_text(opening: &openply_core::Opening) -> String {
    match &opening.eco {
        Some(eco) => format!("{eco} {}", opening.name),
        None => opening.name.clone(),
    }
}

fn player(player: &Player, accuracy: &SideAccuracy) -> PlayerFacts {
    PlayerFacts {
        name: player.name.clone(),
        rating: player.rating,
        accuracy: accuracy.overall.map(|value| (value * 10.0).round() / 10.0),
    }
}

fn position(fen: &str) -> Option<Chess> {
    fen.parse::<Fen>()
        .ok()?
        .into_position(CastlingMode::Standard)
        .ok()
}

fn san(position: Chess, uci: &str) -> Option<String> {
    let played = uci.parse::<UciMove>().ok()?.to_move(&position).ok()?;
    Some(SanPlus::from_move(position, played).to_string())
}
