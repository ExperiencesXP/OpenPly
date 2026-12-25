//! One coach note per ply: the situation, the sentence pools it uses, and the visual payload
//! (arrows and buttons) that goes with it.

use openply_core::{
    BlunderCause, Game, MoveClass, Phase, PlyAnalysis, PositionEval, Pressure, Score,
};
use shakmaty::{Chess, Piece, Position, Role, Square};

use crate::actor::{Actor, Perspective};
use crate::copy::{self, Slots, Varier};
use crate::explain::ideas::{self, Candidate};
use crate::helpers::{self, piece_name};
use crate::motifs::{self, Motif};
use crate::persona::{self, CoachDetail, CoachPersona, CoachVoice};
use crate::replies;
use crate::{Arrow, ArrowColor, CoachNote, Span, VisualAction, VisualButton};

/// A move played in under this long is "fast".
const FAST_THINK_MS: u64 = 3_000;
/// Thinking longer than this on a routine position is worth a clause.
const LONG_THINK_MS: u64 = 30_000;
/// Below this much time left the clock is worth a clause (spec 5: the under-10-seconds band).
const LOW_CLOCK_MS: u64 = 10_000;
/// Above this expected score the position is comfortable enough for "routine" wording.
const COMFORTABLE_EP: f64 = 0.65;

/// Everything one note needs, derived once from the game and the analysis.
#[derive(Debug)]
pub(crate) struct PlyCtx {
    pub game_id: String,
    /// Who is speaking, and how much.
    pub voice: CoachVoice,
    pub ply: u16,
    pub class: MoveClass,
    pub phase: Phase,
    pub san: String,
    pub uci: String,
    pub before: Chess,
    pub after: Chess,
    pub from: Square,
    pub to: Square,
    pub moved: Piece,
    /// Resolved wording for White and Black in this review.
    pub perspective: Perspective,
    /// The move was castling.
    pub castled: bool,
    /// What the engine's own move would have been graded as (grading-4), if it was not played.
    pub best_class: Option<MoveClass>,
    /// The move delivered checkmate.
    pub is_mate: bool,
    /// Why the final position is mate (named pattern, how the move delivered it, guard, pins,
    /// covered squares), when it explains itself.
    pub mate: Option<crate::mate::Mate>,
    /// Validated continuation after the played move, from the next search.
    pub reply_line: Vec<String>,
    pub played_motifs: Vec<Motif>,
    pub best_motifs: Vec<Motif>,
    /// What the opponent threatens in the position after the move.
    pub threat_motifs: Vec<Motif>,
    /// The move that followed in the game.
    pub next: Option<NextMove>,
    /// The engine's line after the played move, for every class.
    pub next_line: Vec<String>,
    /// What the engine looked at before the move, best first; empty without stored evaluations.
    pub options: Vec<Alternative>,
    /// Net material a Brilliant move offers, in pawn units.
    pub sacrificed: u32,
    /// The mover's own piece left attacked and undefended by the move.
    pub own_loose: Option<(Role, Square, Square)>,
    pub best: Option<(String, String)>,
    pub best_pv: Vec<String>,
    /// The main line in SAN, starting with the move itself.
    pub pv_text: String,
    /// The main line in SAN *after* the move (used when the move is the first move of the line).
    pub pv_after: String,
    /// The opponent's cheapest punishment in the position after the move.
    pub engine_reply: Option<(String, String)>,
    pub punish: Option<(String, String)>,
    pub ep_before: f64,
    pub ep_after: f64,
    pub ep_loss: f64,
    pub ep_if_best: Option<f64>,
    pub score_before: Score,
    /// Score after the move, mover's point of view.
    pub score_after: Score,
    /// A reply that mates at once in the position after the move, read off the board.
    pub mate_reply: Option<(String, String)>,
    /// The mover had mate before the move.
    pub mate_available: bool,
    pub opening: String,
    pub think_ms: Option<u64>,
    pub clock_ms: Option<u64>,
    pub pressure: Option<Pressure>,
    pub cause: Option<BlunderCause>,
}

/// The move played in reply.
#[derive(Debug)]
pub(crate) struct NextMove {
    pub san: String,
    pub uci: String,
    pub class: MoveClass,
    pub is_best: bool,
    /// Expected score of the side that replied.
    pub ep_after: f64,
}

/// One move the engine compared before the played one.
#[derive(Debug)]
pub(crate) struct Alternative {
    pub san: String,
    pub uci: String,
    pub score: Score,
    /// Expected score of the mover after it.
    pub ep: f64,
    pub pv: Vec<String>,
}

/// The stored lines for the position before the move, as long as they belong to this position.
fn alternatives(before: &Chess, eval: Option<&PositionEval>) -> Vec<Alternative> {
    let Some(eval) = eval.filter(|eval| {
        motifs::parse_position(&eval.fen)
            .is_some_and(|p| p.board() == before.board() && p.turn() == before.turn())
    }) else {
        return Vec::new();
    };
    eval.lines
        .iter()
        .filter_map(|line| {
            let (san, uci) = helpers::san_of(before, &line.uci)?;
            Some(Alternative {
                san,
                score: line.score,
                ep: openply_analysis::winprob::expected_points(line.score),
                pv: checked_pv(before, Some(&line.uci), &line.pv),
                uci,
            })
        })
        .collect()
}

/// One earlier move of the game, as the sequence mate patterns read it.
fn earlier_move(game: &Game, index: usize) -> Option<crate::mate::LastMove> {
    let fen = match index {
        0 => game.initial_fen.clone(),
        i => game.moves.get(i - 1)?.fen_after.clone(),
    };
    let position = motifs::parse_position(&fen)?;
    let mv = crate::brilliant::move_in(&position, &game.moves.get(index)?.uci)?;
    let mut after = position;
    after.play_unchecked(mv);
    Some(crate::mate::LastMove {
        // A promotion counts as the piece it became (a queen check, not a pawn move).
        role: mv.promotion().unwrap_or(mv.role()),
        captured: mv.capture(),
        to: mv.to(),
        gave_check: after.is_check(),
    })
}

/// The defender's move before ply `index` and the mover's move before that.
fn recent_moves(game: &Game, index: usize) -> crate::mate::Recent {
    crate::mate::Recent {
        defender_last: index.checked_sub(1).and_then(|i| earlier_move(game, i)),
        mover_previous: index.checked_sub(2).and_then(|i| earlier_move(game, i)),
    }
}

