//! The patterns that need a look at the reply before they can be named: double and discovered
//! checks, a removed, drawn-away or blocked defender, a lured piece, an in-between check, a
//! desperado, X-ray support, a battery and zugzwang.
//!
//! # What makes a claim true
//!
//! A pattern that promises material is reported only when the promise survives *every* legal
//! reply: whatever the opponent does, the mover ends at least [`WORTH`] points up or gives mate
//! ([`holds`]). A gain is what the last capture takes, less the most the opponent can take back
//! anywhere on the board ([`net`]), so a second loose piece of the mover's counts against it. This
//! looks no further than that, so a slow counterattack can still be missed; the engine's grade
//! decides whether the coach praises the move at all.
//!
//! The patterns that only state a fact (double check, discovered check, X-ray support, a battery's
//! threat) check that fact with legal moves.
//!
//! Every detector starts with attack maps and generates moves only when the shape is there, because
//! this runs over whole archives.
//!
//! # Squares
//!
//! | id | squares |
//! |---|---|
//! | `double_check` | the moved piece, the other checker, the king |
//! | `discovered_check` | the checker, the king, the moved piece, and a piece it also wins |
//! | `removed_defender` | the moved piece, the defender it takes or hits, what that one guarded |
//! | `deflection` | the moved piece, the defender, what it guards; for a mate the mating square and piece |
//! | `decoy` | the moved piece, the lured piece, the next move's square and origin, and a fork's other target |
//! | `interference` | the moved piece, the blocked defender, what it guarded |
//! | `intermezzo` | the checking piece, the piece that still falls |
//! | `desperado` | the moved piece |
//! | `x_ray` | the supporting piece, the enemy piece in between, the supported piece |
//! | `battery` | the front piece, the rear piece, the target; the target twice for a mate |
//! | `zugzwang` | the enemy king |

use super::{Motif, en_prise, fork, play, sq, value, with_turn};
use openply_analysis::see::{self, capture_gain};
use shakmaty::attacks::{between, ray};
use shakmaty::{
    Bitboard, CastlingMode, Chess, Color, EnPassantMode, FromSetup, Move, Piece, Position, Role,
    Square,
};

/// Fewer points than this are a pawn or a trade of like for like, not a tactic.
const WORTH: i32 = 2;
/// The value of a mate, above anything material can add up to.
const MATE: i32 = 1_000;
/// Zugzwang is only looked for when the opponent has this few moves.
const FEW_MOVES: usize = 8;

/// Whether `id` belongs to this module. All of them are created by the move they are reported for.
pub(crate) fn is_pattern(id: &str) -> bool {
    matches!(
        id,
        "double_check"
            | "discovered_check"
            | "removed_defender"
            | "deflection"
            | "decoy"
            | "interference"
            | "intermezzo"
            | "desperado"
            | "x_ray"
            | "battery"
            | "zugzwang"
    )
}

/// One move with both positions around it.
struct Turn<'a> {
    before: &'a Chess,
    after: &'a Chess,
    mv: Move,
    from: Square,
    to: Square,
    us: Color,
    them: Color,
    /// What the move itself took.
    taken: i32,
}

pub(super) fn created(before: &Chess, after: &Chess, mv: Move, out: &mut Vec<Motif>) {
    let Some(from) = mv.from() else { return };
    if after.is_game_over() {
        return;
    }
    let us = before.turn();
    let t = Turn {
        before,
        after,
        mv,
        from,
        to: mv.to(),
        us,
        them: us.other(),
        taken: takes(mv),
    };
    out.extend(checks(&t));
    if mv.is_castle() {
        return;
    }
    let replies: Vec<Move> = after.legal_moves().into_iter().collect();
    let answered = replies.iter().any(|r| r.to() == t.to && r.is_capture());
    out.extend(removed_defender(&t));
    if answered {
        out.extend(deflection(&t, &replies));
        out.extend(decoy(&t, &replies));
        out.extend(desperado(&t));
        out.extend(x_ray(&t, &replies));
    }
    out.extend(interference(&t));
    out.extend(intermezzo(&t));
    out.extend(battery(&t));
    out.extend(zugzwang(&t, &replies));
}

