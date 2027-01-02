//! Questions about one position, answered from an engine search of it: the talk on the Analysis
//! board. There is no game around it, so nobody is "you", and nothing here knows what was played
//! before except the one move the reader just tried.
//!
//! The answers reuse what the notes and their conversations are made of. A search that goes on can
//! change its mind, so every answer comes with what it rests on ([`PositionReply::basis`]).

use openply_analysis::grade::{GradeTuning, loss_band_with};
use openply_analysis::winprob::expected_points;
use openply_core::{
    Color, DelayKind, Game, GameId, GameResult, Line, MoveClass, MoveRecord, Phase, Platform,
    Player, PlyAnalysis, PositionEval, Score, Source, SpeedOrigin, TimeControl,
};
use serde::{Deserialize, Serialize};
use shakmaty::{Chess, EnPassantMode, Position, Role, fen::Fen};

use crate::actor::{Actor, Perspective};
use crate::copy::{self, Slots, Varier};
use crate::explain::{self, ideas};
use crate::helpers;
use crate::ply::{self, PlyCtx};
use crate::prose::{self, Prose, word};
use crate::replies::{self, CLEAR_GAP, PLAN_MOVES, SLIGHT_GAP, THREAT_GAIN};
use crate::{CoachDetail, CoachLanguage, CoachPersona, CoachVoice, Span, motifs};

/// A search shallower than this has not settled on anything worth explaining.
const MIN_DEPTH: u16 = 10;
/// Up to this move number a position reads as an opening.
const OPENING_MOVES: u32 = 10;
/// Ideas ranked below this are true of too many moves to be the point of one.
const TELLING: u8 = 40;

/// A question about the position on the board. The UI owns the visible wording and skips one it
/// does not know.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PositionQuestion {
    /// "What did Nf3 change?" Always names the move in [`PositionReply::about`].
    Tried,
    /// "Who is better, and why?"
    Standing,
    /// "What is the threat?"
    Danger,
    /// "What does Nf3 do?" Always names the move in [`PositionReply::about`].
    BestMove,
    /// "How does it go on?"
    Line,
}

/// The move a question names.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionMove {
    pub san: String,
    pub uci: String,
}

/// One question about a position with its answer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionReply {
    pub question: PositionQuestion,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub about: Option<PositionMove>,
    pub answer: Vec<Span>,
    /// What the answer rests on. When a later search gives the same question another basis, this
    /// answer is out of date.
    pub basis: String,
}

/// The move that led to the position, and the search of the position it was played in.
#[derive(Debug, Clone, Copy)]
pub struct TriedMove<'a> {
    pub before: &'a PositionEval,
    pub uci: &'a str,
}

/// What the coach can say about the position in `eval`, or nothing while the search is too shallow
/// or its position cannot be read. Scores are from the side to move, as the engine gives them.
/// The players are always White and Black, whatever `voice` calls them in a game.
pub fn position_talk(
    eval: &PositionEval,
    tried: Option<TriedMove<'_>>,
    voice: CoachVoice,
) -> Vec<PositionReply> {
    let Some(pos) = motifs::parse_position(&eval.fen) else {
        return Vec::new();
    };
    let mut varier = Varier::default();
    let mut replies: Vec<PositionReply> = Vec::new();
    replies.extend(tried.and_then(|t| tried_move(&pos, eval, t, voice, &mut varier)));
    if let Some(over) = game_over(&pos, voice.language) {
        replies.push(over);
        return replies;
    }
    if let Some(ctx) = usable(eval).and_then(|best| best_context(&pos, eval, best, voice)) {
        replies.extend(standing(&ctx, &mut varier));
        replies.extend(danger(&ctx, &mut varier));
        replies.extend(best_move(&ctx, &mut varier));
        replies.extend(line(&ctx, &mut varier));
    }
    let order = order(voice.persona);
    replies.sort_by_key(|r| order.iter().position(|q| *q == r.question));
    replies
}

/// What each personality turns to first. A move just tried is what the reader is thinking about.
fn order(persona: CoachPersona) -> [PositionQuestion; 5] {
    use PositionQuestion::*;
    match persona {
        CoachPersona::Classic => [Tried, Standing, Danger, BestMove, Line],
        CoachPersona::Mentor => [Tried, Danger, Standing, BestMove, Line],
        CoachPersona::Tactician => [Tried, Danger, BestMove, Line, Standing],
        CoachPersona::Strategist => [Tried, Standing, BestMove, Line, Danger],
        CoachPersona::Competitor => [Tried, Standing, BestMove, Danger, Line],
    }
}

