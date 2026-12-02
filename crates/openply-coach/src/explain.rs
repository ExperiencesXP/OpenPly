//! The longer explanation behind a note: the follow-up sentence after "why" and the extra rows in
//! the "More" section. Everything here is read straight off the board and the stored analysis, so
//! it names real pieces and squares and never guesses.

use openply_analysis::see::capture_gain;
use openply_core::{BlunderCause, MoveClass, Phase, Score};
use shakmaty::{Bitboard, Board, Chess, Color, File, Move, Piece, Position, Rank, Role, Square};

use crate::Span;
use crate::copy::{self, Slots, Varier};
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

/// Where the mover stands, in words a player uses. Read off expected points.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Standing {
    Lost,
    Worse,
    Level,
    Better,
    Winning,
}

/// At or above this expected score the mover is winning (about +3 on the Lichess curve).
const WINNING_EP: f64 = 0.75;
/// At or above this the mover is better (about +1).
const BETTER_EP: f64 = 0.60;
/// Above this and below `BETTER_EP` the game is level.
const LEVEL_EP: f64 = 0.40;
/// Above this and at or below `LEVEL_EP` the mover is worse; at or below it, lost.
const WORSE_EP: f64 = 0.25;

fn standing(ep: f64) -> Standing {
    if ep >= WINNING_EP {
        Standing::Winning
    } else if ep >= BETTER_EP {
        Standing::Better
    } else if ep > LEVEL_EP {
        Standing::Level
    } else if ep > WORSE_EP {
        Standing::Worse
    } else {
        Standing::Lost
    }
}

/// Moves to the mover's own forced mate, when the score is one.
fn mate_for(score: Score) -> Option<u64> {
    match score {
        Score::Mate(moves) if moves > 0 => Some(u64::from(moves.unsigned_abs())),
        _ => None,
    }
}

/// Moves to the opponent's forced mate, when the score is one.
fn mate_against(score: Score) -> Option<u64> {
    match score {
        Score::Mate(moves) if moves < 0 => Some(u64::from(moves.unsigned_abs())),
        _ => None,
    }
}

