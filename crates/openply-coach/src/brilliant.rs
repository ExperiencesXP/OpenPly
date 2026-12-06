//! Missed-opportunity and failed-sacrifice coaching helpers.

use openply_core::MoveClass;
use shakmaty::{Chess, Move, Position, Role, Square};

use crate::Span;
use crate::actor::Actor;
use crate::helpers;

/// The sentence, or empty when there is no missed opportunity worth a paragraph.
pub(crate) fn missed(
    before: &Chess,
    best_class: Option<MoveClass>,
    played_uci: &str,
    best_san: &str,
    best_uci: &str,
    eval: String,
    mover: &Actor,
) -> Vec<Span> {
    if best_class != Some(MoveClass::Great) || best_uci == played_uci {
        return Vec::new();
    }
    if uci_move(before, best_uci).is_none() {
        return Vec::new();
    }
    let mut spans = vec![Span::Move {
        san: best_san.to_string(),
        uci: best_uci.to_string(),
    }];
    text(
        &mut spans,
        " was great: it was the move the position needed, and nothing else kept the game \
         together.",
    );
    text(
        &mut spans,
        &format!(" {} score would have been ", mover.poss_cap),
    );
    spans.push(Span::Eval { text: eval });
    text(&mut spans, ".");
    spans
}

fn text(spans: &mut Vec<Span>, value: &str) {
    spans.push(Span::Text {
        text: value.to_string(),
    });
}

fn uci_move(position: &Chess, uci: &str) -> Option<Move> {
    let parsed = shakmaty::uci::UciMove::from_ascii(uci.as_bytes()).ok()?;
    parsed.to_move(position).ok()
}

/// A move that looks like the decoy that would have worked and is not one: the opponent recaptures,
/// and the prize behind the offer is still guarded.
///
/// 15.Bxf6+ in the chessigma reference game is the example: it exchanges a bishop, `Nxf6` takes
/// back, and the rook on h8 still guards d8, so the `Qxd8` the sacrifice was aiming at wins
/// nothing. Only moves that took a piece are considered, so an ordinary quiet error never gets this
/// sentence.
pub(crate) struct FailedLure {
    /// The opponent's recapture, in SAN.
    pub recapture: String,
    /// The same move in UCI, for the board arrow.
    pub recapture_uci: String,
    /// The capture the move was aiming at, in SAN, with the square and the piece it targets.
    pub capture: String,
    pub capture_uci: String,
    pub target: Square,
    pub target_piece: Role,
    /// The pieces that still guard the target (cheapest first, at most two), and where they stand.
    pub defenders: Vec<(Role, Square)>,
}

pub(crate) fn failed_lure(before: &Chess, mv: Move) -> Option<FailedLure> {
    if mv.capture().map(helpers::value).unwrap_or(0) < 3 {
        return None;
    }
    let after = before.clone().play(mv).ok()?;
    if after.is_game_over() {
        return None;
    }
    let landing = mv.to();
    let recapture = after
        .legal_moves()
        .into_iter()
        .filter(|candidate| candidate.to() == landing && candidate.capture().is_some())
        .min_by_key(|candidate| {
            candidate
                .from()
                .and_then(|from| after.board().piece_at(from))
                .map_or(100, |piece| helpers::value(piece.role))
        })?;
    let recapture_san = helpers::san_of(&after, &uci_of(recapture))?.0;
    let accepted = after.clone().play(recapture).ok()?;
    let mut best: Option<(i32, Move, Role)> = None;
    for candidate in accepted.legal_moves() {
        let Some(role) = candidate.capture() else {
            continue;
        };
        if helpers::value(role) < 5 {
            continue;
        }
        if openply_analysis::see::capture_gain(&accepted, candidate) > 0 {
            continue;
        }
        if best.is_none_or(|(value, ..)| helpers::value(role) > value) {
            best = Some((helpers::value(role), candidate, role));
        }
    }
    let (_, capture, target_piece) = best?;
    let target = capture.to();
    let board = accepted.board();
    let mut defenders: Vec<(Role, Square)> = board
        .attacks_to(target, accepted.turn().other(), board.occupied())
        .into_iter()
        .filter_map(|square| board.piece_at(square).map(|piece| (piece.role, square)))
        .collect();
    if defenders.is_empty() {
        return None;
    }
    defenders.sort_by_key(|(role, square)| (helpers::value(*role), *square));
    defenders.truncate(2);
    Some(FailedLure {
        recapture: recapture_san,
        recapture_uci: uci_of(recapture),
        capture: helpers::san_of(&accepted, &uci_of(capture))?.0,
        capture_uci: uci_of(capture),
        target,
        target_piece,
        defenders,
    })
}

fn uci_of(mv: Move) -> String {
    helpers::uci_of(mv)
}

/// The legal move `uci` in `position`, for callers that hold a FEN-level context.
pub(crate) fn move_in(position: &Chess, uci: &str) -> Option<Move> {
    uci_move(position, uci)
}