/// The best line of a search deep enough to explain.
fn usable(eval: &PositionEval) -> Option<&Line> {
    eval.best().filter(|_| eval.depth >= MIN_DEPTH)
}

/// `basis` is what the answer rests on, in English whatever the answer is in: it is compared, never
/// shown.
fn reply(
    language: CoachLanguage,
    question: PositionQuestion,
    answer: &Prose,
    basis: String,
) -> PositionReply {
    PositionReply {
        question,
        about: None,
        answer: answer.spans(language),
        basis,
    }
}

/// The English of a sentence, to tell two answers apart.
fn english(prose: &Prose) -> String {
    prose.plain(CoachLanguage::En)
}

/// A finished game needs no engine.
fn game_over(pos: &Chess, language: CoachLanguage) -> Option<PositionReply> {
    let colors = Perspective::colors();
    let about = |color| Slots {
        mover: colors.of(color).clone(),
        ..Slots::default()
    };
    let said = if pos.is_checkmate() {
        copy::render(
            "It is checkmate. {M} {m:have|has} won.",
            &about(!pos.turn()),
        )?
    } else if pos.is_stalemate() {
        copy::render(
            "It is stalemate. {M} {m:are|is} not in check and {m:have|has} no legal move, so the game is drawn.",
            &about(pos.turn()),
        )?
    } else if pos.is_insufficient_material() {
        word("The game is drawn. Neither side has enough material left to give checkmate.")
    } else {
        return None;
    };
    let basis = english(&said);
    Some(reply(language, PositionQuestion::Standing, &said, basis))
}

/// The phase a single position reads as: only the choice of ideas depends on it.
fn phase(pos: &Chess) -> Phase {
    let pieces: i32 = pos
        .board()
        .iter()
        .filter(|(_, piece)| !matches!(piece.role, Role::Pawn | Role::King))
        .map(|(_, piece)| helpers::value(piece.role))
        .sum();
    if u32::try_from(pieces).is_ok_and(|n| n <= openply_analysis::ENDGAME_NON_PAWN_MATERIAL) {
        Phase::Endgame
    } else if pos.fullmoves().get() <= OPENING_MOVES {
        Phase::Opening
    } else {
        Phase::Middlegame
    }
}

fn core_color(color: shakmaty::Color) -> Color {
    match color {
        shakmaty::Color::White => Color::White,
        shakmaty::Color::Black => Color::Black,
    }
}

/// The context of the engine's own move, as if it had been played.
fn best_context(
    pos: &Chess,
    eval: &PositionEval,
    best: &Line,
    voice: CoachVoice,
) -> Option<PlyCtx> {
    let ep = expected_points(best.score);
    context(
        pos,
        eval,
        &best.uci,
        MoveClass::Best,
        (best.score, ep),
        None,
        voice,
    )
}

/// The facts about `uci` in `pos`, through the same door as the notes of a review: a game of that
/// one move, with the engine's reply behind it where `after` is known.
fn context(
    pos: &Chess,
    eval: &PositionEval,
    uci: &str,
    class: MoveClass,
    (score_after, ep_after): (Score, f64),
    after: Option<&PositionEval>,
    voice: CoachVoice,
) -> Option<PlyCtx> {
    let best = eval.best()?;
    let ep_before = expected_points(best.score);
    let mut moves = Vec::new();
    let mut plies = Vec::new();
    let mut at = pos.clone();
    let reply = after.and_then(PositionEval::best);
    let steps = std::iter::once((uci, class, best, ep_before, score_after, ep_after)).chain(
        reply.map(|line| {
            let ep = expected_points(line.score);
            (line.uci.as_str(), MoveClass::Best, line, ep, line.score, ep)
        }),
    );
    for (index, (uci, class, best, ep_before, score_after, ep_after)) in steps.enumerate() {
        let (san, _) = helpers::san_of(&at, uci)?;
        let mover = core_color(at.turn());
        let phase = phase(&at);
        at = motifs::play_uci(&at, uci)?;
        let ply = u16::try_from(index + 1).ok()?;
        moves.push(MoveRecord {
            ply,
            san: san.clone(),
            uci: uci.to_string(),
            fen_after: Fen::from_position(&at, EnPassantMode::Legal).to_string(),
            clock_ms: None,
            think_ms: None,
        });
        plies.push(PlyAnalysis {
            ply,
            color: mover,
            san,
            uci: uci.to_string(),
            phase,
            score_before: best.score,
            score_after,
            ep_before,
            ep_after,
            ep_loss: (ep_before - ep_after).max(0.0),
            class,
            overridden_band: None,
            turning_point: false,
            best_uci: Some(best.uci.clone()),
            best_pv: best.pv.clone(),
            ep_if_best: Some(ep_before),
            think_ms: None,
            pressure: None,
            motifs: Vec::new(),
            blunder_cause: None,
            error_cause: None,
            sacrificed_material: 0,
            best_class: None,
            move_accuracy: 100.0,
            boundary: None,
        });
    }
    let game = board_game(&eval.fen, moves);
    ply::context(
        &game,
        plies.first()?,
        0,
        plies.get(1),
        Some(eval),
        &Perspective::colors(),
        voice,
    )
}

