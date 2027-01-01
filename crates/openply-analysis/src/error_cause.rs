//! Why a serious error happened: the cause of every Blunder, Mistake and Miss, for the game summary.
//!
//! [`crate::cause`] explains how a Blunder loses. This module also explains the errors that lose
//! nothing: a Miss by what the stored best line would have won, a positional slip by what the board
//! shows. It reads two stored lines, needs no search, and never changes a grade.

use openply_core::{
    BlunderCause, ErrorCause, Game, GameAnalysis, MissedChance, MoveClass, Phase, PlyAnalysis,
    PositionalCause, Score,
};
use shakmaty::uci::UciMove;
use shakmaty::{Bitboard, Board, Chess, Color, File, Position, Rank, Role, Square};

use crate::cause::{self, EXCHANGE, Step};
use crate::material;
use crate::see::role_value;

/// A side this far ahead is winning, in centipawns.
const WINNING_CP: i32 = 300;
/// A side no further ahead than this is not winning any more.
const NOT_WINNING_CP: i32 = 100;
/// A side this far ahead is clearly better; anything up to half of it is a level game.
const BETTER_CP: i32 = 120;
const LEVEL_CP: i32 = 60;
/// Checks by the opponent in its first three moves that show an exposed king.
const CHECKS: usize = 2;

/// One graded error with the two lines that explain it.
pub(crate) struct ErrorFacts<'a> {
    pub(crate) class: MoveClass,
    pub(crate) before: &'a Chess,
    /// The played move, then the engine's best play against it.
    pub(crate) played: &'a [String],
    /// The engine's best line instead of the played move.
    pub(crate) best: &'a [String],
    pub(crate) phase: Phase,
    /// Both from the mover's point of view.
    pub(crate) score_before: Score,
    pub(crate) score_after: Score,
    /// What [`cause::blunder_cause`] says, when the move is a Blunder.
    pub(crate) blunder_cause: Option<BlunderCause>,
}

/// Whether moves of this class get a cause.
pub fn is_explained(class: MoveClass) -> bool {
    matches!(
        class,
        MoveClass::Blunder | MoveClass::Mistake | MoveClass::Miss
    )
}

/// The cause of an error, `None` for any other move. `Other` when the lines show no reason.
pub(crate) fn error_cause(facts: &ErrorFacts<'_>) -> Option<ErrorCause> {
    if !is_explained(facts.class) {
        return None;
    }
    // One move has one reason: the summary agrees with the coach and with Insights.
    if let Some(named) = facts.blunder_cause.filter(|c| *c != BlunderCause::Other) {
        return Some(ErrorCause::Lost(named));
    }
    Some(
        mate(facts)
            .or_else(|| material_reason(facts))
            .or_else(|| positional(facts).map(ErrorCause::Positional))
            .unwrap_or(ErrorCause::Lost(BlunderCause::Other)),
    )
}

/// Explain the errors of an analysis stored before causes covered them, from its stored lines. The
/// line after a move is the next ply's best line, so the last move of a game is read without one.
///
/// The position is replayed only when an error has no cause yet, so an analysis that is already
/// explained costs one look at its plies. Returns whether anything changed.
pub fn refresh_error_causes(game: &Game, analysis: &mut GameAnalysis) -> bool {
    let unexplained = |ply: &PlyAnalysis| is_explained(ply.class) && ply.error_cause.is_none();
    let Some(last) = analysis.plies.iter().rposition(unexplained) else {
        return false;
    };
    let Ok(mut position) = crate::start_position(game) else {
        return false;
    };
    let mut changed = false;
    for index in 0..=last {
        let ply = &analysis.plies[index];
        let Some(mv) = game
            .moves
            .get(index)
            .filter(|record| record.uci == ply.uci)
            .and_then(|record| record.uci.parse::<UciMove>().ok())
            .and_then(|uci| uci.to_move(&position).ok())
        else {
            break;
        };
        if unexplained(ply) {
            let played = match analysis.plies.get(index + 1) {
                Some(next) => cause::refutation(&ply.uci, next.best_uci.as_deref(), &next.best_pv),
                None => vec![ply.uci.clone()],
            };
            let found = error_cause(&ErrorFacts {
                class: ply.class,
                before: &position,
                played: &played,
                best: &best_line(ply.best_uci.as_deref(), &ply.best_pv),
                phase: ply.phase,
                score_before: ply.score_before,
                score_after: ply.score_after,
                blunder_cause: ply.blunder_cause,
            });
            analysis.plies[index].error_cause = found;
            changed = true;
        }
        position.play_unchecked(mv);
    }
    changed
}