/// Whether the mover wins one of the named pieces whatever the reply, wherever the piece goes: what a
/// skewer or a trapped piece needs before the coach leads with it.
pub(crate) fn wins_one_of(after: &Chess, targets: &[Square]) -> bool {
    let replies = after.legal_moves();
    !replies.is_empty()
        && replies.into_iter().all(|reply| {
            play(after, reply).is_some_and(|next| {
                targets.iter().any(|&target| {
                    let now = if reply.from() == Some(target) {
                        reply.to()
                    } else {
                        target
                    };
                    next.board().color_at(now) == Some(after.turn())
                        && wins_on(&next, now, WORTH + takes(reply))
                })
            })
        })
}

// ---------------------------------------------------------------------------------------------
// Proof
// ---------------------------------------------------------------------------------------------

/// What a move adds to its own side's material before any answer.
fn takes(mv: Move) -> i32 {
    mv.capture().map_or(0, value) + mv.promotion().map_or(0, |role| value(role) - 1)
}

fn mates(pos: &Chess, mv: Move) -> bool {
    play(pos, mv).is_some_and(|next| next.is_checkmate())
}

/// The points left after `mv` once the opponent has taken back the most it can, on any square.
fn net(pos: &Chess, mv: Move) -> i32 {
    let Some(next) = play(pos, mv) else {
        return -MATE;
    };
    let replies = next.legal_moves();
    if replies.is_empty() {
        return if next.is_check() { MATE } else { -MATE };
    }
    let mut back = 0;
    for reply in replies {
        if reply.promotion().is_some() {
            back = back.max(takes(reply));
        } else if reply.is_capture() {
            back = back.max(capture_gain(&next, reply));
        }
        if mates(&next, reply) {
            return -MATE;
        }
    }
    takes(mv) - back
}

/// Whether the side to move can win `need` points by taking on `target`.
fn wins_on(pos: &Chess, target: Square, need: i32) -> bool {
    pos.capture_moves()
        .into_iter()
        .any(|mv| mv.to() == target && takes(mv) >= need && net(pos, mv) >= need)
}

/// Whether the side to move can win `need` points anywhere, or give mate.
fn wins(pos: &Chess, need: i32) -> bool {
    let moves = pos.legal_moves();
    moves
        .iter()
        .any(|&mv| takes(mv) > 0 && takes(mv) >= need && net(pos, mv) >= need)
        || moves.iter().any(|&mv| mates(pos, mv))
}

/// Whether the mover ends `goal` points up after every legal reply to `after`, counting the
/// `taken` points it already has. `pays` answers whether the next move brings the points still
/// needed.
fn holds(after: &Chess, taken: i32, goal: i32, pays: impl Fn(&Chess, i32) -> bool) -> bool {
    let replies = after.legal_moves();
    !replies.is_empty()
        && replies.into_iter().all(|reply| {
            let need = goal - taken + takes(reply);
            play(after, reply)
                .is_some_and(|next| !next.is_game_over() && (need <= 0 || pays(&next, need)))
        })
}

/// The mover's own pieces worth naming as a target: not pawns, not the king.
fn is_target(piece: Option<Piece>, owner: Color) -> bool {
    piece.is_some_and(|p| p.color == owner && !matches!(p.role, Role::Pawn | Role::King))
}

/// The pieces of the opponent that only `guard` protects in `pos` and that the mover attacks.
fn wards(pos: &Chess, guard: Square, us: Color) -> impl Iterator<Item = Square> + '_ {
    let board = pos.board();
    let theirs = board.by_color(us.other()) & !(board.pawns() | board.kings());
    (board.attacks_from(guard) & theirs)
        .into_iter()
        .filter(move |&ward| {
            board.attacks_to(ward, us.other(), board.occupied()) == Bitboard::from(guard)
                && board.attacks_to(ward, us, board.occupied()).any()
        })
}

/// Whether no piece of its own side protects the piece on `square`.
fn unprotected(pos: &Chess, square: Square) -> bool {
    let board = pos.board();
    board
        .color_at(square)
        .is_some_and(|owner| board.attacks_to(square, owner, board.occupied()).is_empty())
}

fn motif(id: &'static str, squares: &[Square]) -> Motif {
    Motif {
        id,
        squares: squares.iter().map(|&s| sq(s)).collect(),
    }
}

// ---------------------------------------------------------------------------------------------
// Checks
// ---------------------------------------------------------------------------------------------