/// Derives the context, or `None` when the position around this ply cannot be reconstructed.
pub(crate) fn context(
    game: &Game,
    ply: &PlyAnalysis,
    index: usize,
    next: Option<&PlyAnalysis>,
    eval: Option<&PositionEval>,
    perspective: &Perspective,
    voice: CoachVoice,
) -> Option<PlyCtx> {
    let fen_before = if index == 0 {
        game.initial_fen.clone()
    } else {
        game.moves
            .get(index - 1)
            .map(|m| m.fen_after.clone())
            .unwrap_or_else(|| game.initial_fen.clone())
    };
    let fen_after = game
        .moves
        .get(index)
        .map(|m| m.fen_after.clone())
        .unwrap_or_default();
    let before = motifs::parse_position(&fen_before)?;
    let after = if fen_after.is_empty() {
        motifs::play_uci(&before, &ply.uci)?
    } else {
        motifs::parse_position(&fen_after)?
    };
    let from = square_of(&ply.uci, 0)?;
    let to = square_of(&ply.uci, 2)?;
    let moved = before.board().piece_at(from)?;
    let captured = before.board().role_at(to);
    let record = game.moves.get(index);

    let mut played_motifs = motifs::detect(&fen_before, std::slice::from_ref(&ply.uci), 1);
    let is_mate = after.is_checkmate();
    if !ply.class.is_positive() || after.is_game_over() {
        played_motifs.retain(|m| !is_pin_or_fork(m.id));
    }
    // A reply in the PV belongs to the opponent, not to the recommended move.
    let best_uci = ply.best_uci.as_ref().or_else(|| ply.best_pv.first());
    let best_motifs = best_uci
        .filter(|uci| *uci != &ply.uci)
        .map(|uci| motifs::detect(&fen_before, std::slice::from_ref(uci), 1))
        .unwrap_or_default();
    let threats = motifs::detect_threats(&fen_after);
    let mut own_loose = ply
        .class
        .retry_eligible()
        .then(|| helpers::loose_piece(&after, ply.color))
        .flatten();
    // A piece that was just traded for something at least as valuable is not "lost", and a move
    // the engine calls best does not leave a piece hanging either: it is a sacrifice or a threat.
    if let (Some((role, victim, _)), Some(taken)) = (own_loose, captured)
        && victim == to
        && helpers::value(taken) >= helpers::value(role)
    {
        own_loose = None;
    }
    // An immediate recapture on the square the move landed on is a trade only when the played move
    // captured something too; otherwise the opponent simply takes the moved piece or pawn.
    let next = next.filter(|n| {
        n.ply == ply.ply.saturating_add(1)
            && game
                .moves
                .get(index + 1)
                .is_some_and(|record| record.uci == n.uci)
    });
    // A profitable exchange on one square can still hang the queen elsewhere.
    // Cite a capture only when the engine recommends it or grades the actual reply positively.
    let reply_candidates = next.into_iter().flat_map(|n| {
        [
            n.class.is_positive().then_some(n.uci.as_str()),
            n.best_uci.as_deref(),
        ]
        .into_iter()
        .flatten()
    });
    let punish = reply_candidates
        .filter_map(|uci| {
            let mv = crate::brilliant::move_in(&after, uci)?;
            if mv.capture().is_none() || openply_analysis::see::capture_gain(&after, mv) <= 0 {
                return None;
            }
            helpers::san_of(&after, uci)
        })
        .next();
    let best = best_uci.and_then(|uci| helpers::san_of(&before, uci));
    let best_pv = checked_pv(&before, best_uci, &ply.best_pv);
    let pv_san = san_line(&before, &best_pv, 3);
    let next_line = next
        .map(|n| checked_pv(&after, n.best_uci.as_ref(), &n.best_pv))
        .unwrap_or_default();
    let reply_line = if ply.class.retry_eligible() {
        next_line.clone()
    } else {
        Vec::new()
    };
    // A move that mates leaves no reply to look for.
    let mate_reply = if is_mate {
        None
    } else {
        helpers::mating_reply(&after)
    };
    let mate = if is_mate {
        crate::brilliant::move_in(&before, &ply.uci)
            .and_then(|mv| crate::mate::analyse(&before, &mv, &recent_moves(game, index)))
    } else {
        None
    };
    let pv_after = if pv_san.first() == Some(&ply.san) {
        pv_san.get(1..).unwrap_or(&[]).join(" ")
    } else {
        String::new()
    };

    Some(PlyCtx {
        game_id: game.id.as_str().to_string(),
        voice,
        ply: ply.ply,
        class: ply.class,
        phase: ply.phase,
        san: ply.san.clone(),
        uci: ply.uci.clone(),
        engine_reply: next
            .and_then(|n| n.best_uci.as_deref())
            .and_then(|uci| helpers::san_of(&after, uci)),
        next: next.map(|n| NextMove {
            san: n.san.clone(),
            uci: n.uci.clone(),
            class: n.class,
            is_best: n.best_uci.as_ref() == Some(&n.uci),
            ep_after: n.ep_after,
        }),
        next_line,
        options: alternatives(&before, eval),
        sacrificed: ply.sacrificed_material,
        before,
        after,
        from,
        to,
        moved,
        perspective: perspective.clone(),
        castled: moved.role == Role::King && from.file().distance(to.file()) == 2,
        best_class: ply.best_class,
        is_mate,
        mate,
        reply_line,
        played_motifs,
        best_motifs,
        threat_motifs: threats,
        own_loose,
        best,
        best_pv,
        pv_text: pv_san.join(" "),
        pv_after,
        punish,
        ep_before: ply.ep_before,
        ep_after: ply.ep_after,
        ep_loss: ply.ep_loss,
        ep_if_best: ply.ep_if_best,
        score_before: ply.score_before,
        score_after: ply.score_after,
        mate_reply,
        mate_available: matches!(ply.score_before, Score::Mate(m) if m > 0),
        opening: (ply.class == MoveClass::Book)
            .then(|| openply_analysis::book::OpeningBook::bundled().at(&fen_after))
            .flatten()
            .map(|o| o.name)
            .unwrap_or_default(),
        think_ms: record.and_then(|m| m.think_ms).or(ply.think_ms),
        clock_ms: record.and_then(|m| m.clock_ms),
        pressure: ply.pressure,
        cause: ply.blunder_cause,
    })
}

fn square_of(uci: &str, offset: usize) -> Option<Square> {
    let text = uci.get(offset..offset + 2)?;
    Square::from_ascii(text.as_bytes()).ok()
}

/// Never attach a stale continuation from a different engine candidate.
fn checked_pv(pos: &Chess, first: Option<&String>, line: &[String]) -> Vec<String> {
    if first.is_none() || first != line.first() {
        return Vec::new();
    }
    let mut at = pos.clone();
    line.iter()
        .take(8)
        .map_while(|uci| {
            if at.is_game_over() {
                return None;
            }
            at = motifs::play_uci(&at, uci)?;
            Some(uci.clone())
        })
        .collect()
}

pub(crate) fn san_line(pos: &Chess, line: &[String], limit: usize) -> Vec<String> {
    let mut san = Vec::new();
    let mut current = pos.clone();
    for uci in line.iter().take(limit) {
        let Some((text, _)) = helpers::san_of(&current, uci) else {
            break;
        };
        let Some(next) = motifs::play_uci(&current, uci) else {
            break;
        };
        san.push(text);
        current = next;
    }
    san
}

