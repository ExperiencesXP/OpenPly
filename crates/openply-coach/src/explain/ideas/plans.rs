use super::*;

pub(super) fn rook(c: &PositionChange<'_>) -> Option<Candidate> {
    let us = c.before.turn();
    let b = c.after.board();
    let to = if let Some(side) = c.played.castling_side() {
        side.rook_to(us)
    } else if c.moved.role == Role::Rook {
        c.to
    } else {
        return None;
    };
    if has_sound_capture_on(c.after, to) {
        return None;
    }
    let reach = b.attacks_from(to);
    let enemy = b.by_color(!us);
    for target in reach & enemy & !b.pawns() {
        if !c.played.is_castle() && c.before.board().attacks_from(c.from).contains(target) {
            continue;
        }
        let king = b.king_of(!us)?;
        let pinned = (b.by_color(us) & (b.queens() | b.rooks() | b.bishops()))
            .into_iter()
            .any(|s| {
                let ray = shakmaty::attacks::between(king, s) & b.occupied();
                ray == Bitboard::from(target) && b.attacks_from(s).contains(target)
            });
        if pinned {
            return Some(
                Candidate::new(
                    "rook pressure",
                    77,
                    vec![
                        text(if c.played.is_castle() {
                            "castling brings the rook to "
                        } else {
                            "the rook moves to "
                        }),
                        square(to),
                        text(format!(
                            ", adding pressure to the pinned {} on ",
                            piece_name(b.role_at(target)?)
                        )),
                        square(target),
                        text("."),
                    ],
                )
                .mark(to, target),
            );
        }
    }
    let file = file_mask(to.file());
    for pawn in reach & file & b.pawns() & ahead(to, us) {
        if is_front_passed_pawn(b, us, pawn) {
            return Some(
                Candidate::new(
                    "support",
                    59,
                    vec![
                        text("the rook on "),
                        square(to),
                        text(" supports the passed pawn on "),
                        square(pawn),
                        text(" from behind."),
                    ],
                )
                .mark(to, pawn),
            );
        }
    }
    if relative_rank(us, to) == 6
        && relative_rank(us, c.from) != 6
        && let Some(pawn) = (reach & b.pawns() & enemy & Bitboard::from_rank(to.rank())).first()
    {
        return Some(
            Candidate::new(
                "invasion",
                61,
                vec![
                    text("the rook reaches the seventh rank on "),
                    square(to),
                    text(" and attacks the pawn on "),
                    square(pawn),
                    text(" from the side."),
                ],
            )
            .mark(to, pawn),
        );
    }
    if let Some(other) = (reach & file & b.rooks() & b.by_color(us)).first() {
        return Some(
            Candidate::new(
                "doubling",
                49,
                vec![
                    text("the rooks on "),
                    square(to),
                    text(" and "),
                    square(other),
                    text(format!(
                        " now back each other up on the {}-file.",
                        to.file()
                    )),
                ],
            )
            .mark(to, other),
        );
    }
    if (b.pawns() & file & b.by_color(us)).any()
        || (reach & file).count() < 3
        || (!c.played.is_castle() && c.from.file() == to.file())
    {
        return None;
    }
    let kind = if (b.pawns() & file).is_empty() {
        "open"
    } else {
        "semi-open"
    };
    let action = if (reach & file & enemy & b.rooks()).any() {
        "contests"
    } else {
        "occupies"
    };
    Some(Candidate::new(
        "rook file",
        40,
        vec![
            text("the rook on "),
            square(to),
            text(format!(" {action} the {kind} {}-file.", to.file())),
        ],
    ))
}

fn post(pos: &Chess, to: Square, us: Color) -> Option<Square> {
    let b = pos.board();
    if !(3..=5).contains(&relative_rank(us, to))
        || (neighbour_files(to.file()) & b.pawns() & b.by_color(!us) & ahead(to, us)).any()
    {
        return None;
    }
    let king = b.king_of(us)?;
    (b.attacks_to(to, us, b.occupied()) & b.pawns())
        .into_iter()
        .find(|&pawn| {
            b.attacks_to(king, !us, b.occupied() ^ Bitboard::from(pawn))
                .is_empty()
        })
}

