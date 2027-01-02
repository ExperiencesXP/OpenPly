//! The talk about the whole game: where it turned, what went well, what to work on and which moment to
//! replay, with the follow-ups to each.
//!
//! It is about the archive owner. In a game without one, what went well is about the side that played
//! better, and what to work on about the side that lost more.

use openply_core::{BlunderCause, Color, Game, GameAnalysis, MoveClass, Phase, PlyAnalysis};

use crate::actor::{Actor, Perspective};
use crate::copy::{self, Slots, Varier};
use crate::explain::{self, ideas};
use crate::persona::CoachVoice;
use crate::ply::{self, PlyCtx};
use crate::prose::{self, Prose, number, text, word};
use crate::story::{self, BeatKind, Story};
use crate::{CoachQuestion, CoachReply, dialogue, lines, summary};

/// A run of strong moves worth a question.
const LONG_RUN: usize = 4;
/// Enough moves outside the book to compare phases or count strong ones.
const ENOUGH_MOVES: usize = 5;
/// A think worth naming.
const LONG_THINK_MS: u64 = 30_000;
/// At most this many moves are listed in one sentence.
const LISTED: usize = 3;

struct Talk<'a> {
    game: &'a Game,
    analysis: &'a GameAnalysis,
    story: Story,
    perspective: Perspective,
    voice: CoachVoice,
    turning: Option<usize>,
    varier: Varier,
}

pub(crate) fn build(game: &Game, analysis: &GameAnalysis, voice: CoachVoice) -> Vec<CoachReply> {
    if analysis.plies.len() < 4 {
        return Vec::new();
    }
    let turning = summary::turning_ply(analysis)
        .and_then(|turning| analysis.plies.iter().position(|p| p.ply == turning));
    let mut talk = Talk {
        game,
        analysis,
        story: Story::new(game, analysis),
        perspective: Perspective::for_game(game, voice.addressing),
        voice,
        turning,
        varier: Varier::default(),
    };
    let replies = talk.replies();
    dialogue::arrange(replies, dialogue::talk_order(voice.persona))
}

