use std::borrow::Cow;

use openply_analysis::cause::refresh_blunder_causes;
use openply_analysis::sacrifice::{self, Idea};
use openply_coach::motifs;
use openply_core::{
    BlunderCause, Color, Game, GameAnalysis, GameEvals, MoveClass, PlyAnalysis, START_FEN, Score,
};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{EnPassantMode, Position};

use crate::csv::{play, position, replay};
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
    let analysis = with_current_causes(game, analysis);
    analysis
        .plies
        .iter()
        .filter(|ply| selected_side(game, ply.color, include_opponent))
        .filter(|ply| ply.class.retry_eligible())
        .filter_map(|ply| puzzle_for_ply(game, &analysis, evals, ply))
        .collect()
}

/// Cause-targeted training: the owner's puzzles from this game whose recorded cause is exactly
/// `cause`, in ply order.
///
/// The result is read from `analysis`, so a puzzle stored under an earlier analysis is never
/// served. A ply with no cause, a cause the analysis no longer supports, or no usable best line is
/// left out, as is a game with no owner. No match gives an empty list, never other mistakes.
pub fn generate_for_cause(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
    cause: BlunderCause,
) -> Vec<Puzzle> {
    if game.user_color.is_none() {
        return Vec::new();
    }
    let mut puzzles = generate_from_analysis(game, analysis, evals, false);
    puzzles.retain(|puzzle| {
        puzzle
            .origin
            .as_ref()
            .is_some_and(|origin| origin.blunder_cause == Some(cause))
    });
    puzzles
}

/// Put puzzles gathered from several games in the order [`crate::store::PuzzleStore::list`] serves
/// them (speed, rating, id), whatever order the games were read in, and drop repeats.
pub fn order_for_training(puzzles: &mut Vec<Puzzle>) {
    puzzles
        .sort_by(|a, b| (a.speed_rank(), a.rating, &a.id).cmp(&(b.speed_rank(), b.rating, &b.id)));
    puzzles.dedup_by(|a, b| a.id == b.id);
}

/// Why a move the user picked cannot become a puzzle.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NotAPuzzle {
    /// No such ply in the analysis.
    NoSuchMove,
    /// Only inaccuracies, mistakes, misses and blunders are drills: a good move has nothing to fix.
    NotAnError,
    /// The analysis stored no best line for this position, or it does not replay.
    NoSolution,
}

/// The puzzle for one move the user chose to train ("Add to training" in the review).
///
/// As in automatic training, any inaccuracy, mistake, miss or blunder qualifies, not
/// only those made from a clearly winning position. When the position was not a clear win, the
/// follow-up is not forcing, so the drill is the single better move, and any stored engine line
/// within 50cp of the best is accepted too.
pub fn puzzle_for_move(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
    ply: u16,
) -> Result<Puzzle, NotAPuzzle> {
    let analysis = with_current_causes(game, analysis);
    let entry = analysis
        .plies
        .iter()
        .find(|p| p.ply == ply)
        .ok_or(NotAPuzzle::NoSuchMove)?;
    if !entry.class.retry_eligible() {
        return Err(NotAPuzzle::NotAnError);
    }
    puzzle_for_ply(game, &analysis, evals, entry).ok_or(NotAPuzzle::NoSolution)
}

/// The analysis with its causes read as Insights and Review read them: an `Other` stored before the
/// finer causes existed is read again from the stored lines. Nothing is saved.
fn with_current_causes<'a>(game: &Game, analysis: &'a GameAnalysis) -> Cow<'a, GameAnalysis> {
    let unexplained = |ply: &PlyAnalysis| ply.blunder_cause == Some(BlunderCause::Other);
    if !analysis.plies.iter().any(unexplained) {
        return Cow::Borrowed(analysis);
    }
    let mut refreshed = analysis.clone();
    refresh_blunder_causes(game, &mut refreshed);
    Cow::Owned(refreshed)
}

