//! The copy: template pools and the renderer that turns a template plus slot values into spans.
//!
//! # Conventions
//!
//! * Templates are plain English, parameterised over the mover (`{m}`, `{M}`, `{mp}`, `{Mp}`,
//!   `{m_yours}`, `{m:2sg|3sg}`) and the other side (`{o}`, `{O}`, `{op}`, `{Op}`, `{o:2sg|3sg}`)
//!   so the same pool reads naturally in "You / your opponent", "White / Black", and username
//!   modes. No emoji, no exclamation marks, squares lowercase, piece names spelled out, and every
//!   piece gets "the": "the knight on f3", never "knight on f3".
//! * These are the Classic coach's pools, and every personality falls back to them. The other
//!   personalities keep their own in `persona.rs`, where the exclamation mark rule is relaxed.
//! * A template is only usable when every slot it mentions has a value; pools are filtered per
//!   move, so a missing engine PV never leaves a hole in a sentence.
//! * Every pool holds at least six phrasings. Which one is used comes from a stable hash of
//!   (game id, ply, pool), and a pool never repeats its previous choice on consecutive plies.

use std::collections::HashMap;

use crate::Span;
use crate::actor::Actor;
use crate::persona::CoachPersona;

/// Values a template can name. Slots the coach could not derive stay empty and hide their
/// templates.
#[derive(Debug, Default, Clone)]
pub(crate) struct Slots {
    /// The piece that moved (or the piece a sentence is about): "knight".
    pub piece: &'static str,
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
    /// An ordinal such as "second".
    pub count: String,
    /// A past-tense clause about one kind of error, e.g. "left a piece hanging".
    pub phrase: String,
    /// Summary only: who was better for most of the game.
    pub leader: String,
    /// Summary only: how the game ended.
    pub ending: String,
    /// The player who played this move.
    pub mover: Actor,
    /// The other player.
    pub other: Actor,
}

