use super::*;

/// A legal continuation is an example, never proof that every response loses.
/// Count exchanges from the original diagram, including the played capture.
pub(super) fn punishment(ctx: &PlyCtx) -> Option<Candidate> {
    if ctx.reply_line.len() < 3
        || ctx.punish.is_some()
        || ctx.mate_reply.is_some()
        || !ctx.has_better_move()
    {
        return None;
    }
    let mut at = ctx.before.clone();
    let mut balance = 0;
    let mut line = vec![];
    let mut sans = vec![];
    let mut outcome = None;
    for (i, u) in std::iter::once(&ctx.uci)
        .chain(&ctx.reply_line)
        .take(8)
        .enumerate()
    {
        let mv = move_in(&at, u)?;
        let sign = if i % 2 == 0 { 1 } else { -1 };
        balance += sign
            * (mv.capture().map_or(0, helpers::value)
                + mv.promotion().map_or(0, |r| helpers::value(r) - 1));
        if i > 0 {
            sans.push(san_of(&at, u)?.0);
        }
        line.push(u.clone());
        at.play_unchecked(mv);
        if at.is_checkmate() {
            if i % 2 == 0 {
                return None;
            }
            outcome = Some(("ends in checkmate".to_owned(), 104));
            break;
        }
        if at.is_game_over() {
            return None;
        }
        if i >= 3 && i % 2 == 1 && balance <= -2 && (mv.is_capture() || mv.promotion().is_some()) {
            let recovered = at
                .capture_moves()
                .into_iter()
                .map(|m| capture_gain(&at, m))
                .max()
                .unwrap_or(0);
            if balance + recovered.max(0) <= -2
                && !at.legal_moves().iter().any(|m| m.promotion().is_some())
            {
                outcome = Some((
                    format!(
                        "costs {} {} points of material",
                        ctx.mover().lower,
                        -balance
                    ),
                    88,
                ));
                break;
            }
        }
    }
    let (ending, rank) = outcome?;
    let first = move_in(&ctx.after, line.get(1)?)?;
    let mut spans = vec![];
    // Name the actual fork and its second victim, but only on the line where
    // the same knight goes on to take it after the check.
    if let [_, attack, answer, finish] = line.as_slice()
        && first.role() == Role::Knight
    {
        let checked = ctx.after.clone().play(first).ok()?;
        let next = checked.clone().play(move_in(&checked, answer)?).ok()?;
        let capture = move_in(&next, finish)?;
        let target = capture.to();
        if checked.is_check()
            && checked.checkers().contains(first.to())
            && capture.from() == Some(first.to())
            && checked.board().attacks_from(first.to()).contains(target)
            && checked.board().piece_at(target) == next.board().piece_at(target)
            && let Some(victim) = capture.capture()
        {
            spans.extend([
                text(format!(
                    "{} forks the king and the {} on ",
                    san_of(&ctx.after, attack)?.0,
                    piece_name(victim)
                )),
                square(target),
                text(". In this line, "),
            ]);
        }
    }
    if spans.is_empty() {
        spans.push(text("in this line, "))
    }
    spans.push(text(format!("{} {ending}.", sans.join(" "))));
    let mut idea = Candidate::new("continuation", rank, spans).replay(line);
    if let Some(from) = first.from()
        && from != first.to()
    {
        idea.arrows.push(Arrow {
            from: from.to_string(),
            to: first.to().to_string(),
            color: ArrowColor::Blue,
        });
    }
    Some(idea)
}

pub(super) fn loose(ctx: &PlyCtx) -> Option<Candidate> {
    let (role, victim, attacker) = ctx.own_loose?;
    let b = ctx.after.board();
    let cap = ctx
        .after
        .capture_moves()
        .into_iter()
        .find(|m| m.from() == Some(attacker) && m.to() == victim)?;
    let gain = capture_gain(&ctx.after, cap);
    if gain <= 0 {
        return None;
    }
    let mut spans = vec![
        text(format!("the {} on ", piece_name(role))),
        square(victim),
    ];
    let san = san_of(&ctx.after, &uci_of(cap))?.0;
    if let Some(guard) = b.attacks_to(victim, ctx.moved.color, b.occupied()).first() {
        let next = ctx.after.clone().play(cap).ok()?;
        if next
            .capture_moves()
            .iter()
            .any(|r| r.to() == victim && r.from() == Some(guard))
        {
            spans.extend([
                text(format!(
                    " is defended by the {} on ",
                    piece_name(b.role_at(guard)?)
                )),
                square(guard),
                text(format!(", but {san} still gains material in the exchange.")),
            ]);
        } else {
            spans.push(text(format!(
                " can be taken with {san}. The {} on {guard} cannot recapture.",
                piece_name(b.role_at(guard)?)
            )))
        }
    } else {
        spans.push(text(format!(" is undefended and {san} takes it.")))
    }
    Some(Candidate::new("loose piece", 87, spans))
}