/// The cause recorded for this ply, if the analysis still describes the game: it is this game's,
/// every analysed move up to the ply is the move the game holds there, the ply can still be played
/// from the game's position, and any stored evaluations were made from the same start.
fn recorded_cause(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
    ply: &PlyAnalysis,
) -> Option<BlunderCause> {
    if ply.class != MoveClass::Blunder || analysis.game_id != game.id {
        return None;
    }
    let follows_game = analysis
        .plies
        .iter()
        .filter(|earlier| earlier.ply <= ply.ply)
        .all(|earlier| {
            earlier
                .ply
                .checked_sub(1)
                .and_then(|index| game.moves.get(usize::from(index)))
                .is_some_and(|played| played.uci == earlier.uci)
        });
    ply.blunder_cause
        .filter(|_| follows_game && same_start(game, evals, ply))
}

/// Whether the ply belongs to the position the game reaches from its current starting position.
fn same_start(game: &Game, evals: Option<&GameEvals>, ply: &PlyAnalysis) -> bool {
    let playable = fen_before(game, ply.ply)
        .and_then(|fen| position(&fen).ok())
        .is_some_and(|board| {
            board.turn().is_white() == (ply.color == Color::White) && play(&board, &ply.uci).is_ok()
        });
    // The start and the position before the ply, where the evaluations hold them.
    playable
        && [1, ply.ply].into_iter().all(|at| {
            evals
                .and_then(|stored| stored.positions.get(usize::from(at.saturating_sub(1))))
                .is_none_or(|stored| {
                    fen_before(game, at).is_some_and(|fen| same_position(&stored.fen, &fen))
                })
        })
}

/// Same pieces, side to move, castling rights and en-passant square, however the FENs spell them.
fn same_position(a: &str, b: &str) -> bool {
    let key = |fen: &str| {
        let fen = Fen::from_position(&position(fen).ok()?, EnPassantMode::Legal).to_string();
        Some(fen.split(' ').take(4).collect::<Vec<_>>().join(" "))
    };
    key(a).zip(key(b)).is_some_and(|(a, b)| a == b)
}

fn puzzle_for_ply(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
    ply: &PlyAnalysis,
) -> Option<Puzzle> {
    let winning = clear_win(ply.score_before);
    if ply.best_pv.first().is_none_or(|best| best == &ply.uci) {
        return None;
    }
    let fen = fen_before(game, ply.ply)?;
    let mut board = position(&fen).ok()?;
    let max_plies = if winning { MAX_PV_PLIES } else { 1 };
    let mut line = Vec::new();
    for uci in ply.best_pv.iter().take(max_plies) {
        board = play(&board, uci).ok()?;
        line.push(uci.clone());
        if board.is_checkmate() {
            break;
        }
    }
    // A puzzle finishes on the solver's move, not after a trailing engine reply.
    if line.len() % 2 == 0 {
        line.pop();
    }
    if line.is_empty() {
        return None;
    }
    let best_uci = line[0].clone();
    let root = position(&fen).ok()?;
    let accepted_moves = evals
        .and_then(|stored| stored.positions.get(usize::from(ply.ply.saturating_sub(1))))
        .map(|evaluation| {
            let best_score = evaluation
                .lines
                .iter()
                .find(|candidate| candidate.uci == best_uci)
                .map(|candidate| candidate.score)
                .unwrap_or(ply.score_before);
            evaluation
                .lines
                .iter()
                .filter(|candidate| {
                    candidate.uci != best_uci
                        && candidate.uci != ply.uci
                        && if winning {
                            equivalent_win(ply.score_before, candidate.score)
                        } else {
                            close_enough(best_score, candidate.score)
                        }
                        && play(&root, &candidate.uci).is_ok()
                })
                .map(|candidate| candidate.uci.clone())
                .collect()
        })
        .unwrap_or_default();
    // Mate themes describe the stored line itself: it must end with the solver's mating move.
    let ends_in_mate = replay(&fen, &line).is_ok_and(|board| board.is_checkmate());
    let themes = themes(game, analysis, ply, &fen, &line, ends_in_mate);
    let (rating, opponent) = match ply.color {
        Color::White => (game.white.rating, game.black.name.clone()),
        Color::Black => (game.black.rating, game.white.name.clone()),
    };
    Some(Puzzle {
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
            blunder_cause: recorded_cause(game, analysis, evals, ply),
        }),
        accepted_moves,
        daily_date: None,
    })
}

