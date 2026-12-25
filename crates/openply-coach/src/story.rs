//! What a single move means for the game around it: where the game turned, a mistake made twice, a
//! comeback, a run of strong moves, the clock running down. This is where the coach refers back to
//! earlier moves.
//!
//! Every beat is read off the stored analysis and the clock. A beat only names moves that were
//! already played, except the turning point, which the game summary names as well.

use openply_core::{BlunderCause, Color, Game, GameAnalysis, MoveClass, PlyAnalysis};

use crate::CoachAbout;
use crate::actor::Perspective;
use crate::copy::{self, Slots, Varier};
use crate::persona::{CoachDetail, CoachPersona};
use crate::prose::{Prose, word};
use crate::summary;

/// At or below this expected score a side is losing (the same line as `explain`'s "lost").
const LOSING_EP: f64 = 0.25;
/// At or above this a side that was losing is back in the game.
const BACK_EP: f64 = 0.45;
/// A run of strong moves is mentioned every time it grows by this many moves.
const STREAK_STEP: usize = 5;
/// Time trouble: under this much time in a game of at least `LONG_GAME_MS` a side.
const LOW_TIME_MS: u64 = 30_000;
pub(crate) const LONG_GAME_MS: u64 = 180_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BeatKind {
    /// The move the summary calls the turning point.
    Turning,
    /// The same kind of error as an earlier move by the same player.
    Repeat,
    /// A side that was losing is back in the game.
    Comeback,
    /// A player's clock runs low for the first time.
    LowClock,
    /// The first move after the opening book.
    LeftBook,
    /// Five, ten, fifteen strong moves in a row.
    Streak,
    /// A top move in reply to the opponent's error.
    Answer,
}

#[derive(Debug, Clone)]
pub(crate) struct Beat {
    pub kind: BeatKind,
    /// The side the sentence is about.
    side: Color,
    /// The earlier move it refers to, with its move number.
    pub earlier: Option<(String, String, u64)>,
    /// How many times, how many moves, or how many seconds.
    n: u64,
    phrase: &'static str,
    pub opening: String,
}

/// An earlier error of the same kind by the same player.
#[derive(Debug, Clone)]
pub(crate) struct Earlier {
    pub about: CoachAbout,
    pub number: u64,
    pub phrase: &'static str,
    /// Expected points it cost.
    pub loss: f64,
}

/// Every beat of the game, by ply, most important first.
pub(crate) struct Story {
    beats: Vec<Vec<Beat>>,
    earlier: Vec<Option<Earlier>>,
}

