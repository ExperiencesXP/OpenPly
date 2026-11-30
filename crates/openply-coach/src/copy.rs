//! The copy: template pools and the renderer that turns a template plus slot values into spans.
//!
//! # Conventions
//!
//! * Templates are plain English, written for the player who just moved ("you"). No emoji, no
//!   exclamation marks, squares lowercase, piece names spelled out, and every piece gets "the":
//!   "the knight on f3", never "knight on f3".
//! * A template is only usable when every slot it mentions has a value; pools are filtered per
//!   move, so a missing engine PV never leaves a hole in a sentence.
//! * Every pool holds at least six phrasings. Which one is used comes from a stable hash of
//!   (game id, ply, pool), and a pool never repeats its previous choice on consecutive plies.

use std::collections::HashMap;

use crate::Span;

/// Values a template can name. Slots the coach could not derive stay empty and hide their
/// templates.
#[derive(Debug, Default, Clone)]
pub(crate) struct Slots {
    /// The piece that moved (or the piece a sentence is about): "knight".
    pub piece: &'static str,
    /// A second piece, e.g. the piece a better move captures.
    pub piece2: &'static str,
    /// Square the piece moved to, or the square of the piece a sentence is about.
    pub sq: String,
    /// A second square.
    pub sq2: String,
    /// A move the coach names, as (SAN, UCI).
    pub san: Option<(String, String)>,
    pub san2: Option<(String, String)>,
    /// An evaluation such as "+1.4".
    pub eval: String,
    /// A count or a number of seconds.
    pub n: u64,
    pub n2: u64,
    /// A continuation in SAN, e.g. "Qxf7+ Kh8 Qg7#".
    pub pv: String,
    /// The opening name from `Game::opening`.
    pub opening: String,
    /// Summary only: who was better for most of the game.
    pub leader: String,
    /// Summary only: how the game ended.
    pub ending: String,
}

impl Slots {
    pub(crate) fn has(&self, token: &str) -> bool {
        match token {
            "piece" => !self.piece.is_empty(),
            "piece2" => !self.piece2.is_empty(),
            "sq" => !self.sq.is_empty(),
            "sq2" => !self.sq2.is_empty(),
            "san" => self.san.is_some(),
            "san2" => self.san2.is_some(),
            "eval" => !self.eval.is_empty(),
            "pv" => !self.pv.is_empty(),
            "opening" => !self.opening.is_empty(),
            "leader" => !self.leader.is_empty(),
            "ending" => !self.ending.is_empty(),
            "n" => self.n > 0,
            "n2" => self.n2 > 0,
            _ => false,
        }
    }
}

/// Renders `template` into spans, or `None` when a slot it needs has no value.
pub(crate) fn render(template: &str, slots: &Slots) -> Option<Vec<Span>> {
    let mut spans: Vec<Span> = Vec::new();
    let mut literal = String::new();
    let mut chars = template.chars();
    while let Some(ch) = chars.next() {
        match ch {
            '{' => {
                let mut token = String::new();
                loop {
                    match chars.next() {
                        Some('}') => break,
                        Some(c) => token.push(c),
                        None => return None,
                    }
                }
                if !slots.has(&token) {
                    return None;
                }
                flush(&mut spans, &mut literal);
                match token.as_str() {
                    "piece" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.piece.to_string(),
                        },
                    ),
                    "piece2" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.piece2.to_string(),
                        },
                    ),
                    "sq" => push(
                        &mut spans,
                        Span::Square {
                            text: slots.sq.clone(),
                            square: slots.sq.clone(),
                        },
                    ),
                    "sq2" => push(
                        &mut spans,
                        Span::Square {
                            text: slots.sq2.clone(),
                            square: slots.sq2.clone(),
                        },
                    ),
                    "san" => {
                        let (san, uci) = slots.san.clone()?;
                        push(&mut spans, Span::Move { san, uci });
                    }
                    "san2" => {
                        let (san, uci) = slots.san2.clone()?;
                        push(&mut spans, Span::Move { san, uci });
                    }
                    "eval" => push(
                        &mut spans,
                        Span::Eval {
                            text: slots.eval.clone(),
                        },
                    ),
                    "n" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.n.to_string(),
                        },
                    ),
                    "n2" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.n2.to_string(),
                        },
                    ),
                    "pv" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.pv.clone(),
                        },
                    ),
                    "opening" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.opening.clone(),
                        },
                    ),
                    "leader" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.leader.clone(),
                        },
                    ),
                    "ending" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.ending.clone(),
                        },
                    ),
                    _ => return None,
                }
            }
            '}' => return None,
            _ => literal.push(ch),
        }
    }
    flush(&mut spans, &mut literal);
    Some(spans)
}

fn flush(spans: &mut Vec<Span>, literal: &mut String) {
    if !literal.is_empty() {
        let text = std::mem::take(literal);
        push(spans, Span::Text { text });
    }
}

/// Appends, merging adjacent text spans so the UI never has to join fragments itself.
pub(crate) fn push(spans: &mut Vec<Span>, span: Span) {
    if let (Some(Span::Text { text: last }), Span::Text { text }) = (spans.last_mut(), &span) {
        last.push_str(text);
        return;
    }
    spans.push(span);
}

