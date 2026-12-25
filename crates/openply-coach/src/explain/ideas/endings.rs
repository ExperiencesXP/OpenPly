use super::*;

pub(super) fn recognize(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.played.promotion().is_some() {
        return promotion(c);
    }
    let b = c.after.board();
    if (b.occupied() & !(b.kings() | b.pawns())).any() {
        return None;
    }
    match c.moved.role {
        Role::King => king(c),
        Role::Pawn => race(c),
        _ => None,
    }
}

fn promotion(c: &PositionChange<'_>) -> Option<Candidate> {
    let role = c.played.promotion()?;
    if role == Role::Queen {
        return None;
    }
    let queen = c.before.legal_moves().into_iter().find(|m| {
        m.from() == Some(c.from) && m.to() == c.to && m.promotion() == Some(Role::Queen)
    })?;
    let q = c.before.clone().play(queen).ok()?;
    let why = if q.is_stalemate() && !c.after.is_game_over() {
        "queening would stalemate the opponent. Promoting to a"
    } else if c.after.is_check() && !q.is_check() {
        "a queen would miss the check. Promoting to a"
    } else {
        return None;
    };
    Some(Candidate::new(
        "underpromotion",
        96,
        vec![
            text(format!("{why} {} on ", piece_name(role))),
            square(c.to),
            text(if q.is_stalemate() {
                " keeps the game going."
            } else {
                " gives check."
            }),
        ],
    ))
}

fn king(c: &PositionChange<'_>) -> Option<Candidate> {
    let b = c.after.board();
    let us = c.before.turn();
    let them = b.king_of(!us)?;
    let opposition =
        c.to.distance(them) == 2 && (c.to.file() == them.file() || c.to.rank() == them.rank());
    if opposition && b.pawns().any() {
        let mut spans = vec![
            text("the kings face each other on "),
            square(c.to),
            text(" and "),
            square(them),
            text(". This takes the opposition."),
        ];
        if c.after.legal_moves().iter().all(|m| m.role() == Role::King) {
            spans.push(text(" The other king has to move."));
        }
        return Some(Candidate::new("opposition", 57, spans).mark(c.to, them));
    }
    let pawn = b.pawns().single_square()?;
    if b.color_at(pawn) != Some(us) || matches!(pawn.file(), File::A | File::H) {
        return None;
    }
    let rank = relative_rank(us, pawn);
    let goal = if rank < 4 { rank + 2 } else { rank + 1 };
    if relative_rank(us, c.to) != goal || c.to.file().distance(pawn.file()) > 1 || rank >= 6 {
        return None;
    }
    Some(Candidate::new(
        "key square",
        56,
        vec![
            text("the king reaches "),
            square(c.to),
            text(", a key square ahead of the pawn on "),
            square(pawn),
            text(". It can help clear the way to promotion."),
        ],
    ))
}

// The square rule is sufficient only in an empty lane. Include the defender's
// next move and the opportunity to capture the newly promoted piece.
fn free_run(b: &Board, pawn: Square, us: Color, turn: Color) -> Option<u32> {
    if !is_front_passed_pawn(b, us, pawn)
        || (b.occupied() & file_mask(pawn.file()) & ahead(pawn, us)).any()
    {
        return None;
    }
    let mut pushes = 7 - relative_rank(us, pawn);
    if pushes == 6 {
        pushes -= 1
    }
    let end = Square::from_coords(pawn.file(), us.relative_rank(Rank::Eighth));
    let plies = 2 * pushes - u32::from(turn == us);
    let king_moves = pushes + u32::from(turn != us);
    (b.king_of(!us)?.distance(end) > king_moves).then_some(plies)
}