pub(super) fn outpost(c: &PositionChange<'_>) -> Option<Candidate> {
    if !matches!(c.moved.role, Role::Knight | Role::Bishop)
        || c.played.is_capture()
        || has_sound_capture_on(c.after, c.to)
    {
        return None;
    }
    let pawn = post(c.after, c.to, c.moved.color)?;
    let b = c.after.board();
    let mut spans = vec![
        text(format!(
            "the {} occupies an outpost on ",
            piece_name(c.moved.role)
        )),
        square(c.to),
        text(". The pawn on "),
        square(pawn),
        text(" supports it and no opposing pawn on either adjacent file can drive it away."),
    ];
    let mut target = None;
    if let Some(s) = (b.attacks_from(c.to) & b.by_color(c.after.turn()) & !b.kings())
        .into_iter()
        .max_by_key(|s| b.role_at(*s).map(helpers::value))
    {
        spans.extend([
            text(format!(" It attacks the {} on ", piece_name(b.role_at(s)?))),
            square(s),
            text("."),
        ]);
        target = Some(s)
    }
    let idea =
        Candidate::new("outpost", if target.is_some() { 60 } else { 44 }, spans).mark(pawn, c.to);
    Some(if let Some(t) = target {
        idea.mark(c.to, t)
    } else {
        idea
    })
}

pub(super) fn pawn_break(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.moved.role != Role::Pawn || c.played.is_capture() || c.played.promotion().is_some() {
        return None;
    }
    let us = c.moved.color;
    let b = c.after.board();
    let theirs = b.by_color(!us);
    let target = (b.attacks_from(c.to) & theirs & b.pawns()).first()?;
    let chain = (b.attacks_from(target) & theirs & b.pawns()).first();
    let mut spans = vec![
        text("the pawn on "),
        square(c.to),
        text(" challenges the pawn on "),
        square(target),
    ];
    if let Some(s) = chain {
        spans.extend([text(", which supports the pawn on "), square(s)])
    }
    spans.push(text("."));
    let mut score = if chain.is_some() { 50 } else { 38 };
    if let Some(take) = c
        .after
        .capture_moves()
        .into_iter()
        .find(|m| m.from() == Some(target) && m.to() == c.to)
    {
        let after = c.after.clone().play(take).ok()?;
        let board = after.board();
        let file = file_mask(target.file());
        if (file & board.pawns()).is_empty()
            && let Some(r) = (file & board.rooks() & board.by_color(us)).first()
            && board.attacks_from(r).contains(target)
        {
            spans.extend([
                text(format!(
                    " After {}, the {}-file opens for the rook on ",
                    san_of(c.after, &uci_of(take))?.0,
                    target.file()
                )),
                square(r),
                text("."),
            ]);
            score = 57;
        }
    }
    for bishop in b.bishops() & b.by_color(us) {
        if let Some(t) = ((b.attacks_from(bishop) & !c.before.board().attacks_from(bishop))
            & theirs
            & !b.pawns())
        .first()
        {
            spans.extend([
                text(" It also opens the diagonal from "),
                square(bishop),
                text(" to "),
                square(t),
                text("."),
            ]);
            score = 59;
            break;
        }
    }
    Some(Candidate::new("pawn break", score, spans).mark(c.to, target))
}