/// Stable template choice. The hash picks a template; if that is the one used on the previous ply
/// of the same situation, the next one is taken instead, so the same sentence never appears twice
/// in a row.
#[derive(Debug, Default)]
pub(crate) struct Varier {
    last: HashMap<&'static str, &'static str>,
}

impl Varier {
    pub(crate) fn pick<'a>(
        &mut self,
        key: &'static str,
        pool: &'a [&'static str],
        hash: u64,
    ) -> Option<&'a str> {
        if pool.is_empty() {
            return None;
        }
        let mut index = (hash % pool.len() as u64) as usize;
        if let Some(last) = self.last.get(key)
            && pool.len() > 1
            && pool[index] == *last
        {
            index = (index + 1) % pool.len();
        }
        let chosen = pool[index];
        self.last.insert(key, chosen);
        Some(chosen)
    }
}

/// FNV-1a over the seed and the ply: the deterministic tie-breaker for template choice.
pub(crate) fn hash(seed: &str, ply: u16, salt: u64) -> u64 {
    let mut state: u64 = 0xcbf2_9ce4_8422_2325 ^ salt;
    for byte in seed.as_bytes().iter().copied().chain(ply.to_le_bytes()) {
        state ^= u64::from(byte);
        state = state.wrapping_mul(0x0000_0100_0000_01b3);
    }
    state
}

// ---------------------------------------------------------------------------------------------
// Pools. Every pool has at least six phrasings.
// ---------------------------------------------------------------------------------------------

pub(crate) const WHY_BEST: &[&str] = &[
    "the engine picks the {piece} on {sq} as the cleanest way to keep the position.",
    "the {piece} on {sq} does the most useful job here.",
    "this keeps everything defended, with the {piece} on {sq}.",
    "nothing better exists here, and the {piece} on {sq} is easy to keep playing.",
    "the top move, and a natural one: the {piece} on {sq}.",
    "the {piece} on {sq} holds the position together without loosening anything.",
    "the main line after this runs {pv}, and the {piece} on {sq} starts it.",
    "with the {piece} on {sq} the position holds, and the line {pv} is the engine's idea.",
];

pub(crate) const WHY_BEST_CHECK: &[&str] = &[
    "the {piece} on {sq} answers the check and keeps the balance.",
    "this meets the check with the {piece} on {sq} and holds the position together.",
    "the {piece} on {sq} is the engine's defensive choice, keeping the game level.",
    "the check is covered by the {piece} on {sq}, and the position stays balanced.",
    "the {piece} on {sq} keeps the balance while dealing with the check.",
    "a sound answer to the check: the {piece} on {sq} preserves the position.",
];

pub(crate) const WHY_EXCELLENT: &[&str] = &[
    "the {piece} on {sq} is almost the engine's first choice.",
    "an accurate move: the {piece} on {sq} keeps the balance.",
    "this gives up almost nothing, and the {piece} on {sq} stays active.",
    "the {piece} on {sq} is sound, and only a nuance separates it from the top move.",
    "a solid choice, and the {piece} on {sq} keeps the position comfortable.",
    "you keep the thread here, with the {piece} on {sq}.",
    "almost the engine's move, and after the {piece} lands on {sq} the line {pv} follows.",
    "the {piece} on {sq} keeps the balance, and the engine's line runs {pv}.",
];

pub(crate) const WHY_GOOD: &[&str] = &[
    "the {piece} on {sq} is fine, though a slightly better move existed.",
    "this costs a little accuracy, and the {piece} on {sq} is still playable.",
    "reasonable, not ideal: the {piece} on {sq} lets a small edge slip.",
    "good enough: the {piece} on {sq} keeps the game going your way.",
    "the {piece} on {sq} leaves a small improvement on the table.",
    "a playable move, and the position stays roughly as it was.",
    "playable, and the {piece} on {sq} still leaves the line {pv} available.",
    "the position stays workable with the {piece} on {sq}, and {pv} is one way forward.",
];

pub(crate) const WHY_CASTLED: &[&str] = &[
    "you castle, and the king is safer for it.",
    "castling takes the king out of the centre before the position opens.",
    "the king tucks away and the rook joins the game.",
    "castling is the right order here: the king is safe and the rook is active.",
    "you take the king out of the middle, which is what the position asks for.",
    "the castle connects the rooks and keeps the king out of trouble.",
];

pub(crate) const WHY_MATE_THREAT: &[&str] = &[
    "the {piece} on {sq} threatens mate on {sq2}.",
    "this brings the {piece} to {sq}, and mate follows on {sq2}.",
    "mate is threatened on {sq2}, and there is no comfortable defence.",
    "the {piece} on {sq} points at {sq2}, where mate is waiting.",
    "you threaten mate on {sq2} with the {piece} on {sq}.",
    "the threat is mate on {sq2}, and the {piece} on {sq} has created it.",
];

pub(crate) const WHY_MATE: &[&str] = &[
    "this is mate, and the game is over.",
    "checkmate: the king has nowhere to go.",
    "the {piece} on {sq} delivers mate.",
    "mate, and a clean finish.",
    "the king cannot escape, so this is mate.",
    "this finishes the game with mate.",
];