/// Two checkers at once, or one that the moved piece uncovered.
fn checks(t: &Turn<'_>) -> Option<Motif> {
    let checkers = t.after.checkers();
    if checkers.is_empty() || t.mv.is_castle() {
        return None;
    }
    let king = t.after.board().king_of(t.them)?;
    let other = (checkers & !Bitboard::from(t.to)).first()?;
    if checkers.contains(t.to) {
        return Some(motif("double_check", &[t.to, other, king]));
    }
    // An en passant capture can also open a line with the pawn it takes.
    if !between(other, king).contains(t.from) {
        return None;
    }
    let mut squares = vec![other, king, t.to];
    // The check costs the opponent a move: name the piece that move would have saved.
    let board = t.after.board();
    let mover = board.role_at(t.to).map_or(0, value);
    let mut targets: Vec<Square> = (board.attacks_from(t.to) & board.by_color(t.them))
        .into_iter()
        .filter(|&s| {
            is_target(board.piece_at(s), t.them)
                && (board.role_at(s).map_or(0, value) > mover
                    || board.attacks_to(s, t.them, board.occupied()).is_empty())
        })
        .collect();
    targets.sort_by_key(|&s| std::cmp::Reverse(board.role_at(s).map(value)));
    squares.extend(targets.into_iter().find(|&target| {
        holds(t.after, t.taken, t.taken + WORTH, |next, need| {
            board.piece_at(target) == next.board().piece_at(target)
                && next
                    .capture_moves()
                    .into_iter()
                    .any(|mv| mv.from() == Some(t.to) && mv.to() == target && net(next, mv) >= need)
        })
    }));
    Some(motif("discovered_check", &squares))
}

// ---------------------------------------------------------------------------------------------
// Defenders
// ---------------------------------------------------------------------------------------------

/// The move takes the only defender of a piece, or hits it so that defender and piece cannot both
/// be kept. In the first case the exchange on the defender's square must bring more than it would
/// on its own, or the defender was simply loose.
fn removed_defender(t: &Turn<'_>) -> Option<Motif> {
    if t.before.board().color_at(t.to) == Some(t.them) {
        let goal = |ward| {
            (unprotected(t.after, ward)
                && !en_prise(t.before, t.us, ward)
                && en_prise(t.after, t.us, ward))
            .then(|| WORTH.max(capture_gain(t.before, t.mv) + 1))
        };
        return wards(t.before, t.to, t.us)
            .filter(|&ward| goal(ward).is_some_and(|goal| wins_after_removal(t, ward, goal)))
            .map(|ward| motif("removed_defender", &[t.to, t.to, ward]))
            .next();
    }
    let board = t.after.board();
    let hit = board.attacks_from(t.to) & board.by_color(t.them) & !board.kings();
    let fresh = hit & !t.before.board().attacks_from(t.from);
    fresh.into_iter().find_map(|guard| {
        wards(t.after, guard, t.us)
            .filter(|&ward| {
                !en_prise(t.after, t.us, ward)
                    && en_prise(t.after, t.us, guard)
                    && holds(t.after, t.taken, t.taken + WORTH, |next, need| {
                        let still = |s: Square| next.board().piece_at(s) == board.piece_at(s);
                        still(ward) && wins_on(next, ward, need)
                            || still(guard) && wins_on(next, guard, need)
                    })
                    && falls_after_some_reply(t.after, guard, ward)
            })
            .map(|ward| motif("removed_defender", &[t.to, guard, ward]))
            .next()
    })
}

/// After every reply that takes back, the guarded piece itself falls.
fn wins_after_removal(t: &Turn<'_>, ward: Square, goal: i32) -> bool {
    let lost = t.after.board().piece_at(ward);
    t.after.legal_moves().into_iter().any(|r| r.to() == t.to)
        && holds(t.after, t.taken, goal, |next, need| {
            next.board().piece_at(ward) == lost && wins_on(next, ward, need)
                || next.board().color_at(t.to) == Some(t.us) && wins(next, need)
        })
}

/// Whether the piece on `guard` can move away and give up the one on `ward` by doing so.
pub(crate) fn falls_after_some_reply(after: &Chess, guard: Square, ward: Square) -> bool {
    after
        .legal_moves()
        .into_iter()
        .filter(|reply| reply.from() == Some(guard) && reply.to() != ward)
        .any(|reply| play(after, reply).is_some_and(|next| wins_on(&next, ward, WORTH)))
}