/// A game that starts from this position. Its id only picks the phrasing.
pub fn board_game(fen: &str, moves: Vec<MoveRecord>) -> Game {
    let player = || Player {
        name: String::new(),
        rating: None,
        title: None,
    };
    let place: Vec<&str> = fen.split(' ').take(2).collect();
    Game {
        id: GameId(place.join(" ")),
        alternate_ids: Vec::new(),
        source: Source::Pgn,
        platform: Platform::Unknown,
        external_id: None,
        url: None,
        white: player(),
        black: player(),
        user_color: None,
        result: GameResult::Unknown,
        termination: None,
        time_control: TimeControl {
            raw: "-".to_string(),
            initial_ms: 0,
            increment_ms: 0,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: Vec::new(),
            daily_seconds_per_move: None,
            speed: None,
            speed_origin: SpeedOrigin::Derived,
        },
        rated: None,
        started_at: None,
        initial_fen: fen.to_string(),
        moves,
        opening: None,
        origin: None,
        pgn: String::new(),
        tags: Vec::new(),
        favourite: false,
        imported_at: 0,
        updated_at: 0,
    }
}

/// Who is better, and what the count of the material says about it, now and at the end of the
/// engine's line.
fn standing(ctx: &PlyCtx, varier: &mut Varier) -> Option<PositionReply> {
    let phrase = verdict(ctx, ctx.score_before, ctx.ep_before);
    let slots = Slots {
        phrase: phrase.clone(),
        ..ctx.actor_slots()
    };
    let mut answer = replies::say(ctx, varier, "pos_standing", &slots)?;
    let reason = reason(ctx);
    let basis = format!(
        "{}|{}",
        english(&phrase),
        reason.as_ref().map(english).unwrap_or_default()
    );
    if let Some(reason) = reason {
        copy::push_sentence(&mut answer, reason);
    }
    Some(reply(
        ctx.voice.language,
        PositionQuestion::Standing,
        &answer,
        basis,
    ))
}

/// Where the game stands, said about the side that is better: "White is winning".
fn verdict(ctx: &PlyCtx, score: Score, ep: f64) -> Prose {
    let (one, two, score, ep) = if ep < 0.5 {
        (ctx.other(), ctx.mover(), score.negate(), 1.0 - ep)
    } else {
        (ctx.mover(), ctx.other(), score, ep)
    };
    explain::outcome(one, two, score, ep)
}

/// What the material has to do with the verdict. It says the edge lies elsewhere only when the count
/// at the end of the line says so too.
fn reason(ctx: &PlyCtx) -> Option<Prose> {
    if matches!(ctx.score_before, Score::Mate(_)) {
        return None;
    }
    let turn = ctx.before.turn();
    let level = explain::is_level(ctx.ep_before);
    let ahead = if ctx.ep_before < 0.5 { !turn } else { turn };
    let now = replies::is_settled(&ctx.before).then(|| helpers::material_lead(&ctx.before, ahead));
    let moves = ctx.best_pv.len().min(PLAN_MOVES);
    let end = replies::line_end(&ctx.before, &ctx.best_pv, moves)
        .filter(replies::is_settled)
        .map(|at| helpers::material_lead(&at, ahead));
    let (one, two) = (ctx.perspective.of(ahead), ctx.perspective.of(!ahead));
    let points = |up: &Actor, down: &Actor, template: &'static str, n: i32| {
        let slots = Slots {
            mover: up.clone(),
            other: down.clone(),
            ..Slots::default()
        };
        Some(prose::say(
            template,
            &slots,
            vec![("p", replies::points(n))],
        ))
    };
    if level {
        return match now? {
            0 => Some(word("Material is level too.")),
            lead => {
                let (up, down) = if lead > 0 { (one, two) } else { (two, one) };
                points(
                    up,
                    down,
                    "{M} {m:are|is} {p} of material ahead, and {o} {o:have|has} enough for it.",
                    lead.abs(),
                )
            }
        };
    }
    match (now, end) {
        (_, Some(end)) if end > 0 && now.is_none_or(|now| end > now) => points(
            one,
            two,
            "At the end of the engine's line {m} {m:are|is} {p} of material ahead.",
            end,
        ),
        (Some(now), _) if now > 0 => points(one, two, "{M} {m:are|is} {p} of material ahead.", now),
        (Some(now), Some(0)) if now <= 0 => Some(word(
            "Material is level at the end of the engine's line, so the edge is in how the pieces stand.",
        )),
        (Some(now), Some(end)) if now < 0 && end < 0 => points(
            one,
            two,
            "{M} {m:are|is} {p} of material behind, so the edge is in how the pieces stand.",
            -now,
        ),
        _ => None,
    }
}