pub(crate) const WHY_BOOK: &[&str] = &[
    "this is {opening}, straight from the book.",
    "still theory: {opening}.",
    "{opening}, and you are following the main line.",
    "a book move; the line is {opening}.",
    "{opening} covers this, and nothing new has been played yet.",
    "you stay inside {opening} here.",
];

pub(crate) const WHY_FORCED: &[&str] = &[
    "this was the only legal move.",
    "no choice here: it was the only move.",
    "the position left exactly one move, so this was it.",
    "forced, because nothing else was legal.",
    "only one move existed, and this is it.",
    "the rules left you no alternative.",
];

pub(crate) const WHY_GREAT: &[&str] = &[
    "this was the only move that held the position together.",
    "the {piece} on {sq} was the single good move here.",
    "everything else lost ground, and the {piece} on {sq} was the move that worked.",
    "the only move: the {piece} on {sq} keeps the game in balance.",
    "you found the sole move that did not spoil the position, with the {piece} on {sq}.",
    "the {piece} on {sq} was the one move that kept you in the game.",
];

pub(crate) const WHY_BRILLIANT: &[&str] = &[
    "you give up the {piece} on {sq}, and the attack is worth more than the material: {pv}.",
    "the {piece} on {sq} can be taken, but the line {pv} wins it back with interest.",
    "a sound sacrifice: the {piece} on {sq} is bait, and after {pv} the attack is decisive.",
    "the {piece} on {sq} is offered deliberately, and taking it runs into {pv}.",
    "you hand over the {piece} on {sq} and keep the initiative: {pv}.",
    "giving the {piece} on {sq} is the point of the move, and the line {pv} holds.",
];

pub(crate) const WHY_BRILLIANT_PLAIN: &[&str] = &[
    "a sound sacrifice: the material you give up comes back with interest.",
    "the piece is offered on purpose, and the attack is worth more than it.",
    "this gives up material, and the position that follows justifies it.",
    "a sacrifice that works, because the follow-up wins the material back.",
    "the material given is the price of the attack, and it is worth paying.",
    "you offer a piece for the initiative, and the offer holds.",
];

pub(crate) const WHY_MISS: &[&str] = &[
    "the win was there, and it is gone now.",
    "you miss the punishment that was on the board.",
    "the opponent had just handed you the game, and this gives it back.",
    "the chance to punish the previous move disappears here.",
    "this lets the opponent off the hook.",
    "the advantage was yours to take, and it slips away.",
];

/// A missed mate in one: {san} mated at once.
pub(crate) const WHY_MISS_MATE_IN_ONE: &[&str] = &[
    "{san} was mate on the spot, and this misses it.",
    "{san} finished the game, and this lets the win slip.",
    "you had {san} and mate, and this takes the pressure off.",
    "{san} won on the spot, and now the king gets away.",
    "mate was one move away with {san}, and this misses it.",
    "the game could have ended right here with {san}.",
];

/// A missed longer mate: {san} started a forced mate in {n} (always more than one move).
pub(crate) const WHY_MISS_MATE: &[&str] = &[
    "{san} started a forced mate in {n}, and this lets it go.",
    "the mate was there: {san} forced it in {n} moves, and now it is gone.",
    "you had a forced mate in {n} beginning with {san}, and this misses it.",
    "the forced mate was {san}, mate in {n}, and it is no longer on the board.",
    "{san} led to mate in {n}, and this lets the king escape.",
    "a mate in {n} was on the board, starting with {san}, and this lets it slip.",
];

pub(crate) const WHY_MATERIAL: &[&str] = &["this loses the {piece} on {sq} to {san2}."];

pub(crate) const WHY_HUNG: &[&str] = &[
    "the {piece} on {sq} is left with no defender, and the opponent can take it.",
    "nothing defends the {piece} on {sq} after this move.",
    "this leaves the {piece} on {sq} hanging.",
    "the {piece} on {sq} is loose, which is a piece for the opponent.",
    "you move away from the {piece} on {sq} without protecting it.",
    "{san2} simply takes the {piece} on {sq}.",
    "the {piece} on {sq} was the one to look after, and it is left undefended.",
];

pub(crate) const WHY_TACTIC: &[&str] = &[
    "this walks into a one-move tactic: {san2} wins material.",
    "the opponent's reply {san2} now works.",
    "you allow {san2}, which wins material by force.",
    "there is a tactic here, and the opponent gets to play it: {san2}.",
    "{san2} hits two things at once, and you cannot save both.",
    "the move hands the initiative to {san2}.",
];

pub(crate) const WHY_MATE_ALLOWED: &[&str] = &[
    "this opens the king up, and the mate cannot be stopped.",
    "the mating net closes after this move.",
    "the attack on the king is decisive from here.",
    "there is no defence against the mate that follows.",
    "your king runs out of squares.",
    "the king was safe before this move, and now the mate is forced.",
];

/// The move allows mate in one, and {san2} is that mate.
pub(crate) const WHY_MATE_IN_ONE_ALLOWED: &[&str] = &[
    "this allows {san2}, which is mate.",
    "after this, {san2} is mate.",
    "it walks into mate in one: {san2}.",
    "this leaves the king open to {san2}, which is mate.",
    "this overlooks {san2}, mate on the next move.",
    "the opponent answers with {san2}, and that is mate.",
];

