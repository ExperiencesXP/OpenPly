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
            outcome = Some((true, 104));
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
                outcome = Some((false, 88));
                break;
            }
        }
    }
    let (mates, rank) = outcome?;
    let first = move_in(&ctx.after, line.get(1)?)?;
    let mut spans = Prose::new();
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
            spans = tell(
                ctx,
                "line fork",
                &[
                    "{a} forks the king and the {t}.",
                    "{a} is a fork: it hits the king and the {t}.",
                    "the danger is {a}, a fork of the king and the {t}.",
                    "a knight fork decides it: {a} attacks the king and the {t} together.",
                ],
                vec![
                    ("a", text(san_of(&ctx.after, attack)?.0).into()),
                    ("t", on(victim, target)),
                ],
            );
        }
    }
    let (key, pool): (&str, &[&str]) = if mates {
        (
            "line mate",
            &[
                "in this line, {line} ends in checkmate.",
                "one way it can end is {line}, which is checkmate.",
                "the line {line} finishes in checkmate.",
                "play it out: {line} is checkmate.",
            ],
        )
    } else {
        (
            "line loss",
            &[
                "in this line, {line} costs {m} {n} points of material.",
                "after {line}, {m} {m:have|has} given up {n} points of material.",
                "the line {line} wins {n} points of material for {o}.",
                "one way it goes wrong is {line}, at a cost of {n} points of material.",
            ],
        )
    };
    let outcome = tell(
        ctx,
        key,
        pool,
        vec![
            ("line", text(sans.join(" ")).into()),
            ("n", number(-balance)),
        ],
    );
    if spans.is_empty() {
        spans = outcome;
    } else {
        copy::push_sentence(&mut spans, outcome);
    }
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
    let san = san_of(&ctx.after, &uci_of(cap))?.0;
    let guard = b.attacks_to(victim, ctx.moved.color, b.occupied()).first();
    let next = ctx.after.clone().play(cap).ok()?;
    let (key, pool): (&str, &[&str]) = match guard {
        Some(guard)
            if next
                .capture_moves()
                .iter()
                .any(|r| r.to() == victim && r.from() == Some(guard)) =>
        {
            (
                "loose guarded",
                &[
                    "the {t} is defended by the {g}, but {san} still gains material in the exchange.",
                    "the {g} protects the {t}, but not well enough: {san} wins material.",
                    "{san} wins material, even with the {g} defending the {t}.",
                    "count the exchange on {v}: {san} comes out ahead, although the {g} defends the {t}.",
                ],
            )
        }
        Some(_) => (
            "loose false guard",
            &[
                "the {t} can be taken with {san}. The {g} cannot recapture.",
                "the {g} looks like a defender of the {t}, but it cannot take back after {san}.",
                "{san} takes the {t}, and the {g} is not able to recapture.",
                "the {t} only seems to be protected: after {san} the {g} cannot take back.",
            ],
        ),
        None => (
            "loose alone",
            &[
                "the {t} is undefended and {san} takes it.",
                "nothing defends the {t}, so {san} simply takes it.",
                "the {t} has no defender, and {san} picks it up.",
                "{san} takes the {t} for free, because nothing protects it.",
                "the {t} stands without a defender: {san} takes it.",
            ],
        ),
    };
    let guard = guard.unwrap_or(victim);
    let spans = tell(
        ctx,
        key,
        pool,
        vec![
            ("t", on(role, victim)),
            ("v", at(victim)),
            ("g", on(b.role_at(guard)?, guard)),
            ("san", text(san).into()),
        ],
    );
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
            c.say(
                "no stalemate",
                &[
                    "it avoids stalemate by leaving {san} available.",
                    "it keeps the game alive: {san} is still a legal move.",
                    "{o} still {o:have|has} {san} there, so it is not stalemate.",
                    "it leaves {o} the move {san}, so there is no stalemate.",
                ],
                vec![("san", text(san_of(c.after, &uci_of(reply))?.0).into())],
            ),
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
        spans = Some(c.say(
            "capture prevented",
            &[
                "it prevents {san} and keeps the {t} safe from that capture.",
                "it rules out {san}, so the {t} stays safe from that capture.",
                "after it, {san} is not possible, and the {t} survives.",
                "the {t} is safer there, because {san} is no longer possible.",
            ],
            vec![("san", text(san).into()), ("t", on(role, mv.to()))],
        ))
    } else if then.is_check()
        && !then.is_checkmate()
        && !c.after.is_check()
        && !retry.is_some_and(|r| {
            let mut next = c.after.clone();
            next.play_unchecked(r);
            next.is_check()
        })
    {
        spans = Some(c.say(
            "check prevented",
            &[
                "it prevents the check {san}.",
                "it does not allow the check {san}.",
                "after it, {o} {o:do|does} not have the check {san}.",
                "it takes away the check {san}.",
            ],
            vec![("san", text(san).into())],
        ))
    } else if mv.role() == Role::Rook
        && relative_rank(ctx.after.turn(), mv.to()) == 6
        && retry.is_none()
        && !c.after.is_check()
    {
        spans = Some(c.say(
            "entry prevented",
            &[
                "it blocks the rook’s entry on {to}.",
                "it keeps the rook out of {to}.",
                "it closes the way to {to} for the rook.",
                "after it, the rook does not get in on {to}.",
            ],
            vec![("to", at(mv.to()))],
        ))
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
                    c.say(
                        "counter",
                        &[
                            "now {a} would allow {b}, taking the {t}.",
                            "there, {a} runs into {b}, which takes the {t}.",
                            "it has an answer to {a}: {b} takes the {t}.",
                            "after it, {a} fails to {b}, which takes the {t}.",
                        ],
                        vec![
                            ("a", text(san_of(c.after, uci)?.0).into()),
                            ("b", text(san_of(&next, &take)?.0).into()),
                            ("t", on(r.role(), r.to())),
                        ],
                    ),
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
                    c.say(
                        "saved target",
                        &[
                            "in the line {line}, the {t} stays on the board. The played line allows {x}.",
                            "the {t} survives the line {line}, while the move played allows {x}.",
                            "it keeps the {t}: compare {line} with the game, where {x} can follow.",
                            "the {t} is still there after {line}. The move played allows {x}.",
                        ],
                        vec![
                            ("line", text(short.join(" ")).into()),
                            ("t", on(role, t)),
                            ("x", text(san_of(&played, a)?.0).into()),
                        ],
                    ),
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