/// An alternative to a non-winning best move: same mate, a mate the best move does not have, or
/// within the tolerance in centipawns.
fn close_enough(best: Score, alternative: Score) -> bool {
    match (best, alternative) {
        (Score::Mate(best), Score::Mate(alternative)) => best == alternative,
        (Score::Cp(best), Score::Cp(alternative)) => best - alternative <= ALTERNATIVE_TOLERANCE_CP,
        // A forced mate is better than any evaluation in centipawns.
        (Score::Cp(_), Score::Mate(alternative)) => alternative > 0,
        _ => false,
    }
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
        // A forced mate is better than any evaluation in centipawns.
        (Score::Cp(_), Score::Mate(alternative)) => alternative > 0,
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
    ends_in_mate: bool,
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
            "overloaded_defender" | "deflection" => Some("deflection"),
            "double_check" => Some("doubleCheck"),
            "discovered_check" => Some("discoveredCheck"),
            "removed_defender" => Some("capturingDefender"),
            "decoy" => Some("attraction"),
            "interference" => Some("interference"),
            "intermezzo" => Some("intermezzo"),
            "x_ray" => Some("xRayAttack"),
            "zugzwang" => Some("zugzwang"),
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
    // "mate" only when the solver is the side delivering it (a negative score means the solver
    // is being mated). "mateInN" only when the stored line actually reaches that mate: a line
    // truncated at MAX_PV_PLIES (or a one-move drill) would otherwise claim the wrong N.
    if matches!(ply.score_before, Score::Mate(moves) if moves > 0) || ends_in_mate {
        push(&mut themes, "mate");
    }
    if ends_in_mate {
        let moves = line.len().div_ceil(2);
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

/// The refutation starts *after* the actual move. The safe move's PV answers
/// a different position and must never be shown as the punishment.
#[derive(Debug, serde::Serialize)]
pub struct ShieldDrill {
    pub game_id: String,
    pub ply: u16,
    pub fen: String,
    pub trap: String,
    pub safe: String,
    pub refutation: Vec<String>,
    pub note: openply_coach::CoachNote,
}

pub fn shield_drills(
    game: &Game,
    analysis: &GameAnalysis,
    evals: Option<&GameEvals>,
    voice: openply_coach::CoachVoice,
) -> Vec<ShieldDrill> {
    let mut notes = None;
    analysis
        .plies
        .iter()
        .enumerate()
        .filter_map(|(index, ply)| {
            if game.user_color != Some(ply.color)
                || !matches!(ply.class, MoveClass::Mistake | MoveClass::Blunder)
                || !(0.15..=1.0).contains(&ply.ep_loss)
            {
                return None;
            }
            let slot = usize::from(ply.ply.checked_sub(1)?);
            let trap = &game.moves.get(slot)?.uci;
            let safe = ply.best_uci.as_ref().or_else(|| ply.best_pv.first())?;
            if trap != &ply.uci || trap == safe {
                return None;
            }
            let fen = fen_before(game, ply.ply)?;
            let root = position(&fen).ok()?;
            if root.turn().is_white() != (ply.color == Color::White) {
                return None;
            }
            play(&root, safe).ok()?;
            let mut after = play(&root, trap).ok()?;
            let next = analysis
                .plies
                .get(index + 1)
                .filter(|n| usize::from(n.ply) == slot + 2);
            let line = evals
                .and_then(|e| e.positions.get(slot + 1))
                .and_then(|pos| pos.best());
            let reply = next
                .and_then(|p| p.best_uci.as_ref().or_else(|| p.best_pv.first()))
                .or_else(|| line.map(|l| &l.uci))?;
            let pv = next
                .map(|p| &p.best_pv)
                .filter(|pv| pv.first() == Some(reply))
                .or_else(|| line.map(|l| &l.pv).filter(|pv| pv.first() == Some(reply)));
            let mut refutation = vec![reply.clone()];
            after = play(&after, reply).ok()?;
            if let Some(pv) = pv {
                for uci in pv.iter().skip(1).take(5) {
                    let Ok(board) = play(&after, uci) else { break };
                    after = board;
                    refutation.push(uci.clone());
                }
            }
            let note = notes
                .get_or_insert_with(|| openply_coach::coach_notes_with_voice(game, analysis, voice))
                .get(index)?
                .clone();
            Some(ShieldDrill {
                game_id: game.id.0.clone(),
                ply: ply.ply,
                fen,
                trap: trap.clone(),
                safe: safe.clone(),
                refutation,
                note,
            })
        })
        .collect()
}
