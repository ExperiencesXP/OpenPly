use openply_analysis::sacrifice::{self, Idea};
use openply_coach::motifs;
use openply_core::{Color, Game, GameAnalysis, GameEvals, MoveClass, START_FEN, Score};
use shakmaty::Position;
use shakmaty::uci::UciMove;

use crate::csv::{play, position};
use crate::model::{Puzzle, PuzzleConvention, PuzzleOrigin, PuzzleSource, PuzzleTimeControl};

const CLEAR_WIN_CP: i32 = 250;
const ALTERNATIVE_TOLERANCE_CP: i32 = 50;
const MAX_PV_PLIES: usize = 9;

/// Build puzzles from the analysis already stored for a game. No engine or network is used.
///
/// The solution is the legal prefix of the stored best PV, ending after a solver move and always
/// stopping at mate. Opponent moves are the engine's own replies from that PV. Multi-PV alternatives
/// at the root are accepted only when they preserve the win within 50cp (or deliver the same mate).
pub fn generate_from_analysis(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
    include_opponent: bool,
) -> Vec<Puzzle> {
    let mut puzzles = Vec::new();
    for ply in &analysis.plies {
        if !matches!(
            ply.class,
            MoveClass::Mistake | MoveClass::Blunder | MoveClass::Miss
        ) || !clear_win(ply.score_before)
            || ply.best_pv.is_empty()
            || !selected_side(game, ply.color, include_opponent)
        {
            continue;
        }
        let Some(fen) = fen_before(game, ply.ply) else {
            continue;
        };
        let Ok(mut board) = position(&fen) else {
            continue;
        };
        let mut line = Vec::new();
        let mut legal = true;
        for uci in ply.best_pv.iter().take(MAX_PV_PLIES) {
            match play(&board, uci) {
                Ok(after) => {
                    board = after;
                    line.push(uci.clone());
                }
                Err(_) => {
                    legal = false;
                    break;
                }
            }
            if board.is_checkmate() {
                break;
            }
        }
        if !legal || line.is_empty() {
            continue;
        }
        // A puzzle finishes on the solver's move, not after a trailing engine reply.
        if line.len() % 2 == 0 {
            line.pop();
        }
        if line.is_empty() {
            continue;
        }
        let best_uci = line[0].clone();
        let accepted_moves = evals
            .and_then(|stored| stored.positions.get(usize::from(ply.ply.saturating_sub(1))))
            .map(|evaluation| {
                evaluation
                    .lines
                    .iter()
                    .filter(|candidate| {
                        candidate.uci != best_uci
                            && equivalent_win(ply.score_before, candidate.score)
                            && play(
                                &position(&fen).unwrap_or_else(|_| board.clone()),
                                &candidate.uci,
                            )
                            .is_ok()
                    })
                    .map(|candidate| candidate.uci.clone())
                    .collect()
            })
            .unwrap_or_default();
        let themes = themes(game, analysis, ply, &fen, &line);
        let (rating, opponent) = match ply.color {
            Color::White => (game.white.rating, game.black.name.clone()),
            Color::Black => (game.black.rating, game.white.name.clone()),
        };
        puzzles.push(Puzzle {
            id: format!("game:{}:{}", game.id.as_str(), ply.ply),
            fen,
            moves: line,
            convention: PuzzleConvention::SolverFirst,
            rating: i32::from(rating.unwrap_or(1500)),
            rating_deviation: 200,
            popularity: 0,
            plays: 0,
            themes,
            game_url: game.url.clone(),
            opening_tags: game
                .opening
                .as_ref()
                .map(|opening| vec![opening.name.clone()])
                .unwrap_or_default(),
            source: PuzzleSource::Game,
            origin: Some(PuzzleOrigin {
                game_id: game.id.as_str().to_string(),
                ply: ply.ply,
                opponent,
                player_color: ply.color,
                mistake_class: ply.class,
                time_control: Some(PuzzleTimeControl {
                    raw: game.time_control.raw.clone(),
                    initial_ms: game.time_control.initial_ms,
                    increment_ms: game.time_control.increment_ms,
                    speed: game.time_control.speed,
                }),
            }),
            accepted_moves,
            daily_date: None,
        });
    }
    puzzles
}