type Pool = (&'static str, &'static [&'static str], Slots);

/// One more sentence after "why", saying what the move did to the game: a winning position thrown
/// away, a mate allowed, an edge kept. The sentence is picked by how the mover's standing changed,
/// so a mate in one reads as a mate in one, not as two percentages. The exact numbers stay in the
/// "More" rows.
///
/// `why_key` is the pool the why sentence came from, so the two sentences never say the same
/// thing. Empty for book and forced moves, for moves that mate, and when nothing changed enough to
/// be worth a sentence.
pub(crate) fn follow_up(ctx: &PlyCtx, why_key: &str, varier: &mut Varier) -> Vec<Span> {
    if matches!(ctx.class, MoveClass::Book | MoveClass::Forced) || ctx.is_mate {
        return Vec::new();
    }
    let chosen = if ctx.class.retry_eligible() {
        error_stakes(ctx, why_key)
    } else if matches!(ctx.class, MoveClass::Brilliant | MoveClass::Great) {
        good_stakes(ctx)
    } else {
        None
    };
    let Some((key, pool, slots)) = chosen else {
        return Vec::new();
    };
    let usable: Vec<&'static str> = pool
        .iter()
        .copied()
        .filter(|t| copy::render(t, &slots).is_some())
        .collect();
    let hash = copy::hash(&ctx.game_id, ctx.ply, 0x4000_0004);
    let Some(rendered) = varier
        .pick(key, &usable, hash)
        .and_then(|t| copy::render(t, &slots))
    else {
        return Vec::new();
    };
    let mut spans = vec![text(" ")];
    for span in rendered {
        copy::push(&mut spans, span);
    }
    spans
}

/// What an error cost, in order of what matters most: a mate against the mover, a forced mate the
/// mover let go, then the change of standing.
fn error_stakes(ctx: &PlyCtx, why_key: &str) -> Option<Pool> {
    let before = standing(ctx.ep_before);
    let after = standing(ctx.ep_after);
    let mut slots = Slots::default();

    // The opponent can now mate.
    let mate_next = ctx.mate_reply.is_some() || mate_against(ctx.score_after) == Some(1);
    let against = if mate_next {
        Some(1)
    } else {
        mate_against(ctx.score_after)
    };
    if let Some(now) = against {
        // Already being mated: only a quicker mate is news.
        if let Some(was) = mate_against(ctx.score_before) {
            if now >= was {
                return None;
            }
            slots.n = was;
            slots.n2 = now;
            return Some(("stakes_mate_sooner", copy::STAKES_MATE_SOONER, slots));
        }
        if now == 1 {
            if why_key == crate::ply::WHY_MATE_IN_ONE_KEY {
                // The why sentence named the mate; say what the position was worth before it.
                return match before {
                    Standing::Winning | Standing::Better => Some((
                        "stakes_mate_next_from_ahead",
                        copy::STAKES_MATE_NEXT_FROM_AHEAD,
                        slots,
                    )),
                    Standing::Level | Standing::Worse => Some((
                        "stakes_mate_next_from_open",
                        copy::STAKES_MATE_NEXT_FROM_OPEN,
                        slots,
                    )),
                    Standing::Lost => None,
                };
            }
            slots.san2 = ctx.mate_reply.clone();
            return Some(("stakes_mate_next", copy::STAKES_MATE_NEXT, slots));
        }
        slots.n = now;
        return Some(if before >= Standing::Better {
            (
                "stakes_mate_against_from_ahead",
                copy::STAKES_MATE_AGAINST_FROM_AHEAD,
                slots,
            )
        } else {
            ("stakes_mate_against", copy::STAKES_MATE_AGAINST, slots)
        });
    }

    // The mover had a forced mate.
    if let Some(was) = mate_for(ctx.score_before) {
        if let Some(now) = mate_for(ctx.score_after) {
            if now <= was {
                return None;
            }
            slots.n = was;
            slots.n2 = now;
            return Some(("stakes_mate_slower", copy::STAKES_MATE_SLOWER, slots));
        }
        return Some(match after {
            Standing::Winning => (
                "stakes_mate_gone_winning",
                copy::STAKES_MATE_GONE_WINNING,
                slots,
            ),
            Standing::Better => ("stakes_mate_gone_edge", copy::STAKES_MATE_GONE_EDGE, slots),
            _ => (
                "stakes_mate_gone_thrown",
                copy::STAKES_MATE_GONE_THROWN,
                slots,
            ),
        });
    }

    // An ordinary change of standing.
    let drop = pct(ctx.ep_before) - pct(ctx.ep_after);
    let pool: (&'static str, &'static [&'static str]) = match (before, after) {
        _ if after > before => return None,
        // A small swing that happens to cross a line is not worth a sentence.
        _ if drop < NOTABLE_SWING_PCT => return None,
        (Standing::Winning, Standing::Winning) => {
            ("stakes_still_winning", copy::STAKES_STILL_WINNING)
        }
        (Standing::Better, Standing::Better) => ("stakes_smaller_edge", copy::STAKES_SMALLER_EDGE),
        (Standing::Level, Standing::Level) => ("stakes_still_level", copy::STAKES_STILL_LEVEL),
        (Standing::Worse, Standing::Worse) => ("stakes_deeper", copy::STAKES_DEEPER),
        // Telling a player in a lost position that it got more lost helps nobody.
        (Standing::Lost, Standing::Lost) => return None,
        (Standing::Winning, Standing::Better) => ("stakes_win_slips", copy::STAKES_WIN_SLIPS),
        (Standing::Winning | Standing::Better, Standing::Level) => {
            ("stakes_edge_gone", copy::STAKES_EDGE_GONE)
        }
        (Standing::Winning, Standing::Lost) => ("stakes_win_to_loss", copy::STAKES_WIN_TO_LOSS),
        (Standing::Winning | Standing::Better, _) => ("stakes_turned", copy::STAKES_TURNED),
        (Standing::Level, Standing::Worse) => ("stakes_tips", copy::STAKES_TIPS),
        (Standing::Level, _) => ("stakes_level_to_lost", copy::STAKES_LEVEL_TO_LOST),
        (Standing::Worse, _) => ("stakes_worse_to_lost", copy::STAKES_WORSE_TO_LOST),
        (Standing::Lost, _) => return None,
    };
    Some((pool.0, pool.1, slots))
}

/// What a Brilliant or Great move secured.
fn good_stakes(ctx: &PlyCtx) -> Option<Pool> {
    let mut slots = Slots::default();
    if let Some(moves) = mate_for(ctx.score_after) {
        if moves == 1 {
            return Some(("stakes_good_mate_next", copy::STAKES_GOOD_MATE_NEXT, slots));
        }
        slots.n = moves;
        return Some(("stakes_good_mate", copy::STAKES_GOOD_MATE, slots));
    }
    // A sound sacrifice can show a dip before the engine sees it through; say nothing then.
    if pct(ctx.ep_after) + NOTABLE_SWING_PCT <= pct(ctx.ep_before) {
        return None;
    }
    let pool: (&'static str, &'static [&'static str]) = match standing(ctx.ep_after) {
        Standing::Winning => ("stakes_good_winning", copy::STAKES_GOOD_WINNING),
        Standing::Better => ("stakes_good_edge", copy::STAKES_GOOD_EDGE),
        Standing::Level => ("stakes_good_holds", copy::STAKES_GOOD_HOLDS),
        Standing::Worse | Standing::Lost => ("stakes_good_hangs_on", copy::STAKES_GOOD_HANGS_ON),
    };
    Some((pool.0, pool.1, slots))
}

/// The extra rows for the "More" section, in reading order.
/// `has_time_clause` says the note already talks about the clock, so the clock row is left out.
pub(crate) fn rows(ctx: &PlyCtx, has_time_clause: bool) -> Vec<Vec<Span>> {
    let mut rows = Vec::new();
    rows.push(chances_row(ctx));
    if let Some(change) = PositionChange::played(ctx) {
        rows.extend(
            [
                capture_row(&change),
                check_row(&change),
                attack_idea(&change),
            ]
            .into_iter()
            .flatten(),
        );
    }
    if let Some(row) = activity_row(ctx) {
        rows.push(row);
    }
    if let Some(row) = pawn_structure(ctx.after.board(), ctx.to) {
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

/// The same board facts are available for the played move and a legal engine alternative.
struct PositionChange<'a> {
    before: &'a Chess,
    after: &'a Chess,
    played: Move,
    moved: Piece,
    from: Square,
    to: Square,
    phase: Phase,
}

impl<'a> PositionChange<'a> {
    fn new(before: &'a Chess, after: &'a Chess, played: Move, phase: Phase) -> Option<Self> {
        let from = played.from()?;
        let moved = before.board().piece_at(from)?;
        let to = if played.is_castle() {
            after.board().king_of(moved.color)?
        } else {
            played.to()
        };
        Some(Self {
            before,
            after,
            played,
            moved,
            from,
            to,
            phase,
        })
    }

    fn played(ctx: &'a PlyCtx) -> Option<Self> {
        let played = crate::brilliant::move_in(&ctx.before, &ctx.uci)?;
        Self::new(&ctx.before, &ctx.after, played, ctx.phase)
    }
}

/// Lead with one concrete idea of the played move when the position supports it.
pub(crate) fn move_idea(ctx: &PlyCtx) -> Option<Vec<Span>> {
    describe_change(&PositionChange::played(ctx)?)
}

pub(crate) fn alternative_idea(ctx: &PlyCtx, uci: &str) -> Option<Vec<Span>> {
    let played = crate::brilliant::move_in(&ctx.before, uci)?;
    let after = ctx.before.clone().play(played).ok()?;
    crate::ply::tactic_idea(&after, &ctx.best_motifs).or_else(|| {
        describe_change(&PositionChange::new(
            &ctx.before,
            &after,
            played,
            ctx.phase,
        )?)
    })
}

fn describe_change(change: &PositionChange<'_>) -> Option<Vec<Span>> {
    promotion_idea(change)
        .or_else(|| castling_idea(change))
        .or_else(|| check_evasion_idea(change))
        .or_else(|| check_row(change))
        .or_else(|| escape_idea(change))
        .or_else(|| attack_idea(change))
        .or_else(|| capture_row(change))
        .or_else(|| fianchetto_idea(change))
        .or_else(|| pawn_structure(change.after.board(), change.to))
        .or_else(|| development_idea(change))
        .or_else(|| center_pawn_idea(change))
}

fn castling_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let side = ctx.played.castling_side()?;
    Some(vec![
        text("castling brings the king to "),
        square(ctx.to),
        text(" and the rook to "),
        square(side.rook_to(ctx.moved.color)),
        text("."),
    ])
}

pub(crate) fn answered_attack(ctx: &PlyCtx) -> Option<Vec<Span>> {
    let (san, uci) = ctx.engine_reply.as_ref()?;
    let reply = crate::brilliant::move_in(&ctx.after, uci)?;
    let target = reply.from()?;
    let threat = ctx.after.clone().swap_turn().ok()?;
    if !threat
        .capture_moves()
        .into_iter()
        .any(|mv| mv.from() == Some(ctx.to) && mv.to() == target && capture_gain(&threat, mv) > 0)
    {
        return None;
    }
    let after_reply = ctx.after.clone().play(reply).ok()?;
    let change = PositionChange::new(&ctx.after, &after_reply, reply, ctx.phase)?;
    escape_idea(&change)?;
    Some(vec![
        text(format!("the {} on ", piece_name(ctx.moved.role))),
        square(ctx.to),
        text(format!(" attacks the {} on ", piece_name(reply.role()))),
        square(target),
        text(format!(
            ", but {} can move it out of the attack with ",
            side_name(ctx.after.turn())
        )),
        Span::Move {
            san: san.clone(),
            uci: uci.clone(),
        },
        text("."),
    ])
}

fn escape_idea(change: &PositionChange<'_>) -> Option<Vec<Span>> {
    if change.played.is_capture() || change.moved.role == Role::King {
        return None;
    }
    let threat = change.before.clone().swap_turn().ok()?;
    let attack = threat
        .capture_moves()
        .into_iter()
        .find(|mv| mv.to() == change.from && capture_gain(&threat, *mv) > 0)?;
    if change
        .after
        .capture_moves()
        .into_iter()
        .any(|mv| mv.to() == change.to && capture_gain(change.after, mv) > 0)
    {
        return None;
    }
    Some(vec![
        text(format!(
            "the {} moves out of the {}’s attack, from ",
            piece_name(change.moved.role),
            piece_name(attack.role())
        )),
        square(change.from),
        text(" to "),
        square(change.to),
        text("."),
    ])
}

fn check_evasion_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    if !ctx.before.is_check() {
        return None;
    }

    let played = ctx.played;
    let piece = piece_name(ctx.moved.role);
    let action = if played.is_capture() {
        "answers the check by capturing on"
    } else if ctx.moved.role == Role::King {
        "steps out of check to"
    } else {
        "blocks the check on"
    };
    Some(vec![
        text(format!("the {piece} {action} ")),
        square(ctx.to),
        text("."),
    ])
}

fn promotion_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let role = ctx.played.promotion()?;
    Some(vec![
        text(format!("the pawn promotes to a {} on ", piece_name(role))),
        square(ctx.to),
        text("."),
    ])
}

fn fianchetto_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let (wing, bishop_file, centre_file) = match ctx.to.file() {
        File::G => ("kingside", File::F, File::E),
        File::B => ("queenside", File::C, File::D),
        _ => return None,
    };
    let us = ctx.moved.color;
    let relative = |file, rank| Square::from_coords(file, us.relative_rank(rank));
    let home = relative(bishop_file, Rank::First);
    let flank = ctx.to.file();
    let entry = relative(flank, Rank::Second);
    let board = ctx.after.board();
    if ctx.played.is_capture() {
        return None;
    }
    if ctx.moved.role == Role::Pawn
        && ctx.from == entry
        && board.piece_at(home) == Some(Role::Bishop.of(us))
    {
        return Some(vec![
            text("the pawn clears "),
            square(entry),
            text(format!(" for a possible {wing} fianchetto.")),
        ]);
    }
    if ctx.moved.role != Role::Bishop
        || ctx.from != home
        || ctx.to != entry
        || ![Rank::Third, Rank::Fourth]
            .iter()
            .any(|&rank| board.piece_at(relative(flank, rank)) == Some(Role::Pawn.of(us)))
    {
        return None;
    }

    let mut why = vec![
        text("the bishop develops to "),
        square(entry),
        text(format!(
            ", completing the {wing} fianchetto on the long diagonal."
        )),
    ];
    let inside = relative(bishop_file, Rank::Third);
    if let Some(piece) = board.role_at(inside) {
        why.extend([
            text(format!(" The {} on ", piece_name(piece))),
            square(inside),
            text(" currently blocks the diagonal."),
        ]);
    } else {
        why.extend([
            text(" Its line reaches "),
            square(relative(centre_file, Rank::Fourth)),
            text("."),
        ]);
    }
    Some(why)
}

fn development_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let home_rank = ctx.moved.color.relative_rank(Rank::First);
    if ctx.phase != Phase::Opening
        || ctx.from.rank() != home_rank
        || ctx.to.rank() == home_rank
        || !home_minor(ctx.moved.role, ctx.from.file())
    {
        return None;
    }

    Some(vec![
        text(format!(
            "this develops the {} from ",
            piece_name(ctx.moved.role)
        )),
        square(ctx.from),
        text(" to "),
        square(ctx.to),
        text("."),
    ])
}

