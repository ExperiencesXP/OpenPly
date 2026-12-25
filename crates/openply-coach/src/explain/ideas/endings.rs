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
    let (key, pool): (&str, &[&str]) = if q.is_stalemate() && !c.after.is_game_over() {
        (
            "underpromotion stalemate",
            &[
                "queening would stalemate {o}. Promoting to a {r} on {to} keeps the game going.",
                "a queen on {to} would be stalemate, so the pawn becomes a {r} and the game goes on.",
                "the {r} on {to} is the right choice: a queen would stalemate {o}.",
                "with a queen on {to}, {o} would be in stalemate, a draw. The {r} avoids that.",
            ],
        )
    } else if c.after.is_check() && !q.is_check() {
        (
            "underpromotion check",
            &[
                "a queen would miss the check. Promoting to a {r} on {to} gives check.",
                "the new {r} on {to} gives check, and a queen there would not.",
                "promoting to a {r} on {to} comes with check, unlike promoting to a queen.",
                "a {r} instead of a queen, because it gives check from {to}.",
            ],
        )
    } else {
        return None;
    };
    Some(Candidate::new(
        "underpromotion",
        96,
        c.say(
            key,
            pool,
            &[("r", word(piece_name(role))), ("to", at(c.to))],
        ),
    ))
}

fn king(c: &PositionChange<'_>) -> Option<Candidate> {
    let b = c.after.board();
    let us = c.before.turn();
    let them = b.king_of(!us)?;
    let opposition =
        c.to.distance(them) == 2 && (c.to.file() == them.file() || c.to.rank() == them.rank());
    if opposition && b.pawns().any() {
        let mut spans = c.say(
            "opposition",
            &[
                "the kings face each other on {to} and {k}. This takes the opposition.",
                "the king takes the opposition: it stands on {to}, opposite the king on {k}.",
                "with the kings on {to} and {k}, {m} {m:have|has} the opposition.",
                "the king steps to {to}, straight across from the king on {k}, and takes the opposition.",
            ],
            &[("to", at(c.to)), ("k", at(them))],
        );
        if c.after.legal_moves().iter().all(|m| m.role() == Role::King) {
            copy::push_sentence(
                &mut spans,
                c.say(
                    "king must move",
                    &[
                        "The other king has to move.",
                        "{O} {o:have|has} only king moves now.",
                        "{O} must now move the king.",
                        "The king on {k} has to give way.",
                    ],
                    &[("k", at(them))],
                ),
            );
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
        c.say(
            "key square",
            &[
                "the king reaches {to}, a key square ahead of the pawn on {p}. It can help clear the way to promotion.",
                "{to} is a key square for the pawn on {p}, and the king is there now.",
                "the king gets ahead of the pawn on {p}: {to} is one of its key squares.",
                "with the king on the key square {to}, the pawn on {p} has help on its way to promotion.",
            ],
            &[("to", at(c.to)), ("p", at(pawn))],
        ),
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
    let mut spans = c.say(
        "free run",
        &[
            "the pawn on {p} is outside the opposing king’s reach on its way to {goal}.",
            "the king on {k} is too far away to stop the pawn on {p} from reaching {goal}.",
            "nobody catches the pawn on {p}: the king on {k} cannot get to {goal} in time.",
            "the pawn on {p} outruns the king on {k} on its way to {goal}.",
        ],
        &[
            ("p", at(pawn)),
            ("k", at(b.king_of(!us)?)),
            ("goal", at(goal)),
        ],
    );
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
        copy::push_sentence(
            &mut spans,
            c.say(
                "race won",
                &[
                    "If both pawns run, this one queens first{c}.",
                    "In a straight race, it queens first{c}.",
                    "The pawn on {rival} is too slow: this one queens first{c}.",
                    "Against the pawn on {rival}, it queens first{c}.",
                ],
                &[
                    ("rival", self::at(rival)),
                    ("c", word(if at.is_check() { " with check" } else { "" })),
                ],
            ),
        );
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
                copy::push_sentence(
                    &mut spans,
                    c.say(
                        "queen takes queen",
                        &[
                            "The new queen can take the other queen immediately.",
                            "The first queen can then capture the second one at once.",
                            "The other pawn can queen too, but the new queen simply takes it.",
                            "If the other pawn queens as well, the new queen can take it.",
                        ],
                        &[],
                    ),
                );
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
            c.say(
                "race missed",
                &[
                    "the king can no longer catch the pawn on {p} if it runs straight to promotion.",
                    "the pawn on {p} is now out of the king’s reach if it runs.",
                    "after this, the pawn on {p} gets through before the king can stop it.",
                    "the king had to stay close to the pawn on {p}, which can now run through to promotion.",
                ],
                &[("p", at(pawn))],
            ),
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
            return Some(
                Candidate::new(
                    "opposition",
                    55,
                    c.say(
                        "opposition lost",
                        &[
                            "after {san}, the opposing king takes the opposition. The kings face each other on {a} and {b}.",
                            "this gives {o} the opposition: after {san} the kings face each other on {a} and {b}.",
                            "{san} takes the opposition, with the kings on {a} and {b}.",
                            "{o} can take the opposition with {san}, which leaves the kings on {a} and {b}.",
                        ],
                        &[
                            ("san", word(san_of(c.after, reply)?.0)),
                            ("a", at(c.to)),
                            ("b", at(mv.to())),
                        ],
                    ),
                )
                .replay(vec![ctx.uci.clone(), reply.clone()]),
            );
        }
    }
    None
}
