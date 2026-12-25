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
//! * Every pool holds at least ten phrasings. Which one is used comes from a stable hash of
//!   (game id, ply, pool), and a pool never repeats its previous choice on consecutive plies.
//! * A pool is the fallback for a move without a concrete reason, so its templates name the piece
//!   and the squares where they can. They claim nothing the slots and the class do not prove: read
//!   `why_pool` in `ply.rs` to see when each pool is used.
//! * Sentences about a fact on the board go through [`fact`] instead: a group of wordings with named
//!   parts, chosen by [`wording`], so the same fact on the same ply always reads the same.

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
        .get(((start + turn % len + drift % len) % len) as usize)
        .copied()
}

/// [`wording`] for options that are not [`Copy`], such as the details a sentence can end on.
pub(crate) fn pick_wording<T>(turn: u64, key: &str, mut options: Vec<T>) -> Option<T> {
    let order: Vec<usize> = (0..options.len()).collect();
    let index = wording(turn, key, &order)?;
    Some(options.swap_remove(index))
}

/// One named part of a fact: `("t", spans)` fills `{t}`.
pub(crate) type Part<'a> = (&'a str, Vec<Span>);

/// Puts a sentence about the board together: every `{name}` is one of `parts`, or else a token
/// [`render`] knows, so `{m}` and `{o:have|has}` work here too. A part wins over a slot of the same
/// name.
pub(crate) fn compose(template: &str, slots: &Slots, parts: &[Part<'_>]) -> Vec<Span> {
    let mut spans = Vec::new();
    let mut rest = template;
    while let Some((before, tail)) = rest.split_once('{') {
        if !before.is_empty() {
            push(
                &mut spans,
                Span::Text {
                    text: before.to_string(),
                },
            );
        }
        let (token, after) = tail.split_once('}').unwrap_or((tail, ""));
        let filled = match parts.iter().find(|(name, _)| *name == token) {
            Some((_, part)) => Some(part.clone()),
            None => render(&format!("{{{token}}}"), slots),
        };
        debug_assert!(filled.is_some(), "no {token} for: {template}");
        for span in filled.unwrap_or_default() {
            push(&mut spans, span);
        }
        rest = after;
    }
    if !rest.is_empty() {
        push(
            &mut spans,
            Span::Text {
                text: rest.to_string(),
            },
        );
    }
    spans
}

/// One wording of a fact, chosen by [`wording`] and put together by [`compose`].
pub(crate) fn fact(
    turn: u64,
    key: &str,
    pool: &[&str],
    slots: &Slots,
    parts: &[Part<'_>],
) -> Vec<Span> {
    wording(turn, key, pool)
        .map(|template| compose(template, slots, parts))
        .unwrap_or_default()
}

/// The position of a ply in the rotation [`wording`] walks through: each game starts elsewhere.
pub(crate) fn wording_turn(game_id: &str, ply: u16) -> u64 {
    mix(hash(game_id, 0, 0xb000_000b)) % 10_000 + u64::from(ply)
}

/// [`hash`] for choosing a template, mixed so it can be reduced to a small range. The low bits of
/// FNV follow the ply and the last characters of the game id too closely: small pools would alternate
/// between two sentences, and two games would open with the same ones. The personality goes in as
/// well, so two of them that share a pool do not pick the same line.
pub(crate) fn hash_for(persona: CoachPersona, seed: &str, ply: u16, salt: u64) -> u64 {
    mix(hash(persona.id(), 0, hash(seed, ply, salt)))
}

/// The MurmurHash3 finaliser: spreads a [`hash`] over all of its bits, so the remainder of a small
/// division is as good as any other part of it.
fn mix(mut state: u64) -> u64 {
    state ^= state >> 33;
    state = state.wrapping_mul(0xff51_afd7_ed55_8ccd);
    state ^= state >> 33;
    state = state.wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    state ^ (state >> 33)
}

// ---------------------------------------------------------------------------------------------
// Pools. Every pool has at least ten phrasings.
// ---------------------------------------------------------------------------------------------

pub(crate) const WHY_BEST: &[&str] = &[
    "the {piece} does well on {sq}, and no other move scores higher.",
    "moving the {piece} to {sq} is as good as anything on the board here.",
    "{sq} is the right square for the {piece} at this moment.",
    "from {sq2} to {sq}: the {piece} makes a first-rate move.",
    "the {piece} on {sq} keeps everything {m} had.",
    "nothing in the analysis beats the {piece} on {sq}.",
    "the {piece} goes to {sq}, one of the best moves in the position.",
    "{m} {m:find|finds} a top move with the {piece} to {sq}.",
    "the game can go on with {pv} from here.",
    "the line to expect is {pv}.",
    "a top choice: the {piece} leaves {sq2} for {sq}.",
    "the {piece} leaves {sq2}, and no better square turned up for it than {sq}.",
    "putting the {piece} on {sq} matches the best the engine found.",
];

pub(crate) const WHY_BEST_CHECK: &[&str] = &[
    "the {piece} on {sq} answers the check.",
    "moving the {piece} to {sq} is a top reply to the check.",
    "the check is answered by moving the {piece} to {sq}.",
    "this meets the check with the {piece} on {sq}, one of the best ways to do it.",
    "the move to {sq} gets out of check at no cost.",
    "of the ways out of check, the {piece} to {sq} is among the best.",
    "the {piece} goes from {sq2} to {sq}, and the check is dealt with.",
    "out of check and still on course, with the {piece} on {sq}.",
    "{m} {m:answer|answers} the check well with the {piece} to {sq}.",
    "the check called for a reply, and the {piece} on {sq} is a good one.",
];

pub(crate) const WHY_EXCELLENT: &[&str] = &[
    "the {piece} on {sq} comes very close to the best move.",
    "moving the {piece} to {sq} gives away next to nothing.",
    "the {piece} is well placed on {sq}, a hair behind the top choice.",
    "from {sq2} to {sq} is almost as good as it gets for the {piece} here.",
    "the move to {sq} costs very little.",
    "the {piece} goes to {sq}, and hardly any move does more.",
    "{sq} is a fine square for the {piece}, close to the very best.",
    "{m} {m:keep|keeps} nearly everything with the {piece} on {sq}.",
    "this scores nearly as well as the best move on the board.",
    "a strong move: the {piece} from {sq2} to {sq}, with little to improve.",
];

pub(crate) const WHY_GOOD: &[&str] = &[
    "the {piece} on {sq} is a reasonable choice, with a small improvement available.",
    "moving the {piece} to {sq} is playable and gives up only a little.",
    "the {piece} goes to {sq}, a sound move without being the most precise one.",
    "{sq} is a decent square for the {piece}, though not the most useful one here.",
    "from {sq2} to {sq} keeps the {piece} in play at a small cost.",
    "the move to {sq} falls a little short of the best line.",
    "{m} {m:play|plays} a solid move with the {piece} to {sq}.",
    "the {piece} can go to {sq}; one other move asks a bit more.",
    "a useful move, and the {piece} on {sq} leaves the position in good order.",
    "there is a slightly better move than the {piece} to {sq}, but the difference is small.",
];

pub(crate) const WHY_CASTLED: &[&str] = &[
    "{m} {m:castle|castles}, and the king is safer for it.",
    "castling takes the king out of the centre before the position opens.",
    "the king tucks away and the rook joins the game.",
    "castling is the right order here: the king is safe and the rook is active.",
    "{m} {m:take|takes} the king out of the middle, which is what the position asks for.",
    "the castle connects the rooks and keeps the king out of trouble.",
    "{m} {m:castle|castles}, so the king and a rook both move in one turn.",
    "the king steps away from the central files and the rook comes with it.",
    "castling moves two pieces at once: the king and a rook.",
    "the king is off its first square and the rook has left the corner.",
];

pub(crate) const WHY_MATE_THREAT: &[&str] = &[
    "the {piece} on {sq} threatens checkmate on {sq2}.",
    "the threat is mate on {sq2} with the {piece} on {sq}.",
    "{o} must account for mate on {sq2} from the {piece} on {sq}.",
    "if the threat is ignored, the {piece} on {sq} can mate on {sq2}.",
    "the {piece} on {sq} has a mating move to {sq2} if given the chance.",
    "mate on {sq2} is the threat from the {piece} on {sq}.",
    "watch {sq2}: the {piece} on {sq} is ready to mate there.",
    "the {piece} on {sq} has a clear aim, mate on {sq2}.",
    "from {sq} the {piece} eyes {sq2}, where it would be mate.",
    "next comes mate on {sq2}, unless {o} {o:stop|stops} the {piece} on {sq}.",
];

pub(crate) const WHY_MATE: &[&str] = &[
    "this is mate, and the game is over.",
    "checkmate: the king has nowhere to go.",
    "the {piece} on {sq} delivers mate.",
    "mate, and a clean finish.",
    "the king cannot escape, so this is mate.",
    "this finishes the game with mate.",
    "that is checkmate, and nothing can be done about it.",
    "the last move of the game is mate.",
    "there is no answer to the check: it is mate.",
    "{m} {m:end|ends} the game with mate on the board.",
];

/// The lead before a mate's explanation (`crate::mate`), so it does not claim the reason itself.
pub(crate) const WHY_MATE_EXPLAINED: &[&str] = &[
    "the {piece} on {sq} delivers mate.",
    "checkmate.",
    "this is mate, and the game is over.",
    "mate, and a clean finish.",
    "this finishes the game with mate.",
    "the {piece} on {sq} gives check, and it is mate.",
    "the {piece} on {sq} ends the game with mate.",
    "mate, with the {piece} on {sq} giving the check.",
    "the last word belongs to the {piece} on {sq}: checkmate.",
    "check from the {piece} on {sq}, and there is no answer.",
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
    "that is checkmate, and the game is decided.",
    "the final check, and it is mate.",
    "no answer is left: checkmate.",
    "{m} {m:end|ends} the game with this mate.",
];

pub(crate) const WHY_BOOK: &[&str] = &[
    "this is {opening}, straight from the book.",
    "still theory: {opening}.",
    "this move is part of {opening}.",
    "a book move; the line is {opening}.",
    "{opening} covers this, and nothing new has been played yet.",
    "{m} {m:stay|stays} inside {opening} here.",
    "this move appears in the opening book.",
    "the opening is {opening}, and this move belongs to it.",
    "known ground: {opening}.",
    "the moves so far make up {opening}.",
    "the {piece} to {sq} is theory in {opening}.",
    "with the {piece} on {sq}, the game follows {opening}.",
    "the {piece} to {sq} is still in the opening book.",
    "the book knows the {piece} on {sq} here.",
    "a book move with the {piece}, from {sq2} to {sq}.",
];

pub(crate) const WHY_FORCED: &[&str] = &[
    "this was the only legal move.",
    "no choice here: it was the only move.",
    "the position left exactly one move, so this was it.",
    "forced, because nothing else was legal.",
    "only one move existed, and this is it.",
    "the rules left {m} no alternative.",
    "the {piece} to {sq} was the one legal move.",
    "every other move was against the rules here.",
    "{m} had one legal move, and it was the {piece} to {sq}.",
    "there was nothing to choose between: one legal move.",
];

pub(crate) const WHY_GREAT: &[&str] = &[
    "the {piece} to {sq} stands well above every other move here.",
    "one move did the job, and it was the {piece} to {sq}.",
    "the other moves fall clearly short of the {piece} on {sq}.",
    "moving the {piece} from {sq2} to {sq} makes a real difference to the game.",
    "{m} {m:find|finds} the move that matters: the {piece} to {sq}.",
    "the {piece} belongs on {sq} here, and the alternatives give up much more.",
    "{sq} was the square to find for the {piece}.",
    "the gap to the next best move is wide, so the {piece} to {sq} counts for a lot.",
    "the position called for exactly this: the {piece} on {sq}.",
    "it takes a good eye to see that the {piece} has to go to {sq}.",
];

pub(crate) const WHY_BRILLIANT: &[&str] = &[
    "the sacrifice holds up in the line {pv}.",
    "the offer works even after the reply in {pv}.",
    "the compensation shows up in the continuation {pv}.",
    "material goes, and {pv} shows what comes back for it.",
    "the {piece} on {sq} is part of an offer, and the point is {pv}.",
    "{m} {m:give|gives} up material for the line {pv}.",
    "to see why the sacrifice works, follow {pv}.",
    "the idea behind the offer runs {pv}.",
    "the {piece} goes to {sq} with a sacrifice in mind: {pv}.",
    "taking the material does not solve the problem, as {pv} shows.",
];

pub(crate) const WHY_BRILLIANT_PLAIN: &[&str] = &[
    "the position justifies giving up the material.",
    "the sacrifice holds up in the analysis.",
    "{m} {m:give|gives} up material and {m:get|gets} enough for it.",
    "the {piece} goes to {sq} as part of a sound sacrifice.",
    "giving up material works here, and the {piece} on {sq} is the reason to look twice.",
    "the offer is sound: there is enough play for the material.",
    "material is not everything, and the {piece} on {sq} proves it.",
    "a sacrifice that stands up to checking, with the {piece} on {sq}.",
    "the material is worth less here than what {m} {m:get|gets} in return.",
    "it costs material, and the analysis says it is worth it.",
];

/// The opportunity can span an exchange, so do not blame the immediately preceding move.
pub(crate) const WHY_MISS: &[&str] = &[
    "this gives back part of the advantage {o} gave away.",
    "this lets {op} mistake go unpunished.",
    "there was a chance to take advantage of {op} slip here.",
    "this misses a chance to punish {op} mistake.",
    "this lets {o} recover after a mistake.",
    "{op} slip left a chance here, but this move lets it pass.",
    "{o} had slipped, and the {piece} to {sq} does not make use of it.",
    "{op} mistake allowed more than the {piece} to {sq}.",
    "the chance was there after {op} mistake, and the {piece} to {sq} passes it by.",
    "{m} {m:let|lets} {op} mistake pass.",
    "the moment to hit back was now, and the move to {sq} waits.",
];

/// A missed mate in one: {san} mated at once.
pub(crate) const WHY_MISS_MATE_IN_ONE: &[&str] = &[
    "{san} was mate on the spot, and this misses it.",
    "{san} finished the game, and this lets the win slip.",
    "{m} had {san} and mate, and this takes the pressure off.",
    "{san} won on the spot, and now the king gets away.",
    "mate was one move away with {san}, and this misses it.",
    "the game could have ended right here with {san}.",
    "{san} was checkmate in one.",
    "the winning move was {san}, mate at once.",
    "{m} could have ended it with {san}, which is mate.",
    "one move, {san}, was checkmate here.",
];

/// A forced mate was available and let go, with no recorded engine move to name.
pub(crate) const WHY_MISS_MATE_PLAIN: &[&str] = &[
    "a forced mate was on the board, and this lets it go.",
    "there was a forced mate here, and this misses it.",
    "the position held a forced mate, and this move lets the king escape.",
    "{m} had a forced mate, and this takes the pressure off.",
    "a mating line was available, and this misses it.",
    "the king could have been mated by force, and this lets it slip.",
    "mate could be forced from here, and the move to {sq} does not do it.",
    "{m} could have forced mate, and the {piece} to {sq} lets the chance go.",
    "the way to mate was open before the {piece} went to {sq}.",
    "there was a mate to find here, and it goes unplayed.",
];

/// A missed longer mate: {san} started a forced mate in {n} (always more than one move).
pub(crate) const WHY_MISS_MATE: &[&str] = &[
    "{san} started a forced mate in {n}, and this lets it go.",
    "the mate was there: {san} forced it in {n} moves, and now it is gone.",
    "{m} had a forced mate in {n} beginning with {san}, and this misses it.",
    "the forced mate was {san}, mate in {n}, and it is no longer on the board.",
    "{san} led to mate in {n}, and this lets the king escape.",
    "a mate in {n} was on the board, starting with {san}, and this lets it slip.",
    "mate in {n} was there, and the first move was {san}.",
    "{san} was the start of a mate in {n}.",
    "the winning idea was {san}, with mate in {n} to follow.",
    "{m} could have forced mate in {n} with {san}.",
];

pub(crate) const WHY_MATERIAL: &[&str] = &[
    "this loses the {piece} on {sq} to {san2}.",
    "the {piece} on {sq} can be taken by {san2}.",
    "{san2} now takes the {piece} on {sq}.",
    "the {piece} is not safe on {sq}: {san2} wins it.",
    "{sq} is the wrong square for the {piece}, because of {san2}.",
    "moving the {piece} to {sq} runs into {san2}.",
    "after the {piece} goes to {sq}, {san2} simply takes it.",
    "{o} {o:win|wins} the {piece} on {sq} with {san2}.",
    "from {sq2} to {sq} the {piece} walks into {san2}.",
    "the {piece} on {sq} does not survive {san2}.",
];

/// A Miss that also lets the opponent win something: {san2} takes the {piece} on {sq}.
pub(crate) const WHY_MISSED_CAPTURE: &[&str] = &[
    "this allows {san2}, taking the {piece} on {sq}.",
    "the chance goes by, and {san2} takes the {piece} on {sq}.",
    "{o} can now play {san2}, and the {piece} on {sq} goes.",
    "it leaves the {piece} on {sq} to {san2}.",
    "{san2} wins the {piece} on {sq} after this.",
    "the {piece} on {sq} can be taken: {san2}.",
    "now {san2} is possible, which costs the {piece} on {sq}.",
    "{o} {o:get|gets} to play {san2} and take the {piece} on {sq}.",
    "the {piece} on {sq} needed attention, because {san2} takes it.",
    "after this, {san2} picks up the {piece} on {sq}.",
];

pub(crate) const WHY_HUNG: &[&str] = &[
    "the {piece} on {sq} is vulnerable to a profitable capture.",
    "taking the {piece} on {sq} gains material.",
    "this leaves the {piece} on {sq} hanging.",
    "the {piece} on {sq} is exposed to a material gain.",
    "the {piece} on {sq} can be taken at a profit.",
    "taking on {sq} wins material at the expense of the {piece}.",
    "the {piece} on {sq} is left where it can be won.",
    "after this the {piece} on {sq} is a target, and it can be won.",
    "{o} can win material by taking the {piece} on {sq}.",
    "the {piece} on {sq} is the problem: it can be captured at a profit.",
];

pub(crate) const WHY_TACTIC: &[&str] = &[
    "this walks into a one-move tactic: {san2} wins material.",
    "{op} reply {san2} now works.",
    "{m} {m:allow|allows} {san2}, which wins material by force.",
    "there is a tactic here, and {o} {o:get|gets} to play it: {san2}.",
    "{o} can answer with {san2} and come out ahead in the exchange.",
    "after this move, {san2} is a material-winning reply.",
    "{san2} is the reply that hurts, because it wins material.",
    "the move overlooks {san2}, which wins material.",
    "watch what {san2} does here: it wins material.",
    "{o} {o:have|has} {san2} now, and material goes with it.",
    "the answer to this is {san2}, and it costs {m} material.",
];

pub(crate) const WHY_MATE_ALLOWED: &[&str] = &[
    "from here the mate cannot be stopped.",
    "the mating net closes after this move.",
    "the attack on the king is decisive from here.",
    "there is no defence against the mate that follows.",
    "{mp} king runs out of squares.",
    "nothing {m} {m:do|does} now can stop the mate.",
    "the mate against {mp} king is now forced.",
    "{o} can now force mate.",
    "{mp} king cannot get away any more.",
    "after the {piece} goes to {sq}, mate can be forced.",
    "the {piece} to {sq} does not save the king: the mate is forced.",
];

/// The move allows mate in one, and {san2} is that mate.
pub(crate) const WHY_MATE_IN_ONE_ALLOWED: &[&str] = &[
    "this allows {san2}, which is mate.",
    "after this, {san2} is mate.",
    "it walks into mate in one: {san2}.",
    "this leaves the king open to {san2}, which is mate.",
    "this overlooks {san2}, mate on the next move.",
    "{o} {o:answer|answers} with {san2}, and that is mate.",
    "{san2} is mate next, and the {piece} to {sq} does not stop it.",
    "the move to {sq} allows mate at once with {san2}.",
    "{o} can end the game right away with {san2}, mate.",
    "there was one thing to stop, {san2}, and it is mate.",
];

pub(crate) const WHY_ENDGAME: &[&str] = &[
    "there was a stronger way to play this ending than the {piece} to {sq}.",
    "the {piece} on {sq} gets less out of this ending than it could.",
    "this ending needed another move than the {piece} to {sq}.",
    "moving the {piece} to {sq} makes the ending harder for {m}.",
    "the ending asked for something other than the {piece} to {sq}.",
    "with so few pieces left, the move to {sq} costs more than it seems.",
    "the {piece} leaves {sq2} for {sq}, and the ending gets worse for {m}.",
    "{m} had a better plan in this ending than the {piece} to {sq}.",
    "endings turn on single moves, and the {piece} to {sq} is not the one.",
    "this ending offered more than the move to {sq} takes from it.",
];

pub(crate) const WHY_OTHER: &[&str] = &[
    "the {piece} to {sq} leaves {m} with a worse position than necessary.",
    "the position asked for something other than the {piece} on {sq}.",
    "moving the {piece} from {sq2} to {sq} gives {o} the easier game.",
    "the {piece} does not do enough on {sq}.",
    "there was a clearly stronger move than the {piece} to {sq}.",
    "the move to {sq} costs a good part of what {m} had.",
    "the {piece} on {sq} is no help with what the position needed.",
    "the {piece} goes to {sq}, and {op} position improves.",
    "with the {piece} on {sq} the position gets harder to play for {m}.",
    "{o} {o:have|has} less to worry about with the {piece} on {sq}.",
];

pub(crate) const WHY_INACCURACY: &[&str] = &[
    "the {piece} to {sq} gives a little ground.",
    "there was a more useful move than the {piece} to {sq}.",
    "{sq} is not quite the best square for the {piece}.",
    "the {piece} leaves {sq2} for {sq}, and a bit of the position goes with it.",
    "the move to {sq} makes things slightly easier for {o}.",
    "{m} could get more than this from the position.",
    "the {piece} on {sq} does a little less than it could.",
    "a small slip: there was something better than the {piece} to {sq}.",
    "the {piece} to {sq} is close, but another move does more.",
    "{o} can be a little happier after the move to {sq}.",
];

pub(crate) const TIME_SCRAMBLE: &[&str] = &[
    "played with {n2} seconds left on the clock.",
    "the clock was down to {n2} seconds.",
    "{m} had {n2} seconds for this one.",
    "this came with {n2} seconds on the clock and no time to check.",
    "at {n2} seconds {mp} options were shrinking.",
    "time pressure, with {n2} seconds left.",
    "with {n2} seconds to go, every decision is hard.",
    "{n2} seconds were left when this was played.",
    "{mp} clock showed {n2} seconds.",
    "there were {n2} seconds left to find a move.",
];

pub(crate) const TIME_FAST: &[&str] = &[
    "{m} played this in {n} seconds.",
    "a {n}-second decision in a position that asked for more.",
    "this took {n} seconds with the position still unresolved.",
    "{n} seconds is quick for this kind of position.",
    "the move came after {n} seconds.",
    "with {n} seconds spent, there was no time to look for the alternative.",
    "{m} spent {n} seconds on it.",
    "{n} seconds went into this decision.",
    "a quick move, played in {n} seconds.",
    "the answer came in {n} seconds, and there was more to look at.",
];

pub(crate) const TIME_SLOW: &[&str] = &[
    "{m} spent {n} seconds here, and this one was routine.",
    "{n} seconds went on a move that did not need them.",
    "the position was simple, and it still took {n} seconds.",
    "{n} seconds for a move that was almost automatic.",
    "this is not the kind of position that needs {n} seconds.",
    "the clock lost {n} seconds here for very little.",
    "{n} seconds is a lot of time for this decision.",
    "it took {m} {n} seconds to settle on this.",
    "{m} {m:find|finds} the move after {n} seconds, a high price in a comfortable position.",
    "after {n} seconds the choice is right, but the clock pays for it.",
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
    "Next comes {san2}, mate.",
    "{M} {m:have|has} no more time: {san2} is mate.",
    "The king is one move from being mated.",
    "{O} {o:need|needs} just one move now, {san2}.",
];

/// The why sentence already named the mate in one, and the mover was winning before the move.
pub(crate) const STAKES_MATE_NEXT_FROM_WINNING: &[&str] = &[
    "{M} {m:were|was} winning before this move, and it throws the whole game away.",
    "A won position turns into a lost one in a single move.",
    "Until this move the game was {m_yours} to win.",
    "This loses a game that was already won.",
    "{M} {m:were|was} winning a move ago; now the game is over.",
    "A winning position is thrown away on the spot.",
    "The win was there until this move.",
    "It costs a game {m} {m:were|was} winning.",
    "{M} had a winning position, and it is gone at once.",
    "A lead that should have won the game ends here.",
];

/// The why sentence already named the mate in one, and the mover was better before the move.
pub(crate) const STAKES_MATE_NEXT_FROM_AHEAD: &[&str] = &[
    "Until now {m} had the better game.",
    "Before this move the advantage was {m_yours}.",
    "A position where {m} {m:were|was} on top ends on the spot.",
    "{M} {m:were|was} the one pressing until this move.",
    "The game was going {mp} way until here.",
    "A move ago the advantage was {m_yours}.",
    "{M} had the better position up to this point.",
    "{O} {o:were|was} the one under pressure before this.",
    "A good position is over in one move.",
    "The better chances were {m_yours} until this.",
];

/// The why sentence already named the mate in one, and the game was level or worse but still open.
pub(crate) const STAKES_MATE_NEXT_FROM_OPEN: &[&str] = &[
    "Until this move there was still a game to play.",
    "The position was still holding before this.",
    "Before this, the game was still open.",
    "There was still plenty to play for a move ago.",
    "Nothing was decided before this move.",
    "A playable position ends on the spot.",
    "Up to here the result was still open.",
    "There were still chances for both sides a move ago.",
    "The game could still have gone either way before this.",
    "It ends a game that was still being played.",
];

/// The other side now has a forced mate in {n} (more than one move).
pub(crate) const STAKES_MATE_AGAINST: &[&str] = &[
    "From here {o} {o:have|has} a forced mate in {n}.",
    "The engine now sees mate in {n} for {o}.",
    "It allows a forced mate in {n}.",
    "With best play {o} {o:mate|mates} in {n} moves from here.",
    "There is now a forced mate in {n} against {mp} king.",
    "{O} can force mate in {n} from this position.",
    "{Mp} king can now be mated by force in {n}.",
    "The count is mate in {n} for {o}.",
    "Every defence runs into mate, in {n} at the latest.",
    "From this point {m} {m:are|is} facing mate in {n}.",
];

/// As above, from a position where the mover was better.
pub(crate) const STAKES_MATE_AGAINST_FROM_AHEAD: &[&str] = &[
    "{M} {m:were|was} better before this, and now {o} {o:have|has} a forced mate in {n}.",
    "A good position turns into a forced mate in {n} against {m}.",
    "The advantage was {m_yours} a move ago; now there is mate in {n} for {o}.",
    "From the better side of the board to a forced mate in {n} against {m}, in one move.",
    "Instead of pressing, {m} now {m:face|faces} a forced mate in {n}.",
    "It throws away a good position and allows mate in {n}.",
    "{M} had the better game, and now it is mate in {n} for {o}.",
    "The better side a move ago, and now facing mate in {n}.",
    "{Mp} advantage is worth nothing against a forced mate in {n}.",
    "One move turns {mp} advantage into mate in {n} for {o}.",
];

/// The mover was already being mated in {n}; now it is mate in {n2}, sooner.
pub(crate) const STAKES_MATE_SOONER: &[&str] = &[
    "The mate was coming anyway, but now it is mate in {n2} instead of {n}.",
    "{M} {m:were|was} already facing mate in {n}; this shortens it to mate in {n2}.",
    "The position was already lost to a mate in {n}, and this speeds it up to mate in {n2}.",
    "It only changes how quickly it ends: mate in {n2} rather than {n}.",
    "The forced mate gets closer, from {n} moves away to mate in {n2}.",
    "Mate in {n} becomes mate in {n2}.",
    "{M} could hold out for {n} moves before this, and now for {n2}.",
    "It was mate in {n}, and now it is mate in {n2}.",
    "The king falls sooner: mate in {n2}, not {n}.",
    "That brings the mate forward from {n} moves to {n2}.",
];

/// The mover still has a forced mate, a longer one: mate in {n} before, mate in {n2} now.
pub(crate) const STAKES_MATE_SLOWER: &[&str] = &[
    "{M} still {m:have|has} a forced mate, just a longer one: mate in {n2} instead of mate in {n}.",
    "The win is still forced, only slower: mate in {n2} rather than mate in {n}.",
    "Nothing is spoiled for good, since mate in {n2} is still there.",
    "The mate is still on, it just takes {n2} moves now.",
    "It delays the finish: the forced mate goes from mate in {n} to mate in {n2}.",
    "{M} {m:keep|keeps} a forced mate, but the quicker one was mate in {n}.",
    "Mate still follows by force, in {n2} instead of {n}.",
    "The shortest way was mate in {n}, and this one takes {n2}.",
    "{O} {o:get|gets} a few more moves: mate in {n2}, not mate in {n}.",
    "It is mate either way, now in {n2} rather than {n}.",
];

/// The mover had a forced mate, and after the move the position is still winning.
pub(crate) const STAKES_MATE_GONE_WINNING: &[&str] = &[
    "{M} {m:are|is} still winning, but now it has to be won the long way.",
    "The position is still winning, just without a forced finish.",
    "There is still a winning position to convert.",
    "The advantage is still large enough to win with.",
    "{M} {m:keep|keeps} a winning position, though the quick finish is gone.",
    "It is still winning, but {o} {o:get|gets} to play on.",
    "The mate is gone, and the winning position is not.",
    "{M} still {m:have|has} a win to play for, just not a forced mate.",
    "The game is still {m_yours} to win, with more work to do.",
    "{O} {o:get|gets} away from the mate, but not out of trouble.",
];

/// The mover had a forced mate, and after the move only an edge is left.
pub(crate) const STAKES_MATE_GONE_EDGE: &[&str] = &[
    "What is left is an edge, not a forced win.",
    "{M} {m:keep|keeps} the better position, but the win is no longer forced.",
    "The position is still better for {m}, though nothing like a mate.",
    "{M} {m:are|is} still better, but there is real work left.",
    "An edge remains, and {o} {o:are|is} back in the game.",
    "{O} {o:survive|survives} with a worse position, but {o:stay|stays} in the game.",
    "The forced win shrinks to an advantage.",
    "{M} {m:have|has} the better position left, and no mate to go with it.",
    "The mate is gone, and part of the advantage went with it.",
    "Better, but no longer decided: that is what is left for {m}.",
];

/// The mover had a forced mate, and after the move the advantage is gone altogether.
pub(crate) const STAKES_MATE_GONE_THROWN: &[&str] = &[
    "After this there is no win left in the position.",
    "Nothing of the winning position is left.",
    "{O} {o:escape|escapes}, and the advantage goes with it.",
    "From a forced mate to a position {m} could even lose.",
    "The game that was won is open again.",
    "The whole advantage disappears with this move.",
    "{M} had a forced win and {m:have|has} no advantage now.",
    "The mate is gone, and so is the lead.",
    "{O} {o:have|has} got away, and the advantage went with the mate.",
    "What was a forced win is no longer even an advantage.",
];

/// Winning before and after, with a notable drop.
pub(crate) const STAKES_STILL_WINNING: &[&str] = &[
    "{M} {m:are|is} still winning, just by less.",
    "It is still a winning position, so the damage is limited.",
    "The win is still there, but it takes more work now.",
    "{M} {m:stay|stays} clearly ahead, though the margin shrinks.",
    "The advantage survives, a little smaller than before.",
    "Not fatal: the position is still winning.",
    "{M} {m:have|has} enough left to win.",
    "The result is still on course for {m}.",
    "Part of the lead goes, and enough of it stays to win.",
    "{O} {o:get|gets} a little closer, but {m} {m:are|is} still winning.",
];

/// Better before and after, with a notable drop.
pub(crate) const STAKES_SMALLER_EDGE: &[&str] = &[
    "{M} {m:keep|keeps} an edge, a smaller one.",
    "{M} {m:are|is} still better, but not by as much.",
    "The position stays in {mp} favour, just less so.",
    "Some of {mp} advantage goes, though not all of it.",
    "The edge shrinks, but it is still {m_yours}.",
    "{M} {m:remain|remains} the side with the better chances, by a smaller margin.",
    "{O} {o:get|gets} a bit closer, though {m} {m:are|is} still better.",
    "{Mp} position is still the better one, by less.",
    "Part of the edge is handed back, and part of it stays.",
    "The better game is still {m_yours}, only less clearly.",
];

/// Level before and after, with a notable drop.
pub(crate) const STAKES_STILL_LEVEL: &[&str] = &[
    "The game is still roughly level, so the cost is small.",
    "The balance holds, but {op} position gets a little easier.",
    "Nothing is decided: the position stays close to equal.",
    "It is still an even game, just a slightly less comfortable one.",
    "The position stays balanced, with {o} a touch more comfortable.",
    "Both sides still have chances after this.",
    "Neither side is better after it, though {o} had to do less.",
    "It does not tip the balance.",
    "The game is as open as before, with a small plus point for {o}.",
    "An even position stays even, by a narrower margin.",
];

/// Worse before and after, with a notable drop.
pub(crate) const STAKES_DEEPER: &[&str] = &[
    "{M} {m:were|was} already worse, and the gap widens.",
    "The position was difficult before this, and now it is more so.",
    "It adds to a position that was already uncomfortable.",
    "{M} {m:were|was} already on the back foot, and this makes it harder.",
    "{Op} advantage grows.",
    "Defending gets harder from here.",
    "{O} {o:were|was} better before this, and {o:are|is} more so now.",
    "A difficult position gets more difficult.",
    "{M} {m:have|has} even less to hold on to now.",
    "The hole gets a little deeper for {m}.",
];

/// Winning before, better after.
pub(crate) const STAKES_WIN_SLIPS: &[&str] = &[
    "{M} {m:are|is} still better, but the win is no longer in hand.",
    "A winning position becomes merely a better one.",
    "The advantage stays with {m}, though it is no longer decisive.",
    "What was close to a win is now just an edge.",
    "{M} {m:remain|remains} on top, but {o} {o:are|is} back in the game.",
    "The win slips away; an advantage is what remains.",
    "{M} had a win and {m:have|has} an edge now.",
    "The winning margin is gone, and an advantage is left.",
    "{O} {o:have|has} hope again, though {m} {m:are|is} still better.",
    "It takes the win off the table for now, not the advantage.",
];

/// Winning or better before, level after.
pub(crate) const STAKES_EDGE_GONE: &[&str] = &[
    "The advantage {m} had is gone, and the game is level again.",
    "It hands back {mp} advantage: the position is now about equal.",
    "{M} {m:were|was} the one pressing, and now the game is even.",
    "The game goes from favourable to level.",
    "All of {mp} advantage goes, and both sides have chances again.",
    "The edge disappears, and {o} {o:are|is} fully back in the game.",
    "{M} {m:start|starts} again from an even position.",
    "{Op} problems are over, and the position is balanced.",
    "There is no advantage left for {m} after this.",
    "What {m} had gained is gone, and the chances are equal.",
];

/// Better before, worse or lost after (or winning before, worse after).
pub(crate) const STAKES_TURNED: &[&str] = &[
    "The game turns around: {m} {m:were|was} better, and now {o} {o:are|is}.",
    "It flips the evaluation, and {o} {o:are|is} now the one pressing.",
    "From the better side to the worse one in a single move.",
    "{Mp} advantage becomes {op} advantage.",
    "It hands {o} the upper hand.",
    "The position swings against {m}.",
    "{O} {o:take|takes} over the better side of the board.",
    "{M} {m:have|has} to defend now, after having the better game.",
    "The advantage changes hands.",
    "A better position a move ago, a worse one now.",
];

/// Winning before, lost after.
pub(crate) const STAKES_WIN_TO_LOSS: &[&str] = &[
    "That turns a winning position into a losing one.",
    "{M} {m:were|was} winning before this move, and now the game is lost.",
    "It throws away a won game, and {o} {o:are|is} now winning.",
    "A winning position becomes a lost one in a single move.",
    "The whole game swings: from winning to losing.",
    "From a position {m} should win to one that is lost.",
    "{O} {o:go|goes} from losing to winning.",
    "One move costs {m} the whole game.",
    "{M} had the win, and now {o} {o:have|has} it.",
    "The win passes from {m} to {o}.",
];

/// Level before, worse after.
pub(crate) const STAKES_TIPS: &[&str] = &[
    "The balance tips against {m}.",
    "The game was level, and now {o} {o:are|is} better.",
    "It gives {o} the upper hand in an equal position.",
    "{O} {o:take|takes} over the initiative from a level position.",
    "From an even game, {m} {m:are|is} now the side under pressure.",
    "An equal position becomes an uncomfortable one.",
    "The advantage goes to {o}.",
    "It was even, and now {m} {m:have|has} to defend.",
    "{O} {o:come|comes} out of it with the better game.",
    "The scales move towards {o}.",
];

/// Level before, lost after.
pub(crate) const STAKES_LEVEL_TO_LOST: &[&str] = &[
    "A level game becomes a lost one.",
    "The game was even, and now {o} {o:are|is} winning.",
    "It turns a balanced position into a losing one.",
    "From an equal game to a lost one in a single move.",
    "The position was holding, and now it is close to lost.",
    "That decides an even game in {op} favour.",
    "{M} {m:go|goes} from an even game to a losing one.",
    "A balanced game slips away in one move.",
    "{O} {o:get|gets} a winning position out of an even one.",
    "It was still even before this, and now the game is close to lost.",
];

/// Worse before, lost after.
pub(crate) const STAKES_WORSE_TO_LOST: &[&str] = &[
    "A difficult position becomes a lost one.",
    "{M} {m:were|was} worse, and now the position is close to lost.",
    "It turns a hard defence into a losing one.",
    "The position could still be defended before this; now it is very hard to save.",
    "From worse to lost: {o} {o:are|is} now winning.",
    "Whatever chances {m} had to hold the game go with this move.",
    "{O} had an advantage, and now it is a winning one.",
    "It takes away most of what {m} could still hope for.",
    "The defence was still holding, and this breaks it.",
    "{M} {m:were|was} under pressure, and now the position gives way.",
];

/// A Brilliant or Great move that sets up a forced mate in {n} (more than one move).
pub(crate) const STAKES_GOOD_MATE: &[&str] = &[
    "It sets up a forced mate in {n}.",
    "From here {m} {m:have|has} a forced mate in {n}.",
    "The engine sees mate in {n} after it.",
    "It leads by force to mate in {n}.",
    "Mate in {n} is now forced.",
    "{O} cannot stop mate in {n}.",
    "{O} {o:face|faces} a forced mate in {n} now.",
    "There is a forced mate behind it, in {n}.",
    "The way to mate is clear: {n} moves.",
    "Every reply runs into mate, in {n} at the latest.",
];

/// A Brilliant or Great move after which mate follows next move.
pub(crate) const STAKES_GOOD_MATE_NEXT: &[&str] = &[
    "Mate follows on the next move.",
    "Next move is mate.",
    "{O} {o:have|has} no way to stop mate next move.",
    "It leaves {o} one move from being mated.",
    "Mate in one is now on the board.",
    "Whatever the reply, mate comes next.",
    "{M} {m:mate|mates} on the next move.",
    "There is no defence left against mate next move.",
    "{Op} king is one move from the end.",
    "One more move and it is mate.",
];

/// A Brilliant or Great move that leaves the mover winning.
pub(crate) const STAKES_GOOD_WINNING: &[&str] = &[
    "The position after it is winning.",
    "It leaves {m} clearly winning.",
    "{M} {m:come|comes} out of it with a winning position.",
    "After this the game is {m_yours} to win.",
    "It keeps {m} on course for the win.",
    "The position that follows is winning for {m}.",
    "{M} {m:are|is} winning after this.",
    "It puts the win within reach.",
    "The road from here leads to a win for {m}.",
    "What {m} {m:get|gets} is a winning position.",
];

/// A Brilliant or Great move that keeps the mover better.
pub(crate) const STAKES_GOOD_EDGE: &[&str] = &[
    "It keeps {m} on the better side of the position.",
    "{M} {m:keep|keeps} the better position with it.",
    "The advantage stays with {m}.",
    "It keeps an edge that a weaker move would have handed back.",
    "After it, the better chances are still {m_yours}.",
    "It holds on to {mp} advantage.",
    "{M} {m:are|is} still the better side because of it.",
    "{O} still {o:have|has} the harder position after it.",
    "The better game stays with {m}.",
    "It protects the advantage {m} had built up.",
];

/// A Brilliant or Great move that keeps the game level.
pub(crate) const STAKES_GOOD_HOLDS: &[&str] = &[
    "It keeps the game level.",
    "Thanks to it, the balance holds.",
    "It keeps the position equal when it could easily have tipped.",
    "After it, both sides still have chances.",
    "The game stays even because of it.",
    "It holds the balance.",
    "{M} {m:stay|stays} level with it.",
    "The position is balanced, and this is what balances it.",
    "Neither side is better after it.",
    "An even game stays an even game.",
];

/// A Brilliant or Great move in a worse position: praise for staying in the game.
pub(crate) const STAKES_GOOD_HANGS_ON: &[&str] = &[
    "{M} {m:are|is} still worse, but this keeps the game alive.",
    "It keeps the fight going in a difficult position.",
    "The position is still hard, and this gives {m} the best chance.",
    "It does not fix everything, but it keeps {mp} chances alive.",
    "In a tough position, it is the move that keeps the game going.",
    "It makes {o} work for every step.",
    "{M} {m:stay|stays} in the game with it.",
    "There is still something to play for because of it.",
    "{O} still {o:have|has} work to do.",
    "The position is worse, but it is not over.",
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
    "{leader}, but {san} on move {n} was the moment that mattered, and {ending}.",
    "{leader}. The game turned with {san} on move {n}, and {ending}.",
    "{leader}. Then came {san} on move {n}, which turned the game, and {ending}.",
    "{leader}, and {ending}. The turning point was {san} on move {n}.",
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
    WHY_MISSED_CAPTURE,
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
    fn every_pool_has_at_least_ten_phrasings() {
        let stakes = STAKES_POOLS.iter().map(|(_, pool)| *pool);
        for pool in POOLS.iter().copied().chain(stakes) {
            assert!(pool.len() >= 10, "only {}: {pool:?}", pool.len());
            let distinct: std::collections::HashSet<_> = pool.iter().collect();
            assert_eq!(distinct.len(), pool.len(), "a phrasing twice: {pool:?}");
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
            ("missed capture", WHY_MISSED_CAPTURE),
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
        // Any turn is allowed, including one next to the end of the range.
        assert!(wording(u64::MAX, "key", &[1, 2, 3, 4]).is_some());
    }

    #[test]
    fn games_with_similar_ids_start_at_different_wordings() {
        for len in 4..=12usize {
            let options: Vec<usize> = (0..len).collect();
            let first: std::collections::HashSet<usize> = (0..60)
                .map(|id| super::wording_turn(&format!("chesscom:14000{id:04}"), 1))
                .map(|turn| wording(turn, "key", &options).unwrap())
                .collect();
            assert!(first.len() + 1 >= len, "{len}: only {first:?}");
        }
    }
}