fn center_pawn_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    if ctx.phase != Phase::Opening
        || ctx.moved.role != Role::Pawn
        || ctx.from.file() != ctx.to.file()
        || !matches!(ctx.to, Square::D4 | Square::E4 | Square::D5 | Square::E5)
    {
        return None;
    }

    let neighbor = if ctx.to.file() == File::D {
        File::E
    } else {
        File::D
    };
    let covered = (ctx.after.board().attacks_from(ctx.to) & file_mask(neighbor)).single_square()?;
    Some(vec![
        text("the pawn occupies the centre on "),
        square(ctx.to),
        text(" and covers "),
        square(covered),
        text("."),
    ])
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

fn capture_row(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let played = ctx.played;
    let taken = played.capture()?;
    let taken_square = if played.is_en_passant() {
        Square::from_coords(ctx.to.file(), ctx.from.rank())
    } else {
        ctx.to
    };
    let mut spans = vec![
        text(format!("the {} on ", piece_name(ctx.moved.role))),
        square(ctx.from),
        text(format!(" takes the {} on ", piece_name(taken))),
        square(taken_square),
    ];
    let gain = capture_gain(ctx.before, played);
    spans.push(text(match gain {
        0 => ", an even exchange.",
        _ => ".",
    }));
    Some(spans)
}