/// The best line, or only its first move when the source stored no continuation.
pub(crate) fn best_line(best_uci: Option<&str>, best_pv: &[String]) -> Vec<String> {
    if best_pv.is_empty() {
        best_uci.map(str::to_string).into_iter().collect()
    } else {
        best_pv.to_vec()
    }
}

fn mate(facts: &ErrorFacts<'_>) -> Option<ErrorCause> {
    if matches!(facts.score_after, Score::Mate(moves) if moves < 0) {
        return Some(ErrorCause::Lost(BlunderCause::Mate));
    }
    let missed = match (facts.score_before, facts.score_after) {
        (Score::Mate(best), Score::Mate(left)) if best > 0 && left >= best => {
            MissedChance::MissedFasterMate
        }
        (Score::Mate(best), Score::Cp(_)) if best > 0 => MissedChance::MissedMate,
        _ => return None,
    };
    Some(ErrorCause::Missed(missed))
}

/// The error in material: the played line has to end clearly worse than the best line, whatever
/// the last exchange of either still brings. A loss no move could avoid explains nothing.
fn material_reason(facts: &ErrorFacts<'_>) -> Option<ErrorCause> {
    let mover = facts.before.turn();
    let played = cause::replay(facts.before, facts.played);
    let best = cause::replay(facts.before, facts.best);
    let (_, kept) = settled_range(facts.before, &played, mover)?;
    // Without a best line the position before the move is all there is to compare with.
    let (reachable, _) = settled_range(facts.before, &best, mover).unwrap_or((0, 0));
    if kept >= reachable {
        return None;
    }
    let lost = || {
        (kept < 0)
            .then(|| loss(facts, &played))
            .flatten()
            .map(ErrorCause::Lost)
    };
    let missed = || {
        (reachable > 0)
            .then(|| missed_win(facts.before, &best, facts.phase))
            .flatten()
            .map(ErrorCause::Missed)
    };
    // The bigger half of the difference is the reason.
    if facts.class == MoveClass::Miss || reachable > -kept {
        missed().or_else(lost)
    } else {
        lost().or_else(missed)
    }
}

/// The least and the most material `side` has won by the end of the line. They differ when the
/// line stops in the middle of an exchange. `None` for a line without moves.
fn settled_range(before: &Chess, steps: &[Step], side: Color) -> Option<(i32, i32)> {
    let start = material::balance(before, side);
    let last = material::balance(&steps.last()?.after, side) - start;
    let previous = match steps {
        [.., step, _] => material::balance(&step.after, side) - start,
        _ => last,
    };
    Some((last.min(previous), last.max(previous)))
}

/// How the played line loses material, as for a Blunder but with more doubt: a line that stops at
/// the capture shows a loss only when nothing can take back, and a pawn that falls late in a quiet
/// line is ordinary play.
fn loss(facts: &ErrorFacts<'_>, steps: &[Step]) -> Option<BlunderCause> {
    let at = cause::losing_move(facts.before, steps, facts.before.turn(), 1)?;
    if !shows_a_win(steps, at) {
        return None;
    }
    let named = cause::blunder_cause(facts.before, facts.played, facts.phase, false);
    let pawn = matches!(
        named,
        BlunderCause::LostPawn | BlunderCause::EndgameTechnique
    );
    if named == BlunderCause::Other
        || (pawn
            && at > 1
            && material::quiet_reply_and_answer(&steps[0].after, facts.played.get(1..)?))
    {
        return None;
    }
    Some(named)
}