pub(crate) const WHY_ENDGAME: &[&str] = &[
    "in this endgame the king belongs in front of the pawn, not behind it.",
    "the ending needed patience, and this hands the opponent a way through.",
    "the rook belongs behind the passed pawn, and this puts it in front of it.",
    "this lets the opponent's king in, which decides the ending.",
    "keeping the extra pawn was not worth the activity you give up.",
    "the simpler ending was there, and this one is harder to hold.",
];

pub(crate) const WHY_OTHER: &[&str] = &[
    "the move loosens the {piece} on {sq} without gaining anything.",
    "this gives up control of {sq} and asks nothing in return.",
    "it hands the initiative over for no compensation.",
    "the {piece} on {sq} was doing useful work, and this moves it away from it.",
    "nothing is lost outright, but the position is harder to play from here.",
    "this is the quiet kind of slip that leaves you defending.",
];

pub(crate) const WHY_INACCURACY: &[&str] = &[
    "a slightly loose move, and the {piece} on {sq} was better placed where it stood.",
    "this gives the opponent a small target on {sq}.",
    "the position was comfortable, and this loosens it a little.",
    "a small step in the wrong direction, because {sq} was better covered before.",
    "the {piece} on {sq} is a little exposed now.",
    "this is not a disaster, but the {piece} on {sq} is less useful than it was.",
];

/// What the better move achieved, in the opening: development and king safety.
pub(crate) const ACHIEVEMENTS_OPENING: &[&str] = &[
    "keeps the {piece} on {sq} where it belongs",
    "gets the last piece into the game without loosening anything",
    "keeps the king safe before the centre opens",
    "finishes development before the tactics start",
    "stops the pawn break and keeps the centre",
    "takes the sting out of the opponent's plan",
];

/// What the better move achieved, in the middlegame: space, tension, concrete tactics.
pub(crate) const ACHIEVEMENTS_MIDDLEGAME: &[&str] = &[
    "keeps the {piece} on {sq} where it belongs",
    "keeps the tension, which is what the position wants",
    "takes the sting out of the opponent's plan",
    "stops the pawn break and keeps the centre",
    "keeps the pieces coordinated instead of trading them off",
    "leaves the opponent with nothing to attack",
];

/// What the better move achieved, in the endgame: king activity and passed pawns.
pub(crate) const ACHIEVEMENTS_ENDGAME: &[&str] = &[
    "keeps the {piece} on {sq} where it belongs",
    "puts the king in front of the pawn, which is how endings are won",
    "keeps the rook active instead of passive",
    "stops the passed pawn before it runs",
    "keeps the opposition, which is what the ending needs",
    "trades into the ending that is actually winning",
];

/// Used when the better move takes something.
pub(crate) const ACHIEVEMENT_WINS: &str = "wins the {piece2} on {sq}";
/// Used when the better move is mate in one.
pub(crate) const ACHIEVEMENT_MATE_IN_ONE: &str = "mates on the spot";
/// Used when the better move starts a longer forced mate, {n} moves long.
pub(crate) const ACHIEVEMENT_MATE: &str = "starts a forced mate in {n}";
/// Used when the better move forks.
pub(crate) const ACHIEVEMENT_FORK: &str = "forks two pieces and wins one of them";
/// Used when the better move pins.
pub(crate) const ACHIEVEMENT_PIN: &str = "pins the {piece2} on {sq}";

pub(crate) const TIME_SCRAMBLE: &[&str] = &[
    "played with {n2} seconds left on the clock.",
    "the clock was down to {n2} seconds.",
    "you had {n2} seconds for this one.",
    "this came with {n2} seconds on the clock and no time to check.",
    "at {n2} seconds your options were shrinking.",
    "time pressure, with {n2} seconds left.",
];

pub(crate) const TIME_FAST: &[&str] = &[
    "you played this in {n} seconds.",
    "a {n}-second decision in a position that asked for more.",
    "this took {n} seconds with the position still unresolved.",
    "{n} seconds is quick for this kind of position.",
    "the move came after {n} seconds.",
    "with {n} seconds spent, there was no time to look for the alternative.",
];

pub(crate) const TIME_SLOW: &[&str] = &[
    "you spent {n} seconds here, and this one was routine.",
    "{n} seconds went on a move that did not need them.",
    "the position was simple, and it still took {n} seconds.",
    "{n} seconds for a move that was almost automatic.",
    "this is not the kind of position that needs {n} seconds.",
    "the clock lost {n} seconds here for very little.",
];

// ---------------------------------------------------------------------------------------------
// Stakes: the sentence after "why" that says what the move did to the game. Each pool describes
// one change of standing (winning, better, level, worse, lost) or one change in a forced mate, so
// the sentence always matches what happened instead of quoting two percentages. Sentences start
// with a capital: they follow the why sentence.
// ---------------------------------------------------------------------------------------------