impl Slots {
    pub(crate) fn has(&self, token: &str) -> bool {
        if let Some(pair) = token.strip_prefix("m:") {
            return !self.mover.is_empty() && pair.contains('|');
        }
        if let Some(pair) = token.strip_prefix("o:") {
            return !self.other.is_empty() && pair.contains('|');
        }
        match token {
            "piece" => !self.piece.is_empty(),
            "sq" => !self.sq.is_empty(),
            "sq2" => !self.sq2.is_empty(),
            "san" => self.san.is_some(),
            "san2" => self.san2.is_some(),
            "eval" => !self.eval.is_empty(),
            "pv" => !self.pv.is_empty(),
            "opening" => !self.opening.is_empty(),
            "leader" => !self.leader.is_empty(),
            "count" => !self.count.is_empty(),
            "phrase" => !self.phrase.is_empty(),
            "ending" => !self.ending.is_empty(),
            "n" => self.n > 0,
            "n2" => self.n2 > 0,
            "m" | "M" | "mp" | "Mp" | "m_yours" => !self.mover.is_empty(),
            "o" | "O" | "op" | "Op" => !self.other.is_empty(),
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
                if let Some((second, third)) = token
                    .strip_prefix("m:")
                    .and_then(|pair| pair.split_once('|'))
                {
                    push(
                        &mut spans,
                        Span::Text {
                            text: slots.mover.verb(second, third).to_string(),
                        },
                    );
                    continue;
                }
                if let Some((second, third)) = token
                    .strip_prefix("o:")
                    .and_then(|pair| pair.split_once('|'))
                {
                    push(
                        &mut spans,
                        Span::Text {
                            text: slots.other.verb(second, third).to_string(),
                        },
                    );
                    continue;
                }
                match token.as_str() {
                    "piece" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.piece.to_string(),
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
                    "count" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.count.clone(),
                        },
                    ),
                    "phrase" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.phrase.clone(),
                        },
                    ),
                    "ending" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.ending.clone(),
                        },
                    ),
                    "m" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.mover.lower.clone(),
                        },
                    ),
                    "M" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.mover.cap.clone(),
                        },
                    ),
                    "mp" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.mover.poss_lower.clone(),
                        },
                    ),
                    "Mp" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.mover.poss_cap.clone(),
                        },
                    ),
                    "m_yours" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.mover.pred_poss.clone(),
                        },
                    ),
                    "o" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.other.lower.clone(),
                        },
                    ),
                    "O" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.other.cap.clone(),
                        },
                    ),
                    "op" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.other.poss_lower.clone(),
                        },
                    ),
                    "Op" => push(
                        &mut spans,
                        Span::Text {
                            text: slots.other.poss_cap.clone(),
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

/// Picks a usable template from `pool` and renders it. `None` when no template can be filled.
pub(crate) fn say(
    varier: &mut Varier,
    key: &'static str,
    pool: &[&'static str],
    slots: &Slots,
    hash: u64,
) -> Option<Vec<Span>> {
    let usable: Vec<&'static str> = pool
        .iter()
        .copied()
        .filter(|t| render(t, slots).is_some())
        .collect();
    varier
        .pick(key, &usable, hash)
        .and_then(|t| render(t, slots))
}

/// [`say`] for a line the note can do without: `None` once every usable template has been heard.
pub(crate) fn say_once(
    varier: &mut Varier,
    key: &'static str,
    pool: &[&'static str],
    slots: &Slots,
    hash: u64,
) -> Option<Vec<Span>> {
    let fresh: Vec<&'static str> = pool
        .iter()
        .copied()
        .filter(|t| varier.is_fresh(t))
        .collect();
    say(varier, key, &fresh, slots, hash)
}

/// [`say`] with a personality's own pool, which the shared pool relieves once it is used up.
pub(crate) fn say_own(
    varier: &mut Varier,
    key: &'static str,
    own: Option<&[&'static str]>,
    shared: &[&'static str],
    slots: &Slots,
    hash: u64,
) -> Option<Vec<Span>> {
    let Some(own) = own else {
        return say(varier, key, shared, slots, hash);
    };
    say_once(varier, key, own, slots, hash)
        .or_else(|| say_once(varier, key, shared, slots, hash))
        .or_else(|| say(varier, key, own, slots, hash))
}

/// Whether a template reads the same every time: it names nothing on the board and no figure.
pub(crate) fn is_set_phrase(template: &str) -> bool {
    !["{sq", "{san", "{piece", "{pv", "{n", "{eval", "{opening"]
        .iter()
        .any(|slot| template.contains(slot))
}

/// Appends a sentence to `spans` with a space before it, starting with a capital letter.
pub(crate) fn push_sentence(spans: &mut Vec<Span>, mut sentence: Vec<Span>) {
    if sentence.is_empty() {
        return;
    }
    capitalise(&mut sentence);
    if !spans.is_empty() {
        push(
            spans,
            Span::Text {
                text: " ".to_string(),
            },
        );
    }
    for span in sentence {
        push(spans, span);
    }
}

/// Capitalises the first letter when the sentence starts with text. A move or a square stays as
/// it is written on the board.
pub(crate) fn capitalise(spans: &mut [Span]) {
    if let Some(Span::Text { text }) = spans.first_mut()
        && let Some(initial) = text.get_mut(..1)
    {
        initial.make_ascii_uppercase();
    }
}

/// Stable template choice. The hash picks where to start in the pool; from there the first of the
/// least used templates is taken, so a sentence only comes back once the rest of its pool has been
/// heard, and never twice in a row.
#[derive(Debug, Default)]
pub(crate) struct Varier {
    pub(crate) last_concept: Option<&'static str>,
    last: HashMap<&'static str, &'static str>,
    used: HashMap<&'static str, u16>,
}

impl Varier {
    /// A set phrase is fresh until it has been heard once. One that names a piece or a square reads
    /// differently every time and lasts longer.
    fn is_fresh(&self, template: &str) -> bool {
        let limit = if is_set_phrase(template) { 1 } else { 3 };
        self.used.get(template).is_none_or(|used| *used < limit)
    }

    pub(crate) fn pick<'a>(
        &mut self,
        key: &'static str,
        pool: &'a [&'static str],
        hash: u64,
    ) -> Option<&'a str> {
        if pool.is_empty() {
            return None;
        }
        let start = (hash % pool.len() as u64) as usize;
        let last = self.last.get(key).copied();
        let used = |template: &str| self.used.get(template).copied().unwrap_or(0);
        let chosen = (0..pool.len())
            .map(|step| pool[(start + step) % pool.len()])
            .min_by_key(|template| {
                let stale = !self.is_fresh(template);
                (
                    Some(*template) == last && pool.len() > 1,
                    stale,
                    used(template),
                )
            })?;
        *self.used.entry(chosen).or_default() += 1;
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

/// Chooses between wordings of the same fact where no [`Varier`] is at hand. `turn` is
/// [`wording_turn`]; `key` names the group of wordings so different groups do not move in step.
/// One ply always gets the same wording, so a fact computed twice still compares equal. A group of
/// three or more never repeats on consecutive plies or on one player's consecutive moves, and
/// every wording is reached from either side.
pub(crate) fn wording<T: Copy>(turn: u64, key: &str, options: &[T]) -> Option<T> {
    let len = options.len() as u64;
    if len == 0 {
        return None;
    }
    // With an even count one player would only ever hear half of the group: shift every round.
    let drift = if len > 2 && len.is_multiple_of(2) {
        turn / len
    } else {
        0
    };
    let start = hash(key, 0, 0) % len;
    options
        .get(((start + turn + drift) % len) as usize)
        .copied()
}

/// The position of a ply in the rotation [`wording`] walks through: each game starts elsewhere.
pub(crate) fn wording_turn(game_id: &str, ply: u16) -> u64 {
    hash(game_id, 0, 0xb000_000b) % 10_000 + u64::from(ply)
}

/// [`hash`] for the personalities added after Classic, whose picks are fixed by what it has always
/// said. The low bits of FNV follow the ply too closely, so small pools would alternate between two
/// sentences: mix the high bits in (the MurmurHash3 finaliser).
pub(crate) fn hash_for(persona: CoachPersona, seed: &str, ply: u16, salt: u64) -> u64 {
    let mut state = hash(seed, ply, salt);
    if persona == CoachPersona::Classic {
        return state;
    }
    state ^= state >> 33;
    state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
    state ^= state >> 33;
    state = state.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    state ^ (state >> 33)
}

// ---------------------------------------------------------------------------------------------
// Pools. Every pool has at least six phrasings.
// ---------------------------------------------------------------------------------------------

pub(crate) const WHY_BEST: &[&str] = &[
    "the engine rates this among the best moves here.",
    "the {piece} on {sq} matches the engine's best evaluation.",
    "moving the {piece} to {sq} scores as well as the engine's top choice.",
    "this is a top engine choice for the position.",
    "the move to {sq} gets the engine's top evaluation.",
    "the engine finds no stronger move to play here.",
    "the engine's line starts {pv}.",
    "one top-rated continuation is {pv}.",
    "the {piece} does well on {sq}, and the engine has nothing better.",
    "the engine agrees with the {piece} on {sq}.",
    "nothing the engine tried scores above the {piece} on {sq}.",
    "the {piece} from {sq2} to {sq} is a first-rate choice here.",
    "{sq} is a top square for the {piece} in the engine's view.",
];

pub(crate) const WHY_BEST_CHECK: &[&str] = &[
    "the {piece} on {sq} answers the check.",
    "moving the {piece} to {sq} is a top engine reply to the check.",
    "the engine ranks this among the best ways to get out of check.",
    "this answers the check with the {piece} on {sq}.",
    "the move to {sq} gets out of check.",
    "the check is answered by moving the {piece} to {sq}.",
];

pub(crate) const WHY_EXCELLENT: &[&str] = &[
    "the engine rates this close to its first choice.",
    "the {piece} on {sq} comes close to the engine's top evaluation.",
    "this scores nearly as well as the engine's best move.",
    "moving the {piece} to {sq} is close to the best the engine found.",
    "the move to {sq} costs very little in the engine's evaluation.",
    "the evaluation is close to what the engine's first choice would achieve.",
];

pub(crate) const WHY_GOOD: &[&str] = &[
    "the engine rates this as a reasonable move.",
    "the move to {sq} gives up a little compared with the engine's best line.",
    "this falls a little short of the engine's top evaluation.",
    "the engine sees a small improvement over moving the {piece} to {sq}.",
    "the move is within the engine's good range for this position.",
    "the engine scores this slightly below its preferred move.",
];

pub(crate) const WHY_CASTLED: &[&str] = &[
    "{m} {m:castle|castles}, and the king is safer for it.",
    "castling takes the king out of the centre before the position opens.",
    "the king tucks away and the rook joins the game.",
    "castling is the right order here: the king is safe and the rook is active.",
    "{m} {m:take|takes} the king out of the middle, which is what the position asks for.",
    "the castle connects the rooks and keeps the king out of trouble.",
];

pub(crate) const WHY_MATE_THREAT: &[&str] = &[
    "the {piece} on {sq} threatens checkmate on {sq2}.",
    "the threat is mate on {sq2} with the {piece} on {sq}.",
    "{o} must account for mate on {sq2} from the {piece} on {sq}.",
    "if the threat is ignored, the {piece} on {sq} can mate on {sq2}.",
    "the {piece} on {sq} has a mating move to {sq2} if given the chance.",
    "mate on {sq2} is the threat from the {piece} on {sq}.",
];

pub(crate) const WHY_MATE: &[&str] = &[
    "this is mate, and the game is over.",
    "checkmate: the king has nowhere to go.",
    "the {piece} on {sq} delivers mate.",
    "mate, and a clean finish.",
    "the king cannot escape, so this is mate.",
    "this finishes the game with mate.",
];

/// The lead before a mate's explanation (`crate::mate`), so it does not claim the reason itself.
pub(crate) const WHY_MATE_EXPLAINED: &[&str] = &[
    "the {piece} on {sq} delivers mate.",
    "checkmate.",
    "this is mate, and the game is over.",
    "mate, and a clean finish.",
    "this finishes the game with mate.",
    "the {piece} on {sq} gives check, and it is mate.",
];

/// The lead before a mate's explanation when no single moved piece gives the check (castling,
/// promotion, discovered or double check): it names no piece.
pub(crate) const WHY_MATE_EXPLAINED_PLAIN: &[&str] = &[
    "checkmate.",
    "this is mate, and the game is over.",
    "mate, and a clean finish.",
    "this finishes the game with mate.",
    "this is checkmate.",
    "mate, and the game ends here.",
];

pub(crate) const WHY_BOOK: &[&str] = &[
    "this is {opening}, straight from the book.",
    "still theory: {opening}.",
    "this move is part of {opening}.",
    "a book move; the line is {opening}.",
    "{opening} covers this, and nothing new has been played yet.",
    "{m} {m:stay|stays} inside {opening} here.",
    "this move appears in the opening book.",
];

pub(crate) const WHY_FORCED: &[&str] = &[
    "this was the only legal move.",
    "no choice here: it was the only move.",
    "the position left exactly one move, so this was it.",
    "forced, because nothing else was legal.",
    "only one move existed, and this is it.",
    "the rules left {m} no alternative.",
];

pub(crate) const WHY_GREAT: &[&str] = &[
    "the engine rates this move well above the alternatives.",
    "the move to {sq} stands out in the engine's evaluation.",
    "the {piece} on {sq} scores better than the alternatives.",
    "the engine sees an important difference between this move and its next choice.",
    "moving the {piece} to {sq} makes a meaningful difference to the evaluation.",
    "this move gives the engine a better position than the alternatives.",
];

pub(crate) const WHY_BRILLIANT: &[&str] = &[
    "the engine backs the offer. One continuation is {pv}.",
    "the sacrifice holds up in the line {pv}.",
    "the offer works even after the reply in {pv}.",
    "the engine follows the sacrifice with {pv}.",
    "the compensation shows up in the continuation {pv}.",
    "the engine gives {pv} after the sacrifice.",
];

pub(crate) const WHY_BRILLIANT_PLAIN: &[&str] = &[
    "the engine supports this material sacrifice.",
    "the position justifies the material investment.",
    "the engine finds enough compensation for the material.",
    "the offer holds up in the analysis.",
    "the sacrifice keeps the position playable.",
    "giving up material here works according to the analysis.",
];

/// The opportunity can span an exchange, so do not blame the immediately preceding move.
pub(crate) const WHY_MISS: &[&str] = &[
    "this gives back part of the advantage {o} gave away.",
    "this lets {op} mistake go unpunished.",
    "there was a chance to take advantage of {op} slip here.",
    "this misses a chance to punish {op} mistake.",
    "this lets {o} recover after a mistake.",
    "{op} slip left a chance here, but this move lets it pass.",
];

/// A missed mate in one: {san} mated at once.
pub(crate) const WHY_MISS_MATE_IN_ONE: &[&str] = &[
    "{san} was mate on the spot, and this misses it.",
    "{san} finished the game, and this lets the win slip.",
    "{m} had {san} and mate, and this takes the pressure off.",
    "{san} won on the spot, and now the king gets away.",
    "mate was one move away with {san}, and this misses it.",
    "the game could have ended right here with {san}.",
];

/// A forced mate was available and let go, with no recorded engine move to name.
pub(crate) const WHY_MISS_MATE_PLAIN: &[&str] = &[
    "a forced mate was on the board, and this lets it go.",
    "there was a forced mate here, and this misses it.",
    "the position held a forced mate, and this move lets the king escape.",
    "{m} had a forced mate, and this takes the pressure off.",
    "a mating line was available, and this misses it.",
    "the king could have been mated by force, and this lets it slip.",
];

/// A missed longer mate: {san} started a forced mate in {n} (always more than one move).
pub(crate) const WHY_MISS_MATE: &[&str] = &[
    "{san} started a forced mate in {n}, and this lets it go.",
    "the mate was there: {san} forced it in {n} moves, and now it is gone.",
    "{m} had a forced mate in {n} beginning with {san}, and this misses it.",
    "the forced mate was {san}, mate in {n}, and it is no longer on the board.",
    "{san} led to mate in {n}, and this lets the king escape.",
    "a mate in {n} was on the board, starting with {san}, and this lets it slip.",
];

pub(crate) const WHY_MATERIAL: &[&str] = &["this loses the {piece} on {sq} to {san2}."];

pub(crate) const WHY_HUNG: &[&str] = &[
    "the {piece} on {sq} is vulnerable to a profitable capture.",
    "taking the {piece} on {sq} gains material.",
    "this leaves the {piece} on {sq} hanging.",
    "the {piece} on {sq} is exposed to a material gain.",
    "the {piece} on {sq} can be taken at a profit.",
    "taking on {sq} wins material at the expense of the {piece}.",
];

pub(crate) const WHY_TACTIC: &[&str] = &[
    "this walks into a one-move tactic: {san2} wins material.",
    "{op} reply {san2} now works.",
    "{m} {m:allow|allows} {san2}, which wins material by force.",
    "there is a tactic here, and {o} {o:get|gets} to play it: {san2}.",
    "{o} can answer with {san2} and come out ahead in the exchange.",
    "after this move, {san2} is a material-winning reply.",
];

pub(crate) const WHY_MATE_ALLOWED: &[&str] = &[
    "this opens the king up, and the mate cannot be stopped.",
    "the mating net closes after this move.",
    "the attack on the king is decisive from here.",
    "there is no defence against the mate that follows.",
    "{mp} king runs out of squares.",
    "the king was safe before this move, and now the mate is forced.",
];

/// The move allows mate in one, and {san2} is that mate.
pub(crate) const WHY_MATE_IN_ONE_ALLOWED: &[&str] = &[
    "this allows {san2}, which is mate.",
    "after this, {san2} is mate.",
    "it walks into mate in one: {san2}.",
    "this leaves the king open to {san2}, which is mate.",
    "this overlooks {san2}, mate on the next move.",
    "{o} {o:answer|answers} with {san2}, and that is mate.",
];

pub(crate) const WHY_ENDGAME: &[&str] = &[
    "the engine prefers a different continuation in this ending.",
    "there was a stronger way to play the endgame.",
    "the move lowers the evaluation of this ending.",
    "the engine's best continuation gives better endgame prospects.",
    "the endgame evaluation drops after the move to {sq}.",
    "the engine would choose another move in this ending.",
];

pub(crate) const WHY_OTHER: &[&str] = &[
    "the engine rates this below the stronger continuations.",
    "the move to {sq} drops the evaluation.",
    "the engine preferred a different move from this position.",
    "the position after this move scores worse than the engine's alternative.",
    "there was a stronger continuation available.",
    "the engine's evaluation is lower after the move to {sq}.",
];

pub(crate) const WHY_INACCURACY: &[&str] = &[
    "the engine finds an improvement over the move to {sq}.",
    "the evaluation slips after the move to {sq}.",
    "the engine's preferred continuation scores better.",
    "the engine sees a more accurate move here.",
    "the move costs some ground in the evaluation.",
    "another move would have scored better in this position.",
];

pub(crate) const TIME_SCRAMBLE: &[&str] = &[
    "played with {n2} seconds left on the clock.",
    "the clock was down to {n2} seconds.",
    "{m} had {n2} seconds for this one.",
    "this came with {n2} seconds on the clock and no time to check.",
    "at {n2} seconds {mp} options were shrinking.",
    "time pressure, with {n2} seconds left.",
];

pub(crate) const TIME_FAST: &[&str] = &[
    "{m} played this in {n} seconds.",
    "a {n}-second decision in a position that asked for more.",
    "this took {n} seconds with the position still unresolved.",
    "{n} seconds is quick for this kind of position.",
    "the move came after {n} seconds.",
    "with {n} seconds spent, there was no time to look for the alternative.",
];

pub(crate) const TIME_SLOW: &[&str] = &[
    "{m} spent {n} seconds here, and this one was routine.",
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

/// The other side now mates on the next move; the why sentence did not say so. {san2} is the mate.
pub(crate) const STAKES_MATE_NEXT: &[&str] = &[
    "After this, {san2} is mate.",
    "It leaves {san2} as mate on the next move.",
    "{O} now {o:have|has} mate in one with {san2}.",
    "{O} can now mate in one move.",
    "Mate in one is now on the board for {o}.",
    "One move from {o} ends the game: {san2}.",
];

/// The why sentence already named the mate in one, and the mover was winning before the move.
pub(crate) const STAKES_MATE_NEXT_FROM_WINNING: &[&str] = &[
    "{M} {m:were|was} winning before this move, and it throws the whole game away.",
    "A won position turns into a lost one in a single move.",
    "Until this move the game was {m_yours} to win.",
    "This loses a game that was already won.",
    "{M} {m:were|was} winning a move ago; now the game is over.",
    "A winning position is thrown away on the spot.",
];

/// The why sentence already named the mate in one, and the mover was better before the move.
pub(crate) const STAKES_MATE_NEXT_FROM_AHEAD: &[&str] = &[
    "Until now {m} had the better game.",
    "Before this move the advantage was {m_yours}.",
    "A position where {m} {m:were|was} on top ends on the spot.",
    "{M} {m:were|was} the one pressing until this move.",
    "The game was going {mp} way until here.",
    "A move ago the advantage was {m_yours}.",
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

/// The other side now has a forced mate in {n} (more than one move).
pub(crate) const STAKES_MATE_AGAINST: &[&str] = &[
    "From here {o} {o:have|has} a forced mate in {n}.",
    "The engine now sees mate in {n} for {o}.",
    "It allows a forced mate in {n}.",
    "With best play {o} {o:mate|mates} in {n} moves from here.",
    "There is now a forced mate in {n} against {mp} king.",
    "{O} can force mate in {n} from this position.",
];

/// As above, from a position where the mover was better.
pub(crate) const STAKES_MATE_AGAINST_FROM_AHEAD: &[&str] = &[
    "{M} {m:were|was} better before this, and now {o} {o:have|has} a forced mate in {n}.",
    "A good position turns into a forced mate in {n} against {m}.",
    "The advantage was {m_yours} a move ago; now there is mate in {n} for {o}.",
    "From the better side of the board to a forced mate in {n} against {m}, in one move.",
    "Instead of pressing, {m} now {m:face|faces} a forced mate in {n}.",
    "It throws away a good position and allows mate in {n}.",
];

/// The mover was already being mated in {n}; now it is mate in {n2}, sooner.
pub(crate) const STAKES_MATE_SOONER: &[&str] = &[
    "The mate was coming anyway, but now it is mate in {n2} instead of {n}.",
    "{M} {m:were|was} already facing mate in {n}; this shortens it to mate in {n2}.",
    "The position was already lost to a mate in {n}, and this speeds it up to mate in {n2}.",
    "It only changes how quickly it ends: mate in {n2} rather than {n}.",
    "The forced mate gets closer, from {n} moves away to mate in {n2}.",
    "Mate in {n} becomes mate in {n2}.",
];

/// The mover still has a forced mate, a longer one: mate in {n} before, mate in {n2} now.
pub(crate) const STAKES_MATE_SLOWER: &[&str] = &[
    "{M} still {m:have|has} a forced mate, just a longer one: mate in {n2} instead of mate in {n}.",
    "The win is still forced, only slower: mate in {n2} rather than mate in {n}.",
    "Nothing is spoiled for good, since mate in {n2} is still there.",
    "The mate is still on, it just takes {n2} moves now.",
    "It delays the finish: the forced mate goes from mate in {n} to mate in {n2}.",
    "{M} {m:keep|keeps} a forced mate, but the quicker one was mate in {n}.",
];

/// The mover had a forced mate, and after the move the position is still winning.
pub(crate) const STAKES_MATE_GONE_WINNING: &[&str] = &[
    "{M} {m:are|is} still winning, but now it has to be won the long way.",
    "The position is still winning, just without a forced finish.",
    "There is still a winning position to convert.",
    "The advantage is still large enough to win with.",
    "{M} {m:keep|keeps} a winning position, though the quick finish is gone.",
    "It is still winning, but {o} {o:get|gets} to play on.",
];

/// The mover had a forced mate, and after the move only an edge is left.
pub(crate) const STAKES_MATE_GONE_EDGE: &[&str] = &[
    "What is left is an edge, not a forced win.",
    "{M} {m:keep|keeps} the better position, but the win is no longer forced.",
    "The position is still better for {m}, though nothing like a mate.",
    "{M} {m:are|is} still better, but there is real work left.",
    "An edge remains, and {o} {o:are|is} back in the game.",
    "{O} {o:survive|survives} with a worse position, but {o:stay|stays} in the game.",
];

/// The mover had a forced mate, and after the move the advantage is gone altogether.
pub(crate) const STAKES_MATE_GONE_THROWN: &[&str] = &[
    "After this there is no win left in the position.",
    "Nothing of the winning position is left.",
    "{O} {o:escape|escapes}, and the advantage goes with it.",
    "From a forced mate to a position {m} could even lose.",
    "The game that was won is open again.",
    "The whole advantage disappears with this move.",
];

/// Winning before and after, with a notable drop.
pub(crate) const STAKES_STILL_WINNING: &[&str] = &[
    "{M} {m:are|is} still winning, just by less.",
    "It is still a winning position, so the damage is limited.",
    "The win is still there, but it takes more work now.",
    "{M} {m:stay|stays} clearly ahead, though the margin shrinks.",
    "The advantage survives, a little smaller than before.",
    "Not fatal: the position is still winning.",
];

/// Better before and after, with a notable drop.
pub(crate) const STAKES_SMALLER_EDGE: &[&str] = &[
    "{M} {m:keep|keeps} an edge, a smaller one.",
    "{M} {m:are|is} still better, but not by as much.",
    "The position stays in {mp} favour, just less so.",
    "Some of {mp} advantage goes, though not all of it.",
    "The edge shrinks, but it is still {m_yours}.",
    "{M} {m:remain|remains} the side with the better chances, by a smaller margin.",
];

/// Level before and after, with a notable drop.
pub(crate) const STAKES_STILL_LEVEL: &[&str] = &[
    "The game is still roughly level, so the cost is small.",
    "The balance holds, but {op} position gets a little easier.",
    "Nothing is decided: the position stays close to equal.",
    "It is still an even game, just a slightly less comfortable one.",
    "The position stays balanced, with {o} a touch more comfortable.",
    "Both sides still have chances after this.",
];

/// Worse before and after, with a notable drop.
pub(crate) const STAKES_DEEPER: &[&str] = &[
    "{M} {m:were|was} already worse, and the gap widens.",
    "The position was difficult before this, and now it is more so.",
    "It adds to a position that was already uncomfortable.",
    "{M} {m:were|was} already on the back foot, and this makes it harder.",
    "{Op} advantage grows.",
    "Defending gets harder from here.",
];

/// Winning before, better after.
pub(crate) const STAKES_WIN_SLIPS: &[&str] = &[
    "{M} {m:are|is} still better, but the win is no longer in hand.",
    "A winning position becomes merely a better one.",
    "The advantage stays with {m}, though it is no longer decisive.",
    "What was close to a win is now just an edge.",
    "{M} {m:remain|remains} on top, but {o} {o:are|is} back in the game.",
    "The win slips away; an advantage is what remains.",
];

/// Winning or better before, level after.
pub(crate) const STAKES_EDGE_GONE: &[&str] = &[
    "The advantage {m} had is gone, and the game is level again.",
    "It hands back {mp} advantage: the position is now about equal.",
    "{M} {m:were|was} the one pressing, and now the game is even.",
    "The game goes from favourable to level.",
    "All of {mp} advantage goes, and both sides have chances again.",
    "The edge disappears, and {o} {o:are|is} fully back in the game.",
];

/// Better before, worse or lost after (or winning before, worse after).
pub(crate) const STAKES_TURNED: &[&str] = &[
    "The game turns around: {m} {m:were|was} better, and now {o} {o:are|is}.",
    "It flips the evaluation, and {o} {o:are|is} now the one pressing.",
    "From the better side to the worse one in a single move.",
    "{Mp} advantage becomes {op} advantage.",
    "It hands {o} the upper hand.",
    "The position swings against {m}.",
];

/// Winning before, lost after.
pub(crate) const STAKES_WIN_TO_LOSS: &[&str] = &[
    "That turns a winning position into a losing one.",
    "{M} {m:were|was} winning before this move, and now the game is lost.",
    "It throws away a won game, and {o} {o:are|is} now winning.",
    "A winning position becomes a lost one in a single move.",
    "The whole game swings: from winning to losing.",
    "From a position {m} should win to one that is lost.",
];

/// Level before, worse after.
pub(crate) const STAKES_TIPS: &[&str] = &[
    "The balance tips against {m}.",
    "The game was level, and now {o} {o:are|is} better.",
    "It gives {o} the upper hand in an equal position.",
    "{O} {o:take|takes} over the initiative from a level position.",
    "From an even game, {m} {m:are|is} now the side under pressure.",
    "An equal position becomes an uncomfortable one.",
];

/// Level before, lost after.
pub(crate) const STAKES_LEVEL_TO_LOST: &[&str] = &[
    "A level game becomes a lost one.",
    "The game was even, and now {o} {o:are|is} winning.",
    "It turns a balanced position into a losing one.",
    "From an equal game to a lost one in a single move.",
    "The position was holding, and now it is close to lost.",
    "That decides an even game in {op} favour.",
];

/// Worse before, lost after.
pub(crate) const STAKES_WORSE_TO_LOST: &[&str] = &[
    "A difficult position becomes a lost one.",
    "{M} {m:were|was} worse, and now the position is close to lost.",
    "It turns a hard defence into a losing one.",
    "The position could still be defended before this; now it is very hard to save.",
    "From worse to lost: {o} {o:are|is} now winning.",
    "Whatever chances {m} had to hold the game go with this move.",
];

/// A Brilliant or Great move that sets up a forced mate in {n} (more than one move).
pub(crate) const STAKES_GOOD_MATE: &[&str] = &[
    "It sets up a forced mate in {n}.",
    "From here {m} {m:have|has} a forced mate in {n}.",
    "The engine sees mate in {n} after it.",
    "It leads by force to mate in {n}.",
    "Mate in {n} is now forced.",
    "{O} cannot stop mate in {n}.",
];

/// A Brilliant or Great move after which mate follows next move.
pub(crate) const STAKES_GOOD_MATE_NEXT: &[&str] = &[
    "Mate follows on the next move.",
    "Next move is mate.",
    "{O} {o:have|has} no way to stop mate next move.",
    "It leaves {o} one move from being mated.",
    "Mate in one is now on the board.",
    "Whatever the reply, mate comes next.",
];

/// A Brilliant or Great move that leaves the mover winning.
pub(crate) const STAKES_GOOD_WINNING: &[&str] = &[
    "The position after it is winning.",
    "It leaves {m} clearly winning.",
    "{M} {m:come|comes} out of it with a winning position.",
    "After this the game is {m_yours} to win.",
    "It keeps {m} on course for the win.",
    "The position that follows is winning for {m}.",
];

/// A Brilliant or Great move that keeps the mover better.
pub(crate) const STAKES_GOOD_EDGE: &[&str] = &[
    "It keeps {m} on the better side of the position.",
    "{M} {m:keep|keeps} the better position with it.",
    "The advantage stays with {m}.",
    "It keeps an edge that a weaker move would have handed back.",
    "After it, the better chances are still {m_yours}.",
    "It holds on to {mp} advantage.",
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
    "{M} {m:are|is} still worse, but this keeps the game alive.",
    "It keeps the fight going in a difficult position.",
    "The position is still hard, and this gives {m} the best chance.",
    "It does not fix everything, but it keeps {mp} chances alive.",
    "In a tough position, it is the move that keeps the game going.",
    "It makes {o} work for every step.",
];

/// Every stakes pool with its name, for the tests that check pool size and rendering.
#[cfg(test)]
pub(crate) const STAKES_POOLS: &[(&str, &[&str])] = &[
    ("mate next", STAKES_MATE_NEXT),
    ("mate next from winning", STAKES_MATE_NEXT_FROM_WINNING),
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

/// Every pool outside [`STAKES_POOLS`], for the tests.
#[cfg(test)]
pub(crate) const POOLS: &[&[&str]] = &[
    WHY_BEST,
    WHY_BEST_CHECK,
    WHY_EXCELLENT,
    WHY_GOOD,
    WHY_CASTLED,
    WHY_MATE_THREAT,
    WHY_MATE,
    WHY_MATE_EXPLAINED,
    WHY_MATE_EXPLAINED_PLAIN,
    WHY_BOOK,
    WHY_FORCED,
    WHY_GREAT,
    WHY_BRILLIANT,
    WHY_BRILLIANT_PLAIN,
    WHY_MISS,
    WHY_MISS_MATE_IN_ONE,
    WHY_MISS_MATE_PLAIN,
    WHY_MISS_MATE,
    WHY_MATERIAL,
    WHY_HUNG,
    WHY_TACTIC,
    WHY_MATE_ALLOWED,
    WHY_MATE_IN_ONE_ALLOWED,
    WHY_ENDGAME,
    WHY_OTHER,
    WHY_INACCURACY,
    TIME_SCRAMBLE,
    TIME_FAST,
    TIME_SLOW,
    SUMMARY,
];

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Verb forms that do not agree with their subject.
    pub(crate) const BAD_GRAMMAR: &[&str] = &[
        "you is",
        "you was",
        "you has",
        "you castles",
        "you takes",
        "you stays",
        "you gives",
        "you hands",
        "you offers",
        "you moves",
        "you allows",
        "you gets",
        "you answers",
        "you mates",
        "you faces",
        "you keeps",
        "you survives",
        "you escapes",
        "you remains",
        "you comes",
        "opponent are",
        "opponent were",
        "opponent have",
        "White are",
        "White were",
        "White have",
        "Morphy are",
        "Morphy were",
        "Morphy have",
        "the opponent",
        "  ",
    ];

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
            ("mate explained", WHY_MATE_EXPLAINED),
            ("mate explained plain", WHY_MATE_EXPLAINED_PLAIN),
            ("miss mate plain", WHY_MISS_MATE_PLAIN),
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
        let pairs = [
            ("you", Actor::you(), Actor::opponent(), false),
            ("opp", Actor::opponent(), Actor::you(), false),
            (
                "colors",
                Actor::color(openply_core::Color::White),
                Actor::color(openply_core::Color::Black),
                true,
            ),
            (
                "names",
                Actor::named("Morphy"),
                Actor::named("Allies"),
                true,
            ),
        ];
        let all_pools: &[(&str, &[&str])] = &[
            ("best", WHY_BEST),
            ("best check", WHY_BEST_CHECK),
            ("excellent", WHY_EXCELLENT),
            ("good", WHY_GOOD),
            ("castled", WHY_CASTLED),
            ("mate threat", WHY_MATE_THREAT),
            ("mate", WHY_MATE),
            ("mate explained", WHY_MATE_EXPLAINED),
            ("mate explained plain", WHY_MATE_EXPLAINED_PLAIN),
            ("miss mate plain", WHY_MISS_MATE_PLAIN),
            ("book", WHY_BOOK),
            ("forced", WHY_FORCED),
            ("great", WHY_GREAT),
            ("brilliant", WHY_BRILLIANT),
            ("brilliant plain", WHY_BRILLIANT_PLAIN),
            ("miss", WHY_MISS),
            ("miss mate", WHY_MISS_MATE),
            ("miss mate in one", WHY_MISS_MATE_IN_ONE),
            ("material", WHY_MATERIAL),
            ("mate in one allowed", WHY_MATE_IN_ONE_ALLOWED),
            ("hung", WHY_HUNG),
            ("tactic", WHY_TACTIC),
            ("mate allowed", WHY_MATE_ALLOWED),
            ("endgame", WHY_ENDGAME),
            ("other", WHY_OTHER),
            ("inaccuracy", WHY_INACCURACY),
            ("time scramble", TIME_SCRAMBLE),
            ("time fast", TIME_FAST),
            ("time slow", TIME_SLOW),
            ("summary", SUMMARY),
        ];

        for (label, mover, other, forbid_second_person) in pairs {
            let slots = Slots {
                piece: "knight",
                sq: "f6".to_string(),
                sq2: "d8".to_string(),
                san: Some(("Nf3".to_string(), "g1f3".to_string())),
                san2: Some(("Qxb2".to_string(), "d4b2".to_string())),
                eval: "+1.4".to_string(),
                n: 4,
                n2: 9,
                pv: "Qxf7+ Kh8".to_string(),
                opening: "Sicilian Defense".to_string(),
                count: "second".to_string(),
                phrase: "allowed a fork".to_string(),
                leader: "White was better for most of the game".to_string(),
                ending: "Black won".to_string(),
                mover,
                other,
            };
            for (name, pool) in all_pools.iter().chain(STAKES_POOLS.iter()) {
                for template in *pool {
                    let rendered = render(template, &slots).unwrap_or_else(|| {
                        panic!("{label}/{name} template does not render: {template}")
                    });
                    let plain = crate::testkit::plain(&rendered);
                    assert!(
                        !plain.contains('{') && !plain.contains('}'),
                        "{label}/{name} unrendered braces: {plain}"
                    );
                    let lower = plain.to_ascii_lowercase();
                    for bad in BAD_GRAMMAR {
                        assert!(
                            !lower.contains(bad),
                            "{label}/{name} grammar slip ({bad}): {plain}"
                        );
                    }
                    if forbid_second_person {
                        for word in ["you", "your", "yours", "opponent"] {
                            assert!(
                                !lower
                                    .split(|c: char| !c.is_ascii_alphabetic())
                                    .any(|w| w == word),
                                "{label}/{name} leaked {word}: {plain}"
                            );
                        }
                    }
                }
            }
        }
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

#[cfg(test)]
mod wording_tests {
    use super::wording;

    #[test]
    fn wordings_do_not_repeat_and_both_players_hear_all_of_them() {
        for len in 3..=9usize {
            let options: Vec<usize> = (0..len).collect();
            let said: Vec<usize> = (0..200)
                .map(|turn| wording(turn, "key", &options).unwrap())
                .collect();
            for (index, one) in said.iter().enumerate().skip(2) {
                assert_ne!(*one, said[index - 1], "{len}");
                assert_ne!(*one, said[index - 2], "{len}");
            }
            for side in 0..2 {
                let mut heard: Vec<usize> = said.iter().copied().skip(side).step_by(2).collect();
                heard.sort_unstable();
                heard.dedup();
                assert_eq!(heard, options, "{len}");
            }
        }
        assert_eq!(wording::<u8>(3, "key", &[]), None);
    }
}