impl Story {
    pub(crate) fn new(game: &Game, analysis: &GameAnalysis) -> Story {
        let plies = &analysis.plies;
        let turning = summary::turning_ply(analysis);
        let mut beats = Vec::with_capacity(plies.len());
        let mut same_error = Vec::with_capacity(plies.len());
        let mut sides = [Side::default(), Side::default()];
        for (index, ply) in plies.iter().enumerate() {
            let refer = |at: usize| {
                let p = &plies[at];
                (
                    p.san.clone(),
                    p.uci.clone(),
                    summary::move_number(game, p.ply),
                )
            };
            let mut here = Vec::new();
            let beat = |kind, side| Beat {
                kind,
                side,
                earlier: None,
                n: 0,
                phrase: "",
                opening: String::new(),
            };
            let error = ply.class.retry_eligible();

            if turning == Some(ply.ply) {
                here.push(beat(BeatKind::Turning, ply.color));
            }

            let mover = &mut sides[slot(ply.color)];
            let mut last = None;
            if error && let Some(phrase) = ply.blunder_cause.and_then(error_phrase) {
                let earlier = mover.errors.iter().filter(|(p, _)| *p == phrase).count();
                if let Some((_, first)) = mover.errors.iter().find(|(p, _)| *p == phrase) {
                    here.push(Beat {
                        earlier: Some(refer(*first)),
                        n: earlier as u64 + 1,
                        phrase,
                        ..beat(BeatKind::Repeat, ply.color)
                    });
                }
                last = mover
                    .errors
                    .iter()
                    .rfind(|(p, _)| *p == phrase)
                    .map(|(_, at)| Earlier {
                        about: about(&plies[*at]),
                        number: summary::move_number(game, plies[*at].ply),
                        phrase,
                        loss: plies[*at].ep_loss,
                    });
                mover.errors.push((phrase, index));
            }
            same_error.push(last);

            for side in [ply.color, ply.color.other()] {
                let ep = if side == ply.color {
                    ply.ep_after
                } else {
                    1.0 - ply.ep_after
                };
                let state = &mut sides[slot(side)];
                if ep <= LOSING_EP {
                    state.losing_since.get_or_insert(index);
                } else if ep >= BACK_EP
                    // On the other player's good move the news would read as criticism: wait.
                    && (side == ply.color || error)
                    && let Some(since) = state.losing_since.take()
                {
                    here.push(Beat {
                        earlier: Some(refer(since)),
                        ..beat(BeatKind::Comeback, side)
                    });
                }
            }

            let mover = &mut sides[slot(ply.color)];
            let clock = game.moves.get(index).and_then(|m| m.clock_ms);
            if let Some(clock) = clock
                && !mover.low_clock
                && clock < LOW_TIME_MS
                && game.time_control.initial_ms >= LONG_GAME_MS
            {
                mover.low_clock = true;
                here.push(Beat {
                    n: (clock + 500) / 1000,
                    ..beat(BeatKind::LowClock, ply.color)
                });
            }

            let previous = index.checked_sub(1).and_then(|i| plies.get(i));
            if ply.class != MoveClass::Book
                && previous.is_some_and(|p| p.class == MoveClass::Book)
                && let Some(opening) = game
                    .moves
                    .get(index - 1)
                    .and_then(|m| openply_analysis::book::OpeningBook::bundled().at(&m.fen_after))
            {
                here.push(Beat {
                    opening: opening.name,
                    ..beat(BeatKind::LeftBook, ply.color)
                });
            }

            if is_strong(ply.class) {
                mover.streak.get_or_insert((index, 0)).1 += 1;
            } else {
                mover.streak = None;
            }
            if let Some((first, count)) = mover.streak
                && count % STREAK_STEP == 0
            {
                here.push(Beat {
                    earlier: Some(refer(first)),
                    n: count as u64,
                    ..beat(BeatKind::Streak, ply.color)
                });
            }

            if matches!(
                ply.class,
                MoveClass::Best | MoveClass::Great | MoveClass::Brilliant
            ) && previous.is_some_and(is_heavy_error)
            {
                here.push(Beat {
                    earlier: Some(refer(index - 1)),
                    ..beat(BeatKind::Answer, ply.color)
                });
            }
            beats.push(here);
        }
        Story {
            beats,
            earlier: same_error,
        }
    }

    /// The last error of the same kind before the ply at `index`.
    pub(crate) fn earlier(&self, index: usize) -> Option<&Earlier> {
        self.earlier.get(index)?.as_ref()
    }

    /// Every beat of `kind` about `side`, with the index of its ply.
    pub(crate) fn of_kind(
        &self,
        kind: BeatKind,
        side: Color,
    ) -> impl Iterator<Item = (usize, &Beat)> {
        self.beats
            .iter()
            .enumerate()
            .flat_map(move |(index, here)| {
                here.iter()
                    .filter(move |beat| beat.kind == kind && beat.side == side)
                    .map(move |beat| (index, beat))
            })
    }

    /// One sentence for the ply at `index`, or nothing. `has_time_clause` says the note already
    /// talks about the clock.
    pub(crate) fn sentence(
        &self,
        index: usize,
        ctx: &crate::ply::PlyCtx,
        has_time_clause: bool,
        varier: &mut Varier,
    ) -> Prose {
        let brief = ctx.voice.detail == CoachDetail::Brief;
        let Some(beat) = self.beats.get(index).and_then(|beats| {
            beats.iter().find(|b| match b.kind {
                BeatKind::Turning | BeatKind::Repeat => true,
                BeatKind::LowClock => !brief && !has_time_clause,
                _ => !brief,
            })
        }) else {
            return Prose::new();
        };
        let slots = beat.slots(&ctx.perspective);
        let (key, pool) = lines(ctx.voice.persona, beat.kind);
        let hash = copy::hash_for(ctx.voice.persona, &ctx.game_id, ctx.ply, 0x5000_0005);
        copy::say(varier, key, pool, &slots, hash).unwrap_or_default()
    }