/// The opponent now mates on the next move; the why sentence did not say so. {san2} is the mate.
pub(crate) const STAKES_MATE_NEXT: &[&str] = &[
    "After this, {san2} is mate.",
    "It leaves {san2} as mate on the next move.",
    "The opponent now has mate in one with {san2}.",
    "The opponent can now mate in one move.",
    "Mate in one is now on the board for the opponent.",
    "One move from the opponent ends the game: {san2}.",
];

/// The why sentence already named the mate in one, and the mover was better before the move.
pub(crate) const STAKES_MATE_NEXT_FROM_AHEAD: &[&str] = &[
    "Until now you had the better game.",
    "Before this move the advantage was yours.",
    "A position where you were on top ends on the spot.",
    "You were the one pressing until this move.",
    "The game was going your way until here.",
    "A move ago the advantage was yours.",
];

/// The why sentence already named the mate in one, and the game was level or worse but still open.
pub(crate) const STAKES_MATE_NEXT_FROM_OPEN: &[&str] = &[
    "Until this move there was still a game to play.",
    "The position was still holding before this.",
    "Before this, the game was still open.",
    "There was still plenty to play for a move ago.",
    "Nothing was decided before this move.",
    "A playable position ends on the spot.",
];

/// The opponent now has a forced mate in {n} (more than one move).
pub(crate) const STAKES_MATE_AGAINST: &[&str] = &[
    "From here the opponent has a forced mate in {n}.",
    "The engine now sees mate in {n} for the opponent.",
    "It allows a forced mate in {n}.",
    "With best play the opponent mates in {n} moves from here.",
    "There is now a forced mate in {n} against your king.",
    "The opponent can force mate in {n} from this position.",
];

/// As above, from a position where the mover was better.
pub(crate) const STAKES_MATE_AGAINST_FROM_AHEAD: &[&str] = &[
    "You were better before this, and now the opponent has a forced mate in {n}.",
    "A good position turns into a forced mate in {n} against you.",
    "The advantage was yours a move ago; now there is mate in {n} for the opponent.",
    "From the better side of the board to a forced mate in {n} against you, in one move.",
    "Instead of pressing, you now face a forced mate in {n}.",
    "It throws away a good position and allows mate in {n}.",
];

/// The mover was already being mated in {n}; now it is mate in {n2}, sooner.
pub(crate) const STAKES_MATE_SOONER: &[&str] = &[
    "The mate was coming anyway, but now it is mate in {n2} instead of {n}.",
    "You were already facing mate in {n}; this shortens it to mate in {n2}.",
    "The position was already lost to a mate in {n}, and this speeds it up to mate in {n2}.",
    "It only changes how quickly it ends: mate in {n2} rather than {n}.",
    "The forced mate gets closer, from {n} moves away to mate in {n2}.",
    "Mate in {n} becomes mate in {n2}.",
];

/// The mover still has a forced mate, a longer one: mate in {n} before, mate in {n2} now.
pub(crate) const STAKES_MATE_SLOWER: &[&str] = &[
    "You still have a forced mate, just a longer one: mate in {n2} instead of mate in {n}.",
    "The win is still forced, only slower: mate in {n2} rather than mate in {n}.",
    "Nothing is spoiled for good, since mate in {n2} is still there.",
    "The mate is still on, it just takes {n2} moves now.",
    "It delays the finish: the forced mate goes from mate in {n} to mate in {n2}.",
    "You keep a forced mate, but the quicker one was mate in {n}.",
];

/// The mover had a forced mate, and after the move the position is still winning.
pub(crate) const STAKES_MATE_GONE_WINNING: &[&str] = &[
    "You are still winning, but now it has to be won the long way.",
    "The position is still winning, just without a forced finish.",
    "There is still a winning position to convert.",
    "The advantage is still large enough to win with.",
    "You keep a winning position, though the quick finish is gone.",
    "It is still winning, but the opponent gets to play on.",
];

/// The mover had a forced mate, and after the move only an edge is left.
pub(crate) const STAKES_MATE_GONE_EDGE: &[&str] = &[
    "What is left is an edge, not a forced win.",
    "You keep the better position, but the win is no longer forced.",
    "The position is still better for you, though nothing like a mate.",
    "You are still better, but there is real work left.",
    "An edge remains, and the opponent is back in the game.",
    "The opponent survives with a worse position, but survives.",
];

/// The mover had a forced mate, and after the move the advantage is gone altogether.
pub(crate) const STAKES_MATE_GONE_THROWN: &[&str] = &[
    "After this there is no win left in the position.",
    "Nothing of the winning position is left.",
    "The opponent escapes, and the advantage goes with it.",
    "From a forced mate to a position you could even lose.",
    "The game that was won is open again.",
    "The whole advantage disappears with this move.",
];

/// Winning before and after, with a notable drop.
pub(crate) const STAKES_STILL_WINNING: &[&str] = &[
    "You are still winning, just by less.",
    "It is still a winning position, so the damage is limited.",
    "The win is still there, but it takes more work now.",
    "You stay clearly ahead, though the margin shrinks.",
    "The advantage survives, a little smaller than before.",
    "Not fatal: the position is still winning.",
];