/// The moved piece can be taken, but the piece that takes it leaves something behind: a piece only
/// it guarded, or the square of a mate only it prevented.
fn deflection(t: &Turn<'_>, replies: &[Move]) -> Option<Motif> {
    let goal = WORTH.max(capture_gain(t.before, t.mv) + 1);
    for &reply in replies {
        if reply.to() != t.to || !reply.is_capture() {
            continue;
        }
        let guard = reply.from()?;
        let need = goal - t.taken + takes(reply);
        let ward = wards(t.before, guard, t.us).find(|&ward| {
            ward != t.to
                && !en_prise(t.before, t.us, ward)
                && wards(t.after, guard, t.us).any(|s| s == ward)
                && play(t.after, reply)
                    .is_some_and(|next| unprotected(&next, ward) && wins_on(&next, ward, need))
        });
        if let Some(ward) = ward {
            if holds(t.after, t.taken, goal, wins) {
                return Some(motif("deflection", &[t.to, guard, ward]));
            }
            continue;
        }
        // Only a real offer is worth a search for mate.
        if reply.role() == Role::King || capture_gain(t.after, reply) <= 0 {
            continue;
        }
        let next = play(t.after, reply)?;
        let mate = next.legal_moves().into_iter().find(|&mv| {
            mates(&next, mv) && {
                // The same move was there before, and only this defender could answer it.
                t.before.legal_moves().contains(&mv)
                    && play(t.before, mv).is_some_and(|tried| {
                        let answers = tried.legal_moves();
                        tried.is_check()
                            && !answers.is_empty()
                            && answers.iter().all(|a| a.from() == Some(guard))
                    })
            }
        });
        if let Some(mate) = mate
            && holds(t.after, t.taken, goal, wins)
        {
            return Some(motif("deflection", &[t.to, guard, mate.to(), mate.from()?]));
        }
    }
    None
}

/// A real offer whose taker is worse off on the new square: the king is mated there, or the next
/// move forks the lured piece and wins back more than was given.
fn decoy(t: &Turn<'_>, replies: &[Move]) -> Option<Motif> {
    // With many replies the offer can be declined at leisure, and the search below is not worth it.
    if !t.after.is_check() {
        return None;
    }
    let offered = t.after.board().role_at(t.to).map(value)?;
    for &reply in replies {
        if reply.to() != t.to || !reply.is_capture() || capture_gain(t.after, reply) <= 0 {
            continue;
        }
        let lured = reply.from()?;
        if !matches!(reply.role(), Role::King | Role::Queen | Role::Rook) {
            continue;
        }
        let next = play(t.after, reply)?;
        let moves = next.legal_moves();
        if reply.role() == Role::King
            && let Some(mate) = moves.iter().copied().find(|&mv| mates(&next, mv))
        {
            if !t
                .before
                .legal_moves()
                .into_iter()
                .any(|mv| mates(t.before, mv))
                && holds(t.after, t.taken, WORTH, wins)
            {
                return Some(motif("decoy", &[t.to, lured, mate.to(), mate.from()?]));
            }
            continue;
        }
        let up = t.taken - offered;
        let found = moves.into_iter().find_map(|mv| {
            let forked = play(&next, mv)?;
            let shape = fork(&next, &forked, mv)?;
            let squares: Vec<Square> = shape
                .squares
                .iter()
                .filter_map(|s| s.parse().ok())
                .collect();
            let other = *squares[1..].iter().find(|&&s| s != t.to)?;
            (squares[1..].contains(&t.to)
                && holds(&forked, up + takes(mv), WORTH, |last, need| {
                    wins_on(last, other, need) || wins_on(last, t.to, need)
                }))
            .then_some((mv, other))
        });
        if let Some((mv, other)) = found
            // Declining must not get away with less.
            && replies
                .iter()
                .filter(|&&r| r != reply)
                .all(|&r| play(t.after, r).is_some_and(|n| wins(&n, WORTH - t.taken + takes(r))))
        {
            return Some(motif("decoy", &[t.to, lured, mv.to(), mv.from()?, other]));
        }
    }
    None
}

/// The moved piece stands on the line between a defender and what it guarded.
fn interference(t: &Turn<'_>) -> Option<Motif> {
    let old = t.before.board();
    let sliders = old.by_color(t.them) & (old.bishops() | old.rooks() | old.queens());
    let blocked = old.attacks_to(t.to, t.them, old.occupied()) & sliders;
    let goal = || WORTH.max(capture_gain(t.before, t.mv) + 1);
    blocked.into_iter().find_map(|guard| {
        (guard != t.to).then_some(())?;
        wards(t.before, guard, t.us)
            .filter(|&ward| {
                between(guard, ward).contains(t.to)
                    && !en_prise(t.before, t.us, ward)
                    && wins_after_block(t, ward, goal())
            })
            .map(|ward| motif("interference", &[t.to, guard, ward]))
            .next()
    })
}