    /// Up to `limit` sentences about the whole game for the summary, in the order this personality
    /// cares about.
    pub(crate) fn highlights(
        &self,
        persona: CoachPersona,
        perspective: &Perspective,
        limit: usize,
        hash: u64,
    ) -> Vec<Prose> {
        use BeatKind::{Comeback, LowClock, Repeat, Streak};
        let order = match persona {
            CoachPersona::Classic => [Comeback, Repeat, Streak, LowClock],
            CoachPersona::Mentor => [Repeat, Streak, Comeback, LowClock],
            CoachPersona::Tactician => [Comeback, Streak, Repeat, LowClock],
            CoachPersona::Strategist => [Streak, Comeback, Repeat, LowClock],
            CoachPersona::Competitor => [LowClock, Comeback, Repeat, Streak],
        };
        let mut varier = Varier::default();
        order
            .into_iter()
            .filter_map(|kind| {
                // The one that says the most: the longest run, the most repeated error.
                let beat = self
                    .beats
                    .iter()
                    .flatten()
                    .filter(|b| b.kind == kind)
                    .max_by_key(|b| if kind == LowClock { 0 } else { b.n })?;
                let (key, pool) = highlight_lines(kind)?;
                copy::say(&mut varier, key, pool, &beat.slots(perspective), hash)
            })
            .take(limit)
            .collect()
    }
}

#[derive(Default)]
struct Side {
    errors: Vec<(&'static str, usize)>,
    losing_since: Option<usize>,
    streak: Option<(usize, usize)>,
    low_clock: bool,
}

fn slot(color: Color) -> usize {
    match color {
        Color::White => 0,
        Color::Black => 1,
    }
}

/// The move of `ply`, to jump to.
pub(crate) fn about(ply: &PlyAnalysis) -> CoachAbout {
    CoachAbout {
        san: ply.san.clone(),
        uci: ply.uci.clone(),
        ply: ply.ply,
    }
}

pub(crate) fn is_strong(class: MoveClass) -> bool {
    matches!(
        class,
        MoveClass::Brilliant | MoveClass::Great | MoveClass::Best | MoveClass::Excellent
    )
}

fn is_heavy_error(ply: &PlyAnalysis) -> bool {
    matches!(ply.class, MoveClass::Mistake | MoveClass::Blunder)
}

/// "… left a piece hanging". Mates are left out: the moves of one mating attack are one story, not
/// a habit.
pub(crate) fn error_phrase(cause: BlunderCause) -> Option<&'static str> {
    Some(match cause {
        BlunderCause::HungPiece => "left a piece to be taken",
        BlunderCause::OneMoveTactic | BlunderCause::Combination => "allowed a tactic",
        BlunderCause::EndgameTechnique => "slipped in the endgame",
        BlunderCause::MiscountedExchange => "miscounted an exchange",
        BlunderCause::AllowedFork => "allowed a fork",
        BlunderCause::PinOrSkewer => "ran into a pin or a skewer",
        BlunderCause::DiscoveredAttack => "allowed a discovered attack",
        BlunderCause::TrappedPiece => "let a piece get trapped",
        BlunderCause::RemovedDefender => "let a key defender be taken",
        BlunderCause::LostPawn => "left a pawn to be taken",
        BlunderCause::AllowedPromotion => "let a pawn through",
        BlunderCause::Mate | BlunderCause::Other => return None,
    })
}

fn ordinal(n: u64) -> Prose {
    word(match n {
        2 => "second",
        3 => "third",
        4 => "fourth",
        5 => "fifth",
        _ => "latest",
    })
}