// ---------------------------------------------------------------------------------------------
// The note
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Situation {
    Brilliant,
    Great,
    Best,
    Excellent,
    Good,
    Book,
    Forced,
    Error(Cause),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cause {
    /// The opponent's best reply simply takes the piece or pawn that just moved.
    Material,
    /// A piece of the mover is left hanging.
    Hung,
    /// One opponent move wins material.
    Tactic,
    /// Mate appears on the board.
    Mate,
    /// An endgame technique error.
    Endgame,
    /// A small looseness (the default for inaccuracies).
    Light,
    /// A mistake or blunder that none of the specific causes explain.
    Other,
}

fn situation(ctx: &PlyCtx) -> Situation {
    match ctx.class {
        MoveClass::Brilliant => Situation::Brilliant,
        MoveClass::Great => Situation::Great,
        MoveClass::Best => Situation::Best,
        MoveClass::Excellent => Situation::Excellent,
        MoveClass::Good => Situation::Good,
        MoveClass::Book => Situation::Book,
        MoveClass::Forced => Situation::Forced,
        MoveClass::Inaccuracy => Situation::Error(cause(ctx)),
        MoveClass::Mistake | MoveClass::Blunder => Situation::Error(cause(ctx)),
        // A Miss lets a chance go; if the move also allows mate (an older label could), the mate is
        // the story, however many moves away it is.
        MoveClass::Miss
            if ctx.mate_reply.is_some() || matches!(ctx.score_after, Score::Mate(m) if m <= 0) =>
        {
            Situation::Error(Cause::Mate)
        }
        MoveClass::Miss => Situation::Error(Cause::Tactic),
    }
}

fn cause(ctx: &PlyCtx) -> Cause {
    // A mate in one outranks everything else the move did: a hung piece no longer matters.
    if ctx.mate_reply.is_some() {
        return Cause::Mate;
    }
    match ctx.cause {
        Some(BlunderCause::HungPiece) if ctx.own_loose.is_some() => Cause::Hung,
        Some(BlunderCause::Mate) => Cause::Mate,
        Some(BlunderCause::OneMoveTactic) if ctx.punish.is_some() => Cause::Tactic,
        Some(BlunderCause::EndgameTechnique) => Cause::Endgame,
        _ if ctx.mate_threatened_by_opponent() => Cause::Mate,
        _ if moved_piece_is_taken(ctx) => Cause::Material,
        _ if ctx.punish.is_some() => Cause::Tactic,
        _ if ctx.own_loose.is_some() && ctx.ep_loss > 0.15 => Cause::Hung,
        _ if ctx.class == MoveClass::Inaccuracy => Cause::Light,
        _ => Cause::Other,
    }
}

fn moved_piece_is_taken(ctx: &PlyCtx) -> bool {
    // A capture on the moved piece's square is a trade only when the played move captured too.
    ctx.before.board().role_at(ctx.to).is_none()
        && ctx
            .punish
            .as_ref()
            .is_some_and(|(_, uci)| square_of(uci, 2) == Some(ctx.to))
}

impl PlyCtx {
    /// Where this ply stands in the rotation of wordings ([`copy::wording`]).
    pub(crate) fn wording_turn(&self) -> u64 {
        copy::wording_turn(&self.game_id, self.ply)
    }

    pub(crate) fn mover(&self) -> &Actor {
        self.perspective.of(self.moved.color)
    }

    pub(crate) fn other(&self) -> &Actor {
        self.perspective.of(!self.moved.color)
    }

    pub(crate) fn actor_slots(&self) -> Slots {
        Slots {
            mover: self.mover().clone(),
            other: self.other().clone(),
            ..Slots::default()
        }
    }

    fn mate_threatened_by_opponent(&self) -> bool {
        motifs::contains(&self.threat_motifs, "mate_threat").is_some()
    }

    fn fork_in_played_move(&self) -> Option<&Motif> {
        motifs::contains(&self.played_motifs, "fork")
    }

    fn fork_in_best_move(&self) -> Option<&Motif> {
        motifs::contains(&self.best_motifs, "fork")
    }

    pub(crate) fn has_better_move(&self) -> bool {
        self.best.as_ref().is_some_and(|(_, uci)| uci != &self.uci)
    }

    fn think_seconds(&self) -> Option<u64> {
        self.think_ms.map(|ms| (ms + 500) / 1000)
    }

    fn clock_seconds(&self) -> Option<u64> {
        self.clock_ms.map(|ms| (ms + 500) / 1000)
    }
}

/// `story` writes the sentence that ties this move to the rest of the game. It is told whether the
/// note already talks about the clock. `earlier` is the same kind of error earlier in the game.
pub(crate) fn build(
    ctx: &PlyCtx,
    earlier: Option<&crate::story::Earlier>,
    varier: &mut Varier,
    story: impl FnOnce(bool, &mut Varier) -> Vec<Span>,
) -> CoachNote {
    let situation = situation(ctx);
    let header = vec![
        Span::Move {
            san: ctx.san.clone(),
            uci: ctx.uci.clone(),
        },
        Span::Text {
            text: " is ".to_string(),
        },
    ];

    let mut candidates = ideas::played(ctx, varier.last_concept);
    if !ctx.after.is_game_over()
        && (matches!(situation, Situation::Error(Cause::Mate))
            || ctx.mate_available && ctx.class.retry_eligible())
    {
        candidates.clear();
    }
    let (why, idea) = why(ctx, situation, varier, candidates.first());
    let lead = candidates
        .first()
        .filter(|v| Some(&v.spans) == idea.as_ref());
    varier.last_concept = lead.map(|v| v.concept);
    // A legacy missed-great note already names the alternative and its score.
    let missed = missed_clause(ctx);
    let alternative = ctx
        .best
        .as_ref()
        .filter(|_| {
            missed.is_empty()
                && should_share_best_move(ctx.class)
                && ctx.has_better_move()
                && !ctx.mate_available
        })
        .and_then(|(_, u)| ideas::alternative(ctx, u));
    let better = if missed.is_empty() {
        better(ctx, alternative.as_ref(), varier)
    } else {
        Vec::new()
    };
    let time = time_clause(ctx, varier);
    let mut aside = story(!time.is_empty(), varier);
    let lenses = lens(ctx, idea.as_deref(), !aside.is_empty(), !time.is_empty());
    push_lens(ctx, &mut aside, &lenses, varier);
    let mut deeper = deeper(ctx, !time.is_empty());
    deeper.retain(|row| !lenses.contains(row));
    if let Some(idea) = &idea {
        deeper.retain(|row| row != idea);
    }
    for extra in candidates
        .iter()
        .filter(|v| Some(&v.spans) != idea.as_ref())
        .take(2)
    {
        if !deeper.contains(&extra.spans) {
            deeper.push(extra.spans.clone())
        }
    }
    let mut arrows = lead.map(|v| v.arrows.clone()).unwrap_or_default();
    arrows.extend(self::arrows(ctx));
    let arrows = dedupe_arrows(arrows);
    let mut buttons = buttons(ctx);
    if let Some(v) = lead
        && (!v.arrows.is_empty() || v.line.len() > 1)
    {
        let line = if v.line.is_empty() {
            vec![ctx.uci.clone()]
        } else {
            v.line.clone()
        };
        let label = match v.concept {
            "sacrifice" => "Show sacrifice",
            "continuation" | "king exposure" => "Show reply",
            "discovery" => "Show discovery",
            "overload" => "Show defender",
            "mate defence" | "fork defence" | "entry defence" => "Show defence",
            _ => "Show move",
        };
        buttons.insert(
            0,
            VisualButton {
                action: VisualAction::ShowIdea,
                label: label.into(),
                line,
                from_before: true,
                arrows: v.arrows.clone(),
            },
        );
    }
    if let Some(v) = alternative
        && let Some(b) = buttons
            .iter_mut()
            .find(|b| b.action == VisualAction::ShowIdea && b.line.first() != Some(&ctx.uci))
    {
        if !v.line.is_empty() {
            b.line = v.line
        }
        if !v.arrows.is_empty() {
            b.arrows = v.arrows
        }
    }

    let mut shown: Vec<&[Span]> = lenses.iter().map(Vec::as_slice).collect();
    shown.extend(idea.as_deref());
    let replies = replies::build(ctx, &shown, earlier, varier);

    CoachNote {
        ply: ctx.ply,
        class: ctx.class,
        headline: header,
        why,
        better,
        missed,
        time,
        aside,
        deeper,
        arrows,
        buttons,
        replies,
        retry_available: ctx.class.retry_eligible() && ctx.has_better_move(),
    }
}

// ---------------------------------------------------------------------------------------------
// Why
// ---------------------------------------------------------------------------------------------

fn why(
    ctx: &PlyCtx,
    situation: Situation,
    varier: &mut Varier,
    candidate: Option<&Candidate>,
) -> (Vec<Span>, Option<Vec<Span>>) {
    let (key, pool, slots) = why_pool(ctx, situation);
    let own = persona::pool(ctx.voice.persona, key);
    let idea = candidate
        .filter(|v| key != "why_mate_threat" || v.concept == "sacrifice")
        .map(|v| v.spans.clone())
        .or_else(|| {
            if matches!(situation, Situation::Error(Cause::Light | Cause::Other)) {
                crate::explain::answered_attack(ctx)
                    .or_else(|| crate::explain::structural_error_idea(ctx))
            } else {
                None
            }
        });
    let mut spans = if let Some(idea) = &idea {
        idea.clone()
    } else {
        let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x1000_0001);
        let Some(spans) = copy::say_own(varier, key, own, pool, &slots, hash) else {
            return (Vec::new(), None);
        };
        spans
    };
    if let Some(mut opener) = opener(ctx, varier) {
        copy::push_sentence(&mut opener, spans);
        spans = opener;
    }
    // A mate says why it is mate: what guards the checker, what pins a defender, what covers each
    // square the king could have run to.
    if let Some(mate) = &ctx.mate {
        copy::push(
            &mut spans,
            Span::Text {
                text: " ".to_string(),
            },
        );
        for span in crate::mate::render_mate(mate) {
            copy::push(&mut spans, span);
        }
    }
    // An error that looked like a sacrifice gets one concrete sentence about why it is not one:
    // which piece recaptures, and which defender is still there.
    if matches!(situation, Situation::Error(_)) && candidate.is_none() {
        spans.extend(failed_lure_clause(ctx));
    }
    for span in crate::explain::follow_up(ctx, key, varier) {
        copy::push(&mut spans, span);
    }
    (spans, idea)
}