/// Better before and after, with a notable drop.
pub(crate) const STAKES_SMALLER_EDGE: &[&str] = &[
    "You keep an edge, a smaller one.",
    "You are still better, but not by as much.",
    "The position stays in your favour, just less so.",
    "Some of your advantage goes, though not all of it.",
    "The edge shrinks, but it is still yours.",
    "You remain the side with the better chances, by a smaller margin.",
];

/// Level before and after, with a notable drop.
pub(crate) const STAKES_STILL_LEVEL: &[&str] = &[
    "The game is still roughly level, so the cost is small.",
    "The balance holds, but the opponent's position gets a little easier.",
    "Nothing is decided: the position stays close to equal.",
    "It is still an even game, just a slightly less comfortable one.",
    "The position stays balanced, with the opponent a touch more comfortable.",
    "Both sides still have chances after this.",
];

/// Worse before and after, with a notable drop.
pub(crate) const STAKES_DEEPER: &[&str] = &[
    "You were already worse, and the gap widens.",
    "The position was difficult before this, and now it is more so.",
    "It adds to a position that was already uncomfortable.",
    "You were already on the back foot, and this makes it harder.",
    "The opponent's advantage grows.",
    "Defending gets harder from here.",
];

/// Winning before, better after.
pub(crate) const STAKES_WIN_SLIPS: &[&str] = &[
    "You are still better, but the win is no longer in hand.",
    "A winning position becomes merely a better one.",
    "The advantage stays with you, though it is no longer decisive.",
    "What was close to a win is now just an edge.",
    "You remain on top, but the opponent is back in the game.",
    "The win slips away; an advantage is what remains.",
];

/// Winning or better before, level after.
pub(crate) const STAKES_EDGE_GONE: &[&str] = &[
    "The advantage you had is gone, and the game is level again.",
    "It hands back your advantage: the position is now about equal.",
    "You were the one pressing, and now the game is even.",
    "The game goes from favourable to level.",
    "All of your advantage goes, and both sides have chances again.",
    "The edge disappears, and the opponent is fully back in the game.",
];

/// Better before, worse or lost after (or winning before, worse after).
pub(crate) const STAKES_TURNED: &[&str] = &[
    "The game turns around: you were better, and now the opponent is.",
    "It flips the evaluation, and the opponent is now the one pressing.",
    "From the better side to the worse one in a single move.",
    "Your advantage becomes the opponent's advantage.",
    "It hands the opponent the upper hand.",
    "The position swings against you.",
];

/// Winning before, lost after.
pub(crate) const STAKES_WIN_TO_LOSS: &[&str] = &[
    "That turns a winning position into a losing one.",
    "You were winning before this move, and now you are lost.",
    "It throws away a won game, and the opponent is now winning.",
    "A winning position becomes a lost one in a single move.",
    "The whole game swings: from winning to losing.",
    "From a position you should win to one you should lose.",
];

/// Level before, worse after.
pub(crate) const STAKES_TIPS: &[&str] = &[
    "The balance tips against you.",
    "The game was level, and now the opponent is better.",
    "It gives the opponent the upper hand in an equal position.",
    "The opponent takes over the initiative from a level position.",
    "From an even game, you are now the side under pressure.",
    "An equal position becomes an uncomfortable one.",
];

/// Level before, lost after.
pub(crate) const STAKES_LEVEL_TO_LOST: &[&str] = &[
    "A level game becomes a lost one.",
    "The game was even, and now the opponent is winning.",
    "It turns a balanced position into a losing one.",
    "From an equal game to a lost one in a single move.",
    "The position was holding, and now it is close to lost.",
    "That decides an even game in the opponent's favour.",
];

/// Worse before, lost after.
pub(crate) const STAKES_WORSE_TO_LOST: &[&str] = &[
    "A difficult position becomes a lost one.",
    "You were worse, and now the position is close to lost.",
    "It turns a hard defence into a losing one.",
    "The position could still be defended before this; now it is very hard to save.",
    "From worse to lost: the opponent is now winning.",
    "Whatever chances you had to hold the game go with this move.",
];

/// A Brilliant or Great move that sets up a forced mate in {n} (more than one move).
pub(crate) const STAKES_GOOD_MATE: &[&str] = &[
    "It sets up a forced mate in {n}.",
    "From here you have a forced mate in {n}.",
    "The engine sees mate in {n} after it.",
    "It leads by force to mate in {n}.",
    "Mate in {n} is now forced.",
    "The opponent cannot stop mate in {n}.",
];

/// A Brilliant or Great move after which mate follows next move.
pub(crate) const STAKES_GOOD_MATE_NEXT: &[&str] = &[
    "Mate follows on the next move.",
    "Next move is mate.",
    "The opponent has no way to stop mate next move.",
    "It leaves the opponent one move from being mated.",
    "Mate in one is now on the board.",
    "Whatever the reply, mate comes next.",
];

/// A Brilliant or Great move that leaves the mover winning.
pub(crate) const STAKES_GOOD_WINNING: &[&str] = &[
    "The position after it is winning.",
    "It leaves you clearly winning.",
    "You come out of it with a winning position.",
    "After this the game is yours to win.",
    "It keeps you on course for the win.",
    "The position that follows is winning for you.",
];