impl Talk<'_> {
    fn replies(&mut self) -> Vec<CoachReply> {
        let good = self.side(|p| f64::from(u8::from(story::is_strong(p.class))));
        let bad = self.side(|p| p.ep_loss);
        let worst = self.worst(bad);
        let theme = self.theme(bad);
        let focus = theme.as_ref().map_or(worst, |theme| theme.last().copied());
        let replay = self.moment(bad, worst);

        let mut replies = Vec::new();
        replies.extend(self.turning_point());
        replies.extend(self.went_well(good));
        replies.extend(self.work_on(bad, focus, theme.as_deref()));
        replies.extend(self.replay(replay));
        replies.extend(self.clock(bad));
        replies.extend(self.comeback(good));
        replies.extend(self.streak(good));
        replies.extend(self.opening(good));
        replies.extend(focus.and_then(|at| self.next_time(at)));
        replies.extend(self.where_else(bad, focus, theme.as_deref()));

        // What happened at the moments just named, and what the better move would have changed.
        let mut moments: Vec<usize> = Vec::new();
        for at in [self.turning, self.high_points(good).first().copied(), focus]
            .into_iter()
            .flatten()
        {
            if !moments.contains(&at) {
                moments.push(at);
            }
        }
        for at in &moments {
            replies.extend(self.what_happened(*at));
        }
        for at in replay.into_iter().chain(self.turning) {
            if !replies.iter().any(|r| {
                r.question == CoachQuestion::WhatIf
                    && r.about.as_ref().is_some_and(|a| a.ply == self.ply(at).ply)
            }) {
                replies.extend(self.what_if(at));
            }
        }
        replies
    }

    /// The archive owner, or the side with the higher average of `weight`.
    fn side(&self, weight: impl Fn(&PlyAnalysis) -> f64) -> Color {
        if let Some(user) = self.game.user_color {
            return user;
        }
        let average = |side: Color| {
            let own: Vec<f64> = self
                .analysis
                .plies
                .iter()
                .filter(|p| p.color == side && p.class != MoveClass::Book)
                .map(&weight)
                .collect();
            own.iter().sum::<f64>() / own.len().max(1) as f64
        };
        if average(Color::Black) > average(Color::White) {
            Color::Black
        } else {
            Color::White
        }
    }

    fn ply(&self, at: usize) -> &PlyAnalysis {
        &self.analysis.plies[at]
    }

    fn number(&self, at: usize) -> u64 {
        summary::move_number(self.game, self.ply(at).ply)
    }

    fn san(&self, at: usize) -> Option<(String, String)> {
        let ply = self.ply(at);
        Some((ply.san.clone(), ply.uci.clone()))
    }

    fn actor(&self, side: Color) -> &Actor {
        self.perspective.of_core(side)
    }

    /// Expected score of `side` when `ep` belongs to the player of the move at `at`.
    fn ep_of(&self, side: Color, at: usize, ep: f64) -> f64 {
        if self.ply(at).color == side {
            ep
        } else {
            1.0 - ep
        }
    }

    fn slots(&self, side: Color) -> Slots {
        Slots {
            mover: self.actor(side).clone(),
            other: self.actor(side.other()).clone(),
            ..Slots::default()
        }
    }

    /// Slots that name the move at `at` as `{san}` on move `{n}`.
    fn slots_at(&self, side: Color, at: usize) -> Slots {
        Slots {
            san: self.san(at),
            n: self.number(at),
            ..self.slots(side)
        }
    }

    fn say(&mut self, key: &'static str, slots: &Slots) -> Option<Prose> {
        let hash = copy::hash_for(
            self.voice.persona,
            self.game.id.as_str(),
            0,
            0xb000_000b ^ copy::hash(key, 0, 0),
        );
        let pool = lines::pool(self.voice.persona, key);
        let mut spans = copy::say(&mut self.varier, key, pool, slots, hash)?;
        copy::capitalise(&mut spans);
        Some(spans)
    }

    fn reply(
        &self,
        question: CoachQuestion,
        at: Option<usize>,
        answer: Option<Prose>,
    ) -> Option<CoachReply> {
        Some(CoachReply {
            question,
            about: at.map(|at| story::about(self.ply(at))),
            answer: answer
                .filter(|spans| !spans.is_empty())?
                .spans(self.voice.language),
            next: Vec::new(),
        })
    }

    fn context(&self, at: usize) -> Option<PlyCtx> {
        ply::context(
            self.game,
            self.ply(at),
            at,
            self.analysis.plies.get(at + 1),
            None,
            &self.perspective,
            self.voice,
        )
    }

    // -----------------------------------------------------------------------------------------
    // The four questions every game gets
    // -----------------------------------------------------------------------------------------

    fn turning_point(&mut self) -> Option<CoachReply> {
        let Some(at) = self.turning else {
            let at = (0..self.analysis.plies.len())
                .max_by(|a, b| self.ply(*a).ep_loss.total_cmp(&self.ply(*b).ep_loss))
                .filter(|at| self.ply(*at).ep_loss > 0.0)?;
            let slots = self.slots_at(self.ply(at).color, at);
            let answer = self.say("talk_no_turn", &slots);
            return self.reply(CoachQuestion::TurningPoint, Some(at), answer);
        };
        let side = self.game.user_color.unwrap_or(self.ply(at).color);
        let clause = |ep| explain::standing_then(self.actor(side), self.ep_of(side, at, ep));
        let (before, after) = (
            clause(self.ply(at).ep_before),
            clause(self.ply(at).ep_after),
        );
        let key = if before == after {
            "talk_turn_same"
        } else {
            "talk_turn"
        };
        let slots = Slots {
            phrase: before,
            ending: after,
            ..self.slots_at(side, at)
        };
        let answer = self.say(key, &slots);
        self.reply(CoachQuestion::TurningPoint, Some(at), answer)
    }

    /// The Brilliant and Great moves of `side`, Brilliant first.
    fn high_points(&self, side: Color) -> Vec<usize> {
        let of = |class| {
            (0..self.analysis.plies.len())
                .filter(move |at| self.ply(*at).color == side && self.ply(*at).class == class)
        };
        of(MoveClass::Brilliant)
            .chain(of(MoveClass::Great))
            .collect()
    }

    /// The moves of `side` after the opening book.
    fn own_moves(&self, side: Color) -> Vec<usize> {
        (0..self.analysis.plies.len())
            .filter(|at| self.ply(*at).color == side && self.ply(*at).class != MoveClass::Book)
            .collect()
    }

    fn went_well(&mut self, side: Color) -> Option<CoachReply> {
        let high = self.high_points(side);
        let mut answer = Prose::new();
        if let Some(first) = high.first() {
            let slots = self.slots_at(side, *first);
            copy::push_sentence(&mut answer, self.say("talk_high_point", &slots)?);
        }
        if let Some(second) = high.get(1) {
            let slots = self.slots_at(side, *second);
            copy::push_sentence(&mut answer, self.say("talk_second_point", &slots)?);
        }
        let own = self.own_moves(side);
        let strong = own
            .iter()
            .filter(|at| story::is_strong(self.ply(**at).class))
            .count();
        if own.len() >= ENOUGH_MOVES && strong * 2 >= own.len() {
            let slots = Slots {
                n: strong as u64,
                n2: own.len() as u64,
                ..self.slots(side)
            };
            copy::push_sentence(&mut answer, self.say("talk_share", &slots)?);
        } else if let Some(phase) = self.steadiest_phase(&own) {
            let slots = Slots {
                phrase: word(phase),
                ..self.slots(side)
            };
            copy::push_sentence(&mut answer, self.say("talk_phase", &slots)?);
        }
        self.reply(CoachQuestion::WentWell, high.first().copied(), Some(answer))
    }

    /// The phase with the lowest average loss, when at least two phases can be compared.
    fn steadiest_phase(&self, own: &[usize]) -> Option<&'static str> {
        let mut phases: Vec<(f64, &'static str)> = [
            (Phase::Opening, "opening"),
            (Phase::Middlegame, "middlegame"),
            (Phase::Endgame, "endgame"),
        ]
        .into_iter()
        .filter_map(|(phase, name)| {
            let losses: Vec<f64> = own
                .iter()
                .map(|at| self.ply(*at))
                .filter(|p| p.phase == phase)
                .map(|p| p.ep_loss)
                .collect();
            (losses.len() >= ENOUGH_MOVES)
                .then(|| (losses.iter().sum::<f64>() / losses.len() as f64, name))
        })
        .collect();
        phases.sort_by(|a, b| a.0.total_cmp(&b.0));
        phases.get(1).and(phases.first()).map(|(_, name)| *name)
    }

    /// The errors of `side` in the order they were played.
    fn errors(&self, side: Color) -> Vec<usize> {
        self.own_moves(side)
            .into_iter()
            .filter(|at| self.ply(*at).class.retry_eligible())
            .collect()
    }

    fn worst(&self, side: Color) -> Option<usize> {
        self.errors(side)
            .into_iter()
            .max_by(|a, b| self.ply(*a).ep_loss.total_cmp(&self.ply(*b).ep_loss))
    }

    /// The errors of the kind that came up most often, when one came up at least twice; the most
    /// expensive one last.
    fn theme(&self, side: Color) -> Option<Vec<usize>> {
        let mut groups: Vec<(&'static str, Vec<usize>)> = Vec::new();
        for at in self.errors(side) {
            let Some(phrase) = self.ply(at).blunder_cause.and_then(story::error_phrase) else {
                continue;
            };
            match groups.iter_mut().find(|(p, _)| *p == phrase) {
                Some((_, moves)) => moves.push(at),
                None => groups.push((phrase, vec![at])),
            }
        }
        let cost = |moves: &[usize]| moves.iter().map(|at| self.ply(*at).ep_loss).sum::<f64>();
        let (_, mut moves) = groups
            .into_iter()
            .filter(|(_, moves)| moves.len() > 1)
            .max_by(|a, b| (a.1.len().cmp(&b.1.len())).then(cost(&a.1).total_cmp(&cost(&b.1))))?;
        moves.sort_by(|a, b| self.ply(*a).ep_loss.total_cmp(&self.ply(*b).ep_loss));
        Some(moves)
    }

    fn work_on(
        &mut self,
        side: Color,
        focus: Option<usize>,
        theme: Option<&[usize]>,
    ) -> Option<CoachReply> {
        let focus = focus?;
        let cause = self.ply(focus).blunder_cause;
        let mut answer = Prose::new();
        if let Some(moves) = theme {
            let slots = Slots {
                n: moves.len() as u64,
                phrase: word(cause.and_then(story::error_phrase)?),
                ..self.slots(side)
            };
            answer = self.say("talk_theme", &slots)?;
            self.push_moves(&mut answer, moves);
        } else {
            let slots = self.slots_at(side, focus);
            copy::push_sentence(&mut answer, self.say("talk_worst", &slots)?);
        }
        let slots = Slots {
            phrase: word(topic(cause, self.ply(focus).phase)),
            ..self.slots(side)
        };
        copy::push_sentence(&mut answer, self.say("talk_topic", &slots)?);
        self.reply(CoachQuestion::WorkOn, Some(focus), Some(answer))
    }

    /// Appends "Nf3 on move 4, Bd3 on move 9 and Qe2 on move 14." in the order of the game.
    fn push_moves(&self, answer: &mut Prose, moves: &[usize]) {
        let mut moves = moves.to_vec();
        moves.sort_by(|a, b| self.ply(*b).ep_loss.total_cmp(&self.ply(*a).ep_loss));
        let more = moves.len().saturating_sub(LISTED);
        moves.truncate(LISTED);
        moves.sort_unstable();
        let last = moves.len().saturating_sub(1);
        for (index, at) in moves.iter().enumerate() {
            if index > 0 && index == last && more == 0 {
                answer.extend(word(" and "));
            } else if index > 0 {
                answer.push(text(", "));
            }
            let slots = Slots {
                san: self.san(*at),
                n: self.number(*at),
                ..Slots::default()
            };
            answer.extend(prose::say("{san} on move {n}", &slots, Vec::new()));
        }
        if more > 0 {
            let rest = vec![("n", number(more))];
            answer.extend(prose::say(" and {n} more.", &Slots::default(), rest));
        } else {
            answer.push(text("."));
        }
    }

    /// The moment to replay: the most expensive error with a better move, preferring one the talk has
    /// not named as the turning point.
    fn moment(&self, side: Color, worst: Option<usize>) -> Option<usize> {
        let better = |at: &usize| {
            let ply = self.ply(*at);
            ply.best_uci.as_ref().is_some_and(|best| *best != ply.uci)
        };
        let mut errors: Vec<usize> = self.errors(side).into_iter().filter(better).collect();
        errors.sort_by(|a, b| self.ply(*b).ep_loss.total_cmp(&self.ply(*a).ep_loss));
        let other = errors.iter().copied().find(|at| Some(*at) != self.turning);
        match (errors.first().copied(), other) {
            // Another moment is only worth more when it cost nearly as much.
            (Some(first), Some(other))
                if self.ply(other).ep_loss * 2.0 >= self.ply(first).ep_loss =>
            {
                Some(other)
            }
            (Some(first), _) => Some(first),
            (None, _) => worst,
        }
    }

    fn replay(&mut self, moment: Option<usize>) -> Option<CoachReply> {
        let (key, at) = match moment {
            Some(at) => ("talk_replay", at),
            None => {
                let side = self.side(|p| f64::from(u8::from(story::is_strong(p.class))));
                ("talk_replay_best", *self.high_points(side).first()?)
            }
        };
        let slots = self.slots_at(self.ply(at).color, at);
        let mut answer = self.say(key, &slots)?;
        if self.turning == Some(at) {
            copy::push_sentence(&mut answer, self.say("talk_same_moment", &slots)?);
        }
        self.reply(CoachQuestion::Replay, Some(at), Some(answer))
    }

    // -----------------------------------------------------------------------------------------
    // Follow-ups
    // -----------------------------------------------------------------------------------------

    /// The clock: when it ran low and what came after, or where the longest think went.
    fn clock(&mut self, side: Color) -> Option<CoachReply> {
        let low = self
            .story
            .of_kind(BeatKind::LowClock, side)
            .map(|(at, _)| at)
            .next();
        if let Some(at) = low {
            let slots = self.slots_at(side, at);
            let mut answer = self.say("talk_clock", &slots)?;
            // The move the clock ran low on was not played "after that".
            let after = self.errors(side).into_iter().filter(|e| *e > at).count();
            let slots = Slots {
                count: number(after),
                ..self.slots(side)
            };
            let key = if after > 0 {
                "talk_clock_after"
            } else if self.errors(side).contains(&at) {
                "talk_clock_there"
            } else {
                "talk_clock_clean"
            };
            copy::push_sentence(&mut answer, self.say(key, &slots)?);
            return self.reply(CoachQuestion::Clock, Some(at), Some(answer));
        }
        // "Never low" needs a clock for every move and a game long enough to have time trouble.
        let own: Vec<usize> = (0..self.analysis.plies.len())
            .filter(|at| self.ply(*at).color == side)
            .collect();
        let record = |at: usize| self.game.moves.get(at);
        let timed = self.game.time_control.initial_ms >= story::LONG_GAME_MS
            && own
                .iter()
                .all(|at| record(*at).is_some_and(|m| m.clock_ms.is_some()));
        let (think, at) = own
            .iter()
            .filter_map(|at| Some((record(*at)?.think_ms?, *at)))
            .max_by_key(|(think, at)| (*think, std::cmp::Reverse(*at)))?;
        if !timed || think < LONG_THINK_MS {
            return None;
        }
        let slots = Slots {
            n2: (think + 500) / 1000,
            ..self.slots_at(side, at)
        };
        let answer = self.say("talk_long_think", &slots);
        self.reply(CoachQuestion::Clock, Some(at), answer)
    }

    fn comeback(&mut self, side: Color) -> Option<CoachReply> {
        let (at, beat) = self.story.of_kind(BeatKind::Comeback, side).next()?;
        let (san, uci, number) = beat.earlier.clone()?;
        let slots = Slots {
            san: Some((san, uci)),
            n2: number,
            san2: self.san(at),
            n: self.number(at),
            ..self.slots(side)
        };
        let answer = self.say("talk_comeback", &slots);
        self.reply(CoachQuestion::Comeback, Some(at), answer)
    }

    fn streak(&mut self, side: Color) -> Option<CoachReply> {
        let own: Vec<usize> = (0..self.analysis.plies.len())
            .filter(|at| self.ply(*at).color == side)
            .collect();
        let run = own
            .split(|at| !story::is_strong(self.ply(*at).class))
            // The first of the longest runs.
            .rev()
            .max_by_key(|run| run.len())
            .filter(|run| run.len() >= LONG_RUN)?;
        let (first, last) = (*run.first()?, *run.last()?);
        let slots = Slots {
            count: number(run.len()),
            san: self.san(first),
            n2: self.number(first),
            san2: self.san(last),
            n: self.number(last),
            ..self.slots(side)
        };
        let answer = self.say("talk_streak", &slots);
        self.reply(CoachQuestion::Streak, Some(first), answer)
    }

    fn opening(&mut self, side: Color) -> Option<CoachReply> {
        let left = [side, side.other()]
            .into_iter()
            .find_map(|s| self.story.of_kind(BeatKind::LeftBook, s).next())?;
        let (at, opening) = (left.0, left.1.opening.clone());
        let ep = self.ep_of(side, at, self.ply(at).ep_before);
        let slots = Slots {
            opening,
            phrase: explain::standing_then(self.actor(side), ep),
            ..self.slots_at(side, at)
        };
        let answer = self.say("talk_opening", &slots);
        self.reply(CoachQuestion::Opening, Some(at), answer)
    }

    /// The habit against the errors the player should work on.
    fn next_time(&mut self, focus: usize) -> Option<CoachReply> {
        let ply = self.ply(focus);
        let key = crate::replies::habit(ply.blunder_cause, ply.phase);
        let slots = self.slots(ply.color);
        let answer = self.say(key, &slots);
        self.reply(CoachQuestion::NextTime, None, answer)
    }

    /// The errors the talk has not named yet.
    fn where_else(
        &mut self,
        side: Color,
        focus: Option<usize>,
        theme: Option<&[usize]>,
    ) -> Option<CoachReply> {
        let rest: Vec<usize> = self
            .errors(side)
            .into_iter()
            .filter(|at| Some(*at) != focus && !theme.unwrap_or_default().contains(at))
            .collect();
        let costliest = rest
            .iter()
            .copied()
            .max_by(|a, b| self.ply(*a).ep_loss.total_cmp(&self.ply(*b).ep_loss))?;
        let mut answer = self.say("talk_else", &self.slots(side))?;
        self.push_moves(&mut answer, &rest);
        self.reply(CoachQuestion::WhereElse, Some(costliest), Some(answer))
    }

    /// The reason behind one move: the idea the note leads with, or the cause of the error.
    fn what_happened(&mut self, at: usize) -> Option<CoachReply> {
        let ctx = self.context(at)?;
        let mut answer = Prose::new();
        if let Some(idea) = ideas::played(&ctx, None).into_iter().next() {
            copy::push_sentence(&mut answer, idea.spans);
        }
        if let Some(row) = explain::cause_row(&ctx) {
            copy::push_sentence(&mut answer, row);
        }
        if answer.is_empty() && ctx.class.retry_eligible() && ctx.has_better_move() {
            let slots = Slots {
                san: ctx.best.clone(),
                ..ctx.actor_slots()
            };
            answer = self.say("talk_preferred", &slots)?;
        }
        self.reply(CoachQuestion::WhatHappened, Some(at), Some(answer))
    }

    fn what_if(&mut self, at: usize) -> Option<CoachReply> {
        let ctx = self.context(at)?;
        let (san, uci) = ctx.best.clone().filter(|_| ctx.has_better_move())?;
        let ep = ctx.ep_if_best.filter(|_| ctx.class.retry_eligible())?;
        let with = explain::outcome(ctx.mover(), ctx.other(), ctx.score_before, ep);
        let without = explain::outcome(ctx.mover(), ctx.other(), ctx.score_after, ctx.ep_after);
        let key = if with == without {
            "if_same"
        } else {
            "if_change"
        };
        let slots = Slots {
            san: Some((san.clone(), uci.clone())),
            phrase: with,
            ending: without,
            ..ctx.actor_slots()
        };
        let mut answer = self.say(key, &slots)?;
        if let Some(idea) = ideas::alternative(&ctx, &uci) {
            copy::push_sentence(&mut answer, idea.spans);
        }
        Some(CoachReply {
            question: CoachQuestion::WhatIf,
            about: Some(crate::CoachAbout {
                san,
                uci,
                ply: ctx.ply,
            }),
            answer: answer.spans(self.voice.language),
            next: Vec::new(),
        })
    }
}