/// A short opening line before the reason, on the moves that matter: serious errors, and Great and
/// Brilliant moves.
fn opener(ctx: &PlyCtx, varier: &mut Varier) -> Option<Vec<Span>> {
    if ctx.voice.detail == CoachDetail::Brief {
        return None;
    }
    let key = match ctx.class {
        MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder => "open_error",
        MoveClass::Brilliant | MoveClass::Great => "open_praise",
        _ => return None,
    };
    // "Look at the captures" is poor advice for an error without a direct punishment.
    let quiet = key == "open_error" && ctx.punish.is_none() && ctx.mate_reply.is_none();
    let pool = persona::pool(ctx.voice.persona, "open_error_quiet")
        .filter(|_| quiet)
        .or_else(|| persona::pool(ctx.voice.persona, key))?;
    let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x7000_0007);
    copy::say_once(varier, key, pool, &ctx.actor_slots(), hash)
}

/// The board facts this personality points out next to the reason. At normal length that is one
/// fact, mostly on moves that matter or have no concrete reason yet, and only when the note does not
/// already look back at the game. A detailed coach adds two to every move.
fn lens(
    ctx: &PlyCtx,
    idea: Option<&[Span]>,
    has_story: bool,
    has_time_clause: bool,
) -> Vec<Vec<Span>> {
    if ctx.is_mate || matches!(ctx.class, MoveClass::Book | MoveClass::Forced) {
        return Vec::new();
    }
    let limit = match ctx.voice.detail {
        CoachDetail::Brief => 0,
        CoachDetail::Normal => {
            let matters = ctx.class.retry_eligible()
                || matches!(ctx.class, MoveClass::Brilliant | MoveClass::Great);
            // Every other routine move with a concrete reason gets a remark too, so the coach
            // stays present without commenting on everything.
            let turn = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0xa000_000a)
                .is_multiple_of(2);
            let wanted = (matters || idea.is_none() || turn) && !has_story;
            usize::from(ctx.voice.persona != CoachPersona::Classic && wanted)
        }
        CoachDetail::Detailed => 2,
    };
    // The why sentence already names the reply that wins material or mates.
    let named_reply = ctx.punish.is_some() || ctx.mate_reply.is_some();
    let threat = threat_row(ctx).filter(|_| named_reply);
    crate::explain::facts(ctx, ctx.voice.persona)
        .into_iter()
        .filter(|fact| Some(fact.as_slice()) != idea && Some(fact) != threat.as_ref())
        .filter(|fact| !(has_time_clause && is_clock_fact(fact)))
        .take(limit)
        .collect()
}

fn is_clock_fact(fact: &[Span]) -> bool {
    matches!(fact.first(), Some(Span::Text { text }) if text.starts_with("clock: "))
}

/// Adds the lens facts to the aside, the first one with this personality's lead-in.
fn push_lens(ctx: &PlyCtx, aside: &mut Vec<Span>, lenses: &[Vec<Span>], varier: &mut Varier) {
    for (index, fact) in lenses.iter().enumerate() {
        let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x8000_0008);
        let lead = persona::pool(ctx.voice.persona, "lens")
            .filter(|_| index == 0 && !crate::explain::is_labelled(fact))
            .and_then(|pool| copy::say_once(varier, "lens", pool, &Slots::default(), hash));
        let sentence = match lead {
            Some(mut lead) => {
                for span in fact {
                    copy::push(&mut lead, span.clone());
                }
                lead
            }
            None => fact.clone(),
        };
        copy::push_sentence(aside, sentence);
    }
}

/// "It looked like a sacrifice, but Nxf6 recaptures and the king on e7 and the rook on h8 still
/// guard d8, so Qxd8 cannot win the queen." Empty unless the move took a piece and the prize
/// behind it is still defended.
fn failed_lure_clause(ctx: &PlyCtx) -> Vec<Span> {
    let Some(mv) = crate::brilliant::move_in(&ctx.before, &ctx.uci) else {
        return Vec::new();
    };
    let Some(lure) = crate::brilliant::failed_lure(&ctx.before, mv) else {
        return Vec::new();
    };
    let mut guards = Vec::new();
    for (index, (role, square)) in lure.defenders.iter().enumerate() {
        let lead = if index > 0 { " and the " } else { "the " };
        copy::push(
            &mut guards,
            text(format!("{lead}{} on ", piece_name(*role))),
        );
        guards.push(square_named(&square.to_string()));
    }
    let one = lure.defenders.len() == 1;
    let mut spans = vec![text(" ")];
    for span in copy::fact(
        ctx.wording_turn(),
        "failed lure",
        &[
            "It looked like a sacrifice, but {back} recaptures and {guards} still {guard} {sq}, so {take} cannot win the {p}.",
            "The idea would be {take}, but after {back} {guards} still {guard} {sq}, and the {p} is safe.",
            "As a sacrifice it falls short: {back} recaptures, and {guards} {guard} {sq} against {take}.",
            "The move aims at {take}, but {back} recaptures and {guards} {keep} {sq} covered.",
        ],
        &Slots::default(),
        &[
            ("back", move_named(&lure.recapture, &lure.recapture_uci)),
            ("take", move_named(&lure.capture, &lure.capture_uci)),
            ("guards", guards),
            ("guard", vec![text(if one { "guards" } else { "guard" })]),
            ("keep", vec![text(if one { "keeps" } else { "keep" })]),
            ("sq", vec![square_named(&lure.target.to_string())]),
            ("p", vec![text(piece_name(lure.target_piece))]),
        ],
    ) {
        copy::push(&mut spans, span);
    }
    spans
}