fn check_row(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    if !ctx.after.is_check() || ctx.after.is_checkmate() {
        return None;
    }
    let replies = ctx.after.legal_moves().len();
    let king = ctx.after.board().king_of(!ctx.moved.color)?;
    Some(vec![
        text("it gives check to the king on "),
        square(king),
        text(match replies {
            1 => format!(
                ". {} has only one legal reply.",
                side_name(ctx.after.turn())
            ),
            n => format!(". {} has {n} legal replies.", side_name(ctx.after.turn())),
        }),
    ])
}

/// Look for a retreat or an even trade for the minor piece attacked by a pawn push.
fn pawn_kick(ctx: &PositionChange<'_>, target: Square, role: Role) -> Vec<Span> {
    let mut retreats = false;
    let mut trade = None;
    for reply in ctx.after.legal_moves() {
        if reply.from() != Some(target) {
            continue;
        }
        let Ok(next) = ctx.after.clone().play(reply) else {
            continue;
        };
        let recaptures = next.capture_moves();
        let can_recapture = recaptures.iter().any(|mv| mv.to() == reply.to());
        match reply.capture() {
            None if !can_recapture => retreats = true,
            Some(taken)
                if trade.is_none()
                    && matches!(taken, Role::Bishop | Role::Knight)
                    && can_recapture
                    && capture_gain(ctx.after, reply) == 0 =>
            {
                trade = Some((taken, reply));
            }
            _ => {}
        }
    }

    let mut spans = vec![
        text("the pawn on "),
        square(ctx.to),
        text(format!(" kicks the {} on ", piece_name(role))),
        square(target),
        text("."),
    ];
    let side = side_name(ctx.after.turn());
    if let Some((taken, reply)) = trade {
        let san = shakmaty::san::SanPlus::from_move(ctx.after.clone(), reply).to_string();
        let choice = if retreats {
            "retreat or trade"
        } else {
            "trade"
        };
        spans.extend([
            text(format!(
                " {side} can {choice} it for the {} on ",
                piece_name(taken)
            )),
            square(reply.to()),
            text(" with "),
            Span::Move {
                san,
                uci: helpers::uci_of(reply),
            },
            text("."),
        ]);
    } else if retreats {
        spans.push(text(format!(
            " {side} can retreat the {}.",
            piece_name(role)
        )));
    }
    spans
}

