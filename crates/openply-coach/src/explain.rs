//! The longer explanation behind a note: the follow-up sentence after "why" and the extra rows in
//! the "More" section. Everything here is read straight off the board and the stored analysis, so
//! it names real pieces and squares and never guesses.

use openply_core::{BlunderCause, MoveClass, Phase};
use shakmaty::{Bitboard, Board, Color, File, Position, Rank, Role, Square};

use crate::Span;
use crate::copy;
use crate::helpers::{self, piece_name};
use crate::ply::PlyCtx;

/// A change in winning chances below this many percentage points is not worth a sentence.
const NOTABLE_SWING_PCT: i64 = 5;

fn text(value: impl Into<String>) -> Span {
    Span::Text { text: value.into() }
}

fn square(sq: Square) -> Span {
    Span::Square {
        text: sq.to_string(),
        square: sq.to_string(),
    }
}

fn side_name(color: Color) -> &'static str {
    match color {
        Color::White => "White",
        Color::Black => "Black",
    }
}

fn pct(ep: f64) -> i64 {
    (ep.clamp(0.0, 1.0) * 100.0).round() as i64
}

/// One more sentence after "why", saying what the move costs or keeps in plain winning chances.
/// Empty for book and forced moves, and when the swing is too small to matter.
pub(crate) fn follow_up(ctx: &PlyCtx) -> Vec<Span> {
    if matches!(ctx.class, MoveClass::Book | MoveClass::Forced) || ctx.is_mate {
        return Vec::new();
    }
    let before = pct(ctx.ep_before);
    let after = pct(ctx.ep_after);
    let drop = before - after;
    if ctx.class.retry_eligible() {
        if drop < NOTABLE_SWING_PCT {
            return Vec::new();
        }
        return vec![text(format!(
            " In plain terms, your winning chances fall from about {before}% to {after}%."
        ))];
    }
    if matches!(ctx.class, MoveClass::Brilliant | MoveClass::Great) && after >= before {
        return vec![text(format!(
            " It keeps your winning chances at about {after}%."
        ))];
    }
    Vec::new()
}

/// The extra rows for the "More" section, in reading order.
/// `has_time_clause` says the note already talks about the clock, so the clock row is left out.
pub(crate) fn rows(ctx: &PlyCtx, has_time_clause: bool) -> Vec<Vec<Span>> {
    let mut rows = Vec::new();
    rows.push(chances_row(ctx));
    if let Some(row) = capture_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = check_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = targets_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = activity_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = pawn_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = development_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = king_row(ctx) {
        rows.push(row);
    }
    rows.push(material_row(&ctx.after));
    if let Some(row) = cause_row(ctx) {
        rows.push(row);
    }
    if !has_time_clause && let Some(row) = clock_row(ctx) {
        rows.push(row);
    }
    rows
}

fn chances_row(ctx: &PlyCtx) -> Vec<Span> {
    let before = pct(ctx.ep_before);
    let after = pct(ctx.ep_after);
    let mut spans = vec![text(format!(
        "winning chances for {}: {before}% before the move, {after}% after it",
        side_name(ctx.moved.color)
    ))];
    if let Some(best) = ctx.ep_if_best
        && ctx.has_better_move()
        && pct(best) > after
    {
        copy::push(
            &mut spans,
            text(format!(" ({}% with the engine's move)", pct(best))),
        );
    }
    copy::push(&mut spans, text("."));
    spans
}

fn capture_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    let taken = ctx.before.board().role_at(ctx.to).or_else(|| {
        // En passant: a pawn moving diagonally onto an empty square.
        (ctx.moved.role == Role::Pawn && ctx.from.file() != ctx.to.file()).then_some(Role::Pawn)
    })?;
    if ctx.castled {
        return None;
    }
    Some(vec![
        text(format!("the {} on ", piece_name(ctx.moved.role))),
        square(ctx.from),
        text(format!(" takes the {} on ", piece_name(taken))),
        square(ctx.to),
        text(
            match helpers::value(taken) - helpers::value(ctx.moved.role) {
                gain if gain > 0 && ctx.moved.role != Role::King => {
                    ", winning material even if the capturing piece is taken back."
                }
                0 => ", an even trade if it is recaptured.",
                _ => ".",
            },
        ),
    ])
}