fn text(value: impl Into<String>) -> Span {
    Span::Text { text: value.into() }
}

fn square_named(name: &str) -> Span {
    Span::Square {
        text: name.to_string(),
        square: name.to_string(),
    }
}

fn move_named(san: &str, uci: &str) -> Vec<Span> {
    vec![Span::Move {
        san: san.to_string(),
        uci: uci.to_string(),
    }]
}

/// The pool key of the why sentence that already names the opponent's mate in one, so the
/// follow-up does not repeat it.
pub(crate) const WHY_MATE_IN_ONE_KEY: &str = "why_mate_in_one";

fn why_pool(ctx: &PlyCtx, situation: Situation) -> (&'static str, &'static [&'static str], Slots) {
    let mut slots = base_slots(ctx);
    match situation {
        Situation::Best | Situation::Excellent | Situation::Good | Situation::Great
            if ctx.is_mate =>
        {
            if let Some(mate) = &ctx.mate {
                // The explanation that follows says why the king is lost; the lead stays short.
                // It names a piece only when that piece is the one checker and the move was a
                // plain one: a castling, promotion or discovered mate checks with something else.
                if let ([checker], true) =
                    (mate.anatomy.checkers.as_slice(), mate.mechanisms.is_empty())
                {
                    slots.piece = piece_name(checker.0);
                    slots.sq = checker.1.to_string();
                    ("why_mate", copy::WHY_MATE_EXPLAINED, slots)
                } else {
                    ("why_mate", copy::WHY_MATE_EXPLAINED_PLAIN, slots)
                }
            } else {
                ("why_mate", copy::WHY_MATE, slots)
            }
        }
        Situation::Best if ctx.castled => ("why_castled", copy::WHY_CASTLED, slots),
        Situation::Excellent if ctx.castled => ("why_castled", copy::WHY_CASTLED, slots),
        Situation::Good if ctx.castled => ("why_castled", copy::WHY_CASTLED, slots),
        Situation::Great if ctx.castled => ("why_castled", copy::WHY_CASTLED, slots),
        Situation::Best if ctx.before.is_check() => ("why_best_check", copy::WHY_BEST_CHECK, slots),
        Situation::Best | Situation::Excellent | Situation::Good
            if motifs::contains(&ctx.played_motifs, "mate_threat").is_some() =>
        {
            if let Some(mate) = motifs::contains(&ctx.played_motifs, "mate_threat")
                && let [from, to, ..] = mate.squares.as_slice()
            {
                slots.sq = from.clone();
                slots.sq2 = to.clone();
                slots.piece = square_of(from, 0)
                    .and_then(|sq| ctx.after.board().role_at(sq))
                    .map(piece_name)
                    .unwrap_or_default();
            }
            ("why_mate_threat", copy::WHY_MATE_THREAT, slots)
        }
        Situation::Best => {
            if ctx.best_pv.first() != Some(&ctx.uci) || ctx.pv_text.split_whitespace().count() < 2 {
                slots.pv.clear();
            }
            ("why_best", copy::WHY_BEST, slots)
        }
        Situation::Excellent => ("why_excellent", copy::WHY_EXCELLENT, slots),
        Situation::Good => ("why_good", copy::WHY_GOOD, slots),
        Situation::Book => ("why_book", copy::WHY_BOOK, slots),
        Situation::Forced => ("why_forced", copy::WHY_FORCED, slots),
        Situation::Great => ("why_great", copy::WHY_GREAT, slots),
        Situation::Brilliant => {
            // The line only reads well starting after the move itself.
            slots.pv = ctx.pv_after.clone();
            if slots.pv.is_empty() {
                ("why_brilliant_plain", copy::WHY_BRILLIANT_PLAIN, slots)
            } else {
                ("why_brilliant", copy::WHY_BRILLIANT, slots)
            }
        }
        Situation::Error(cause) => match cause {
            Cause::Material => ("why_material", copy::WHY_MATERIAL, slots),
            Cause::Hung => {
                if let Some((role, square, _)) = ctx.own_loose {
                    slots.piece = piece_name(role);
                    slots.sq = square.to_string();
                }
                ("why_hung", copy::WHY_HUNG, slots)
            }
            Cause::Tactic if ctx.class == MoveClass::Miss => {
                if ctx.mate_available && slots.san.is_some() {
                    match ctx.score_before {
                        Score::Mate(moves) if moves > 1 => {
                            slots.n = u64::from(moves.unsigned_abs());
                            ("why_miss_mate", copy::WHY_MISS_MATE, slots)
                        }
                        _ => ("why_miss_mate_in_one", copy::WHY_MISS_MATE_IN_ONE, slots),
                    }
                } else if ctx.mate_available {
                    // A forced mate was there, but the engine's move is not recorded.
                    ("why_miss_mate_plain", copy::WHY_MISS_MATE_PLAIN, slots)
                } else if let Some((_, uci)) = &ctx.punish
                    && let Some(mv) = crate::brilliant::move_in(&ctx.after, uci)
                    && let Some(role) = mv.capture()
                {
                    slots.piece = piece_name(role);
                    slots.sq = mv.to().to_string();
                    ("why_missed_capture", copy::WHY_MISSED_CAPTURE, slots)
                } else {
                    ("why_miss", copy::WHY_MISS, slots)
                }
            }
            Cause::Tactic => ("why_tactic", copy::WHY_TACTIC, slots),
            Cause::Mate => match ctx.mate_reply.clone() {
                Some(reply) => {
                    slots.san2 = Some(reply);
                    (WHY_MATE_IN_ONE_KEY, copy::WHY_MATE_IN_ONE_ALLOWED, slots)
                }
                None => ("why_mate_allowed", copy::WHY_MATE_ALLOWED, slots),
            },
            Cause::Endgame => ("why_endgame", copy::WHY_ENDGAME, slots),
            Cause::Light => ("why_inaccuracy", copy::WHY_INACCURACY, slots),
            Cause::Other => ("why_other", copy::WHY_OTHER, slots),
        },
    }
}

/// Slots for wording about the move that was played: the piece and the square it went to.
fn base_slots(ctx: &PlyCtx) -> Slots {
    Slots {
        piece: piece_name(ctx.moved.role),
        sq: ctx.to.to_string(),
        sq2: ctx.from.to_string(),
        san: ctx.best.clone(),
        san2: ctx.punish.clone(),
        eval: better_eval_text(ctx),
        n: ctx.think_seconds().unwrap_or(0),
        n2: ctx.clock_seconds().unwrap_or(0),
        pv: ctx.pv_text.clone(),
        opening: ctx.opening.clone(),
        mover: ctx.mover().clone(),
        other: ctx.other().clone(),
        ..Slots::default()
    }
}

fn better_eval_text(ctx: &PlyCtx) -> String {
    // A mate is a mate: the expected-points inversion would print a meaningless +8.0.
    if let Score::Mate(_) = ctx.score_before {
        return helpers::score_text(ctx.score_before);
    }
    match ctx.ep_if_best {
        Some(ep) => helpers::ep_eval_text(ep),
        None => helpers::score_text(ctx.score_before),
    }
}

// ---------------------------------------------------------------------------------------------
// Better, time, deeper
// ---------------------------------------------------------------------------------------------

/// Whether the coach should share the engine's best move for a played move of this class.
/// Best, Excellent, Brilliant, Great, Book and Forced moves are left clean; Good moves and all
/// error classes can still share the engine's best move.
fn should_share_best_move(class: MoveClass) -> bool {
    matches!(
        class,
        MoveClass::Good
            | MoveClass::Inaccuracy
            | MoveClass::Mistake
            | MoveClass::Miss
            | MoveClass::Blunder
    )
}

/// The missed-opportunity sentence for this ply, empty when the engine had nothing better.
fn missed_clause(ctx: &PlyCtx) -> Vec<Span> {
    if !should_share_best_move(ctx.class) {
        return Vec::new();
    }
    let Some((san, uci)) = ctx.best.as_ref() else {
        return Vec::new();
    };
    crate::brilliant::missed(
        &ctx.before,
        ctx.best_class,
        &ctx.uci,
        san,
        uci,
        better_eval_text(ctx),
        ctx.mover(),
    )
}

fn better(ctx: &PlyCtx, candidate: Option<&Candidate>, varier: &mut Varier) -> Vec<Span> {
    if !should_share_best_move(ctx.class) || !ctx.has_better_move() {
        return Vec::new();
    }
    let Some((san, uci)) = ctx.best.clone() else {
        return Vec::new();
    };

    let explanation = match ctx.score_before {
        Score::Mate(1) => Some(copy::fact(
            ctx.wording_turn(),
            "better mates",
            &[
                "It mates on the spot.",
                "It is checkmate at once.",
                "It ends the game with mate.",
                "That is mate in one.",
            ],
            &Slots::default(),
            &[],
        )),
        Score::Mate(moves) if moves > 1 => Some(copy::fact(
            ctx.wording_turn(),
            "better forces mate",
            &[
                "It starts a forced mate in {n}.",
                "There is a forced mate in {n} behind it.",
                "It leads to a forced mate in {n}.",
                "From there it is a forced mate in {n}.",
            ],
            &Slots::default(),
            &[("n", vec![text(moves.to_string())])],
        )),
        _ => candidate
            .filter(|_| ctx.voice.detail != CoachDetail::Brief)
            .map(|v| v.spans.clone()),
    };
    let verdicts = ctx.voice.persona.better_verdicts();
    let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x2000_0002);
    let mut spans = vec![Span::Move { san, uci }];
    copy::push(
        &mut spans,
        Span::Text {
            text: varier
                .pick("better", verdicts, hash)
                .unwrap_or(" was better.")
                .to_string(),
        },
    );
    if let Some(mut explanation) = explanation {
        if let Some(Span::Text { text }) = explanation.first_mut()
            && let Some(initial) = text.get_mut(..1)
        {
            initial.make_ascii_uppercase();
        }
        copy::push(
            &mut spans,
            Span::Text {
                text: " ".to_string(),
            },
        );
        for span in explanation {
            copy::push(&mut spans, span);
        }
    }
    if !ctx.voice.persona.quotes_scores() && ctx.voice.detail != CoachDetail::Detailed {
        return spans;
    }
    copy::push_sentence(
        &mut spans,
        copy::fact(
            ctx.wording_turn(),
            "better score",
            &[
                "{Mp} score would have been {eval}.",
                "The engine puts it at {eval} for {m}.",
                "With it, the score is {eval} for {m}.",
                "After it, {mp} score stands at {eval}.",
                "That line is rated {eval} for {m}.",
                "The evaluation with it: {eval} for {m}.",
            ],
            &Slots {
                eval: better_eval_text(ctx),
                ..ctx.actor_slots()
            },
            &[],
        ),
    );
    spans
}