/// What the best line would have won.
fn missed_win(before: &Chess, steps: &[Step], phase: Phase) -> Option<MissedChance> {
    let at = cause::losing_move(before, steps, before.turn().other(), 0)?;
    let win = &steps[at];
    if win.mv.is_promotion() {
        return Some(MissedChance::MissedPromotion);
    }
    let victim = win.mv.capture()?;
    if !shows_a_win(steps, at) {
        return None;
    }
    if victim == Role::Pawn {
        let late = at > 0 && phase != Phase::Endgame && steps[..at].iter().all(is_quiet);
        return (!late).then_some(MissedChance::MissedPawn);
    }
    if at == 0 {
        let free = cause::takes_an_undefended_piece(win)
            || role_value(victim) >= role_value(win.mv.role()) + EXCHANGE;
        return Some(if free {
            MissedChance::MissedFreePiece
        } else {
            MissedChance::MissedMaterial
        });
    }
    Some(match cause::named_tactic(&steps[at - 2], win) {
        Some(BlunderCause::AllowedFork) => MissedChance::MissedFork,
        Some(BlunderCause::PinOrSkewer) => MissedChance::MissedPinOrSkewer,
        Some(BlunderCause::DiscoveredAttack) => MissedChance::MissedDiscoveredAttack,
        Some(BlunderCause::TrappedPiece) => MissedChance::MissedTrappedPiece,
        Some(BlunderCause::RemovedDefender) => MissedChance::MissedRemovedDefender,
        _ => MissedChance::MissedMaterial,
    })
}

/// A line that ends with the capture does not say what takes back.
fn shows_a_win(steps: &[Step], at: usize) -> bool {
    let win = &steps[at];
    let board = win.after.board();
    at + 1 < steps.len()
        || win.mv.is_promotion()
        || board
            .attacks_to(win.mv.to(), win.after.turn(), board.occupied())
            .is_empty()
}

fn is_quiet(step: &Step) -> bool {
    !step.mv.is_capture() && !step.mv.is_promotion() && !step.after.is_check()
}

fn positional(facts: &ErrorFacts<'_>) -> Option<PositionalCause> {
    let played = cause::replay(facts.before, facts.played);
    let best = cause::replay(facts.before, facts.best);
    if played.first()?.after.is_stalemate() {
        return Some(PositionalCause::AllowedStalemate);
    }
    let opponent = facts.before.turn().other();
    // Without the best line nothing says that another move was different.
    if best.len() > 1 {
        if facts.phase != Phase::Endgame
            && checks_by(&played, opponent) >= CHECKS
            && checks_by(&best, opponent) == 0
        {
            return Some(PositionalCause::ExposedKing);
        }
        let gained = advanced_passed_pawns(&played.last()?.after, opponent);
        if gained > advanced_passed_pawns(facts.before, opponent)
            && gained > advanced_passed_pawns(&best.last()?.after, opponent)
        {
            return Some(PositionalCause::AllowedPassedPawn);
        }
    }
    let was_winning = match facts.score_before {
        Score::Cp(cp) => cp >= WINNING_CP,
        Score::Mate(moves) => moves > 0,
    };
    let is_level = matches!(facts.score_after, Score::Cp(cp) if cp <= NOT_WINNING_CP);
    if was_winning && is_level {
        return Some(PositionalCause::ThrewAwayWin);
    }
    if !best.is_empty() && gives_up_castling(facts, &played[0], &best[0]) {
        return Some(PositionalCause::LostCastling);
    }
    if best.len() > 2 && is_chased(&played) && !is_chased(&best) {
        return Some(PositionalCause::ChasedPiece);
    }
    let (Score::Cp(was), Score::Cp(is)) = (facts.score_before, facts.score_after) else {
        return None;
    };
    if was >= BETTER_CP && is <= LEVEL_CP {
        return Some(PositionalCause::GaveAwayAdvantage);
    }
    (was >= -LEVEL_CP && is <= -BETTER_CP).then_some(PositionalCause::HandedOverAdvantage)
}

/// The king stays in the middle against a queen because of this move.
fn gives_up_castling(facts: &ErrorFacts<'_>, played: &Step, best: &Step) -> bool {
    let mover = facts.before.turn();
    let can_castle = |position: &Chess| position.castles().has_color(mover);
    let their_queen = played.after.board().by_color(mover.other()) & played.after.board().queens();
    facts.phase != Phase::Endgame
        && their_queen.any()
        && can_castle(facts.before)
        && !played.mv.is_castle()
        && !can_castle(&played.after)
        && (can_castle(&best.after) || best.mv.is_castle())
}