/// New threats to win pieces with the piece that moved. Test legal captures and the exchange
/// on each target so a pinned attacker or an unsound capture does not produce a threat.
fn attack_idea(ctx: &PositionChange<'_>) -> Option<Vec<Span>> {
    let board = ctx.after.board();
    let opposing_pieces = board.by_color(ctx.after.turn()) & !(board.pawns() | board.kings());
    if ctx.played.is_castle() || (board.attacks_from(ctx.to) & opposing_pieces).is_empty() {
        return None;
    }
    let moved = board.piece_at(ctx.to)?;
    let earlier_attacks = ctx.before.board().attacks_from(ctx.from);
    let threat = ctx.after.clone().swap_turn().ok()?;
    let mut targets: Vec<(Square, Role)> = threat
        .capture_moves()
        .into_iter()
        .filter(|mv| mv.from() == Some(ctx.to))
        .filter_map(|mv| {
            let role = mv.capture()?;
            let target = mv.to();
            let was_attacked = moved.role == ctx.moved.role && earlier_attacks.contains(target);
            (role != Role::Pawn && !was_attacked && capture_gain(&threat, mv) > 0)
                .then_some((target, role))
        })
        .collect();
    if targets.is_empty()
        || ctx.after.is_game_over()
        || ctx
            .after
            .capture_moves()
            .into_iter()
            .any(|mv| mv.to() == ctx.to && capture_gain(ctx.after, mv) >= 0)
    {
        return None;
    }
    if let [(target, role @ (Role::Bishop | Role::Knight))] = targets.as_slice()
        && ctx.moved.role == Role::Pawn
        && moved.role == Role::Pawn
        && ctx.from.file() == ctx.to.file()
    {
        return Some(pawn_kick(ctx, *target, *role));
    }

    targets.sort_by_key(|(sq, role)| (-helpers::value(*role), *sq));
    targets.dedup();
    targets.truncate(3);
    let mut spans = vec![
        text(format!("the {} on ", piece_name(moved.role))),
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
    if matches!(ctx.moved.role, Role::Pawn | Role::King)
        || ctx.castled
        || ctx.before.board().role_at(ctx.to).is_some()
    {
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

/// Describe the pawn that actually occupies the destination, including after captures.
fn pawn_structure(board: &Board, to: Square) -> Option<Vec<Span>> {
    let pawn = board.piece_at(to)?;
    if pawn.role != Role::Pawn {
        return None;
    }
    let us = pawn.color;
    let ours = board.pawns() & board.by_color(us);
    let same_file = ours & file_mask(to.file());
    let forward = ahead(to, us);
    let neighbours = adjacent_files(to.file()) & !file_mask(to.file());
    let enemy_blockers = board.pawns() & board.by_color(!us) & adjacent_files(to.file()) & forward;
    // Describe the front passer. A friendly pawn ahead blocks the rear pawn on this file.
    if enemy_blockers.is_empty() && (same_file & forward).is_empty() {
        return Some(passed_pawn_row(us, to));
    }
    if same_file.count() > 1 {
        let squares = same_file.into_iter().filter(|sq| *sq != to);
        let description = if same_file.count() == 2 {
            " shares its file with the pawn"
        } else {
            " shares its file with the pawns"
        };
        let mut spans = vec![text("the pawn on "), square(to), text(description)];
        for (i, sq) in squares.enumerate() {
            spans.push(text(if i == 0 { " on " } else { " and " }));
            spans.push(square(sq));
        }
        spans.push(text("."));
        return Some(spans);
    }
    if (ours & neighbours).is_empty() {
        return Some(vec![
            text("the pawn on "),
            square(to),
            text(" is isolated, with no friendly pawn on an adjacent file."),
        ]);
    }
    if let Some(partner) = (ours & neighbours & Bitboard::from_rank(to.rank())).first() {
        return Some(vec![
            text("the pawns on "),
            square(to),
            text(" and "),
            square(partner),
            text(" stand side by side."),
        ]);
    }
    None
}

fn passed_pawn_row(us: Color, to: Square) -> Vec<Span> {
    let promote_rank = us.relative_rank(Rank::Eighth);
    let distance = to.rank().distance(promote_rank);
    vec![
        text("the pawn on "),
        square(to),
        text(format!(
            " is passed and is {distance} rank{} from promotion.",
            if distance == 1 { "" } else { "s" }
        )),
    ]
}

fn home_minor(role: Role, file: File) -> bool {
    matches!(
        (role, file),
        (Role::Knight, File::B | File::G) | (Role::Bishop, File::C | File::F)
    )
}

fn home_minors(board: &Board, color: Color) -> usize {
    let rank = color.relative_rank(Rank::First);
    [File::B, File::C, File::F, File::G]
        .into_iter()
        .filter(|file| {
            let sq = Square::from_coords(*file, rank);
            board.color_at(sq) == Some(color)
                && board
                    .role_at(sq)
                    .is_some_and(|role| home_minor(role, *file))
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
    None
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
    use crate::{Span, coach_notes, copy, testkit};
    use openply_core::{MoveClass, Score};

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

    fn why_at(game: &openply_core::Game, scripts: &[testkit::Script], ply: u16) -> String {
        let analysis = testkit::analysis_for(game, scripts);
        let note = coach_notes(game, &analysis)
            .into_iter()
            .find(|n| n.ply == ply)
            .expect("note");
        testkit::plain(&note.why)
    }

    #[test]
    fn pawn_kick_names_the_bishop_and_its_retreat_or_trade() {
        let game = testkit::game_from_san(
            "pgn:pawn-kick",
            &["e4", "e5", "Nf3", "Nc6", "Bb5", "Nf6", "O-O", "a6"],
        );
        for class in [MoveClass::Best, MoveClass::Book] {
            let analysis =
                testkit::analysis_for(&game, &[testkit::Script::new(8, class, 0.5, 0.5)]);
            let notes = coach_notes(&game, &analysis);
            let why = &notes.last().expect("note for a6").why;
            assert_eq!(
                testkit::plain(why),
                "the pawn on a6 kicks the bishop on b5. White can retreat or trade it for the knight on c6 with Bxc6."
            );
            assert!(why.iter().any(|span| matches!(
                span,
                Span::Move { san, uci } if san == "Bxc6" && uci == "b5c6"
            )));
        }
    }

    #[test]
    fn an_unrecapturable_capture_is_not_called_a_trade() {
        let game = testkit::game_from_fen_san(
            "pgn:pawn-kick-without-recapture",
            "r3k3/p7/2n5/1B6/8/8/8/4K3 b - - 0 4",
            &["a6"],
        );
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
            1,
        );
        assert!(why.contains("kicks the bishop on b5"), "{why}");
        assert!(!why.contains("trade"), "{why}");
    }

    #[test]
    fn a_pinned_pawn_cannot_kick_a_bishop() {
        let game = testkit::game_from_fen_san(
            "pgn:pinned-pawn",
            "k7/p7/2n5/1B6/8/8/8/R3K3 b - - 0 4",
            &["a6"],
        );
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
            1,
        );
        assert!(!why.contains("kicks"), "{why}");
    }

    #[test]
    fn new_threats_can_come_from_bishops_and_knights() {
        for (fen, san, expected) in [
            (
                "6k1/8/2r5/8/8/8/4B3/4K3 w - - 0 1",
                "Bb5",
                "the bishop on b5 now attacks the rook on c6.",
            ),
            (
                "4k3/8/8/4q3/8/8/8/1K4N1 w - - 0 1",
                "Nf3",
                "the knight on f3 now attacks the queen on e5.",
            ),
        ] {
            let game = testkit::game_from_fen_san("test:threat", fen, &[san]);
            let scripts = [testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)];
            assert_eq!(why_at(&game, &scripts, 1), expected);
            assert!(
                !deeper_text(&game, &scripts, 1)
                    .iter()
                    .any(|row| row == expected)
            );
        }
    }

    #[test]
    fn an_existing_attack_is_not_described_as_new() {
        let game = testkit::game_from_fen_san(
            "test:standing-attack",
            "4k3/8/2r5/1B6/8/8/8/4K3 w - - 0 1",
            &["Ba4"],
        );
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
            1,
        );
        assert!(!why.contains("now attacks"), "{why}");
    }

    #[test]
    fn quiet_opening_moves_explain_central_control_and_development() {
        let game = testkit::game_from_san("test:opening-ideas", &["e4", "e5", "Nf3"]);
        let scripts = [
            testkit::Script::new(1, MoveClass::Book, 0.5, 0.5),
            testkit::Script::new(3, MoveClass::Excellent, 0.5, 0.5),
        ];
        assert_eq!(
            why_at(&game, &scripts, 1),
            "the pawn occupies the centre on e4 and covers d5."
        );
        assert_eq!(
            why_at(&game, &scripts, 3),
            "this develops the knight from g1 to f3."
        );
    }

    #[test]
    fn both_sides_can_prepare_and_complete_either_fianchetto() {
        for (moves, wing, squares) in [
            (["g3", "g6", "Bg2", "Bg7"], "kingside", ["e4", "e5"]),
            (["b3", "b6", "Bb2", "Bb7"], "queenside", ["d4", "d5"]),
        ] {
            let game = testkit::game_from_san("test:fianchetto", &moves);
            let analysis =
                testkit::analysis_for(&game, &[testkit::Script::new(3, MoveClass::Book, 0.5, 0.5)]);
            let notes = coach_notes(&game, &analysis);
            for note in &notes[..2] {
                assert!(testkit::plain(&note.why).contains(&format!("possible {wing} fianchetto")));
            }
            for (note, centre) in notes[2..].iter().zip(squares) {
                let why = testkit::plain(&note.why);
                assert!(
                    why.contains(&format!("completing the {wing} fianchetto")),
                    "{why}"
                );
                assert!(
                    why.contains(&format!("Its line reaches {centre}.")),
                    "{why}"
                );
            }
        }
    }

    #[test]
    fn a_blocked_fianchetto_names_the_blocker_and_a_retreat_is_not_development() {
        let game = testkit::game_from_san("test:blocked", &["Nf3", "Nf6", "g3", "g6", "Bg2"]);
        let why = why_at(&game, &[], 5);
        assert!(
            why.contains("knight on f3 currently blocks the diagonal"),
            "{why}"
        );
        assert!(!why.contains("e4"));

        let game = testkit::game_from_fen_san(
            "test:retreat",
            "4k3/8/8/8/8/5BP1/8/4K3 w - - 0 1",
            &["Bg2"],
        );
        assert!(!why_at(&game, &[], 1).contains("fianchetto"));
    }

    #[test]
    fn the_engine_alternative_uses_the_same_move_ideas() {
        let game = testkit::game_from_san("test:better-move", &["a3"]);
        let scripts = [testkit::Script::new(1, MoveClass::Good, 0.54, 0.50).best("e2e4", &[])];
        let notes = coach_notes(&game, &testkit::analysis_for(&game, &scripts));
        let better = testkit::plain(&notes[0].better);
        assert!(
            better.starts_with("e4 was better. The pawn occupies the centre on e4 and covers d5."),
            "{better}"
        );

        let scripts = [testkit::Script::new(1, MoveClass::Good, 0.54, 0.50).best("h2h3", &[])];
        let notes = coach_notes(&game, &testkit::analysis_for(&game, &scripts));
        let better = testkit::plain(&notes[0].better);
        assert!(
            better.starts_with("h3 was better. Your score would have been "),
            "{better}"
        );
    }

    #[test]
    fn structure_claims_match_the_pawns_on_the_board() {
        for (fen, pawn, fact) in [
            (
                "4k3/8/8/P7/8/P7/P7/4K3 w - - 0 1",
                "a2",
                "shares its file with the pawns on a3 and a5",
            ),
            ("4k3/8/8/P7/8/P7/P7/4K3 w - - 0 1", "a5", "is passed"),
            ("4k3/8/6p1/7P/8/8/8/4K3 w - - 0 1", "h5", "is isolated"),
            ("4k3/8/7p/7P/8/8/8/4K3 w - - 0 1", "h5", "is isolated"),
            ("4k3/8/8/7p/6P1/8/8/4K3 b - - 0 1", "h5", "is isolated"),
            ("4k3/8/6P1/7p/8/8/8/4K3 b - - 0 1", "h5", "is passed"),
            (
                "4k3/6p1/8/8/6PP/8/8/4K3 w - - 0 1",
                "h4",
                "h4 and g4 stand side by side",
            ),
        ] {
            let pos = crate::motifs::parse_position(fen).unwrap();
            let row = super::pawn_structure(shakmaty::Position::board(&pos), pawn.parse().unwrap())
                .unwrap();
            let actual = testkit::plain(&row);
            assert!(actual.contains(fact), "{fen}: {actual}");
        }
    }

    #[test]
    fn passed_pawn_geometry_matches_every_two_pawn_placement() {
        use shakmaty::{Board, Color, Rank, Square};
        let pawn_squares: Vec<_> = Square::ALL
            .into_iter()
            .filter(|sq| !matches!(sq.rank(), Rank::First | Rank::Eighth))
            .collect();
        for us in [Color::White, Color::Black] {
            for &pawn in &pawn_squares {
                for &enemy in &pawn_squares {
                    if pawn == enemy {
                        continue;
                    }
                    let mut board = Board::empty();
                    board.set_piece_at(pawn, us.pawn());
                    board.set_piece_at(enemy, (!us).pawn());
                    let ahead = us.relative_rank(enemy.rank()) > us.relative_rank(pawn.rank());
                    let passed = !ahead || pawn.file().distance(enemy.file()) > 1;
                    let row = super::pawn_structure(&board, pawn).unwrap();
                    assert_eq!(
                        testkit::plain(&row).contains("is passed"),
                        passed,
                        "{us} {pawn} vs {enemy}"
                    );
                }
            }
        }
    }

    #[test]
    fn advanced_centre_pawns_cover_the_forward_diagonal_for_each_color() {
        for (fen, san, fact) in [
            (
                "4k3/3p4/8/8/4P3/8/5P2/4K3 w - - 0 1",
                "e5",
                "e5 and covers d6",
            ),
            (
                "4k3/5p2/8/4p3/8/8/3P4/4K3 b - - 0 1",
                "e4",
                "e4 and covers d3",
            ),
        ] {
            let game = testkit::game_from_fen_san("test:centre", fen, &[san]);
            let why = why_at(
                &game,
                &[testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)],
                1,
            );
            assert!(why.contains(fact), "{why}");
        }
    }

    #[test]
    fn endgame_notes_name_passed_pawns_and_promotions() {
        for (fen, san, expected) in [
            (
                "4k3/8/8/4P3/8/8/8/4K3 w - - 0 1",
                "e6",
                "the pawn on e6 is passed and is 2 ranks from promotion.",
            ),
            (
                "8/4P3/7k/8/8/8/8/4K3 w - - 0 1",
                "e8=Q",
                "the pawn promotes to a queen on e8.",
            ),
        ] {
            let game = testkit::game_from_fen_san("test:pawn-ending", fen, &[san]);
            let scripts = [testkit::Script::new(1, MoveClass::Best, 0.5, 0.5)];
            let mut analysis = testkit::analysis_for(&game, &scripts);
            analysis.plies[0].phase = openply_core::Phase::Endgame;
            let notes = coach_notes(&game, &analysis);
            assert_eq!(testkit::plain(&notes[0].why), expected);
        }
    }

    fn says_one_of(text: &str, pool: &[&str]) -> bool {
        pool.iter().any(|t| text.contains(t))
    }

    #[test]
    fn an_error_says_what_it_did_to_the_game_not_two_percentages() {
        let game = testkit::opera_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(18, MoveClass::Blunder, 0.42, 0.16)],
            18,
        );
        assert!(says_one_of(&why, copy::STAKES_LEVEL_TO_LOST), "{why}");
        assert!(!why.contains('%'), "{why}");
        assert!(!why.contains("In plain terms"), "{why}");
    }

    #[test]
    fn each_change_of_standing_gets_its_own_sentence() {
        let game = testkit::opera_game();
        for (before, after, pool) in [
            (0.95, 0.85, copy::STAKES_STILL_WINNING),
            (0.90, 0.65, copy::STAKES_WIN_SLIPS),
            (0.70, 0.50, copy::STAKES_EDGE_GONE),
            (0.70, 0.30, copy::STAKES_TURNED),
            (0.90, 0.10, copy::STAKES_WIN_TO_LOSS),
            (0.50, 0.30, copy::STAKES_TIPS),
            (0.35, 0.10, copy::STAKES_WORSE_TO_LOST),
            (0.38, 0.28, copy::STAKES_DEEPER),
        ] {
            let why = why_at(
                &game,
                &[testkit::Script::new(18, MoveClass::Mistake, before, after)],
                18,
            );
            assert!(says_one_of(&why, pool), "{before} -> {after}: {why}");
        }
    }

    #[test]
    fn a_small_slip_or_a_lost_cause_gets_no_follow_up() {
        let game = testkit::opera_game();
        for (before, after) in [(0.50, 0.47), (0.61, 0.58), (0.15, 0.05)] {
            let why = why_at(
                &game,
                &[testkit::Script::new(
                    18,
                    MoveClass::Inaccuracy,
                    before,
                    after,
                )],
                18,
            );
            for (_, pool) in copy::STAKES_POOLS {
                assert!(!says_one_of(&why, pool), "{before} -> {after}: {why}");
            }
        }
    }

    /// Black's rook leaves the back rank, and Re8 is mate.
    fn back_rank_game() -> openply_core::Game {
        testkit::game_from_fen_san(
            "test:backrank",
            "3r2k1/5ppp/8/8/8/8/5PPP/4R1K1 b - - 0 1",
            &["Rd2"],
        )
    }

    #[test]
    fn a_blundered_mate_in_one_names_the_mate_and_drops_the_percentages() {
        let game = back_rank_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Blunder, 0.50, 0.0).score_after(Score::Mate(-1))],
            1,
        );
        assert!(why.contains("Re8#"), "{why}");
        assert!(why.contains("mate"), "{why}");
        assert!(says_one_of(&why, copy::STAKES_MATE_NEXT_FROM_OPEN), "{why}");
        assert!(!why.contains('%'), "{why}");
    }

    #[test]
    fn a_mate_in_one_thrown_from_a_good_position_says_so() {
        let game = back_rank_game();
        let why = why_at(
            &game,
            &[testkit::Script::new(1, MoveClass::Blunder, 0.80, 0.0).score_after(Score::Mate(-1))],
            1,
        );
        assert!(why.contains("Re8#"), "{why}");
        assert!(
            says_one_of(&why, copy::STAKES_MATE_NEXT_FROM_AHEAD),
            "{why}"
        );
    }

    #[test]
    fn a_longer_mate_allowed_gives_its_length() {
        let game = testkit::opera_game();
        let why =
            why_at(
                &game,
                &[testkit::Script::new(18, MoveClass::Blunder, 0.42, 0.0)
                    .score_after(Score::Mate(-3))],
                18,
            );
        let with_three: Vec<String> = copy::STAKES_MATE_AGAINST
            .iter()
            .map(|t| t.replace("{n}", "3"))
            .collect();
        assert!(with_three.iter().any(|t| why.contains(t)), "{why}");
    }

    #[test]
    fn a_missed_longer_mate_is_not_called_a_mate_in_one() {
        let game = testkit::game_from_fen_san(
            "chesscom:miss3",
            "6k1/5ppp/8/8/8/8/8/R6K w - - 0 1",
            &["Rc1"],
        );
        let analysis = testkit::analysis_for(
            &game,
            &[testkit::Script::new(1, MoveClass::Miss, 0.99, 0.55)
                .best("a1a8", &[])
                .mate(3)
                .score_after(Score::Cp(40))],
        );
        let note = coach_notes(&game, &analysis).remove(0);
        let why = testkit::plain(&note.why);
        assert!(why.contains("Ra8"), "{why}");
        assert!(
            why.contains("mate in 3") || why.contains("in 3 moves"),
            "{why}"
        );
        assert!(!why.contains("on the spot"), "{why}");
        assert!(!why.contains("one move away"), "{why}");
        assert!(says_one_of(&why, copy::STAKES_MATE_GONE_THROWN), "{why}");
        let better = testkit::plain(&note.better);
        assert!(
            better.is_empty() || better.contains("forced mate in 3"),
            "{better}"
        );
    }

    #[test]
    fn a_great_move_says_what_it_kept_without_percentages() {
        let game = testkit::opera_game();
        for (before, after, pool) in [
            (0.50, 0.50, copy::STAKES_GOOD_HOLDS),
            (0.70, 0.70, copy::STAKES_GOOD_EDGE),
            (0.90, 0.92, copy::STAKES_GOOD_WINNING),
            (0.20, 0.20, copy::STAKES_GOOD_HANGS_ON),
        ] {
            let why = why_at(
                &game,
                &[testkit::Script::new(20, MoveClass::Great, before, after)],
                20,
            );
            assert!(says_one_of(&why, pool), "{before} -> {after}: {why}");
            assert!(!why.contains('%'), "{why}");
        }
    }

    #[test]
    fn a_passed_pawn_and_a_capture_are_named() {
        let game = testkit::game_from_fen_san(
            "test:passed",
            "4k3/8/8/3p4/4P3/8/8/4K3 w - - 0 1",
            &["exd5"],
        );
        let why = why_at(&game, &[], 1);
        assert!(why.contains("takes the pawn on d5"), "{why}");
        let rows = deeper_text(&game, &[], 1);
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