impl Beat {
    fn slots(&self, perspective: &Perspective) -> Slots {
        let (san, number) = match &self.earlier {
            Some((san, uci, number)) => (Some((san.clone(), uci.clone())), *number),
            None => (None, 0),
        };
        Slots {
            san,
            n: self.n,
            n2: number,
            count: if self.kind == BeatKind::Repeat {
                ordinal(self.n)
            } else {
                Prose::new()
            },
            phrase: word(self.phrase),
            opening: self.opening.clone(),
            mover: perspective.of_core(self.side).clone(),
            other: perspective.of_core(self.side.other()).clone(),
            ..Slots::default()
        }
    }
}

type Pool = &'static [&'static str];

/// The sentence pools for one beat. `{m}` is the side the beat is about, `{san}` the earlier move,
/// `{n2}` its move number and `{n}` the count or the seconds. At least six phrasings each: a
/// beat comes up once or twice in a game, but in most games.
fn lines(persona: CoachPersona, kind: BeatKind) -> (&'static str, Pool) {
    use CoachPersona::{Classic, Competitor, Mentor, Strategist, Tactician};
    match kind {
        BeatKind::Turning => (
            "story_turning",
            match persona {
                Classic => &[
                    "This is where the game turned.",
                    "The game turns on this move.",
                    "This is the turning point of the game.",
                    "From here on the game takes another course.",
                    "Of all the moves in this game, this one changed the most.",
                    "The turning point comes with this move.",
                ],
                Mentor => &[
                    "If only one position from this game gets a second look, make it this one: the game turned here.",
                    "The game turned here, so it is a good place to pause.",
                    "This was the turning point, and the most useful position to replay.",
                    "This is the move that changed the game, so try to explain it in one sentence.",
                    "Set up this position again after the game: it is where things turned.",
                    "The game turned on this decision, which makes it the best one to learn from.",
                ],
                Tactician => &[
                    "Mark this position: the game turned right here!",
                    "This is the move the whole game turns on!",
                    "Turning point!",
                    "Here it is: the move that swings the whole game!",
                    "Hold on tight, because everything changes here!",
                    "This is the moment that decides the story!",
                ],
                Strategist => &[
                    "The course of the game changes with this move.",
                    "This is the turning point: the position is a different one from here on.",
                    "From this move on it is a different game.",
                    "The balance of the game shifts for good here.",
                    "Everything before this led up to it, and everything after follows from it.",
                    "This is the hinge of the game.",
                ],
                Competitor => &[
                    "The score turned on this move.",
                    "This was the big swing of the game.",
                    "Turning point. The rest of the score follows from here.",
                    "No move in this game moved the score more.",
                    "This is the entry that decided the balance sheet.",
                    "The game changed hands around this move.",
                ],
            },
        ),
        BeatKind::Repeat => (
            "story_repeat",
            match persona {
                Classic => &[
                    "This is the {count} time {m} {phrase}, after {san} on move {n2}.",
                    "{M} also {phrase} with {san} on move {n2}.",
                    "The same thing happened with {san} on move {n2}: {m} {phrase}.",
                    "It resembles {san} on move {n2}, when {m} {phrase}.",
                    "Earlier, with {san} on move {n2}, {m} also {phrase}.",
                    "{M} {phrase} before in this game: {san} on move {n2}.",
                ],
                Mentor => &[
                    "Compare it with {san} on move {n2}, when {m} also {phrase}. A pattern is good news: one habit fixes both.",
                    "{M} {phrase} with {san} on move {n2} as well. That makes it a habit to work on, not bad luck.",
                    "It is the same theme as {san} on move {n2}, when {m} {phrase}. Look at the two side by side.",
                    "Remember {san} on move {n2}? {M} {phrase} there too, so this is worth a little practice.",
                    "Two moves with one lesson: {m} also {phrase} with {san} on move {n2}.",
                    "It has come up before: {m} {phrase} with {san} on move {n2}. Knowing the pattern is half the cure.",
                ],
                Tactician => &[
                    "Same trick as {san} on move {n2}: {m} {phrase} again!",
                    "{M} {phrase} with {san} on move {n2}, and here it is again!",
                    "That is the {count} time {m} {phrase}! The first was {san} on move {n2}.",
                    "Seen this film before: {m} {phrase} with {san} on move {n2}!",
                    "First {san} on move {n2}, now this: {m} {phrase} again!",
                    "Once more! {M} {phrase} with {san} on move {n2} as well.",
                ],
                Strategist => &[
                    "A theme of this game: {m} {phrase} with {san} on move {n2}, too.",
                    "It repeats the problem of {san} on move {n2}, when {m} {phrase}.",
                    "One weakness runs through the game. {M} {phrase} with {san} on move {n2} as well.",
                    "The same weakness showed with {san} on move {n2}, when {m} {phrase}.",
                    "There is a pattern here: {m} also {phrase} with {san} on move {n2}.",
                    "It belongs together with {san} on move {n2}, when {m} {phrase}.",
                ],
                Competitor => &[
                    "Paid for once already: {m} {phrase} with {san} on move {n2}.",
                    "That is the {count} time {m} {phrase}, counting {san} on move {n2}.",
                    "Same bill as {san} on move {n2}, when {m} {phrase}.",
                    "A repeat expense: {m} {phrase} with {san} on move {n2} as well.",
                    "{M} already {phrase} with {san} on move {n2}, so this one is billed twice.",
                    "The {count} entry of the same kind: {m} {phrase} with {san} on move {n2}, too.",
                ],
            },
        ),
        BeatKind::Comeback => (
            "story_comeback",
            match persona {
                Classic => &[
                    "{M} {m:were|was} losing after {san} on move {n2}, and {m:are|is} now back in the game.",
                    "After {san} on move {n2} {m} {m:were|was} losing. That is no longer the case.",
                    "{M} {m:have|has} recovered from the losing position after {san} on move {n2}.",
                    "The position after {san} on move {n2} was losing for {m}, and now it is not.",
                    "{M} {m:are|is} back in the game, having been losing after {san} on move {n2}.",
                    "Since {san} on move {n2} {m} {m:have|has} come back from a losing position.",
                ],
                Mentor => &[
                    "{M} {m:were|was} losing after {san} on move {n2}, and staying in the game paid off.",
                    "Remember {san} on move {n2}? {M} {m:were|was} losing there, and kept going. The game is open again.",
                    "This is why it pays to keep playing: {m} {m:were|was} losing after {san} on move {n2}.",
                    "{M} {m:were|was} losing after {san} on move {n2}, and now there is a game again.",
                    "{M} did not give up after {san} on move {n2}, and the position is playable again.",
                    "Look how far this has come since {san} on move {n2}, when {m} {m:were|was} losing.",
                ],
                Tactician => &[
                    "{M} {m:were|was} losing after {san} on move {n2}, and now the game is on again!",
                    "Comeback! {M} {m:were|was} losing after {san} on move {n2}.",
                    "Losing after {san} on move {n2}, and right back in it now: that is {m}!",
                    "Back from the brink! {M} {m:were|was} losing after {san} on move {n2}.",
                    "{M} {m:were|was} going down after {san} on move {n2}, and look now!",
                    "Never count {m} out: this was losing after {san} on move {n2}!",
                ],
                Strategist => &[
                    "The losing position after {san} on move {n2} has been repaired, and {m} {m:have|has} a playable game.",
                    "{M} {m:have|has} rebuilt the position since {san} on move {n2}, when it was losing.",
                    "The defence since {san} on move {n2} has worked for {m}.",
                    "{M} {m:have|has} put the position back in order after {san} on move {n2}, when it was losing.",
                    "The problems left by {san} on move {n2} are largely solved, and {m} {m:are|is} no longer losing.",
                    "From a losing position after {san} on move {n2}, {m} {m:have|has} worked back to a sound one.",
                ],
                Competitor => &[
                    "{M} {m:were|was} losing after {san} on move {n2}. The point is up for grabs again.",
                    "Written off after {san} on move {n2}, and back in the running now: {m}.",
                    "{M} {m:have|has} clawed back the deficit from {san} on move {n2}.",
                    "{M} {m:were|was} losing after {san} on move {n2}, and the debt is paid off.",
                    "The loss that loomed after {san} on move {n2} is off the books for now.",
                    "Back from a losing score after {san} on move {n2}: {m} {m:are|is} in the game.",
                ],
            },
        ),
        BeatKind::LowClock => (
            "story_clock",
            match persona {
                Classic => &[
                    "{Mp} clock is down to {n} seconds here.",
                    "Time becomes a factor: {m} {m:have|has} {n} seconds left.",
                    "{M} {m:have|has} {n} seconds left from this point.",
                    "{M} {m:are|is} down to {n} seconds.",
                    "With {n} seconds on the clock, {m} {m:have|has} to play faster from here.",
                    "From here {m} {m:play|plays} with {n} seconds left on the clock.",
                ],
                Mentor => &[
                    "{M} {m:have|has} {n} seconds left, so from here simple and safe moves are worth more than perfect ones.",
                    "With {n} seconds left, {mp} moves need to be simple. Judge the rest of the game with that in mind.",
                    "The clock is down to {n} seconds for {m}. Everything gets harder from here.",
                    "With {n} seconds left for {m}, one check for loose pieces is the best use of time.",
                    "{Mp} clock shows {n} seconds, so be kind when judging the moves that follow.",
                    "At {n} seconds, a simple plan helps more than a long calculation, and that goes for {m} here.",
                ],
                Tactician => &[
                    "Tick, tock: {n} seconds left for {m}!",
                    "Time trouble! {M} {m:have|has} {n} seconds left.",
                    "Only {n} seconds on {mp} clock now!",
                    "{Mp} clock is running hot: {n} seconds left!",
                    "{n} seconds for {m}, so think fast!",
                    "The clock joins the attack, with {n} seconds left for {m}!",
                ],
                Strategist => &[
                    "Time is now part of the position: {m} {m:have|has} {n} seconds left.",
                    "With {n} seconds left, long plans are over for {m}.",
                    "{Mp} clock, at {n} seconds, starts to shape the decisions.",
                    "At {n} seconds, {m} {m:need|needs} moves that explain themselves.",
                    "{M} {m:have|has} {n} seconds left, which favours simple positions.",
                    "The clock becomes a weakness for {m}, with {n} seconds left.",
                ],
                Competitor => &[
                    "{n} seconds left for {m}. The clock is now worth as much as a piece.",
                    "{Mp} clock is down to {n} seconds, and that is a second way to lose the point.",
                    "Time check: {n} seconds for {m}.",
                    "{M} {m:have|has} {n} seconds in the bank.",
                    "The time budget is nearly used up: {n} seconds for {m}.",
                    "{n} seconds left, and from here {m} {m:play|plays} the clock as well.",
                ],
            },
        ),
        BeatKind::LeftBook => (
            "story_book",
            match persona {
                Classic => &[
                    "The known theory of the {opening} ends here.",
                    "This is the first move outside the opening book ({opening}).",
                    "The game leaves the book line, {opening}.",
                    "With this move the game leaves the {opening} book.",
                    "The opening book covers the {opening} up to here and no further.",
                    "Up to this point the game was known theory ({opening}).",
                ],
                Mentor => &[
                    "The opening book ends here ({opening}), so from now on ideas matter more than memory.",
                    "This is the first move past the book in the {opening}. Knowing the plans helps more than knowing more moves.",
                    "Theory stops here ({opening}). A good place to ask what each piece still needs.",
                    "From here there is no book to lean on ({opening}), so look for the least active piece.",
                    "The {opening} moves are behind us, and now the thinking starts.",
                    "This is where the {opening} becomes a game of its own. Think about plans, not lines.",
                ],
                Tactician => &[
                    "Out of the book ({opening}). Now the real fight starts!",
                    "Theory over ({opening}), calculation on!",
                    "The {opening} book closes here. Game on!",
                    "No more book moves: the {opening} is live!",
                    "The {opening} goes off script right here!",
                    "Theory ends, trouble begins: welcome to the {opening}!",
                ],
                Strategist => &[
                    "The {opening} has been set up, and the plans begin here.",
                    "Theory ends here ({opening}). What remains is the structure it left behind.",
                    "The opening, {opening}, gives way to independent play.",
                    "The {opening} leaves both sides with a structure, and the play starts from it.",
                    "From here the pieces, not the books, decide what the {opening} is worth.",
                    "The book on the {opening} closes, and the middlegame plans take over.",
                ],
                Competitor => &[
                    "End of the free moves: the {opening} book stops here.",
                    "Out of the {opening} book. From here every point has to be earned.",
                    "Book over ({opening}). The score starts counting now.",
                    "The {opening} book has paid out all it has.",
                    "No more free theory in the {opening}: from here it costs clock time.",
                    "The {opening} moves were on the house. These are not.",
                ],
            },
        ),
        BeatKind::Streak => (
            "story_streak",
            match persona {
                Classic => &[
                    "{M} {m:have|has} now played {n} strong moves in a row, starting with {san} on move {n2}.",
                    "That makes {n} strong moves in a row since {san} on move {n2}.",
                    "{n} strong moves in a row for {m}, from {san} on move {n2} onwards.",
                    "Since {san} on move {n2} {m} {m:have|has} played {n} strong moves without a break.",
                    "The run of strong moves that began with {san} on move {n2} is now {n} long.",
                    "{M} {m:are|is} on a run of {n} strong moves, the first being {san} on move {n2}.",
                ],
                Mentor => &[
                    "Take a moment to enjoy this: {n} strong moves in a row since {san} on move {n2}.",
                    "{n} good decisions in a row, starting with {san} on move {n2}. That is real consistency.",
                    "{M} {m:have|has} been steady since {san} on move {n2}: {n} strong moves in a row.",
                    "From {san} on move {n2} until now, {n} strong moves in a row. Remember what the thinking was like here.",
                    "This is what focus looks like: {n} strong moves in a row since {san} on move {n2}.",
                    "{n} strong moves in a row for {m}. It began with {san} on move {n2}.",
                ],
                Tactician => &[
                    "{n} strong moves in a row since {san} on move {n2}. On fire!",
                    "What a run: {n} in a row, starting with {san} on move {n2}!",
                    "{n} strong moves on the trot for {m}!",
                    "{M} {m:are|is} flying: {n} strong moves in a row since {san} on move {n2}!",
                    "Count them: {n} strong moves in a row for {m}!",
                    "Everything lands: {n} strong moves in a row since {san} on move {n2}!",
                ],
                Strategist => &[
                    "{n} strong moves in a row since {san} on move {n2}: steady, consistent play.",
                    "The play has been consistent since {san} on move {n2}, with {n} strong moves in a row.",
                    "{M} {m:have|has} kept the thread for {n} moves, from {san} on move {n2}.",
                    "One good decision has followed another since {san} on move {n2}: {n} strong moves in a row.",
                    "The moves since {san} on move {n2} fit together, {n} strong ones in a row.",
                    "{n} strong moves in a row show a clear plan, beginning with {san} on move {n2}.",
                ],
                Competitor => &[
                    "{n} moves in a row with next to nothing dropped, since {san} on move {n2}.",
                    "A clean run of {n} moves for {m}, from {san} on move {n2}.",
                    "{n} out of {n} strong moves since {san} on move {n2}.",
                    "{M} {m:have|has} strung together {n} strong moves since {san} on move {n2}.",
                    "{n} in a row in the plus column, from {san} on move {n2}.",
                    "The winning habit: {n} strong moves in a row since {san} on move {n2}.",
                ],
            },
        ),
        BeatKind::Answer => (
            "story_answer",
            match persona {
                Classic => &[
                    "It is the right answer to {san}.",
                    "{san} gave a chance, and this takes it.",
                    "This makes the most of {san}.",
                    "{san} was an error, and this is the reply it called for.",
                    "It makes use of the error {san}.",
                    "After {san} there was something to gain, and this gains it.",
                ],
                Mentor => &[
                    "{san} changed the position, and this responds to it.",
                    "The question after {san} was what had changed. This is the answer.",
                    "{san} left a chance, and this shows how to take one.",
                    "An error like {san} is only a chance when someone notices it, and {m} did.",
                    "{san} gave {m} something to work with, and it was not missed.",
                    "This is a good habit: after {san}, stop and look for what it allows.",
                ],
                Tactician => &[
                    "{san} left a target, and this goes straight for it!",
                    "The right reply to {san}!",
                    "{san} asked for it, and here it comes!",
                    "{san} was loose, and {m} {m:pounce|pounces}!",
                    "No mercy for {san}!",
                    "{san} opened the door, and in {m} {m:go|goes}!",
                ],
                Strategist => &[
                    "{san} loosened the position, and this uses it.",
                    "It is the logical consequence of {san}.",
                    "This is what {san} made possible.",
                    "{san} conceded something, and this move takes it.",
                    "The position changed with {san}, and {m} {m:adapt|adapts} to it at once.",
                    "It turns the error {san} into something useful.",
                ],
                Competitor => &[
                    "{san} left something on the table, and {m} {m:collect|collects}.",
                    "Paid in full for {san}.",
                    "{san} was an offer, and this accepts it.",
                    "{san} came at a price, and this collects it.",
                    "{M} {m:cash|cashes} in on {san}.",
                    "An error like {san} has to be charged for, and it is.",
                ],
            },
        ),
    }
}