pub(super) fn contrast(ctx: &PlyCtx, c: &PositionChange<'_>) -> Option<Candidate> {
    if !ctx.class.retry_eligible() {
        return None;
    }
    if ctx.after.is_stalemate() && !c.after.is_game_over() {
        let reply = c.after.legal_moves().into_iter().next()?;
        return Some(Candidate::new(
            "avoid stalemate",
            102,
            vec![text(format!(
                "it avoids stalemate by leaving {} available.",
                san_of(c.after, &uci_of(reply))?.0
            ))],
        ));
    }
    let (san, uci) = ctx.engine_reply.as_ref()?;
    let mv = move_in(&ctx.after, uci)?;
    let then = ctx.after.clone().play(mv).ok()?;
    let retry = move_in(c.after, uci);
    // Look for the same piece surviving both the attempted tactic on the
    // alternative board and the engine's actual line, at matching depth.
    if let Some(idea) = saved_target(ctx, c) {
        return Some(idea);
    }
    let mut spans = None;
    if let Some(role) = mv.capture()
        && !mv.is_en_passant()
        && capture_gain(&ctx.after, mv) > 0
        && retry.is_none()
        && c.after.board().piece_at(mv.to()) == ctx.after.board().piece_at(mv.to())
        && !has_sound_capture_on(c.after, mv.to())
        && !c.after.is_check()
    {
        spans = Some(vec![
            text(format!(
                "it prevents {san} and keeps the {} on ",
                piece_name(role)
            )),
            square(mv.to()),
            text(" safe from that capture."),
        ])
    } else if then.is_check()
        && !then.is_checkmate()
        && !c.after.is_check()
        && !retry.is_some_and(|r| {
            let mut next = c.after.clone();
            next.play_unchecked(r);
            next.is_check()
        })
    {
        spans = Some(vec![text(format!("it prevents the check {san}."))])
    } else if mv.role() == Role::Rook
        && relative_rank(ctx.after.turn(), mv.to()) == 6
        && retry.is_none()
        && !c.after.is_check()
    {
        spans = Some(vec![
            text("it blocks the rook’s entry on "),
            square(mv.to()),
            text("."),
        ])
    } else if let Some(r) = retry
        && !r.is_capture()
        && !r.is_castle()
        && r.promotion().is_none()
        && !c.after.is_check()
    {
        let next = c.after.clone().play(r).ok()?;
        if !has_sound_capture_on(&then, mv.to())
            && let Some(cap) = next
                .capture_moves()
                .into_iter()
                .find(|m| m.to() == mv.to() && capture_gain(&next, *m) > 0)
        {
            let take = uci_of(cap);
            return Some(
                Candidate::new(
                    "counter",
                    85,
                    vec![
                        text(format!(
                            "now {} would allow {}, taking the {} on ",
                            san_of(c.after, uci)?.0,
                            san_of(&next, &take)?.0,
                            piece_name(r.role())
                        )),
                        square(r.to()),
                        text("."),
                    ],
                )
                .replay(vec![uci_of(c.played), uci.clone(), take]),
            );
        }
    }
    Some(Candidate::new("contrast", 83, spans?))
}

// Compare equal-length prefixes. A move of the victim or an intervening
// exchange invalidates a square-based comparison, so omit the claim.
fn saved_target(ctx: &PlyCtx, c: &PositionChange<'_>) -> Option<Candidate> {
    if ctx.reply_line.len() < 3 || ctx.best_pv.len() < 4 {
        return None;
    }
    let mut played = ctx.after.clone();
    let mut best = c.after.clone();
    let mut stationary =
        ctx.before.board().by_color(ctx.before.turn()) & !ctx.before.board().pawns();
    for mv in [c.played, move_in(&ctx.before, &ctx.uci)?] {
        if mv.is_castle() {
            return None;
        }
        stationary.discard(mv.from()?);
    }
    for (i, (a, b)) in ctx
        .reply_line
        .iter()
        .zip(ctx.best_pv.iter().skip(1))
        .enumerate()
    {
        let attack = move_in(&played, a)?;
        let defence = move_in(&best, b)?;
        if attack.is_castle() || defence.is_castle() {
            return None;
        }
        let t = attack.to();
        if i >= 2
            && i % 2 == 0
            && stationary.contains(t)
            && let Some(role) = attack.capture()
            && capture_gain(&played, attack) >= 2
            && defence.to() != t
            && !has_sound_capture_on(&best, t)
            && best.board().piece_at(t) == played.board().piece_at(t)
        {
            let mut short = Vec::new();
            let mut at = c.after.clone();
            for u in &ctx.best_pv[1..=i + 1] {
                short.push(san_of(&at, u)?.0);
                at.play_unchecked(move_in(&at, u)?);
            }
            return Some(
                Candidate::new(
                    "saved target",
                    90,
                    vec![
                        text(format!(
                            "in the line {}, the {} on ",
                            short.join(" "),
                            piece_name(role)
                        )),
                        square(t),
                        text(format!(
                            " stays on the board. The played line allows {}.",
                            san_of(&played, a)?.0
                        )),
                    ],
                )
                .replay(ctx.best_pv[..=i + 1].to_vec()),
            );
        }
        for mv in [attack, defence] {
            stationary.discard(mv.from()?);
            stationary.discard(mv.to());
        }
        played.play_unchecked(attack);
        best.play_unchecked(defence);
    }
    None
}