fn time_clause(ctx: &PlyCtx, varier: &mut Varier) -> Vec<Span> {
    let slots = base_slots(ctx);
    let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x3000_0003);
    let pick = |key: &'static str, pool: &'static [&'static str], varier: &mut Varier| {
        let own = persona::pool(ctx.voice.persona, key);
        copy::say_own(varier, key, own, pool, &slots, hash).unwrap_or_default()
    };

    if let Some(clock) = ctx.clock_ms
        && (clock < LOW_CLOCK_MS || ctx.pressure == Some(Pressure::Scramble))
        && !ctx.class.is_positive()
    {
        if slots.n2 == 1 {
            return copy::fact(
                ctx.wording_turn(),
                "one second left",
                &[
                    "one second remained on the clock.",
                    "{m} had one second left.",
                    "the clock showed a single second.",
                    "this was played with one second to go.",
                ],
                &slots,
                &[],
            );
        }
        return pick("time_scramble", copy::TIME_SCRAMBLE, varier);
    }
    // Beyond real time trouble, a brief coach and the Strategist leave the clock alone.
    if ctx.voice.detail == CoachDetail::Brief || ctx.voice.persona == CoachPersona::Strategist {
        return Vec::new();
    }
    if let Some(think) = ctx.think_ms
        && think <= FAST_THINK_MS
        && !ctx.class.is_positive()
        && ctx.phase != Phase::Opening
    {
        if slots.n == 1 {
            return copy::fact(
                ctx.wording_turn(),
                "one second spent",
                &[
                    "{m} played this in one second.",
                    "this took one second.",
                    "the move came after a single second.",
                    "{m} spent one second on it.",
                ],
                &slots,
                &[],
            );
        }
        return pick("time_fast", copy::TIME_FAST, varier);
    }
    if let Some(think) = ctx.think_ms
        && think >= LONG_THINK_MS
        && ctx.class.is_positive()
        && ctx.ep_before >= COMFORTABLE_EP
    {
        return pick("time_slow", copy::TIME_SLOW, varier);
    }
    Vec::new()
}

fn deeper(ctx: &PlyCtx, has_time_clause: bool) -> Vec<Vec<Span>> {
    let mut rows = Vec::new();
    if let Some(row) = threat_row(ctx) {
        rows.push(row);
    }
    if let Some(text) = crate::lesson::continuation(ctx) {
        rows.push(vec![Span::Text { text }]);
    } else if !ctx.pv_text.is_empty() {
        let pool: &[&str] = if ctx.best_pv.first() == Some(&ctx.uci) {
            &[
                "the engine line starting with {mp} move is {pv}.",
                "the engine continues {pv}, {mp} move first.",
                "from {mp} move on, the engine's line is {pv}.",
                "the line the engine expects: {pv}.",
            ]
        } else {
            &[
                "the engine preferred {pv}.",
                "the engine's own choice here was {pv}.",
                "the engine would have gone {pv}.",
                "the line the engine had ready: {pv}.",
            ]
        };
        let slots = Slots {
            pv: ctx.pv_text.clone(),
            ..ctx.actor_slots()
        };
        rows.push(copy::fact(
            ctx.wording_turn(),
            "engine line",
            pool,
            &slots,
            &[],
        ));
    }
    // The concept row only describes what this move itself created, so the same standing pin is
    // not repeated on every ply.
    let destination = ctx.to.to_string();
    if let Some(motif) = ctx.played_motifs.iter().find(|m| {
        is_pin_or_fork(m.id) || (is_tactical(m.id) && m.squares.first() == Some(&destination))
    }) && let Some(row) = describe_motif(&ctx.after, motif)
    {
        rows.push(row);
    }
    rows.extend(crate::explain::rows(ctx, has_time_clause));
    rows
}