fn selected_side(game: &Game, color: Color, include_opponent: bool) -> bool {
    match game.user_color {
        Some(user) => color == user || include_opponent,
        None => true,
    }
}

fn clear_win(score: Score) -> bool {
    match score {
        Score::Cp(cp) => cp >= CLEAR_WIN_CP,
        Score::Mate(mate) => mate > 0,
    }
}

fn equivalent_win(best: Score, alternative: Score) -> bool {
    match (best, alternative) {
        (Score::Mate(best), Score::Mate(alternative)) if best > 0 && alternative > 0 => {
            best == 1 && alternative == 1 || alternative <= best
        }
        (Score::Cp(best), Score::Cp(alternative)) => {
            alternative >= CLEAR_WIN_CP && best - alternative <= ALTERNATIVE_TOLERANCE_CP
        }
        _ => false,
    }
}

fn fen_before(game: &Game, ply: u16) -> Option<String> {
    let index = usize::from(ply.checked_sub(1)?);
    if index == 0 {
        return Some(if game.initial_fen.is_empty() {
            START_FEN.to_string()
        } else {
            game.initial_fen.clone()
        });
    }
    let fen = game.moves.get(index - 1)?.fen_after.clone();
    (!fen.is_empty()).then_some(fen)
}

fn themes(
    _game: &Game,
    _analysis: &GameAnalysis,
    ply: &openply_core::PlyAnalysis,
    fen: &str,
    line: &[String],
) -> Vec<String> {
    let mut themes = Vec::new();
    for motif in motifs::detect(fen, line, line.len()) {
        let theme = match motif.id {
            "fork" => Some("fork"),
            "pin_absolute" | "pin_relative" => Some("pin"),
            "skewer" => Some("skewer"),
            "hanging_piece" => Some("hangingPiece"),
            "discovered_attack" => Some("discoveredAttack"),
            "trapped_piece" => Some("trappedPiece"),
            "back_rank_threat" => Some("backRankMate"),
            "overloaded_defender" => Some("deflection"),
            _ => None,
        };
        if let Some(theme) = theme {
            push(&mut themes, theme);
        }
    }
    // A mate played immediately creates no next-move threat; inspect the root for that case.
    if motifs::detect_threats(fen)
        .iter()
        .any(|motif| motif.id == "back_rank_threat")
    {
        push(&mut themes, "backRankMate");
    }
    if let Score::Mate(_) = ply.score_before {
        let moves = line.len().div_ceil(2);
        push(&mut themes, "mate");
        push_owned(&mut themes, format!("mateIn{moves}"));
    }
    if ply.sacrificed_material >= 2 {
        push(&mut themes, "sacrifice");
    }
    if let Ok(board) = position(fen)
        && let Ok(uci) = UciMove::from_ascii(line[0].as_bytes())
        && let Ok(mv) = uci.to_move(&board)
        && let Some(sacrifice) = sacrifice::offered_by(&board, mv)
    {
        push(&mut themes, "sacrifice");
        if matches!(sacrifice.idea, Idea::Decoy { .. }) {
            push(&mut themes, "deflection");
        }
    }
    match ply.best_class {
        Some(MoveClass::Brilliant) => push(&mut themes, "brilliant"),
        Some(MoveClass::Great) => push(&mut themes, "great"),
        _ => {}
    }
    if themes.is_empty() {
        push(&mut themes, "advantage");
    }
    themes
}

fn push(themes: &mut Vec<String>, theme: &str) {
    push_owned(themes, theme.to_string());
}

fn push_owned(themes: &mut Vec<String>, theme: String) {
    if !themes.contains(&theme) {
        themes.push(theme);
    }
}