// Only compare a real threat in the null-move position with the identical
// attempt after the move. Never pass out of check or fabricate a forced line.
pub(super) fn prevent(c: &PositionChange<'_>) -> Option<Candidate> {
    if c.after.is_check() || c.played.is_capture() || c.before.is_check() {
        return None;
    }
    let old = c.before.clone().swap_turn().ok()?;
    let king = old.board().king_of(c.moved.color)?;
    for m in old.legal_moves() {
        let src = m.from()?;
        let mut check = old.clone();
        check.play_unchecked(m);
        if !check.is_check() {
            continue;
        }
        let uci = uci_of(m);
        if check.is_checkmate() {
            if helpers::mating_reply(c.after).is_some() {
                return None;
            }
            let san = san_of(&old, &uci)?.0;
            let mut spans = vec![text(format!("this prevents {san}."))];
            let mut line = vec![uci_of(c.played)];
            if let Some(attempt) = move_in(c.after, &uci) {
                let next = c.after.clone().play(attempt).ok()?;
                if next.is_check() {
                    let reply = next
                        .legal_moves()
                        .into_iter()
                        .min_by_key(|r| (r.to() != c.from, r.role() != Role::King))?;
                    let answer = uci_of(reply);
                    let how = if reply.role() == Role::King && !reply.is_capture() {
                        "gives the king an escape"
                    } else if reply.is_capture() {
                        "captures the attacker"
                    } else {
                        "blocks the check"
                    };
                    spans.push(text(format!(
                        " After {}, {} {how}.",
                        san_of(c.after, &uci)?.0,
                        san_of(&next, &answer)?.0
                    )));
                    line.extend([uci, answer]);
                }
            }
            return Some(Candidate::new("mate defence", 97, spans).replay(line));
        }
        if check.is_game_over()
            || m.role() != Role::Knight
            || !check.board().attacks_from(m.to()).contains(king)
        {
            continue;
        }
        let targets = check.board().attacks_from(m.to())
            & (check.board().queens() | check.board().rooks())
            & check.board().by_color(c.moved.color);
        for t in targets {
            if !check.legal_moves().into_iter().all(|r| {
                let mut next = check.clone();
                next.play_unchecked(r);
                next.capture_moves().into_iter().any(|cap| {
                    cap.from() == Some(m.to())
                        && cap.to() == t
                        && capture_gain(&next, cap) > r.capture().map_or(0, helpers::value)
                })
            }) {
                continue;
            }
            let Some(retry) = move_in(c.after, &uci) else {
                continue;
            };
            let next = c.after.clone().play(retry).ok()?;
            if !next.is_check() || next.board().piece_at(t) != old.board().piece_at(t) {
                continue;
            }
            if let Some(answer) = next.capture_moves().into_iter().find(|r| {
                r.to() == m.to() && r.from() == Some(c.to) && capture_gain(&next, *r) >= 0
            }) {
                let spans = vec![
                    text(format!(
                        "this stops the knight fork from {}. After {}, {} takes the knight and saves the {} on ",
                        src,
                        san_of(c.after, &uci)?.0,
                        san_of(&next, &uci_of(answer))?.0,
                        piece_name(next.board().role_at(t)?)
                    )),
                    square(t),
                    text("."),
                ];
                return Some(
                    Candidate::new("fork defence", 84, spans)
                        .mark(c.to, m.to())
                        .replay(vec![uci_of(c.played), uci, uci_of(answer)]),
                );
            }
        }
    }
    stop_advance(c, &old)
}

