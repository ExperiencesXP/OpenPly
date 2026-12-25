//! What a quiet move does to the position: files, squares, pieces and kings.
//!
//! Every idea compares the board before the move with the board after it, so it always states a
//! change. Whatever praises a piece also checks that the piece is not simply lost there.
use super::*;

mod errors;
mod kings;
mod material;
mod pawns;
mod pieces;

pub(super) fn recognize(c: &PositionChange<'_>) -> Vec<Candidate> {
    if c.played.promotion().is_some() || c.after.is_game_over() {
        return Vec::new();
    }
    let mut list = material::recognize(c);
    // A check comes first, and only then the plans it interrupts.
    if !c.after.is_check() {
        list.extend(pieces::recognize(c));
        list.extend(pawns::recognize(c));
        list.extend(kings::recognize(c));
    }
    list
}

/// What an error conceded on the board, where nothing tactical explains it. A fact about the move,
/// not the proof of what it cost, so everything that names a cause goes first.
pub(super) fn error(c: &PositionChange<'_>, ctx: &PlyCtx) -> Vec<Candidate> {
    let explained = ctx.punish.is_some()
        || ctx.mate_reply.is_some()
        || ctx.mate_available
        || ctx.class == MoveClass::Miss
        || matches!(ctx.score_after, Score::Mate(_))
        || (ctx.own_loose.is_some() && ctx.ep_loss > 0.15)
        || answered_attack(ctx).is_some()
        || structural_error_idea(ctx).is_some()
        || crate::brilliant::failed_lure(c.before, c.played).is_some();
    if explained || c.after.is_game_over() || c.played.promotion().is_some() {
        return Vec::new();
    }
    let mut list = errors::concessions(c);
    list.extend(errors::allowed(c, ctx));
    if errors::loses_castling(c) {
        // The same words as the row under "More", so the note does not say it twice.
        list.extend(king_row(ctx).map(|row| Candidate::new("castling rights", 48, row)));
    }
    // What the better move concedes as well is no reason to prefer it.
    let best = ctx.best.as_ref().and_then(|(_, uci)| {
        let mv = move_in(c.before, uci)?;
        let after = c.before.clone().play(mv).ok()?;
        let best = PositionChange::new(c.before, &after, mv, c.phase, c.perspective, c.turn)?;
        let mut shared: Vec<&str> = errors::concessions(&best)
            .iter()
            .map(|idea| idea.concept)
            .collect();
        if errors::loses_castling(&best) {
            shared.push("castling rights");
        }
        Some(shared)
    });
    if let Some(shared) = best {
        list.retain(|idea| !shared.contains(&idea.concept));
    }
    list
}

/// One of the wordings of a fact. `{0}` to `{9}` are squares, `{a}` to `{d}` words, and the slots
/// for the two players are those of [`copy::render`].
fn say(
    c: &PositionChange<'_>,
    key: &str,
    options: &[&str],
    squares: &[Square],
    words: &[&str],
) -> Option<Vec<Span>> {
    say_move(c, key, options, squares, words, None)
}

/// [`say`] with a move for `{san}`.
fn say_move(
    c: &PositionChange<'_>,
    key: &str,
    options: &[&str],
    squares: &[Square],
    words: &[&str],
    san: Option<(String, String)>,
) -> Option<Vec<Span>> {
    let slots = Slots {
        san,
        mover: c.perspective.of(c.moved.color).clone(),
        other: c.perspective.of(!c.moved.color).clone(),
        ..Slots::default()
    };
    let mut spans = Vec::new();
    let mut rest = copy::wording(c.turn, key, options)?;
    while let Some((before, tail)) = rest.split_once('{') {
        let (slot, after) = tail.split_once('}')?;
        if !before.is_empty() {
            copy::push(&mut spans, text(before));
        }
        match slot.as_bytes() {
            [n @ b'0'..=b'9'] => {
                copy::push(&mut spans, square(*squares.get(usize::from(n - b'0'))?));
            }
            [w @ b'a'..=b'd'] => {
                copy::push(&mut spans, text(*words.get(usize::from(w - b'a'))?));
            }
            _ => {
                for span in copy::render(&format!("{{{slot}}}"), &slots)? {
                    copy::push(&mut spans, span);
                }
            }
        }
        rest = after;
    }
    if !rest.is_empty() {
        copy::push(&mut spans, text(rest));
    }
    Some(spans)
}

/// The squares from the mover's side of the board up, so both colours choose the same one.
fn ordered(squares: Bitboard, us: Color) -> Vec<Square> {
    let mut list: Vec<Square> = squares.into_iter().collect();
    list.sort_by_key(|s| (relative_rank(us, *s), s.file()));
    list
}

/// Whether the side to move wins material by capturing on `target`.
fn is_lost_on(pos: &Chess, target: Square) -> bool {
    pos.capture_moves()
        .into_iter()
        .any(|mv| mv.to() == target && capture_gain(pos, mv) > 0)
}

fn ours(board: &Board, us: Color) -> Bitboard {
    board.by_color(us)
}

fn name_at(board: &Board, sq: Square) -> Option<&'static str> {
    board.role_at(sq).map(piece_name)
}

fn has_both_bishops(board: &Board, side: Color) -> bool {
    let bishops = board.bishops() & board.by_color(side);
    (bishops & Bitboard::LIGHT_SQUARES).any() && (bishops & Bitboard::DARK_SQUARES).any()
}

const CENTRE: [Square; 4] = [Square::D4, Square::E4, Square::D5, Square::E5];

fn centre() -> Bitboard {
    CENTRE.into_iter().collect()
}

/// A king that has settled behind its pawns: on one of its first two ranks, away from the middle.
fn sheltered_king(board: &Board, side: Color) -> Option<Square> {
    board
        .king_of(side)
        .filter(|k| relative_rank(side, *k) <= 1 && !matches!(k.file(), File::D | File::E))
}

/// "4 squares", "one square", "none".
fn squares_word(n: usize) -> String {
    match n {
        0 => "none".to_string(),
        1 => "one square".to_string(),
        n => format!("{n} squares"),
    }
}

#[cfg(test)]
mod tests;