/// What the side that is not to move would do with a free move, and whether the engine's move stops
/// it. No question without a threat: "nothing" would claim more than was looked at.
fn danger(ctx: &PlyCtx, varier: &mut Varier) -> Option<PositionReply> {
    if ctx.before.is_check() {
        let answer = replies::say(ctx, varier, "pos_check", &ctx.actor_slots())?;
        return Some(reply(
            ctx.voice.language,
            PositionQuestion::Danger,
            &answer,
            "check".to_string(),
        ));
    }
    let threat = helpers::threat_by(&ctx.before, !ctx.before.turn(), THREAT_GAIN)?;
    let key = if threat.target.is_some() {
        "pos_threat_capture"
    } else {
        "pos_threat_mate"
    };
    let mut answer = replies::say(ctx, varier, key, &replies::threat_slots(ctx, &threat))?;
    // A check only puts the threat off, and a line in which it is carried out does not stop it.
    let met = !ctx.after.is_check()
        && !ctx.best_pv.contains(&threat.mv.1)
        && !threat.still_works(&ctx.after, THREAT_GAIN);
    if met {
        let slots = Slots {
            san: ctx.best.clone(),
            ..ctx.actor_slots()
        };
        copy::push_sentence(
            &mut answer,
            replies::say(ctx, varier, "pos_threat_met", &slots)?,
        );
    }
    let stops = if met { ctx.uci.as_str() } else { "" };
    let basis = format!("{}|{stops}", threat.mv.1);
    Some(reply(
        ctx.voice.language,
        PositionQuestion::Danger,
        &answer,
        basis,
    ))
}

/// The ideas behind the engine's move, and how far it stands above the next one.
fn best_move(ctx: &PlyCtx, varier: &mut Varier) -> Option<PositionReply> {
    let best = ctx.best.clone()?;
    let slots = Slots {
        san: Some(best.clone()),
        ..ctx.actor_slots()
    };
    let mut answer = replies::say(ctx, varier, "pos_best", &slots)?;
    if ctx.is_mate {
        copy::push_sentence(&mut answer, word("it is checkmate."));
    }
    let most = match ctx.voice.detail {
        CoachDetail::Brief => 1,
        CoachDetail::Normal => 2,
        CoachDetail::Detailed => 3,
    };
    let mut ideas = ideas::played(ctx, None);
    // "It is the first choice" does not say what a move does.
    if ideas.is_empty() && !ctx.is_mate {
        return None;
    }
    // Without a telling idea the plainest one is still worth a sentence.
    if ideas.iter().any(|idea| idea.rank >= TELLING) {
        ideas.retain(|idea| idea.rank >= TELLING);
    } else {
        ideas.truncate(1);
    }
    for idea in ideas.into_iter().take(most) {
        copy::push_sentence(&mut answer, idea.spans);
    }
    let mut basis = best.1.clone();
    if let Some((key, next, phrase)) = compared(ctx) {
        basis = format!("{basis}|{key}|{}|{}", next.1, english(&phrase));
        let slots = Slots {
            san2: Some(next),
            phrase,
            ..ctx.actor_slots()
        };
        copy::push_sentence(&mut answer, replies::say(ctx, varier, key, &slots)?);
    }
    Some(PositionReply {
        about: Some(PositionMove {
            san: best.0,
            uci: best.1,
        }),
        ..reply(
            ctx.voice.language,
            PositionQuestion::BestMove,
            &answer,
            basis,
        )
    })
}