// A quiet block or a new guard can stop a passed pawn or make an
// otherwise safe seventh-rank invasion fail to a concrete capture.
fn stop_advance(c: &PositionChange<'_>, old: &Chess) -> Option<Candidate> {
    let side = old.turn();
    let b = old.board();
    let guards = c.after.board().attacks_from(c.to) | Bitboard::from(c.to);
    for m in old.legal_moves() {
        let from = m.from()?;
        let to = m.to();
        if m.is_capture() || !guards.contains(to) {
            continue;
        }
        let promotion = m.promotion() == Some(Role::Queen);
        let rook =
            m.role() == Role::Rook && relative_rank(side, to) == 6 && relative_rank(side, from) < 6;
        if !(promotion || rook) {
            continue;
        }
        let mut next = old.clone();
        next.play_unchecked(m);
        if has_sound_capture_on(&next, to) {
            continue;
        }
        let uci = uci_of(m);
        let mut line = vec![uci_of(c.played)];
        let mut spans = vec![];
        if promotion
            && c.to == to
            && !c
                .after
                .legal_moves()
                .iter()
                .any(|r| r.from() == Some(from) && r.promotion().is_some())
        {
            spans.extend([
                text(format!(
                    "the {} blockades the pawn on ",
                    piece_name(c.moved.role)
                )),
                square(from),
                text(" and prevents promotion on "),
                square(to),
                text("."),
            ]);
        } else if let Some(retry) = move_in(c.after, &uci) {
            if retry.is_capture()
                || (rook
                    && !next.is_check()
                    && (next.board().attacks_from(to) & b.by_color(!side) & !b.kings()).is_empty())
            {
                continue;
            }
            let actual = c.after.clone().play(retry).ok()?;
            let Some(answer) = actual
                .capture_moves()
                .into_iter()
                .find(|r| r.to() == to && r.from() == Some(c.to) && capture_gain(&actual, *r) > 0)
            else {
                continue;
            };
            let take = uci_of(answer);
            spans.extend([
                text(format!("the {} now guards ", piece_name(c.moved.role))),
                square(to),
                text(format!(
                    ". If {}, {} takes the {}.",
                    san_of(c.after, &uci)?.0,
                    san_of(&actual, &take)?.0,
                    if promotion {
                        "new queen"
                    } else {
                        "invading rook"
                    }
                )),
            ]);
            line.extend([uci, take]);
        } else {
            continue;
        }
        let rank = if promotion { 83 } else { 56 };
        return Some(
            Candidate::new("entry defence", rank, spans)
                .mark(c.to, to)
                .replay(line),
        );
    }
    None
}

pub(super) fn danger(c: &PositionChange<'_>, ctx: &PlyCtx) -> Option<Candidate> {
    let (_, best) = ctx.best.as_ref()?;
    let alt = c.before.clone().play(move_in(c.before, best)?).ok()?;
    if matches!(c.moved.role, Role::Knight | Role::Bishop)
        && post(c.before, c.from, c.moved.color).is_some()
        && alt.board().piece_at(c.from) == Some(c.moved)
        && !has_sound_capture_on(&alt, c.from)
        && !c.played.is_capture()
        && !c.before.is_check()
    {
        return Some(Candidate::new(
            "outpost",
            45,
            vec![
                text(format!(
                    "the {} leaves its pawn-supported outpost on ",
                    piece_name(c.moved.role)
                )),
                square(c.from),
                text(". The alternative keeps it there."),
            ],
        ));
    }
    let (san, uci) = ctx.engine_reply.as_ref()?;
    let reply = move_in(c.after, uci)?;
    let next = c.after.clone().play(reply).ok()?;
    if !next.is_check() || next.is_checkmate() || c.before.is_check() || c.after.is_check() {
        return None;
    }
    let old = c.before.clone().swap_turn().ok()?;
    for p in [&old, &alt] {
        if let Some(m) = move_in(p, uci)
            && p.clone().play(m).ok()?.is_check()
        {
            return None;
        }
    }
    let king = c.after.board().king_of(c.moved.color)?;
    let checker = next.checkers().first()?;
    let role = piece_name(next.board().role_at(checker)?);
    let mut spans = vec![
        text("this opens a route to the king on "),
        square(king),
        text(format!(". After {san}, the {role} on ")),
        square(checker),
        text(" gives check."),
    ];
    if c.moved.role == Role::Pawn && c.from.distance(king) == 1 {
        spans[0] = text("the pawn leaves the shield around the king on ")
    }
    let flights = next
        .legal_moves()
        .into_iter()
        .filter(|m| m.role() == Role::King)
        .count();
    if flights == 0 {
        spans.push(text(" The king has no legal escape square."))
    }
    if flights == 1
        && let Some(escape) = next
            .legal_moves()
            .into_iter()
            .find(|m| m.role() == Role::King)
    {
        spans.extend([
            text(" The king can only move to "),
            square(escape.to()),
            text("."),
        ]);
    }
    Some(Candidate::new("king exposure", 74, spans).replay(vec![ctx.uci.clone(), uci.clone()]))
}