fn is_pin_or_fork(id: &str) -> bool {
    matches!(id, "fork" | "pin_absolute" | "pin_relative")
}

fn is_tactical(id: &str) -> bool {
    matches!(id, "skewer" | "trapped_piece")
}

pub(crate) fn threat_row(ctx: &PlyCtx) -> Option<Vec<Span>> {
    let (key, pool, part): (&str, &[&str], copy::Part<'_>) =
        if let Some(motif) = motifs::contains(&ctx.threat_motifs, "mate_threat") {
            (
                "row mate threat",
                &[
                    "{o} {o:threaten|threatens} mate on {x}.",
                    "there is a threat of mate on {x}.",
                    "{o} {o:have|has} mate on {x} in mind.",
                    "the square to watch is {x}, where {o} can mate.",
                ],
                ("x", vec![square_named(motif.squares.last()?)]),
            )
        } else if let Some(motif) = motifs::contains(&ctx.threat_motifs, "promotion_threat") {
            (
                "row promotion threat",
                &[
                    "{o} {o:are|is} one step from promoting on {x}.",
                    "{o} {o:have|has} a pawn one step from promoting on {x}.",
                    "one more step and {o} {o:promote|promotes} on {x}.",
                    "the square to watch is {x}, where {o} can promote.",
                ],
                ("x", vec![square_named(motif.squares.last()?)]),
            )
        } else {
            let (san, uci) = ctx.punish.as_ref()?;
            (
                "row reply",
                &[
                    "{o} can play {x}.",
                    "the reply to see is {x}.",
                    "{o} now {o:have|has} {x}.",
                    "it allows the reply {x}.",
                    "{o} can answer with {x}.",
                ],
                ("x", move_named(san, uci)),
            )
        };
    Some(copy::fact(
        ctx.wording_turn(),
        key,
        pool,
        &ctx.actor_slots(),
        &[part],
    ))
}

pub(crate) fn describe_motif(after: &Chess, motif: &Motif) -> Option<Vec<Span>> {
    let square = |index: usize| motif.squares.get(index).cloned();
    let role_at = |text: &str| {
        square_of(text, 0)
            .and_then(|sq| after.board().role_at(sq))
            .map(piece_name)
    };
    let square_span = |text: String| Span::Square {
        text: text.clone(),
        square: text,
    };
    let mut spans = Vec::new();
    match motif.id {
        "fork" => {
            let attacker = square(0)?;
            let first = square(1)?;
            let second = square(2)?;
            let attacker_role = role_at(&attacker).unwrap_or("piece");
            let first_role = role_at(&first).unwrap_or("piece");
            let second_role = role_at(&second).unwrap_or("piece");
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!("the {attacker_role} on "),
                },
            );
            copy::push(&mut spans, square_span(attacker.clone()));
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!(" forks the {first_role} on "),
                },
            );
            copy::push(&mut spans, square_span(first));
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!(" and the {second_role} on "),
                },
            );
            copy::push(&mut spans, square_span(second));
            copy::push(
                &mut spans,
                Span::Text {
                    text: ".".to_string(),
                },
            );
            Some(spans)
        }
        "pin_absolute" | "pin_relative" => {
            let attacker = square(0)?;
            let pinned = square(1)?;
            let behind = square(2)?;
            let pin = if motif.id == "pin_absolute" {
                " in an absolute pin to the "
            } else {
                " in a relative pin to the "
            };
            Some(vec![
                Span::Text {
                    text: format!("the {} on ", role_at(&attacker)?),
                },
                square_span(attacker),
                Span::Text {
                    text: format!(" holds the {} on ", role_at(&pinned)?),
                },
                square_span(pinned),
                Span::Text {
                    text: format!("{pin}{} on ", role_at(&behind)?),
                },
                square_span(behind),
                Span::Text { text: ".".into() },
            ])
        }
        "skewer" => {
            let attacker = square(0)?;
            let front = square(1)?;
            let behind = square(2)?;
            let attacker_role = role_at(&attacker).unwrap_or("piece");
            let role = role_at(&front).unwrap_or("piece");
            let behind_role = role_at(&behind).unwrap_or("piece");
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!("the {attacker_role} on "),
                },
            );
            copy::push(&mut spans, square_span(attacker));
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!(" attacks the {role} on "),
                },
            );
            copy::push(&mut spans, square_span(front));
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!(", and the {behind_role} on "),
                },
            );
            copy::push(&mut spans, square_span(behind));
            copy::push(
                &mut spans,
                Span::Text {
                    text: " is on the same line behind it.".to_string(),
                },
            );
            Some(spans)
        }
        "discovered_attack" => {
            let attacker = square(0)?;
            let target = square(1)?;
            let role = role_at(&target).unwrap_or("piece");
            copy::push(
                &mut spans,
                Span::Text {
                    text: "the move uncovers the attack from ".to_string(),
                },
            );
            copy::push(&mut spans, square_span(attacker));
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!(", which now hits the {role} on "),
                },
            );
            copy::push(&mut spans, square_span(target));
            copy::push(
                &mut spans,
                Span::Text {
                    text: ".".to_string(),
                },
            );
            Some(spans)
        }
        "hanging_piece" => {
            let victim = square(1)?;
            let role = role_at(&victim).unwrap_or("piece");
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!("the {role} on "),
                },
            );
            copy::push(&mut spans, square_span(victim));
            copy::push(
                &mut spans,
                Span::Text {
                    text: " is loose and can be taken.".to_string(),
                },
            );
            Some(spans)
        }
        "trapped_piece" => {
            let trapped = motif.squares.last()?.clone();
            let role = role_at(&trapped).unwrap_or("piece");
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!("the {role} on "),
                },
            );
            copy::push(&mut spans, square_span(trapped));
            copy::push(
                &mut spans,
                Span::Text {
                    text: " has no safe square to go to.".to_string(),
                },
            );
            Some(spans)
        }
        "overloaded_defender" => {
            let defender = square(0)?;
            let role = role_at(&defender).unwrap_or("piece");
            copy::push(
                &mut spans,
                Span::Text {
                    text: format!("the {role} on "),
                },
            );
            copy::push(&mut spans, square_span(defender));
            copy::push(
                &mut spans,
                Span::Text {
                    text: " is defending more than it can hold.".to_string(),
                },
            );
            Some(spans)
        }
        "mate_threat" => {
            let square = square(1)?;
            let mut spans = vec![Span::Text {
                text: "mate is threatened on ".to_string(),
            }];
            copy::push(&mut spans, square_span(square));
            copy::push(
                &mut spans,
                Span::Text {
                    text: ".".to_string(),
                },
            );
            Some(spans)
        }
        "back_rank_threat" => Some(vec![Span::Text {
            text: "mate on the back rank is threatened.".to_string(),
        }]),
        "promotion_threat" => {
            let square = square(1)?;
            let mut spans = vec![Span::Text {
                text: "the pawn is one step from promoting on ".to_string(),
            }];
            copy::push(&mut spans, square_span(square));
            copy::push(
                &mut spans,
                Span::Text {
                    text: ".".to_string(),
                },
            );
            Some(spans)
        }
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// Arrows and buttons
// ---------------------------------------------------------------------------------------------

