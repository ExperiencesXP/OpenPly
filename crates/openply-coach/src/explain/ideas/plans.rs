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
            let (key, pool): (&str, &[&str]) = if c.played.is_castle() {
                (
                    "castle pressure",
                    &[
                        "castling brings the rook to {to}, adding pressure to the pinned {t}.",
                        "castling puts a rook on {to}, where it bears down on the pinned {t}.",
                        "the rook lands on {to} with castling and attacks the pinned {t}.",
                        "the king castles, and the rook on {to} now hits the pinned {t}.",
                    ],
                )
            } else {
                (
                    "rook pressure",
                    &[
                        "the rook moves to {to}, adding pressure to the pinned {t}.",
                        "the pinned {t} now has the rook on {to} to deal with.",
                        "from {to} the rook attacks the {t}, which is pinned.",
                        "the rook goes to {to} and leans on the pinned {t}.",
                        "the {t} is pinned, and now the rook on {to} attacks it.",
                    ],
                )
            };
            return Some(
                Candidate::new(
                    "rook pressure",
                    77,
                    c.say(
                        key,
                        pool,
                        vec![("to", at(to)), ("t", on(b.role_at(target)?, target))],
                    ),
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
                    c.say(
                        "rook support",
                        &[
                            "the rook on {to} supports the passed pawn on {p} from behind.",
                            "behind the passed pawn on {p}, the rook on {to} helps it forward.",
                            "the rook gets behind the passed pawn on {p}, to {to}.",
                            "rooks belong behind passed pawns, and from {to} this one backs the pawn on {p}.",
                            "from {to} the rook pushes the passed pawn on {p} from behind.",
                        ],
                        vec![("to", at(to)), ("p", at(pawn))],
                    ),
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
                c.say(
                    "invasion",
                    &[
                        "the rook reaches the seventh rank on {to} and attacks the pawn on {p} from the side.",
                        "a rook on the seventh rank: from {to} it attacks the pawn on {p}.",
                        "the rook gets in on {to}, where the pawn on {p} is a target from the side.",
                        "from {to}, on the seventh rank, the rook hits the pawn on {p}.",
                    ],
                    vec![("to", at(to)), ("p", at(pawn))],
                ),
            )
            .mark(to, pawn),
        );
    }
    if let Some(other) = (reach & file & b.rooks() & b.by_color(us)).first() {
        return Some(
            Candidate::new(
                "doubling",
                49,
                c.say(
                    "doubling",
                    &[
                        "the rooks on {to} and {other} now back each other up on the {f}-file.",
                        "both rooks stand on the {f}-file now, on {to} and {other}.",
                        "the rook joins the one on {other}, so two rooks work together on the {f}-file.",
                        "the rook on {to} lines up with the rook on {other} on the {f}-file.",
                    ],
                    vec![
                        ("to", at(to)),
                        ("other", at(other)),
                        ("f", text(to.file().to_string()).into()),
                    ],
                ),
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
    let mut parts = vec![
        ("to", at(to)),
        ("kind", word(kind)),
        ("f", text(to.file().to_string()).into()),
    ];
    let spans = if let Some(rival) = (reach & file & enemy & b.rooks()).first() {
        parts.push(("rival", at(rival)));
        c.say(
            "contested file",
            &[
                "the rook on {to} contests the {kind} {f}-file with the rook on {rival}.",
                "the rook on {to} faces the rook on {rival} on the {kind} {f}-file.",
                "the {kind} {f}-file is disputed: the rook on {to} stands opposite the rook on {rival}.",
                "from {to} the rook challenges the rook on {rival} for the {kind} {f}-file.",
            ],
            parts,
        )
    } else {
        let mut pool = vec![
            "the rook on {to} occupies the {kind} {f}-file.",
            "the rook takes up the {kind} {f}-file from {to}.",
            "the {kind} {f}-file has a rook on it now, on {to}.",
            "from {to} the rook looks along the {kind} {f}-file.",
        ];
        if let Some(pawn) = (reach & file & enemy & b.pawns()).first() {
            parts.push(("pawn", at(pawn)));
            pool.extend([
                "along the {kind} {f}-file, the rook on {to} looks at the pawn on {pawn}.",
                "the rook on {to} has the {kind} {f}-file, with the pawn on {pawn} at the end of it.",
            ]);
        }
        c.say("rook file", &pool, parts)
    };
    Some(Candidate::new("rook file", 40, spans))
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
    let mut spans = c.say(
        "outpost",
        &[
            "the {p} occupies an outpost on {to}. The pawn on {g} supports it and no opposing pawn on either adjacent file can drive it away.",
            "the {p} has an outpost on {to}: the pawn on {g} holds it there, and no enemy pawn can chase it off.",
            "the {p} settles on an outpost on {to}, backed by the pawn on {g} and out of reach of the enemy pawns.",
            "with the pawn on {g} behind it, the {p} sits on an outpost on {to} that no enemy pawn can attack.",
        ],
        vec![
            ("p", piece(c.moved.role)),
            ("to", at(c.to)),
            ("g", at(pawn)),
        ],
    );
    let mut target = None;
    if let Some(s) = (b.attacks_from(c.to) & b.by_color(c.after.turn()) & !b.kings())
        .into_iter()
        .max_by_key(|s| b.role_at(*s).map(helpers::value))
    {
        copy::push_sentence(
            &mut spans,
            c.say(
                "outpost target",
                &[
                    "It attacks the {t}.",
                    "From there it attacks the {t}.",
                    "The {t} is in its sights.",
                    "It also hits the {t}.",
                ],
                vec![("t", on(b.role_at(s)?, s))],
            ),
        );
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
    let mut parts = vec![("to", at(c.to)), ("t", at(target))];
    let mut spans = if let Some(s) = chain {
        parts.push(("s", at(s)));
        c.say(
            "chain break",
            &[
                "the pawn on {to} challenges the pawn on {t}, which supports the pawn on {s}.",
                "the pawn on {to} goes after the pawn on {t}, the one that holds up the pawn on {s}.",
                "the pawn on {s} relies on the pawn on {t}, and the pawn on {to} puts that support under pressure.",
                "to loosen the pawn on {s}, the pawn on {to} attacks its supporter on {t}.",
                "the pawn on {to} attacks the chain at {t}, the square that props up the pawn on {s}.",
            ],
            parts,
        )
    } else {
        c.say(
            "pawn break",
            &[
                "the pawn on {to} challenges the pawn on {t}.",
                "the pawn comes to {to} and asks the pawn on {t} a question.",
                "the pawn on {t} comes under attack from the pawn on {to}.",
                "there is tension in the pawns now, between {to} and {t}.",
                "{m} {m:attack|attacks} the pawn on {t} with the pawn on {to}.",
                "the pawns on {to} and {t} are now in contact.",
                "the pawn on {t} is put to the test by the pawn on {to}.",
                "with the pawn on {to}, a trade against the pawn on {t} is in the air.",
            ],
            parts,
        )
    };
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
            copy::push_sentence(
                &mut spans,
                c.say(
                    "break file",
                    &[
                        "After {san}, the {f}-file opens for the rook on {r}.",
                        "If {san}, the {f}-file opens up for the rook on {r}.",
                        "Taking with {san} would open the {f}-file for the rook on {r}.",
                        "The rook on {r} gets an open {f}-file after {san}.",
                    ],
                    vec![
                        ("san", text(san_of(c.after, &uci_of(take))?.0).into()),
                        ("f", text(target.file().to_string()).into()),
                        ("r", at(r)),
                    ],
                ),
            );
            score = 57;
        }
    }
    for bishop in b.bishops() & b.by_color(us) {
        if let Some(t) = ((b.attacks_from(bishop) & !c.before.board().attacks_from(bishop))
            & theirs
            & !b.pawns())
        .first()
        {
            copy::push_sentence(
                &mut spans,
                c.say(
                    "break diagonal",
                    &[
                        "It also opens the diagonal from {b} to {x}.",
                        "The bishop on {b} now has a clear line to the {t}.",
                        "The move also lets the bishop on {b} look at the {t}.",
                        "Behind it, the diagonal from {b} to the {t} is open.",
                    ],
                    vec![("b", at(bishop)), ("x", at(t)), ("t", on(b.role_at(t)?, t))],
                ),
            );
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
            let mut spans = c.say(
                "mate defence",
                &[
                    "this prevents {san}.",
                    "{san} was the threat, and this stops it.",
                    "the threat was {san}, and it is no longer mate.",
                    "{san} was coming, and this takes care of it.",
                    "it takes the sting out of {san}.",
                ],
                vec![("san", text(san).into())],
            );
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
                    copy::push_sentence(
                        &mut spans,
                        c.say(
                            "mate answer",
                            &[
                                "After {a}, {b} {how}.",
                                "Now {a} can be met by {b}, which {how}.",
                                "If {a}, then {b} {how}.",
                                "The answer to {a} is {b}: it {how}.",
                            ],
                            vec![
                                ("a", text(san_of(c.after, &uci)?.0).into()),
                                ("b", text(san_of(&next, &answer)?.0).into()),
                                ("how", word(how)),
                            ],
                        ),
                    );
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
                let spans = c.say(
                    "fork defence",
                    &[
                        "this stops the knight fork from {src}. After {a}, {b} takes the knight and saves the {t}.",
                        "the knight on {src} was ready to fork with {a}. Now {b} takes it and saves the {t}.",
                        "{a} would have been a fork, and now {b} takes the knight, so the {t} is safe.",
                        "a knight fork was in the air: {a} hits the king and the {t}. This prepares {b} as the answer.",
                    ],
                    vec![
                        ("src", at(src)),
                        ("a", text(san_of(c.after, &uci)?.0).into()),
                        ("b", text(san_of(&next, &uci_of(answer))?.0).into()),
                        ("t", on(next.board().role_at(t)?, t)),
                    ],
                );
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
        let spans;
        if promotion
            && c.to == to
            && !c
                .after
                .legal_moves()
                .iter()
                .any(|r| r.from() == Some(from) && r.promotion().is_some())
        {
            spans = c.say(
                "blockade",
                &[
                    "the {p} blockades the pawn on {from} and prevents promotion on {to}.",
                    "the {p} stands in front of the pawn on {from}, so it cannot promote on {to}.",
                    "with the {p} on {to}, the pawn on {from} has nowhere to go.",
                    "the pawn on {from} was one step from {to}, and the {p} gets there first.",
                ],
                vec![
                    ("p", piece(c.moved.role)),
                    ("from", at(from)),
                    ("to", at(to)),
                ],
            );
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
            spans = c.say(
                "entry guard",
                &[
                    "the {p} now guards {to}. If {a}, {b} takes the {x}.",
                    "{to} is under guard now: after {a}, {b} takes the {x}.",
                    "the {p} covers {to}, because {a} can now be answered by {b}, taking the {x}.",
                    "from {post} the {p} watches {to}. Should {a} come, {b} takes the {x}.",
                ],
                vec![
                    ("p", piece(c.moved.role)),
                    ("post", at(c.to)),
                    ("to", at(to)),
                    ("a", text(san_of(c.after, &uci)?.0).into()),
                    ("b", text(san_of(&actual, &take)?.0).into()),
                    (
                        "x",
                        word(if promotion {
                            "new queen"
                        } else {
                            "invading rook"
                        }),
                    ),
                ],
            );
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
        && let Some(guard) = post(c.before, c.from, c.moved.color)
        && alt.board().piece_at(c.from) == Some(c.moved)
        && !has_sound_capture_on(&alt, c.from)
        && !c.played.is_capture()
        && !c.before.is_check()
    {
        return Some(Candidate::new(
            "outpost",
            45,
            c.say(
                "outpost left",
                &[
                    "the {p} leaves its pawn-supported outpost on {from}. The alternative keeps it there.",
                    "the {p} had an outpost on {from}, held by the pawn on {g}, and gives it up here. The alternative keeps it there.",
                    "{from} was an outpost for the {p}, and this move leaves it behind. The alternative stays put.",
                    "on {from} the {p} had the pawn on {g} to support it and no enemy pawn to fear. The alternative lets it stay.",
                ],
                vec![
                    ("p", piece(c.moved.role)),
                    ("from", at(c.from)),
                    ("g", at(guard)),
                ],
            ),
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
    let role = next.board().role_at(checker)?;
    let (key, pool): (&str, &[&str]) = if c.moved.role == Role::Pawn && c.from.distance(king) == 1 {
        (
            "shield left",
            &[
                "the pawn leaves the shield around the king on {k}.",
                "the king on {k} has one pawn fewer in its shield now.",
                "the pawn on {from} was part of the shield around the king on {k}, and it has moved away.",
                "this takes a pawn from the shield in front of the king on {k}.",
            ],
        )
    } else {
        (
            "route opened",
            &[
                "this opens a route to the king on {k}.",
                "the way to the king on {k} is open now.",
                "this lets a check through to the king on {k}.",
                "the king on {k} can be reached after this.",
            ],
        )
    };
    let mut spans = c.say(key, pool, vec![("k", at(king)), ("from", at(c.from))]);
    copy::push_sentence(
        &mut spans,
        c.say(
            "exposed check",
            &[
                "After {san}, the {c} gives check.",
                "{O} can play {san}, with check from the {c}.",
                "The {c} gives check after {san}.",
                "The point is {san}: check from the {c}.",
            ],
            vec![("san", text(san).into()), ("c", on(role, checker))],
        ),
    );
    let flights = next
        .legal_moves()
        .into_iter()
        .filter(|m| m.role() == Role::King)
        .count();
    if flights == 0 {
        copy::push_sentence(
            &mut spans,
            c.say(
                "no flight",
                &[
                    "The king has no legal escape square.",
                    "The king itself cannot move then.",
                    "No square is free for the king after that.",
                    "The king then has nowhere to step.",
                ],
                Vec::new(),
            ),
        );
    }
    if flights == 1
        && let Some(escape) = next
            .legal_moves()
            .into_iter()
            .find(|m| m.role() == Role::King)
    {
        copy::push_sentence(
            &mut spans,
            c.say(
                "one flight",
                &[
                    "The king can only move to {e}.",
                    "The only square left for the king is {e}.",
                    "That leaves the king just {e}.",
                    "The king then has one square, {e}.",
                ],
                vec![("e", at(escape.to()))],
            ),
        );
    }
    Some(Candidate::new("king exposure", 74, spans).replay(vec![ctx.uci.clone(), uci.clone()]))
}