/// A Brilliant or Great move that keeps the mover better.
pub(crate) const STAKES_GOOD_EDGE: &[&str] = &[
    "It keeps you on the better side of the position.",
    "You keep the better position with it.",
    "The advantage stays with you.",
    "It keeps an edge that a weaker move would have handed back.",
    "After it, the better chances are still yours.",
    "It holds on to your advantage.",
];

/// A Brilliant or Great move that keeps the game level.
pub(crate) const STAKES_GOOD_HOLDS: &[&str] = &[
    "It keeps the game level.",
    "Thanks to it, the balance holds.",
    "It keeps the position equal when it could easily have tipped.",
    "After it, both sides still have chances.",
    "The game stays even because of it.",
    "It holds the balance.",
];

/// A Brilliant or Great move in a worse position: praise for staying in the game.
pub(crate) const STAKES_GOOD_HANGS_ON: &[&str] = &[
    "You are still worse, but it keeps you in the game.",
    "It keeps the fight going in a difficult position.",
    "The position is still hard, and this gives you the best chance.",
    "It does not fix everything, but it keeps your chances alive.",
    "In a tough position, it is the move that keeps the game going.",
    "It makes the opponent work for every step.",
];

/// Every stakes pool with its name, for the tests that check pool size and rendering.
#[cfg(test)]
pub(crate) const STAKES_POOLS: &[(&str, &[&str])] = &[
    ("mate next", STAKES_MATE_NEXT),
    ("mate next from ahead", STAKES_MATE_NEXT_FROM_AHEAD),
    ("mate next from open", STAKES_MATE_NEXT_FROM_OPEN),
    ("mate against", STAKES_MATE_AGAINST),
    ("mate against from ahead", STAKES_MATE_AGAINST_FROM_AHEAD),
    ("mate sooner", STAKES_MATE_SOONER),
    ("mate slower", STAKES_MATE_SLOWER),
    ("mate gone winning", STAKES_MATE_GONE_WINNING),
    ("mate gone edge", STAKES_MATE_GONE_EDGE),
    ("mate gone thrown", STAKES_MATE_GONE_THROWN),
    ("still winning", STAKES_STILL_WINNING),
    ("smaller edge", STAKES_SMALLER_EDGE),
    ("still level", STAKES_STILL_LEVEL),
    ("deeper", STAKES_DEEPER),
    ("win slips", STAKES_WIN_SLIPS),
    ("edge gone", STAKES_EDGE_GONE),
    ("turned", STAKES_TURNED),
    ("win to loss", STAKES_WIN_TO_LOSS),
    ("tips", STAKES_TIPS),
    ("level to lost", STAKES_LEVEL_TO_LOST),
    ("worse to lost", STAKES_WORSE_TO_LOST),
    ("good mate", STAKES_GOOD_MATE),
    ("good mate next", STAKES_GOOD_MATE_NEXT),
    ("good winning", STAKES_GOOD_WINNING),
    ("good edge", STAKES_GOOD_EDGE),
    ("good holds", STAKES_GOOD_HOLDS),
    ("good hangs on", STAKES_GOOD_HANGS_ON),
];

/// The one-sentence game summary. Three clauses: who was better, the turning point, the result.
pub(crate) const SUMMARY: &[&str] = &[
    "{leader}, until {san} on move {n} changed it, and {ending}.",
    "{leader}; the game turned on {san} at move {n}, and {ending}.",
    "{leader}, and the moment it turned was {san} on move {n}, after which {ending}.",
    "{leader}, with {san} on move {n} as the turning point, and {ending}.",
    "{leader} until move {n}, where {san} turned the game, and {ending}.",
    "{leader}, the turning point being {san} on move {n}, and {ending}.",
];

#[cfg(test)]
mod tests {
    use super::*;

    fn slots() -> Slots {
        Slots {
            piece: "knight",
            sq: "f6".to_string(),
            san: Some(("Nf3".to_string(), "g1f3".to_string())),
            eval: "+1.4".to_string(),
            n: 4,
            ..Slots::default()
        }
    }

    #[test]
    fn rendering_merges_neighbouring_text_and_names_squares() {
        let spans = render("the {piece} on {sq} is loose", &slots()).unwrap();
        assert_eq!(
            spans,
            vec![
                Span::Text {
                    text: "the knight on ".to_string()
                },
                Span::Square {
                    text: "f6".to_string(),
                    square: "f6".to_string()
                },
                Span::Text {
                    text: " is loose".to_string()
                },
            ]
        );
    }

    #[test]
    fn a_missing_slot_hides_the_template() {
        assert!(render("{san2} wins a piece", &slots()).is_none());
        assert!(render("no slots here", &slots()).is_some());
        assert!(render("{n2} seconds left", &slots()).is_none());
    }