fn check_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if !ctx.after.is_check() || ctx.is_mate {
        return None;
    }
    let replies = ctx.after.legal_moves().len();
    let king = ctx.after.board().king_of(!ctx.moved.color)?;
    Some(vec![
        text("it gives check to the king on "),
        square(king),
        text(match replies {
            1 => ", which has only one legal reply.".to_string(),
            n => format!(", which has {n} legal replies."),
        }),
    ])
}

/// Opponent pieces the moved piece now attacks that are worth at least as much as it, or that
/// nothing defends.
fn targets_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if ctx.castled {
        return None;
    }
    let board = ctx.after.board();
    let them = !ctx.moved.color;
    let attacked = board.attacks_from(ctx.to) & board.by_color(them);
    let mut targets: Vec<(Square, Role)> = attacked
        .into_iter()
        .filter_map(|sq| board.role_at(sq).map(|role| (sq, role)))
        .filter(|(sq, role)| {
            *role != Role::King
                && (helpers::value(*role) > helpers::value(ctx.moved.role)
                    || board.attacks_to(*sq, them, board.occupied()).is_empty())
        })
        .collect();
    if targets.is_empty() {
        return None;
    }
    targets.sort_by_key(|(_, role)| -helpers::value(*role));
    targets.truncate(3);
    let mut spans = vec![
        text(format!("the {} on ", piece_name(ctx.moved.role))),
        square(ctx.to),
        text(" now attacks "),
    ];
    for (index, (sq, role)) in targets.iter().enumerate() {
        if index > 0 {
            spans.push(text(if index + 1 == targets.len() {
                " and "
            } else {
                ", "
            }));
        }
        spans.push(text(format!("the {} on ", piece_name(*role))));
        spans.push(square(*sq));
    }
    spans.push(text("."));
    Some(spans)
}

/// How many squares a piece reaches, not counting squares its own side occupies.
fn reach(board: &Board, sq: Square) -> usize {
    let Some(color) = board.color_at(sq) else {
        return 0;
    };
    (board.attacks_from(sq) & !board.by_color(color)).count()
}

fn activity_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if matches!(ctx.moved.role, Role::Pawn | Role::King) || ctx.castled {
        return None;
    }
    let before = reach(ctx.before.board(), ctx.from);
    let after = reach(ctx.after.board(), ctx.to);
    if before == after {
        return None;
    }
    let verdict = if after > before {
        "more active"
    } else {
        "less active"
    };
    Some(vec![
        text(format!(
            "the {} reaches {after} squares from ",
            piece_name(ctx.moved.role)
        )),
        square(ctx.to),
        text(format!(", against {before} from ")),
        square(ctx.from),
        text(format!(": {verdict}.")),
    ])
}

fn file_mask(file: File) -> Bitboard {
    Bitboard::from_file(file)
}

fn adjacent_files(file: File) -> Bitboard {
    [file.offset(-1), Some(file), file.offset(1)]
        .into_iter()
        .flatten()
        .fold(Bitboard::EMPTY, |acc, f| acc | file_mask(f))
}

/// Squares strictly ahead of `sq` from `color`'s side.
fn ahead(sq: Square, color: Color) -> Bitboard {
    let rank = u32::from(sq.rank());
    (0..8u32)
        .filter(|r| match color {
            Color::White => *r > rank,
            Color::Black => *r < rank,
        })
        .fold(Bitboard::EMPTY, |acc, r| {
            acc | Bitboard::from_rank(Rank::new(r))
        })
}