type Compared = (&'static str, (String, String), Prose);

/// The engine's second move beside its first. Silent in between, where neither "as good" nor
/// "worse" is safe to say.
fn compared(ctx: &PlyCtx) -> Option<Compared> {
    let next = ctx.options.iter().find(|option| option.uci != ctx.uci)?;
    let gap = ctx.ep_before - next.ep;
    let named = (next.san.clone(), next.uci.clone());
    let mates = |score| matches!(score, Score::Mate(_));
    if gap.abs() < CLEAR_GAP / 2.0 && mates(ctx.score_before) == mates(next.score) {
        return Some(("pos_close", named, Prose::new()));
    }
    let (with, without) = (
        verdict(ctx, ctx.score_before, ctx.ep_before),
        verdict(ctx, next.score, next.ep),
    );
    (gap >= SLIGHT_GAP && with != without).then_some(("pos_gap", named, without))
}

/// The engine's main line, in the words of the plan in a review.
fn line(ctx: &PlyCtx, varier: &mut Varier) -> Option<PositionReply> {
    let mut answer = replies::plan(ctx, varier)?;
    let moves = ctx.best_pv.len().min(PLAN_MOVES);
    if let Some(row) =
        replies::line_balance(ctx, &ctx.before, &ctx.best_pv, moves, replies::When::After)
    {
        copy::push_sentence(&mut answer, row);
    }
    // The tail of a line changes with every depth. What it is about is its beginning.
    let basis = ctx.best_pv.iter().take(3).cloned().collect::<Vec<_>>();
    Some(reply(
        ctx.voice.language,
        PositionQuestion::Line,
        &answer,
        basis.join(" "),
    ))
}

/// What the move the reader tried did to the game, against the engine's choice in that position.
fn tried_move(
    pos: &Chess,
    eval: &PositionEval,
    tried: TriedMove<'_>,
    voice: CoachVoice,
    varier: &mut Varier,
) -> Option<PositionReply> {
    let before = motifs::parse_position(&tried.before.fen)?;
    let best = usable(tried.before)?;
    // The two searches must belong together: that move, in that position, gives this one.
    let after = motifs::play_uci(&before, tried.uci)?;
    if after.board() != pos.board() || after.turn() != pos.turn() {
        return None;
    }
    let (score_after, ep_after) = if after.is_checkmate() {
        (Score::Mate(1), 1.0)
    } else if after.is_game_over() {
        (Score::Cp(0), 0.5)
    } else {
        let score = usable(eval)?.score.negate();
        (score, expected_points(score))
    };
    let loss = expected_points(best.score) - ep_after;
    let is_best = best.uci == tried.uci;
    let class = loss_band_with(loss, is_best, &GradeTuning::default());
    let ctx = context(
        &before,
        tried.before,
        tried.uci,
        class,
        (score_after, ep_after),
        Some(eval),
        voice,
    )?;
    let own = (ctx.san.clone(), ctx.uci.clone());
    let about = Some(PositionMove {
        san: own.0.clone(),
        uci: own.1.clone(),
    });
    if ctx.is_mate {
        return Some(PositionReply {
            about,
            ..reply(
                voice.language,
                PositionQuestion::Tried,
                &word("It ended the game: that is checkmate."),
                "mate".to_string(),
            )
        });
    }
    let with = verdict(&ctx, ctx.score_before, ctx.ep_before);
    let now = if after.is_game_over() {
        word("the game is drawn")
    } else {
        verdict(&ctx, score_after, ep_after)
    };
    let key = if is_best {
        "pos_tried_best"
    } else if loss < CLEAR_GAP {
        "pos_tried_near"
    } else if with == now {
        "pos_tried_same"
    } else {
        "pos_tried_change"
    };
    let slots = Slots {
        san: Some(own),
        san2: ctx.best.clone(),
        phrase: now.clone(),
        ending: with.clone(),
        ..ctx.actor_slots()
    };
    let mut answer = replies::say(&ctx, varier, key, &slots)?;
    let wanted = usize::from(voice.detail != CoachDetail::Brief);
    for idea in ideas::played(&ctx, None)
        .into_iter()
        .filter(|idea| idea.rank >= TELLING)
        .take(wanted)
    {
        copy::push_sentence(&mut answer, idea.spans);
    }
    let basis = format!("{key}|{}|{}|{}", best.uci, english(&with), english(&now));
    Some(PositionReply {
        about,
        ..reply(voice.language, PositionQuestion::Tried, &answer, basis)
    })
}