/// Whole-game sentences for the summary.
fn highlight_lines(kind: BeatKind) -> Option<(&'static str, Pool)> {
    Some(match kind {
        BeatKind::Repeat => (
            "summary_repeat",
            &[
                "{M} {phrase} more than once, the first time with {san} on move {n2}.",
                "One thing came back: {m} {phrase} {n} times, starting with {san} on move {n2}.",
                "A repeated theme was that {m} {phrase}, first with {san} on move {n2}.",
                "{M} {phrase} {n} times in all; the first was {san} on move {n2}.",
                "The same slip came up {n} times: {m} {phrase}, first with {san} on move {n2}.",
                "It started with {san} on move {n2}: {m} {phrase}, and not for the last time.",
            ],
        ),
        BeatKind::Comeback => (
            "summary_comeback",
            &[
                "{M} {m:were|was} losing after {san} on move {n2} and got back into the game.",
                "After {san} on move {n2} {m} {m:were|was} losing, and still got back into the game.",
                "{M} recovered from the losing position after {san} on move {n2}.",
                "It was a losing position for {m} after {san} on move {n2}, and it did not stay that way.",
                "{M} came back from a losing position, the one after {san} on move {n2}.",
                "There was a comeback in it: {m} {m:were|was} losing after {san} on move {n2}.",
            ],
        ),
        BeatKind::Streak => (
            "summary_streak",
            &[
                "{M} had a run of at least {n} strong moves, starting with {san} on move {n2}.",
                "{M} put together at least {n} strong moves in a row from {san} on move {n2}.",
                "At least {n} strong moves in a row came from {m}, starting with {san} on move {n2}.",
                "One stretch stands out for {m}: at least {n} strong moves in a row from {san} on move {n2}.",
                "From {san} on move {n2}, {m} played at least {n} strong moves in a row.",
                "{san} on move {n2} began a run of at least {n} strong moves for {m}.",
            ],
        ),
        BeatKind::LowClock => (
            "summary_clock",
            &[
                "{Mp} clock ran down to {n} seconds along the way.",
                "Time trouble played a part: {m} got down to {n} seconds.",
                "{M} had to play on with {n} seconds or less.",
                "{M} had {n} seconds left at one point.",
                "The clock mattered as well, with {m} down to {n} seconds.",
                "{Mp} time ran short: {n} seconds were left at one point.",
            ],
        ),
        _ => return None,
    })
}

#[cfg(test)]
pub(crate) fn all_lines() -> Vec<(CoachPersona, BeatKind, Pool)> {
    let kinds = [
        BeatKind::Turning,
        BeatKind::Repeat,
        BeatKind::Comeback,
        BeatKind::LowClock,
        BeatKind::LeftBook,
        BeatKind::Streak,
        BeatKind::Answer,
    ];
    CoachPersona::ALL
        .into_iter()
        .flat_map(|persona| {
            kinds.into_iter().flat_map(move |kind| {
                let own = (persona, kind, lines(persona, kind).1);
                let whole = highlight_lines(kind).map(|(_, pool)| (persona, kind, pool));
                std::iter::once(own).chain(whole)
            })
        })
        .collect()
}