fn wins_after_block(t: &Turn<'_>, ward: Square, goal: i32) -> bool {
    let lost = t.after.board().piece_at(ward);
    if !unprotected(t.after, ward) {
        return false;
    }
    // Without a check in the way the piece must be up for grabs at once.
    let loose = t.after.is_check() || en_prise(t.after, t.us, ward);
    loose
        && holds(t.after, t.taken, goal, |next, need| {
            next.board().piece_at(ward) == lost && wins_on(next, ward, need) || wins(next, need)
        })
        && t.after.legal_moves().into_iter().any(|reply| {
            play(t.after, reply).is_some_and(|next| {
                next.board().piece_at(ward) == lost
                    && wins_on(&next, ward, WORTH.max(goal - t.taken + takes(reply)))
            })
        })
}

// ---------------------------------------------------------------------------------------------
// Timing
// ---------------------------------------------------------------------------------------------

/// A capture was there to be made; the move takes something with check first, and the capture is
/// still there after every reply.
fn intermezzo(t: &Turn<'_>) -> Option<Motif> {
    if !t.after.is_check() || t.taken == 0 {
        return None;
    }
    let board = t.before.board();
    let mut best: Option<(i32, Square)> = None;
    for mv in t.before.capture_moves() {
        let target = mv.to();
        if target == t.to || !is_target(board.piece_at(target), t.them) || takes(mv) < WORTH {
            continue;
        }
        let gain = net(t.before, mv);
        if gain >= WORTH && best.is_none_or(|(most, _)| gain > most) {
            best = Some((gain, target));
        }
    }
    let (gain, target) = best?;
    let piece = board.piece_at(target);
    holds(t.after, t.taken, gain + 1, |next, need| {
        next.board().piece_at(target) == piece && wins_on(next, target, need)
    })
    // `holds` waives the capture when the check alone paid enough; the claim names it, so ask again.
    .then(|| {
        t.after.legal_moves().into_iter().all(|reply| {
            play(t.after, reply).is_some_and(|next| {
                next.board().piece_at(target) == piece && wins_on(&next, target, WORTH)
            })
        })
    })
    .filter(|&still| still)
    .map(|_| motif("intermezzo", &[t.to, target]))
}

/// The moved piece was lost whatever the mover did, so it takes something on its way out.
fn desperado(t: &Turn<'_>) -> Option<Motif> {
    let old = t.before.board();
    let role = old.role_at(t.from)?;
    if t.taken == 0
        || matches!(role, Role::Pawn | Role::King)
        || t.before.is_check()
        || old.attacks_to(t.from, t.them, old.occupied()).is_empty()
    {
        return None;
    }
    let doomed = |pos: &Chess| {
        pos.capture_moves()
            .into_iter()
            .any(|mv| mv.to() == t.from && capture_gain(pos, mv) > WORTH)
    };
    (doomed(&with_turn(t.before, t.them)?)
        && see::is_trapped(t.before, t.from)
        && t.before
            .legal_moves()
            .into_iter()
            .filter(|mv| mv.from() != Some(t.from))
            .all(|mv| play(t.before, mv).is_some_and(|next| doomed(&next))))
    .then(|| motif("desperado", &[t.to]))
}

/// Every move the opponent has costs material or allows mate, and passing would cost nothing.
fn zugzwang(t: &Turn<'_>, replies: &[Move]) -> Option<Motif> {
    if t.after.is_check() || replies.len() > FEW_MOVES || t.taken > 0 {
        return None;
    }
    if !holds(t.after, 0, WORTH, wins) {
        return None;
    }
    // If the opponent could pass, nothing would be there to take, and no single move would win
    // something by force either.
    let pass = with_turn(t.after, t.us)?;
    let threat = wins(&pass, 1)
        || pass.legal_moves().into_iter().any(|mv| {
            play(&pass, mv)
                .is_some_and(|next| !next.is_game_over() && holds(&next, takes(mv), WORTH, wins))
        });
    if threat {
        return None;
    }
    Some(motif("zugzwang", &[t.after.board().king_of(t.them)?]))
}