fn pawn_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if ctx.moved.role != Role::Pawn {
        return None;
    }
    let board = ctx.after.board();
    // A promotion leaves no pawn behind to describe.
    if board.role_at(ctx.to) != Some(Role::Pawn) {
        return None;
    }
    let us = ctx.moved.color;
    let ours = board.pawns() & board.by_color(us);
    let theirs = board.pawns() & board.by_color(!us);
    let file = ctx.to.file();
    if (theirs & adjacent_files(file) & ahead(ctx.to, us)).is_empty() {
        let promote_rank = us.relative_rank(Rank::Eighth);
        let distance = ctx.to.rank().distance(promote_rank);
        return Some(vec![
            text("the pawn on "),
            square(ctx.to),
            text(format!(
                " is passed: no enemy pawn can stop it, and it is {distance} step{} from promoting.",
                if distance == 1 { "" } else { "s" }
            )),
        ]);
    }
    if (ours & file_mask(file)).count() > 1 {
        return Some(vec![
            text("the pawn on "),
            square(ctx.to),
            text(format!(" is doubled on the {}-file.", file.char())),
        ]);
    }
    let neighbours = [file.offset(-1), file.offset(1)]
        .into_iter()
        .flatten()
        .fold(Bitboard::EMPTY, |acc, f| acc | file_mask(f));
    if (ours & neighbours).is_empty() {
        return Some(vec![
            text("the pawn on "),
            square(ctx.to),
            text(" is isolated: no friendly pawn on a neighbouring file can protect it."),
        ]);
    }
    None
}

fn home_minors(board: &Board, color: Color) -> usize {
    let rank = color.relative_rank(Rank::First);
    [File::B, File::C, File::F, File::G]
        .into_iter()
        .filter(|file| {
            let sq = Square::from_coords(*file, rank);
            let role = board.role_at(sq);
            board.color_at(sq) == Some(color)
                && match file {
                    File::B | File::G => role == Some(Role::Knight),
                    _ => role == Some(Role::Bishop),
                }
        })
        .count()
}

fn development_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if ctx.phase != Phase::Opening {
        return None;
    }
    let us = ctx.moved.color;
    let ours = home_minors(ctx.after.board(), us);
    let theirs = home_minors(ctx.after.board(), !us);
    let count = |n: usize| match n {
        0 => "all minor pieces developed".to_string(),
        1 => "one minor piece still at home".to_string(),
        n => format!("{n} minor pieces still at home"),
    };
    Some(vec![text(format!(
        "development: {} has {}, {} has {}.",
        side_name(us),
        count(ours),
        side_name(!us),
        count(theirs)
    ))])
}

fn king_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if ctx.phase == Phase::Endgame || ctx.castled {
        return None;
    }
    let us = ctx.moved.color;
    let could = ctx.before.castles().has_color(us);
    let can = ctx.after.castles().has_color(us);
    if could && !can {
        let piece = piece_name(ctx.moved.role);
        return Some(vec![text(format!(
            "moving the {piece} gives up the right to castle for good."
        ))]);
    }
    // A king left in the middle only matters when the move went wrong.
    if !ctx.class.retry_eligible() || ctx.ply < 14 {
        return None;
    }
    let king = ctx.after.board().king_of(us)?;
    let central = matches!(king.file(), File::D | File::E);
    let home = king.rank() == us.relative_rank(Rank::First);
    if !(central && home) {
        return None;
    }
    Some(vec![
        text("the king is still in the centre on "),
        square(king),
        text(if can {
            "; castling would have tucked it away."
        } else {
            "; it can no longer castle, so the centre files need watching."
        }),
    ])
}

fn material_row(after: &shakmaty::Chess) -> Vec<Span> {
    let board = after.board();
    let side_value = |color: Color| -> i32 {
        let m = board.material_side(color);
        i32::from(m.pawn)
            + 3 * i32::from(m.knight)
            + 3 * i32::from(m.bishop)
            + 5 * i32::from(m.rook)
            + 9 * i32::from(m.queen)
    };
    let white = side_value(Color::White);
    let black = side_value(Color::Black);
    let diff = white - black;
    if diff == 0 {
        return vec![text(format!("material is level ({white} points each)."))];
    }
    let leader = if diff > 0 { "White" } else { "Black" };
    let n = diff.abs();
    vec![text(format!(
        "material: {leader} is up {n} point{} ({white} to {black}).",
        if n == 1 { "" } else { "s" }
    ))]
}