    #[test]
    fn every_pool_has_at_least_six_phrasings() {
        for (name, pool) in [
            ("best", WHY_BEST),
            ("best check", WHY_BEST_CHECK),
            ("excellent", WHY_EXCELLENT),
            ("good", WHY_GOOD),
            ("book", WHY_BOOK),
            ("forced", WHY_FORCED),
            ("great", WHY_GREAT),
            ("brilliant", WHY_BRILLIANT),
            ("brilliant plain", WHY_BRILLIANT_PLAIN),
            ("miss", WHY_MISS),
            ("miss mate", WHY_MISS_MATE),
            ("miss mate in one", WHY_MISS_MATE_IN_ONE),
            ("mate in one allowed", WHY_MATE_IN_ONE_ALLOWED),
            ("hung", WHY_HUNG),
            ("tactic", WHY_TACTIC),
            ("mate allowed", WHY_MATE_ALLOWED),
            ("endgame", WHY_ENDGAME),
            ("other", WHY_OTHER),
            ("inaccuracy", WHY_INACCURACY),
            ("achievements opening", ACHIEVEMENTS_OPENING),
            ("achievements middlegame", ACHIEVEMENTS_MIDDLEGAME),
            ("achievements endgame", ACHIEVEMENTS_ENDGAME),
            ("time scramble", TIME_SCRAMBLE),
            ("time fast", TIME_FAST),
            ("time slow", TIME_SLOW),
            ("summary", SUMMARY),
        ] {
            assert!(pool.len() >= 6, "{name} has only {} phrasings", pool.len());
        }
        for (name, pool) in STAKES_POOLS {
            assert!(pool.len() >= 6, "{name} has only {} phrasings", pool.len());
        }
    }

    #[test]
    fn a_pool_does_not_repeat_its_own_previous_choice() {
        let mut varier = Varier::default();
        let mut previous = None;
        for ply in 1..=20 {
            let chosen = varier
                .pick("test", WHY_BEST, hash("chesscom:abc", ply, 7))
                .expect("choice");
            assert_ne!(Some(chosen), previous, "repeated on ply {ply}");
            previous = Some(chosen);
        }
    }

    #[test]
    fn template_choice_is_stable_for_the_same_inputs() {
        let mut first = Varier::default();
        let mut second = Varier::default();
        for ply in 1..=8 {
            assert_eq!(
                first.pick("k", WHY_BEST, hash("g", ply, 1)),
                second.pick("k", WHY_BEST, hash("g", ply, 1))
            );
        }
    }

    #[test]
    fn every_pool_renders_with_full_slots() {
        let slots = Slots {
            piece: "knight",
            piece2: "rook",
            sq: "f6".to_string(),
            sq2: "d8".to_string(),
            san: Some(("Nf3".to_string(), "g1f3".to_string())),
            san2: Some(("Qxb2".to_string(), "d4b2".to_string())),
            eval: "+1.4".to_string(),
            n: 4,
            n2: 9,
            pv: "Qxf7+ Kh8".to_string(),
            opening: "Sicilian Defense".to_string(),
            leader: "White was better for most of the game".to_string(),
            ending: "Black won".to_string(),
        };
        for pool in [
            WHY_BEST,
            WHY_BEST_CHECK,
            WHY_EXCELLENT,
            WHY_GOOD,
            WHY_BOOK,
            WHY_FORCED,
            WHY_GREAT,
            WHY_BRILLIANT,
            WHY_BRILLIANT_PLAIN,
            WHY_MISS,
            WHY_MISS_MATE,
            WHY_MISS_MATE_IN_ONE,
            WHY_MATE_IN_ONE_ALLOWED,
            WHY_HUNG,
            WHY_TACTIC,
            WHY_MATE_ALLOWED,
            WHY_ENDGAME,
            WHY_OTHER,
            WHY_INACCURACY,
            ACHIEVEMENTS_OPENING,
            ACHIEVEMENTS_MIDDLEGAME,
            ACHIEVEMENTS_ENDGAME,
            TIME_SCRAMBLE,
            TIME_FAST,
            TIME_SLOW,
            SUMMARY,
        ] {
            for template in pool {
                assert!(
                    render(template, &slots).is_some(),
                    "template does not render: {template}"
                );
            }
        }
        for (name, pool) in STAKES_POOLS {
            for template in *pool {
                assert!(
                    render(template, &slots).is_some(),
                    "{name} template does not render: {template}"
                );
            }
        }
        assert!(render(ACHIEVEMENT_WINS, &slots).is_some());
        assert!(render(ACHIEVEMENT_MATE, &slots).is_some());
        assert!(render(ACHIEVEMENT_MATE_IN_ONE, &slots).is_some());
        assert!(render(ACHIEVEMENT_FORK, &slots).is_some());
        assert!(render(ACHIEVEMENT_PIN, &slots).is_some());
    }

    #[test]
    fn templates_never_leave_a_piece_without_its_article() {
        for pool in [
            WHY_BEST,
            WHY_BEST_CHECK,
            WHY_EXCELLENT,
            WHY_GOOD,
            WHY_GREAT,
            WHY_INACCURACY,
            WHY_OTHER,
            WHY_HUNG,
            ACHIEVEMENTS_OPENING,
            ACHIEVEMENTS_MIDDLEGAME,
            ACHIEVEMENTS_ENDGAME,
        ] {
            for template in pool {
                let mut rest = *template;
                while let Some(position) = rest.find("{piece}") {
                    let before = &rest[..position];
                    assert!(
                        before.ends_with("the "),
                        "missing article before the piece in: {template}"
                    );
                    rest = &rest[position + "{piece}".len()..];
                }
            }
        }
    }
}