/// What to practise against one cause of errors.
fn topic(cause: Option<BlunderCause>, phase: Phase) -> &'static str {
    match cause {
        Some(BlunderCause::HungPiece) => "keeping every piece protected",
        Some(BlunderCause::MiscountedExchange) => "counting exchanges",
        Some(BlunderCause::RemovedDefender) => "noticing which piece defends what",
        Some(BlunderCause::TrappedPiece) => "keeping an escape square for each piece",
        Some(BlunderCause::LostPawn) => "looking after the pawns",
        Some(BlunderCause::OneMoveTactic | BlunderCause::Combination) => {
            "calculating the forcing replies"
        }
        Some(BlunderCause::AllowedFork) => "seeing forks before they happen",
        Some(BlunderCause::PinOrSkewer) => "pins and skewers",
        Some(BlunderCause::DiscoveredAttack) => "discovered attacks",
        Some(BlunderCause::Mate) => "king safety",
        Some(BlunderCause::EndgameTechnique) => "basic endings",
        Some(BlunderCause::AllowedPromotion) => "stopping passed pawns",
        Some(BlunderCause::Other) | None => match phase {
            Phase::Opening => "comparing candidate moves in the opening",
            Phase::Middlegame => "comparing candidate moves in the middlegame",
            Phase::Endgame => "comparing candidate moves in the endgame",
        },
    }
}