fn arrow(from: &str, to: &str, color: ArrowColor) -> Arrow {
    Arrow {
        from: from.to_string(),
        to: to.to_string(),
        color,
    }
}

fn arrows(ctx: &PlyCtx) -> Vec<Arrow> {
    let mut arrows: Vec<Arrow> = Vec::new();
    // Red: the loss. The opponent's cheapest attacker onto the piece left hanging.
    if let Some((_, victim, attacker)) = ctx.own_loose {
        arrows.push(arrow(
            &attacker.to_string(),
            &victim.to_string(),
            ArrowColor::Red,
        ));
    }
    // Red: a mate the opponent now has.
    if let Some(motif) = motifs::contains(&ctx.threat_motifs, "mate_threat")
        && motif.squares.len() >= 2
    {
        arrows.push(arrow(&motif.squares[0], &motif.squares[1], ArrowColor::Red));
    }
    // Green: what should have been played.
    if should_share_best_move(ctx.class)
        && ctx.has_better_move()
        && let Some((_, uci)) = ctx.best.as_ref()
        && let (Some(from), Some(to)) = (square_of(uci, 0), square_of(uci, 2))
    {
        arrows.push(arrow(&from.to_string(), &to.to_string(), ArrowColor::Green));
    }
    // Blue: the opponent's plan, i.e. the reply that punishes the move.
    if let Some((_, uci)) = ctx.punish.as_ref()
        && let (Some(from), Some(to)) = (square_of(uci, 0), square_of(uci, 2))
    {
        arrows.push(arrow(&from.to_string(), &to.to_string(), ArrowColor::Blue));
    }
    // Orange: what makes a mate a mate (the checker's guard, the pieces covering the king's squares).
    if let Some(mate) = &ctx.mate {
        for (from, to) in crate::mate::arrows(&mate.anatomy) {
            arrows.push(arrow(
                &from.to_string(),
                &to.to_string(),
                ArrowColor::Orange,
            ));
        }
    }
    // Orange: the main idea of the move that was played, when it created a fork.
    if let Some(fork) = ctx.fork_in_played_move() {
        for target in fork.squares.iter().skip(1).take(2) {
            arrows.push(arrow(&fork.squares[0], target, ArrowColor::Orange));
        }
    }
    dedupe_arrows(arrows)
}

fn dedupe_arrows(arrows: Vec<Arrow>) -> Vec<Arrow> {
    let mut seen: Vec<Arrow> = Vec::new();
    for arrow in arrows {
        if seen.len() >= 6 {
            break;
        }
        if seen
            .iter()
            .any(|a| a.from == arrow.from && a.to == arrow.to && a.color == arrow.color)
        {
            continue;
        }
        seen.push(arrow);
    }
    seen
}

fn buttons(ctx: &PlyCtx) -> Vec<VisualButton> {
    let mut buttons = Vec::new();

    if let Some(fork) = ctx
        .fork_in_played_move()
        .or_else(|| ctx.fork_in_best_move())
    {
        let from_move = ctx.fork_in_played_move().is_some();
        let line = if from_move {
            vec![ctx.uci.clone()]
        } else {
            ctx.best.iter().map(|(_, uci)| uci.clone()).collect()
        };
        let arrows = fork
            .squares
            .iter()
            .skip(1)
            .map(|target| arrow(&fork.squares[0], target, ArrowColor::Orange))
            .collect();
        buttons.push(VisualButton {
            action: VisualAction::ShowFork,
            label: "Show fork".to_string(),
            line,
            from_before: true,
            arrows,
        });
    }

    if let Some((role, victim, attacker)) = ctx.own_loose {
        let mut line = vec![ctx.uci.clone()];
        if let Some((_, uci)) = ctx
            .punish
            .clone()
            .filter(|(_, uci)| square_of(uci, 2) == Some(victim))
            .or_else(|| helpers::capture_on(&ctx.after, victim))
        {
            line.push(uci);
        }
        buttons.push(VisualButton {
            action: VisualAction::ShowLostPiece,
            label: format!("Show lost {}", piece_name(role)),
            line,
            from_before: true,
            arrows: vec![arrow(
                &attacker.to_string(),
                &victim.to_string(),
                ArrowColor::Red,
            )],
        });
    }

    let mate_motif = motifs::contains(&ctx.threat_motifs, "mate_threat");
    if ctx.mate_available && ctx.has_better_move() {
        buttons.push(VisualButton {
            action: VisualAction::ShowMate,
            label: "Show mate".to_string(),
            line: best_line(ctx),
            from_before: true,
            arrows: Vec::new(),
        });
    } else if let Some(motif) = mate_motif
        && motif.squares.len() >= 2
    {
        buttons.push(VisualButton {
            action: VisualAction::ShowMate,
            label: "Show mate".to_string(),
            line: ctx.mate_reply.iter().map(|(_, uci)| uci.clone()).collect(),
            from_before: false,
            arrows: vec![arrow(&motif.squares[0], &motif.squares[1], ArrowColor::Red)],
        });
    }

    if let Some((_, uci)) = ctx.punish.as_ref()
        && !ctx.class.is_positive()
        && let (Some(from), Some(to)) = (square_of(uci, 0), square_of(uci, 2))
    {
        buttons.push(VisualButton {
            action: VisualAction::ShowThreat,
            label: "Show threat".to_string(),
            line: vec![uci.clone()],
            from_before: false,
            arrows: vec![arrow(&from.to_string(), &to.to_string(), ArrowColor::Blue)],
        });
    }

    if ctx.has_better_move() {
        let arrows = match ctx.fork_in_best_move() {
            Some(fork) => fork
                .squares
                .iter()
                .skip(1)
                .map(|target| arrow(&fork.squares[0], target, ArrowColor::Orange))
                .collect(),
            None => Vec::new(),
        };
        buttons.push(VisualButton {
            action: VisualAction::ShowIdea,
            label: "Show idea".to_string(),
            line: best_line(ctx),
            from_before: true,
            arrows,
        });
    }

    buttons
}

/// The better line to replay: the PV when it exists, otherwise the single best move.
fn best_line(ctx: &PlyCtx) -> Vec<String> {
    if !ctx.best_pv.is_empty() {
        return ctx.best_pv.iter().take(8).cloned().collect();
    }
    ctx.best
        .as_ref()
        .map(|(_, uci)| vec![uci.clone()])
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn square_helpers_reject_short_and_invalid_input() {
        assert!(square_of("e2e4", 0).is_some());
        assert!(square_of("e2e4", 2).is_some());
        assert!(square_of("e2", 2).is_none());
        assert!(square_of("z9z9", 0).is_none());
    }

    #[test]
    fn san_line_stops_at_the_first_illegal_move() {
        let pos =
            motifs::parse_position("rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1")
                .unwrap();
        let line = vec!["g1f3".to_string(), "e7e5".to_string(), "e1e5".to_string()];
        assert_eq!(san_line(&pos, &line, 3), vec!["Nf3", "e5"]);
    }
}