/// The reply is a quiet move that attacks the piece just moved with something cheaper, and the
/// best answer is to move that piece away again.
fn is_chased(steps: &[Step]) -> bool {
    let [moved, reply, answer, ..] = steps else {
        return false;
    };
    let square = moved.mv.to();
    !moved.mv.is_capture()
        && !moved.mv.is_castle()
        && !reply.mv.is_capture()
        && !reply.after.is_check()
        && role_value(reply.mv.role()) < role_value(moved.mv.role())
        && reply
            .after
            .board()
            .attacks_from(reply.mv.to())
            .contains(square)
        && answer.mv.from() == Some(square)
        && !answer.mv.is_capture()
}

fn checks_by(steps: &[Step], side: Color) -> usize {
    steps
        .iter()
        .filter(|step| step.before.turn() == side && step.after.is_check())
        .count()
}

/// Passed pawns of `side` on its fifth rank or beyond that the other side cannot take at once.
fn advanced_passed_pawns(position: &Chess, side: Color) -> usize {
    let board = position.board();
    let enemy_pawns = board.by_color(side.other()) & board.pawns();
    let takes = |square: Square| {
        position.turn() != side
            && position
                .legal_moves()
                .iter()
                .any(|mv| mv.is_capture() && mv.to() == square)
    };
    (board.by_color(side) & board.pawns())
        .into_iter()
        .filter(|&square| {
            side.relative_rank(square.rank()) >= Rank::Fifth
                && (enemy_pawns & path_ahead(square, side)).is_empty()
                && !own_pawn_ahead(board, square, side)
                && !takes(square)
        })
        .count()
}

/// Every square on the pawn's file and its neighbours that lies ahead of it.
fn path_ahead(square: Square, side: Color) -> Bitboard {
    let (file, rank) = (u32::from(square.file()), side.relative_rank(square.rank()));
    Bitboard::from_iter(Square::ALL.into_iter().filter(|other| {
        u32::from(other.file()).abs_diff(file) <= 1 && side.relative_rank(other.rank()) > rank
    }))
}

/// Of doubled pawns only the front one is a passed pawn.
fn own_pawn_ahead(board: &Board, square: Square, side: Color) -> bool {
    let file: File = square.file();
    (board.by_color(side) & board.pawns() & Bitboard::from(file) & path_ahead(square, side)).any()
}

#[cfg(test)]
mod tests {
    use super::*;
    use shakmaty::CastlingMode;
    use shakmaty::fen::Fen;

    fn position(fen: &str) -> Chess {
        fen.parse::<Fen>()
            .unwrap()
            .into_position(CastlingMode::Standard)
            .unwrap()
    }

    struct Case {
        class: MoveClass,
        fen: &'static str,
        scores: (Score, Score),
        best: &'static str,
        played: &'static str,
    }

    fn cause_of(case: &Case) -> String {
        let before = position(case.fen);
        let line = |text: &str| -> Vec<String> {
            let line: Vec<String> = text.split_whitespace().map(str::to_string).collect();
            assert_eq!(
                cause::replay(&before, &line).len(),
                line.len().min(material::WINDOW),
                "the whole line is legal"
            );
            line
        };
        let found = error_cause(&ErrorFacts {
            class: case.class,
            before: &before,
            played: &line(case.played),
            best: &line(case.best),
            phase: Phase::Middlegame,
            score_before: case.scores.0,
            score_after: case.scores.1,
            blunder_cause: None,
        });
        serde_json::to_value(found)
            .unwrap()
            .as_str()
            .unwrap_or("none")
            .to_string()
    }