// ---------------------------------------------------------------------------------------------
// Lines
// ---------------------------------------------------------------------------------------------

fn runs_along(role: Role, a: Square, b: Square) -> bool {
    let straight = a.file() == b.file() || a.rank() == b.rank();
    match role {
        Role::Queen => true,
        Role::Rook => straight,
        Role::Bishop => !straight,
        _ => false,
    }
}

/// The moved piece looks undefended, but the enemy piece that could take it would open the line of
/// the mover's piece behind it.
fn x_ray(t: &Turn<'_>, replies: &[Move]) -> Option<Motif> {
    let board = t.after.board();
    if board.attacks_to(t.to, t.us, board.occupied()).any() {
        return None;
    }
    let sliders = board.by_color(t.us) & (board.bishops() | board.rooks() | board.queens());
    let captures = || {
        replies
            .iter()
            .copied()
            .filter(|mv| mv.to() == t.to && mv.is_capture())
    };
    let found = captures().find_map(|mv| {
        let middle = mv.from()?;
        let next = play(t.after, mv)?;
        next.capture_moves()
            .into_iter()
            .filter(|back| back.to() == t.to)
            .filter_map(|back| back.from())
            .find(|&rear| {
                sliders.contains(rear)
                    && (between(rear, t.to) & board.occupied()) == Bitboard::from(middle)
            })
            .map(|rear| [rear, middle, t.to])
    })?;
    captures()
        .all(|mv| capture_gain(t.after, mv) <= 0)
        .then(|| motif("x_ray", &found))
}

/// Two of the mover's pieces now stand one behind the other, and the front one threatens a mate or
/// a capture that only works because of the piece behind it.
fn battery(t: &Turn<'_>) -> Option<Motif> {
    let board = t.after.board();
    let role = board.role_at(t.to)?;
    let sliders = board.by_color(t.us) & (board.bishops() | board.rooks() | board.queens());
    if t.after.is_check() || !sliders.contains(t.to) || t.mv.promotion().is_some() {
        return None;
    }
    let partners = board.attacks_from(t.to) & sliders;
    if partners.is_empty() {
        return None;
    }
    let mut pass: Option<Chess> = None;
    for partner in partners {
        let line = ray(t.to, partner);
        let runs = board
            .role_at(partner)
            .is_some_and(|other| runs_along(other, t.to, partner));
        // Moving along the line they already shared creates nothing.
        if !runs || !runs_along(role, t.to, partner) || line.contains(t.from) {
            continue;
        }
        for (front, rear) in [(t.to, partner), (partner, t.to)] {
            let ahead = board.attacks_from(front) & line & !between(front, rear);
            let targets = ahead & !Bitboard::from(rear);
            if targets.is_empty() {
                continue;
            }
            if pass.is_none() {
                pass = Some(with_turn(t.after, t.us)?);
            }
            let pass = pass.as_ref()?;
            for mv in pass.legal_moves() {
                if mv.from() != Some(front) || !targets.contains(mv.to()) {
                    continue;
                }
                let mate = mates(pass, mv);
                if !mate && !(is_target(board.piece_at(mv.to()), t.them) && net(pass, mv) >= WORTH)
                {
                    continue;
                }
                let works = |pos: Option<Chess>| {
                    pos.is_some_and(|pos| {
                        pos.legal_moves().contains(&mv)
                            && if mate {
                                mates(&pos, mv)
                            } else {
                                net(&pos, mv) >= WORTH
                            }
                    })
                };
                // The piece behind has to matter, the threat has to be new, and neither piece may
                // be there for the taking.
                if works(without(pass, rear))
                    || works(Some(t.before.clone()))
                    || t.after.capture_moves().into_iter().any(|take| {
                        (take.to() == front || take.to() == rear)
                            && capture_gain(t.after, take) >= 0
                    })
                {
                    continue;
                }
                let mut squares = vec![front, rear, mv.to()];
                if mate {
                    squares.push(mv.to());
                }
                return Some(motif("battery", &squares));
            }
        }
    }
    None
}

/// `pos` with one piece lifted off the board.
fn without(pos: &Chess, square: Square) -> Option<Chess> {
    let mut setup = pos.to_setup(EnPassantMode::Legal);
    setup.board.discard_piece_at(square);
    setup.ep_square = None;
    Chess::from_setup(setup, CastlingMode::Standard).ok()
}

#[cfg(test)]
mod tests;
