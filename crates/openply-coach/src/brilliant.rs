//! The missed-opportunity sentence: what the engine's own move would have earned, in plain words.
//!
//! Rules `openply-grading-4`: when the engine's first choice is not the move played, the analysis
//! grades that move as if it had been played and stores `best_class` when it would have been
//! Brilliant or Great. This module turns that into the coach's own sentence, naming the mechanism
//! the sacrifice actually uses — the piece that is offered, the defender it pulls away, and the
//! capture that then wins — rather than a generic "material given up".

use openply_analysis::sacrifice::{Idea, Sacrifice};
use openply_core::MoveClass;
use shakmaty::{Chess, Move, Position, Role, Square};

use crate::Span;
use crate::helpers::{self, piece_name};

/// The sentence, or empty when there is no missed opportunity worth a paragraph.
pub(crate) fn missed(
    before: &Chess,
    best_class: Option<MoveClass>,
    played_uci: &str,
    best_san: &str,
    best_uci: &str,
    eval: String,
) -> Vec<Span> {
    let Some(class) = best_class else {
        return Vec::new();
    };
    if best_uci == played_uci {
        return Vec::new();
    }
    let Some(mv) = uci_move(before, best_uci) else {
        return Vec::new();
    };
    let mut spans = vec![Span::Move {
        san: best_san.to_string(),
        uci: best_uci.to_string(),
    }];
    match class {
        MoveClass::Brilliant => match openply_analysis::sacrifice::offered_by(before, mv) {
            Some(offered) => brilliant(&mut spans, before, mv, &offered),
            None => text(
                &mut spans,
                " was brilliant: it gave material to reach a position the opponent cannot hold.",
            ),
        },
        MoveClass::Great => text(
            &mut spans,
            " was great: it was the move the position needed, and nothing else kept the game \
             together.",
        ),
        _ => return Vec::new(),
    }
    text(&mut spans, " Your score would have been ");
    spans.push(Span::Eval { text: eval });
    text(&mut spans, ".");
    spans
}

/// The sentence core for a Brilliant move, from the mechanism the sacrifice uses.
fn brilliant(spans: &mut Vec<Span>, before: &Chess, mv: Move, offered: &Sacrifice) {
    let Some(after) = before.clone().play(mv).ok() else {
        text(
            spans,
            " was brilliant: it gave material for a position the opponent cannot hold.",
        );
        return;
    };
    match &offered.idea {
        Idea::Decoy {
            piece,
            square,
            taker,
            target,
            target_piece,
            capture,
        } => {
            text(spans, " was brilliant: it offers the ");
            text(spans, piece_name(*piece));
            text(spans, " on ");
            square_span(spans, *square);
            text(spans, "; taking it pulls the ");
            text(spans, piece_name(*taker));
            text(spans, " off ");
            square_span(spans, *target);
            text(spans, ", and after ");
            let recapture = uci_move(&after, &uci(offered.offer.from, offered.offer.square));
            match helpers::san_of(&after, &uci(offered.offer.from, offered.offer.square)) {
                Some((san, _)) => text(spans, &san),
                None => text(spans, "the recapture"),
            }
            text(spans, ", ");
            let win = recapture
                .and_then(|recapture| after.clone().play(recapture).ok())
                .and_then(|accepted| helpers::san_of(&accepted, capture));
            match win {
                Some((san, uci)) => spans.push(Span::Move { san, uci }),
                None => text(spans, "the follow-up"),
            }
            text(spans, " wins the ");
            text(spans, piece_name(*target_piece));
            text(spans, ".");
        }
        Idea::Mate { capture } => {
            text(
                spans,
                " was brilliant: the piece is offered, and taking it allows mate in one",
            );
            if let Some((san, uci)) = helpers::san_of(&after, capture) {
                text(spans, " (");
                spans.push(Span::Move { san, uci });
                text(spans, ")");
            }
            text(spans, ".");
        }
        Idea::Material {
            capture,
            target,
            target_piece,
        } => {
            text(spans, " was brilliant: it gives up material, and ");
            match helpers::san_of(&after, capture) {
                Some((san, uci)) => spans.push(Span::Move { san, uci }),
                None => text(spans, "the follow-up"),
            }
            text(spans, " wins the ");
            text(spans, piece_name(*target_piece));
            text(spans, " on ");
            square_span(spans, *target);
            text(spans, ".");
        }
        Idea::Sound => text(
            spans,
            " was brilliant: it gives up material for a position the opponent cannot hold.",
        ),
    }
}

fn text(spans: &mut Vec<Span>, value: &str) {
    spans.push(Span::Text {
        text: value.to_string(),
    });
}

fn square_span(spans: &mut Vec<Span>, square: Square) {
    spans.push(Span::Square {
        text: square.to_string(),
        square: square.to_string(),
    });
}

fn uci(from: Square, to: Square) -> String {
    format!("{from}{to}")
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