fn cause_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    if !ctx.class.retry_eligible() {
        return None;
    }
    let what = match ctx.cause? {
        BlunderCause::HungPiece => "a piece left without enough defenders",
        BlunderCause::OneMoveTactic => "a tactic the opponent can play straight away",
        BlunderCause::Mate => "a mating attack",
        BlunderCause::EndgameTechnique => "endgame technique, not a tactic",
        BlunderCause::Other => return None,
    };
    Some(vec![text(format!("what went wrong: {what}."))])
}

fn clock_text(ms: u64) -> String {
    let secs = (ms + 500) / 1000;
    if secs >= 3600 {
        format!("{}:{:02}:{:02}", secs / 3600, (secs / 60) % 60, secs % 60)
    } else {
        format!("{}:{:02}", secs / 60, secs % 60)
    }
}

fn clock_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    let think = ctx.think_ms?;
    let secs = (think + 500) / 1000;
    let spent = if secs < 60 {
        format!("{secs}s")
    } else {
        clock_text(think)
    };
    Some(vec![text(match ctx.clock_ms {
        Some(clock) => format!("clock: {spent} on this move, {} left.", clock_text(clock)),
        None => format!("clock: {spent} on this move."),
    })])
}

#[cfg(test)]
mod tests {
    use crate::{coach_notes, testkit};
    use openply_core::MoveClass;

    fn deeper_text(
        game: &openply_core::Game,
        scripts: &[testkit::Script],
        ply: u16,
    ) -> Vec<String> {
        let analysis = testkit::analysis_for(game, scripts);
        let note = coach_notes(game, &analysis)
            .into_iter()
            .find(|n| n.ply == ply)
            .expect("note");
        note.deeper.iter().map(|row| testkit::plain(row)).collect()
    }

    #[test]
    fn more_rows_carry_chances_material_and_activity() {
        let game = testkit::opera_game();
        let rows = deeper_text(&game, &[], 3);
        assert!(
            rows.iter()
                .any(|r| r.starts_with("winning chances for White")),
            "{rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.starts_with("material is level")),
            "{rows:?}"
        );
        assert!(
            rows.iter()
                .any(|r| r.contains("squares from f3") && r.contains("from g1")),
            "{rows:?}"
        );
        assert!(
            rows.iter().any(|r| r.starts_with("development:")),
            "{rows:?}"
        );
    }

    #[test]
    fn an_error_says_how_much_the_chances_drop() {
        let game = testkit::opera_game();
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(18, MoveClass::Blunder, 0.42, 0.16)],
        );
        let note = coach_notes(&game, &analysis)
            .into_iter()
            .find(|n| n.ply == 18)
            .expect("ply 18");
        let why = testkit::plain(&note.why);
        assert!(why.contains("from about 42% to 16%"), "{why}");
    }

    #[test]
    fn a_passed_pawn_and_a_capture_are_named() {
        let game = testkit::game_from_fen_san(
            "test:passed",
            "4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1",
            &["exd5"],
        );
        let rows = deeper_text(&game, &[], 1);
        assert!(
            rows.iter().any(|r| r.contains("takes the pawn on d5")),
            "{rows:?}"
        );
        assert!(rows.iter().any(|r| r.contains("d5 is passed")), "{rows:?}");
    }

    #[test]
    fn a_king_move_that_forfeits_castling_is_called_out() {
        let game = testkit::game_from_san("test:king", &["e4", "e5", "Ke2"]);
        let rows = deeper_text(&game, &[], 3);
        assert!(
            rows.iter()
                .any(|r| r.contains("gives up the right to castle")),
            "{rows:?}"
        );
    }
}