fn race(c: &PositionChange<'_>) -> Option<Candidate> {
    let b = c.after.board();
    let us = c.moved.color;
    let pawn = c.to;
    if b.pawns().count() > 2 || c.after.is_check() {
        return None;
    }
    let moves = free_run(b, pawn, us, !us)?;
    let goal = Square::from_coords(pawn.file(), us.relative_rank(Rank::Eighth));
    let mut spans = vec![
        text("the pawn on "),
        square(pawn),
        text(" is outside the opposing king’s reach on its way to "),
        square(goal),
        text("."),
    ];
    let mut line = vec![uci_of(c.played)];
    if b.pawns().count() == 2 {
        let rival = (b.pawns() & b.by_color(!us)).single_square()?;
        let other = free_run(b, rival, !us, !us)?;
        if moves >= other {
            return None;
        }
        // Play the race, including a legal double push, stopping for checks.
        let mut at = c.after.clone();
        let mut files = [pawn.file(); 2];
        files[0] = rival.file();
        for i in 0..moves {
            let file = files[i as usize % 2];
            let mv = at
                .legal_moves()
                .into_iter()
                .filter(|m| {
                    m.role() == Role::Pawn
                        && !m.is_capture()
                        && m.to().file() == file
                        && m.promotion().is_none_or(|r| r == Role::Queen)
                })
                .max_by_key(|m| relative_rank(at.turn(), m.to()))?;
            line.push(uci_of(mv));
            at.play_unchecked(mv);
            if i + 1 < moves && (at.is_check() || at.is_game_over()) {
                return None;
            }
        }
        if at.board().role_at(goal) != Some(Role::Queen) {
            return None;
        }
        spans.push(text(if at.is_check() {
            " If both pawns run, this one queens first with check."
        } else {
            " If both pawns run, this one queens first."
        }));
        if other == moves + 1
            && !at.is_check()
            && let Some(promote) = at
                .legal_moves()
                .into_iter()
                .find(|m| m.promotion() == Some(Role::Queen))
        {
            let next = at.clone().play(promote).ok()?;
            if let Some(take) = next.capture_moves().into_iter().find(|m| {
                m.from() == Some(goal) && m.to() == promote.to() && capture_gain(&next, *m) > 0
            }) {
                spans.push(text(" The new queen can take the other queen immediately."));
                line.extend([uci_of(promote), uci_of(take)]);
            }
        }
    }
    Some(
        Candidate::new("pawn race", 67, spans)
            .mark(pawn, goal)
            .replay(line),
    )
}

pub(super) fn error(c: &PositionChange<'_>, ctx: &PlyCtx) -> Option<Candidate> {
    let b = c.after.board();
    if (b.occupied() & !(b.pawns() | b.kings())).any() {
        return None;
    }
    let alt = c
        .before
        .clone()
        .play(move_in(c.before, &ctx.best.as_ref()?.1)?)
        .ok()?;
    let them = c.after.turn();
    if let Some(pawn) = b.pawns().single_square()
        && b.color_at(pawn) == Some(them)
        && alt.board().piece_at(pawn) == b.piece_at(pawn)
        && free_run(b, pawn, them, them).is_some()
        && free_run(alt.board(), pawn, them, them).is_none()
    {
        return Some(Candidate::new(
            "race missed",
            73,
            vec![
                text("the king can no longer catch the pawn on "),
                square(pawn),
                text(" if it runs straight to promotion."),
            ],
        ));
    }
    if c.moved.role == Role::King
        && let Some(reply) = ctx.reply_line.first()
    {
        let mv = move_in(c.after, reply)?;
        if mv.role() != Role::King {
            return None;
        }
        let next = c.after.clone().play(mv).ok()?;
        let opp = PositionChange::new(c.after, &next, mv, c.phase, c.perspective, c.turn)?;
        if king(&opp)?.concept == "opposition" && alt.board().king_of(!them)?.distance(mv.to()) != 2
        {
            return Some(Candidate::new("opposition",55,vec![text(format!("after {}, the opposing king takes the opposition. The kings face each other on ",san_of(c.after,reply)?.0)),square(c.to),text(" and "),square(mv.to()),text(".")]).replay(vec![ctx.uci.clone(),reply.clone()]));
        }
    }
    None
}