    fn check(expected: &str, class: MoveClass, scores: (Score, Score), lines: [&'static str; 3]) {
        let [fen, best, played] = lines;
        let case = Case {
            class,
            fen,
            scores,
            best,
            played,
        };
        assert_eq!(cause_of(&case), expected, "{fen}");
    }

    const fn cp(before: i32, after: i32) -> (Score, Score) {
        (Score::Cp(before), Score::Cp(after))
    }

    use MoveClass::{Miss, Mistake};

    // The positions come from the committed development games, with Stockfish's stored lines.

    #[test]
    fn a_missed_mate_is_named_and_a_slower_mate_is_not_called_missed() {
        let fen = "1k6/2p5/rp6/8/4P3/1KPPq3/5r2/8 b - - 4 59";
        let lines = [fen, "e3d3 e4e5 d3b5", "a6a3 b3a3 e3c5 a3b3 c5b5 b3a3 b5a5"];
        check("missed_mate", Miss, (Score::Mate(2), Score::Cp(900)), lines);
        check(
            "missed_faster_mate",
            Miss,
            (Score::Mate(2), Score::Mate(5)),
            lines,
        );
        check("mate", Mistake, (Score::Cp(-300), Score::Mate(-4)), lines);
    }

    #[test]
    fn mate_in_one_is_named_whichever_side_it_helps() {
        check(
            "missed_mate",
            Miss,
            (Score::Mate(1), Score::Cp(-545)),
            [
                "6k1/p4pp1/b6p/2R1P2P/3p2q1/3P1nN1/P3QP2/5K2 b - - 1 31",
                "g4h3",
                "g4f4 e5e6 f3d2 f1g1 d2f3 g1g2 f3h4",
            ],
        );
        check(
            "mate",
            Mistake,
            (Score::Cp(-134), Score::Mate(-1)),
            [
                "6r1/kb1p4/1p1b4/p5q1/2P5/4QP2/PP4P1/R3RK2 w - - 3 34",
                "e3g5 g8g5 e1d1 g5g6 d1d3 b7c6 a1d1",
                "b2b4 g5g2",
            ],
        );
    }

    #[test]
    fn a_miss_says_what_the_best_line_wins() {
        // Rxa1 Rxa1 Qxa1: queen and rook for a rook.
        check(
            "missed_free_piece",
            Miss,
            cp(831, 633),
            [
                "2br2k1/5ppp/3P4/1pP5/1P4P1/r1QKPN1P/4P3/q2R1B1R w - - 3 27",
                "d1a1 a3a1 c3a1 c8b7 h1g1 h7h6 f3d4",
                "d1c1 a1c1 c3a3 c1a3 d3c2 c8b7 c2d1",
            ],
        );
        check(
            "missed_fork",
            Miss,
            cp(1033, 1),
            [
                "4r1k1/p1p5/b5p1/7q/3rN1pP/1P1PR1P1/4Q3/3R2K1 w - - 1 35",
                "e4f6 g8f7 f6h5 e8e3 e2e3 a6c8 e3d4",
                "g1g2 a6b7 g2h2 b7e4 d3e4 d4d1 e2d1",
            ],
        );
        check(
            "missed_free_piece",
            Miss,
            cp(480, -523),
            [
                "4k3/7p/5p2/8/8/1P2N3/6rP/1K6 w - - 0 46",
                "e3g2 e8e7 b3b4 e7d6 b1c2 d6d7 c2d3",
                "e3d5 e8f7 b3b4 g2h2 d5e3 h2h5 b1c2",
            ],
        );
        check(
            "missed_trapped_piece",
            Mistake,
            cp(39, -171),
            [
                "N1bq2kr/pp1p1ppp/2n1p3/2B5/2B1P3/5N2/PP4PP/3RR1K1 b - - 0 15",
                "b7b5 c4b5 c8b7 b2b4 b7a8 b5f1 h7h6",
                "b7b6 c5d6 c8b7 a8c7 h7h5 b2b4 h8h6",
            ],
        );
        check(
            "missed_pawn",
            Miss,
            cp(191, 136),
            [
                "rnbqkbnr/p3pppp/1p1p4/2p5/3PP3/5N2/PPP2PPP/RNBQKB1R w KQkq - 0 4",
                "d4c5 e7e6 c5d6 d8d6 d1d6 f8d6 f3d4",
                "b1c3 c5d4 d1d4 b8c6 d4a4 c8d7 f1b5",
            ],
        );
        check(
            "missed_material",
            Miss,
            cp(419, 10),
            [
                "6k1/5p1p/8/5B2/5p2/5P1P/7r/4BK2 w - - 1 40",
                "e1f2 g8g7 f1g1 h2h3 f5h3 g7g6 f2d4",
                "f1g1 h2e2 e1b4 e2b2 b4d6 b2b6 d6e7",
            ],
        );
    }

    #[test]
    fn a_mistake_names_its_loss_like_a_blunder_does() {
        check(
            "hung_piece",
            Mistake,
            cp(-566, -1009),
            [
                "5r2/7p/k2Q2p1/2P5/1P6/3K4/4rp2/8 b - - 2 48",
                "a6b5 d6f8 e2b2 d3c3 b2b4 f8b8 b5c5",
                "a6a7 d6f8 e2b2 d3c3 a7b7 c3b2 b7c6",
            ],
        );
    }

    #[test]
    fn a_loss_that_every_move_allows_is_not_the_reason() {
        // The rook on e8 falls after either pawn move.
        check(
            "other",
            Mistake,
            cp(-900, -1100),
            [
                "3Qr3/p6k/8/8/8/8/8/K7 b - - 0 1",
                "a7a6 d8e8 h7g7",
                "a7a5 d8e8 h7g7",
            ],
        );
    }

    #[test]
    fn positional_causes_are_read_from_the_board() {
        check(
            "exposed_king",
            Mistake,
            cp(181, 90),
            [
                "1rn1q2k/1b1p2b1/2pP2p1/p1P1p1Pn/Q1B1N3/P3Br2/8/1R2K2R w - - 0 30",
                "e1d2 c8a7 a4d1 f3e3 d2e3 a7b5 e4f6",
                "e1e2 e8f8 c4d3 f3e3 e2e3 f8f4 e3e2",
            ],
        );
        check(
            "allowed_passed_pawn",
            Mistake,
            cp(-54, -406),
            [
                "8/1pk1n3/pN1p4/P1pPp1p1/1P2PnB1/2P2P2/3K4/8 b - - 0 37",
                "c5b4 c3b4 e7g8 b6c4 g8f6 g4f5 f6e8",
                "f4g2 b4c5 d6c5 b6c4 e7g6 d5d6 c7c6",
            ],
        );
        check(
            "lost_castling",
            Mistake,
            cp(31, -134),
            [
                "r1bqkbnr/pppppppp/2n5/8/8/4P3/PPPP1PPP/RNBQKBNR w KQkq - 1 2",
                "d2d4 d7d5 c2c4 e7e5 c4d5 d8d5 b1c3",
                "e1e2 d7d5 d2d4 e7e5 d4e5 c6e5 b1d2",
            ],
        );
        check(
            "chased_piece",
            Mistake,
            cp(-30, -94),
            [
                "r1bqkbnr/ppp1pppp/2n5/1P1p4/4P3/8/P1PP1PPP/RNBQKBNR b KQkq - 0 3",
                "c6a5 e4d5 g8f6 g1f3 d8d5 b1c3 d5c5",
                "c6e5 d2d4 e5g6 e4e5 e7e6 f1d3 c8d7",
            ],
        );
        check(
            "allowed_stalemate",
            Mistake,
            cp(900, 0),
            ["7k/8/8/6Q1/8/8/8/K7 w - - 0 1", "a1b1 h8h7", "g5g6"],
        );
    }

    #[test]
    fn what_remains_is_what_the_scores_say() {
        let lines = [
            "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1",
            "e2e4 e7e5 g1f3 b8c6",
            "a2a3 e7e5 b2b3 d7d5",
        ];
        check("threw_away_win", Mistake, cp(300, 100), lines);
        check("gave_away_advantage", Mistake, cp(120, 60), lines);
        check("handed_over_advantage", Mistake, cp(-60, -120), lines);
        check("other", Mistake, cp(299, 101), lines);
        check("other", Mistake, cp(-61, -300), lines);
        check("none", MoveClass::Inaccuracy, cp(300, 0), lines);
    }

    #[test]
    fn one_move_of_a_line_does_not_prove_a_win() {
        // A source without continuations: the knight on e5 is guarded, so taking it proves nothing.
        check(
            "other",
            Miss,
            cp(50, 0),
            ["4k3/8/3p4/4n3/8/5N2/8/4K3 w - - 0 1", "f3e5", "e1e2"],
        );
        check(
            "missed_free_piece",
            Miss,
            cp(50, 0),
            ["4k3/8/8/4n3/8/5N2/8/4K3 w - - 0 1", "f3e5", "e1e2"],
        );
    }

    #[test]
    fn a_cause_is_one_plain_string_and_an_unknown_one_reads_as_none() {
        let read = |text: &str| serde_json::from_value::<ErrorCause>(text.into()).ok();
        assert_eq!(read("mate"), Some(ErrorCause::Lost(BlunderCause::Mate)));
        assert_eq!(
            read("missed_mate"),
            Some(ErrorCause::Missed(MissedChance::MissedMate))
        );
        assert_eq!(
            read("exposed_king"),
            Some(ErrorCause::Positional(PositionalCause::ExposedKing))
        );
        assert_eq!(read("zugzwang"), None);
    }
}
