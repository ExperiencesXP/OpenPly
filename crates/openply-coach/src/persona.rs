//! Who is speaking: the coach personalities, how much they say, and the wording each one owns.
//!
//! A personality changes three things: which board facts it brings up first (`explain::facts`),
//! which phrase pools it draws from (this file), and whether it talks in numbers. It never changes
//! what is true. Every claim still comes from the stored analysis, so a personality without its own
//! pool for a situation simply uses the shared one in [`crate::copy`].
//!
//! # Conventions
//!
//! * The rules at the top of `copy.rs` apply here too, with one exception: the Tactician may use a
//!   single exclamation mark at the end of a sentence.
//! * Nobody insults the player. Wording is about the move and the position.
//! * A pool here holds at least four phrasings, because it is only heard by readers who chose that
//!   personality, and the concrete board facts already vary the note around it.

use serde::{Deserialize, Serialize};

use crate::actor::CoachAddressing;

/// The coach's personality (`coach.persona`). [`CoachPersona::id`] is the stored and wire value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoachPersona {
    /// Measured and factual: what the engine says and what the move did.
    #[default]
    Classic,
    /// Patient: turns each error into a question to ask next time.
    Mentor,
    /// Excitable: checks, captures and threats first.
    Tactician,
    /// Calm: pawns, piece activity, kings and plans; few numbers.
    Strategist,
    /// Practical: the score, the clock and the result.
    Competitor,
}

impl CoachPersona {
    /// Every personality, in the order Settings lists them.
    pub const ALL: [CoachPersona; 5] = [
        CoachPersona::Classic,
        CoachPersona::Mentor,
        CoachPersona::Tactician,
        CoachPersona::Strategist,
        CoachPersona::Competitor,
    ];

    /// The stored and wire value, e.g. `"mentor"`.
    pub const fn id(self) -> &'static str {
        match self {
            CoachPersona::Classic => "classic",
            CoachPersona::Mentor => "mentor",
            CoachPersona::Tactician => "tactician",
            CoachPersona::Strategist => "strategist",
            CoachPersona::Competitor => "competitor",
        }
    }

    /// English display name. The UI has its own translations under `coachVoice.*`.
    pub const fn name(self) -> &'static str {
        match self {
            CoachPersona::Classic => "Classic",
            CoachPersona::Mentor => "Mentor",
            CoachPersona::Tactician => "Tactician",
            CoachPersona::Strategist => "Strategist",
            CoachPersona::Competitor => "Competitor",
        }
    }

    /// One English sentence on what this coach notices and how it speaks.
    pub const fn description(self) -> &'static str {
        match self {
            CoachPersona::Classic => {
                "Measured and factual. Says what the move did and what the engine preferred."
            }
            CoachPersona::Mentor => {
                "Patient and encouraging. Turns each error into a question to ask next time."
            }
            CoachPersona::Tactician => {
                "Lively and direct. Looks at checks, captures and threats first."
            }
            CoachPersona::Strategist => {
                "Calm and positional. Talks about pawns, piece activity and plans, with few numbers."
            }
            CoachPersona::Competitor => {
                "Practical and dry. Watches the score, the clock and the result."
            }
        }
    }

    /// Whether the note quotes the engine's score at normal length.
    pub(crate) fn quotes_scores(self) -> bool {
        !matches!(self, CoachPersona::Mentor | CoachPersona::Strategist)
    }

    /// How much sooner this coach brings up an idea, added to the idea's own rank.
    pub(crate) fn taste(self, concept: &str) -> u8 {
        let liked: &[&str] = match self {
            CoachPersona::Classic => &[],
            CoachPersona::Mentor => &[
                "castle",
                "development",
                "escape",
                "saved target",
                "evasion",
                "protects",
                "first defender",
                "luft",
                "castling path",
                "reinforces",
                "unpin",
                "connected rooks",
            ],
            CoachPersona::Tactician => &[
                "check",
                "attack",
                "discovery",
                "overload",
                "pin_absolute",
                "pin_relative",
                "king pressure",
                "battery",
                "rook lift",
                "king cover",
                "pawn storm",
                "pawn target",
            ],
            CoachPersona::Strategist => &[
                "structure",
                "centre",
                "development",
                "fianchetto",
                "castle",
                "outpost",
                "pawn break",
                "rook file",
                "key square",
                "bishop pair",
                "opposite bishops",
                "named ending",
                "open diagonal",
                "connected rooks",
                "centralised",
                "knight route",
                "blockade",
                "denied square",
                "space",
                "pawn support",
                "king activity",
                "king escort",
            ],
            CoachPersona::Competitor => &[
                "capture",
                "promotion",
                "escape",
                "trade ahead",
                "queens off",
                "named ending",
                "pawn target",
            ],
        };
        if liked.contains(&concept) { 40 } else { 0 }
    }

    /// The verdicts that can follow the better move: "Nf3 was better."
    pub(crate) fn better_verdicts(self) -> &'static [&'static str] {
        match self {
            CoachPersona::Classic => &[" was better."],
            CoachPersona::Mentor => &[
                " was the move to find.",
                " was worth looking for.",
                " would have helped more.",
            ],
            CoachPersona::Tactician => &[" was stronger!", " was the shot!", " hits harder!"],
            CoachPersona::Strategist => &[
                " suited the position better.",
                " was the more harmonious move.",
                " would have kept the position healthier.",
            ],
            CoachPersona::Competitor => {
                &[" was the better bet.", " paid more.", " was worth more."]
            }
        }
    }
}

/// How much the coach says (`coach.detail`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoachDetail {
    /// The reason and the better move.
    Brief,
    #[default]
    Normal,
    /// Extra board facts in every note, and a longer game summary.
    Detailed,
}

/// Everything about how the coach speaks. `CoachVoice::default()` is the Classic coach at normal
/// length, addressing the archive owner as "you".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CoachVoice {
    pub addressing: CoachAddressing,
    pub persona: CoachPersona,
    pub detail: CoachDetail,
}

impl From<CoachAddressing> for CoachVoice {
    fn from(addressing: CoachAddressing) -> Self {
        CoachVoice {
            addressing,
            ..CoachVoice::default()
        }
    }
}

type Pool = &'static [&'static str];

/// This personality's own phrasings for the pool `key`, or `None` to use the shared pool. A
/// template may only use slots the shared pool for the same key can rely on, or be one of several
/// so that filtering never leaves the pool empty.
pub(crate) fn pool(persona: CoachPersona, key: &str) -> Option<Pool> {
    match persona {
        CoachPersona::Classic => None,
        CoachPersona::Mentor => mentor(key),
        CoachPersona::Tactician => tactician(key),
        CoachPersona::Strategist => strategist(key),
        CoachPersona::Competitor => competitor(key),
    }
}

/// Every key a personality can override, for the tests.
#[cfg(test)]
pub(crate) const KEYS: &[&str] = &[
    "open_error",
    "open_error_quiet",
    "open_praise",
    "lens",
    "why_best",
    "why_best_check",
    "why_excellent",
    "why_good",
    "why_castled",
    "why_forced",
    "why_great",
    "why_brilliant",
    "why_brilliant_plain",
    "why_miss",
    "why_hung",
    "why_material",
    "why_tactic",
    "why_mate_in_one",
    "why_mate_allowed",
    "why_endgame",
    "why_other",
    "why_inaccuracy",
    "stakes_still_winning",
    "stakes_smaller_edge",
    "stakes_still_level",
    "stakes_deeper",
    "stakes_win_slips",
    "stakes_edge_gone",
    "stakes_turned",
    "stakes_win_to_loss",
    "stakes_tips",
    "stakes_level_to_lost",
    "stakes_worse_to_lost",
    "stakes_good_winning",
    "stakes_good_edge",
    "stakes_good_holds",
    "stakes_good_hangs_on",
    "time_scramble",
    "time_fast",
    "time_slow",
    "summary",
];

fn mentor(key: &str) -> Option<Pool> {
    Some(match key {
        "open_error" => &[
            "This one is worth slowing down for.",
            "Take a moment with this position.",
            "There is something to learn here.",
            "This is a good position to come back to.",
            "It pays to look at this one twice.",
            "Here is a position with a lesson in it.",
            "Pause here before reading on.",
            "No rush with this one.",
            "This is where practice pays off.",
        ],
        "open_praise" => &[
            "Well played.",
            "This is a move to remember.",
            "Good work here.",
            "A move like this deserves a second look.",
        ],
        "lens" => &[
            "Keep in mind: ",
            "Worth noticing: ",
            "One thing to see: ",
            "A detail to remember: ",
            "Take this along: ",
            "Also useful to know: ",
        ],
        "why_best" => &[
            "a good decision, and the engine agrees.",
            "this is the move to trust here: nothing scores better.",
            "nothing to add. The engine would play the same way.",
            "the {piece} belongs on {sq}, and the engine confirms it.",
            "this is what careful play looks like: the engine finds nothing stronger.",
            "the {piece} goes to {sq}, and that is a decision to be happy with.",
            "putting the {piece} on {sq} is as good as it gets here.",
            "{sq} is a good home for the {piece}, and the engine sees it the same way.",
            "trust the {piece} on {sq}: nothing scores better.",
        ],
        "why_best_check" => &[
            "calm under check: the {piece} on {sq} is a top answer.",
            "a check can be unsettling, and this answers it well.",
            "the check is dealt with, and the engine agrees with the choice.",
            "first the king, then everything else. This answers the check well.",
        ],
        "why_excellent" => &[
            "a sound choice, very close to the engine's own.",
            "this does the job nicely, with almost nothing given away.",
            "a move to be content with; the engine sees hardly any difference.",
            "the {piece} is well placed on {sq}, close to the best there is.",
        ],
        "why_good" => &[
            "a sensible move that keeps things in order.",
            "a reasonable choice, and an easy one to understand.",
            "this is fine. The engine has a small preference elsewhere.",
            "solid enough, with a small refinement available.",
        ],
        "why_castled" => &[
            "the king is safer and a rook joins in, two good things in one move.",
            "castling is a habit worth keeping: the king leaves the centre.",
            "{m} {m:look|looks} after the king first, and the engine approves.",
            "the king finds shelter, which makes the next moves easier to plan.",
        ],
        "why_forced" => &[
            "there was only one legal move, so nothing to think about here.",
            "no decision to make: this was the only legal move.",
            "the rules made this choice. Save the thinking for the next move.",
            "only one move was allowed, and this is it.",
        ],
        "why_great" => &[
            "finding this took care: the alternatives score clearly worse.",
            "this was the one to find, and {m} found it.",
            "patience pays off, because the other moves give up much more.",
            "the {piece} to {sq} stands well above the alternatives.",
        ],
        "why_brilliant" => &[
            "giving something up takes trust, and the line {pv} shows why it works.",
            "it looks like a gift, but follow {pv} and the point appears.",
            "the material is an investment. One way it continues is {pv}.",
            "a brave idea that holds up: {pv}.",
        ],
        "why_brilliant_plain" => &[
            "giving up material takes trust, and the analysis supports it.",
            "the material is an investment, and the position repays it.",
            "a brave idea that holds up in the analysis.",
            "it looks like a gift, but the engine finds enough in return.",
        ],
        "why_miss" => &[
            "{o} left a chance here, and it slipped by.",
            "there was an opportunity after {op} slip, and this lets it pass.",
            "a chance came up, and it is easy to overlook one of these.",
            "{op} mistake went unanswered here.",
        ],
        "why_hung" => &[
            "the {piece} on {sq} is left without enough protection.",
            "the {piece} on {sq} needed a guard, and it can now be won.",
            "one piece got left behind: the {piece} on {sq}.",
            "after this, nobody is looking after the {piece} on {sq} well enough.",
        ],
        "why_material" => &[
            "the {piece} is not safe on {sq}, because {san2} takes it.",
            "this puts the {piece} on {sq} where {san2} wins it.",
            "the square was the problem: {san2} takes the {piece} on {sq}.",
            "the {piece} on {sq} has too little support against {san2}.",
        ],
        "why_tactic" => &[
            "one reply changes everything here: {san2}.",
            "this is easy to overlook, but {san2} now wins material.",
            "{o} {o:have|has} a strong answer in {san2}.",
            "the move allows {san2}, which wins material.",
        ],
        "why_mate_in_one" => &[
            "the king needed attention first: {san2} is mate.",
            "one check was overlooked, and {san2} is mate.",
            "king safety comes first, and here {san2} is mate.",
            "this leaves {san2}, and that is mate.",
        ],
        "why_mate_allowed" => &[
            "the king needed help here, and now the mate is forced.",
            "king safety decides this one: the mate can no longer be stopped.",
            "this was the moment to look after the king, and the attack now runs to mate.",
            "the king has too few safe squares left, and mate follows.",
        ],
        "why_endgame" => &[
            "endings reward patience, and there was a better way here.",
            "this ending had a better path in it.",
            "small steps matter in endings, and this one costs a little.",
            "the engine would handle this ending differently.",
        ],
        "why_other" => &[
            "a stronger idea was available, and it is worth comparing the two.",
            "another move does more here. What does it do that this one does not?",
            "the idea is understandable, but the position asked for something else.",
            "another candidate move deserved a look before this one.",
        ],
        "why_inaccuracy" => &[
            "a small step off the path, nothing more.",
            "understandable, though there was a more useful move.",
            "this gives up a little; one more candidate move was worth a look.",
            "close, but the engine sees something a bit better.",
        ],
        "stakes_still_winning" => &[
            "{M} {m:are|is} still winning, so there is no harm done to the result yet.",
            "The win is still there; it only needs more care now.",
            "There is still a winning position to work with.",
            "No need to worry about the result: the position is still winning.",
        ],
        "stakes_smaller_edge" => &[
            "{M} {m:are|is} still better, with a little less to spare.",
            "The advantage is smaller, but it is still {m_yours}.",
            "There is still an edge to build on.",
            "Some of the advantage goes, and plenty remains.",
        ],
        "stakes_still_level" => &[
            "The game is still level, so this is a lesson that costs little.",
            "Nothing is decided: the position is still balanced.",
            "The balance holds, and there is time to put it right.",
            "Both sides still have everything to play for.",
        ],
        "stakes_deeper" => &[
            "It was already a hard position, and it is now a little harder.",
            "Defending is difficult work, and this adds to it.",
            "{M} {m:were|was} under pressure before this, and the pressure grows.",
            "The position was uncomfortable already, which makes good moves harder to find.",
        ],
        "stakes_win_slips" => &[
            "{M} {m:are|is} still better, but the win needs to be earned again.",
            "The win is no longer certain, though the better side is still {m_yours}.",
            "A winning position becomes a good one. It can still be won.",
            "There is still an advantage, and more work to do with it.",
        ],
        "stakes_edge_gone" => &[
            "The advantage is gone, and the game starts again from level.",
            "It is an even game now, with time to rebuild.",
            "What {m} had built up is gone, but nothing is lost: the game is level.",
            "Back to an even position.",
        ],
        "stakes_turned" => &[
            "The better side changes here, and {o} {o:take|takes} over.",
            "This is how quickly a good position can turn.",
            "{M} {m:were|was} better before this, and now {o} {o:are|is}.",
            "A good position becomes a difficult one, which is why it is worth a second look.",
        ],
        "stakes_win_to_loss" => &[
            "A winning position turns into a losing one, which makes this the move to study.",
            "{M} {m:were|was} winning before this, and one move changed that.",
            "It hurts, because the position was winning. It is also the best lesson here.",
            "From winning to losing in one move: a position to return to.",
        ],
        "stakes_tips" => &[
            "The game was level, and now {o} {o:have|has} the easier side.",
            "It was balanced until here, and now {m} {m:have|has} to defend.",
            "{M} {m:have|has} a harder task from here.",
            "An even position becomes an uncomfortable one.",
        ],
        "stakes_level_to_lost" => &[
            "The game was level before this, so one careful look was worth a lot.",
            "A balanced game becomes a losing one here.",
            "From level to losing in one move: this is the one to learn from.",
            "Everything was still even a move ago, and now {o} {o:are|is} winning.",
        ],
        "stakes_worse_to_lost" => &[
            "There was still a defence to look for, and now it is very hard to save.",
            "The position was difficult, and now it is close to lost.",
            "It was a hard defence already, and it gets much harder here.",
            "A difficult position becomes a losing one.",
        ],
        "stakes_good_winning" => &[
            "And it leaves {m} winning.",
            "The position after it is winning, and well earned.",
            "From here the game is {m_yours} to win.",
            "The reward is a winning position.",
        ],
        "stakes_good_edge" => &[
            "It keeps the better position in {mp} hands.",
            "The advantage stays, thanks to this move.",
            "The better chances are still {m_yours}.",
            "It looks after the advantage well.",
        ],
        "stakes_good_holds" => &[
            "It keeps the game level, and that took care.",
            "Thanks to it, the balance holds.",
            "The game stays even, which is a success here.",
            "Holding the balance is an achievement too.",
        ],
        "stakes_good_hangs_on" => &[
            "The position is still difficult, and this is how to defend one.",
            "It does not solve everything, but it keeps the chances alive.",
            "Still worse, still fighting: this is good defence.",
            "It gives {m} the best chance in a hard position.",
        ],
        "summary" => &[
            "{leader}, and {ending}. The move to learn from is {san} on move {n}, where the game turned.",
            "{leader}, and {ending}. Start the review at move {n}: {san} changed the game.",
            "{leader}, and {ending}. If there is time for one position, take the one at move {n}, where {san} was played.",
            "{leader}, and {ending}. The lesson is at move {n}, where {san} turned the game.",
        ],
        _ => return None,
    })
}

fn tactician(key: &str) -> Option<Pool> {
    Some(match key {
        "open_error" => &[
            "Checks, captures, threats: run the list here!",
            "Look at the forcing moves first!",
            "Stop and calculate!",
            "This position needed one more look at the replies!",
            "Danger on the board!",
            "Something is hanging in the air here!",
            "Alarm bells!",
            "Look for the shot!",
            "Forcing moves decide this one!",
        ],
        "open_error_quiet" => &[
            "Careful here!",
            "One more look was worth it here!",
            "Stop and compare!",
            "Two candidates, one much better!",
            "Dig a little deeper here!",
            "There was more in the position!",
            "Keep looking!",
            "This one was worth a long think!",
            "Do not settle yet!",
        ],
        "open_praise" => &[
            "There it is!",
            "Now that is a move!",
            "Strong stuff!",
            "Good eyes!",
        ],
        "lens" => &[
            "Eyes open: ",
            "Look: ",
            "On the radar: ",
            "Spot this: ",
            "Check it out: ",
            "Sharp detail: ",
        ],
        "why_best" => &[
            "calculated or felt, it is the engine's top choice!",
            "the {piece} hits {sq}, and nothing scores higher!",
            "top of the engine's list!",
            "nothing beats the {piece} on {sq} here!",
            "spot on: the engine wants the same move!",
            "the {piece} lands on {sq}, right on target!",
            "{sq} is the square, and the {piece} finds it!",
            "full power: the {piece} on {sq} is a top move!",
            "the {piece} to {sq}, and the engine nods!",
        ],
        "why_best_check" => &[
            "check answered, and answered well: the {piece} on {sq}!",
            "out of check with a top choice!",
            "the {piece} on {sq} deals with the check!",
            "a check is a question, and this is the right answer!",
        ],
        "why_excellent" => &[
            "right next to the engine's first choice!",
            "sharp enough: the engine barely sees a difference!",
            "the {piece} on {sq} does nearly everything the top move does!",
            "a hair away from the engine's favourite!",
        ],
        "why_good" => &[
            "it works, and the engine has a slightly better idea.",
            "playable. The {piece} on {sq} keeps things rolling.",
            "fine move, small upgrade available.",
            "it works, and the engine likes one move a little more.",
        ],
        "why_castled" => &[
            "king tucked away, rook in the game!",
            "the king leaves the danger zone in the middle!",
            "castled! Now the rook can join in.",
            "the king is out of the firing line!",
        ],
        "why_forced" => &[
            "one legal move, zero calculation!",
            "nothing to calculate: it was the only legal move.",
            "only move. Next!",
            "forced! The rules allowed nothing else.",
        ],
        "why_great" => &[
            "this is the move that works, and the others fall short!",
            "one move stands out, and this is it!",
            "the {piece} to {sq} beats every alternative by a distance!",
            "the engine sees daylight between this and the rest!",
        ],
        "why_brilliant" => &[
            "take it and see what happens: {pv}!",
            "a real sacrifice, and it works: {pv}!",
            "material for fireworks: {pv}!",
            "the offer is sound! Follow {pv}.",
        ],
        "why_brilliant_plain" => &[
            "a real sacrifice, and it works!",
            "material goes, and the position pays it back!",
            "the offer is sound!",
            "bold, and the engine backs it!",
        ],
        "why_miss" => &[
            "{o} slipped, and the shot was there to be found!",
            "a target appeared, and this lets it go!",
            "{op} mistake was there to punish!",
            "after a slip, hit back! This lets {o} off.",
        ],
        "why_hung" => &[
            "loose piece! The {piece} on {sq} can be won.",
            "the {piece} on {sq} is up for grabs!",
            "count the attackers on {sq}: the {piece} goes!",
            "a target on {sq}: the {piece} can be taken at a profit!",
        ],
        "why_material" => &[
            "{san2} just takes the {piece} on {sq}!",
            "the {piece} walks onto {sq}, and {san2} snaps it up!",
            "one capture says it all: {san2} wins the {piece} on {sq}!",
            "{san2}, and the {piece} on {sq} is gone!",
        ],
        "why_tactic" => &[
            "{san2} hits hard and wins material!",
            "the forcing reply is {san2}, and it wins material!",
            "bang! {san2} works now.",
            "{o} {o:get|gets} the shot {san2}!",
        ],
        "why_mate_in_one" => &[
            "check every check: {san2} is mate!",
            "{san2} is mate on the spot!",
            "it allows {san2}, and that is mate!",
            "one check ends it: {san2}, mate!",
        ],
        "why_mate_allowed" => &[
            "the king is caught, and the mate is forced!",
            "the attack crashes through to mate!",
            "every check counts now: the mate is forced!",
            "the net closes, and there is no way out!",
        ],
        "why_endgame" => &[
            "calculate endings too: another move scores higher!",
            "the endgame had a stronger move in it!",
            "fewer pieces, same homework: the engine had better!",
            "the engine counts this ending out differently!",
        ],
        "why_other" => &[
            "there was a much stronger move here!",
            "the engine had a bigger move in mind!",
            "the evaluation drops, and another move keeps it up!",
            "another move was clearly stronger!",
        ],
        "why_inaccuracy" => &[
            "a touch off: the engine had something better!",
            "there was a stronger move here!",
            "close, but the engine wanted more!",
            "a small slip: another move scores better!",
        ],
        "stakes_still_winning" => &[
            "Still winning! Just less crushing.",
            "The win survives this one!",
            "{M} {m:keep|keeps} the winning position, so stay alert!",
            "No disaster: the position is still winning!",
        ],
        "stakes_smaller_edge" => &[
            "{M} {m:keep|keeps} the edge, with less bite!",
            "Still better, only not by as much!",
            "The initiative shrinks, but the edge is still {m_yours}!",
            "Some of the edge is gone, not all of it!",
        ],
        "stakes_still_level" => &[
            "Still level, still tense!",
            "The balance holds, for now!",
            "Nobody is winning yet!",
            "The game is still wide open!",
        ],
        "stakes_deeper" => &[
            "It was bad before, and now it is worse!",
            "The pressure keeps building against {m}!",
            "{O} {o:get|gets} even more to attack with!",
            "The defence just got harder!",
        ],
        "stakes_win_slips" => &[
            "The knockout is gone, but {m} {m:are|is} still better!",
            "Winning a move ago, only better now!",
            "{O} {o:escape|escapes} the worst, though {m} {m:keep|keeps} the edge!",
            "The win slips to an edge!",
        ],
        "stakes_edge_gone" => &[
            "And just like that, the game is level!",
            "The advantage is gone in one move!",
            "{O} {o:are|is} right back in it!",
            "All that pressure, and now it is even!",
        ],
        "stakes_turned" => &[
            "The tables turn! Now {o} {o:have|has} the upper hand.",
            "One move, and the attack runs the other way!",
            "The whole position flips against {m}!",
            "{M} {m:were|was} better, and now {o} {o:are|is}!",
        ],
        "stakes_win_to_loss" => &[
            "From winning to losing in one move!",
            "A won game, gone in a single move!",
            "The whole game swings! It was winning, and now it is losing.",
            "One move ago {m} {m:were|was} winning!",
        ],
        "stakes_tips" => &[
            "The balance snaps, and {o} {o:take|takes} over!",
            "It was even, and now {o} {o:have|has} the initiative!",
            "Level a move ago, trouble now!",
            "{O} {o:get|gets} the upper hand!",
        ],
        "stakes_level_to_lost" => &[
            "An even game, decided in one move!",
            "Level before, losing after!",
            "That is all it takes: {o} {o:are|is} winning now!",
            "One move, and an even game is lost!",
        ],
        "stakes_worse_to_lost" => &[
            "The last defence breaks!",
            "Worse becomes losing!",
            "It was holding by a thread, and the thread snaps!",
            "Now {o} {o:are|is} winning outright!",
        ],
        "stakes_good_winning" => &[
            "And it wins!",
            "The position after it is winning!",
            "{M} {m:are|is} winning, and this is why!",
            "Now it is a winning position!",
        ],
        "stakes_good_edge" => &[
            "And {m} {m:keep|keeps} the upper hand!",
            "The pressure stays on!",
            "The edge is still {m_yours}!",
            "It holds on to the initiative!",
        ],
        "stakes_good_holds" => &[
            "And the balance holds!",
            "It keeps everything level!",
            "Even, thanks to this move!",
            "The game stays on a knife edge!",
        ],
        "stakes_good_hangs_on" => &[
            "Still worse, still swinging!",
            "The fight goes on!",
            "It makes {o} work for it!",
            "Down, but far from out!",
        ],
        "summary" => &[
            "{leader}, then {san} on move {n} blew it open, and {ending}!",
            "{leader}; the big moment was {san} on move {n}, and {ending}!",
            "{leader}, and {san} on move {n} was the move that swung it! In the end, {ending}.",
            "{leader}, until {san} on move {n} changed everything, and {ending}!",
        ],
        _ => return None,
    })
}

fn strategist(key: &str) -> Option<Pool> {
    Some(match key {
        "open_error" => &[
            "Consider the position as a whole.",
            "Step back from the last move for a moment.",
            "Compare the two sides before reading on.",
            "The question here is what the position asks for.",
            "Look at how the pieces work together here.",
            "This decision shapes what follows.",
            "Think about the plan behind this one.",
            "The balance of the position is at stake here.",
            "Look at the whole board for a moment.",
        ],
        "open_praise" => &[
            "A move with a clear purpose.",
            "This fits the position.",
            "The position asked a question, and this answers it.",
            "A mature decision.",
        ],
        "lens" => &[
            "On the board: ",
            "Seen as a whole: ",
            "In the longer run: ",
            "For the position: ",
            "A lasting feature: ",
            "In the background: ",
        ],
        "why_best" => &[
            "the {piece} belongs on {sq}, and no other move improves the position more.",
            "this is what the position asks for.",
            "a move in harmony with the position; nothing scores better.",
            "the {piece} is well used on {sq}.",
            "the position is in good order after this, and the engine would not change it.",
            "from {sq} the {piece} does its work, and the engine has no improvement.",
            "the {piece} finds a good square on {sq}.",
            "the {piece} on {sq} serves the position as well as any move can.",
            "{sq} suits the {piece}, and the whole position with it.",
        ],
        "why_best_check" => &[
            "the check is met without disturbing the position more than necessary.",
            "the {piece} on {sq} meets the check in a sound way.",
            "the king's problem is solved first, as it should be.",
            "a check asks for order, and the {piece} on {sq} restores it.",
        ],
        "why_excellent" => &[
            "a natural move that keeps the position in good shape.",
            "the {piece} stands well on {sq}.",
            "this serves the position almost as well as anything can.",
            "consistent play, very close to the ideal move.",
        ],
        "why_good" => &[
            "a useful move, if not the most ambitious one.",
            "the {piece} has a reasonable post on {sq}.",
            "the position keeps its shape after this.",
            "a steady move; the engine sees a slightly better one.",
        ],
        "why_castled" => &[
            "the king finds its shelter and the rooks can start to cooperate.",
            "with the king settled, the rest of the position can be organised.",
            "castling puts the king and the rook where they belong.",
            "king safety first, plans second: the right order.",
        ],
        "why_forced" => &[
            "the position left a single legal move.",
            "there is no plan to choose here: only one move was legal.",
            "a move made by necessity, since nothing else was legal.",
            "only one legal move existed.",
        ],
        "why_great" => &[
            "one move holds the position together, and this is it.",
            "the alternatives concede far more than the {piece} on {sq} does.",
            "an exact decision: every other move leaves a worse position.",
            "the {piece} to {sq} meets the needs of the position better than anything else.",
        ],
        "why_brilliant" => &[
            "material is given up for the position, and {pv} shows the return.",
            "position over material: the line {pv} justifies it.",
            "the position pays the material back. One continuation is {pv}.",
            "the pieces that remain do more than the material that goes: {pv}.",
        ],
        "why_brilliant_plain" => &[
            "material is given up, and the position provides the compensation.",
            "position over material, and the analysis agrees.",
            "what remains on the board is worth more than what is given.",
            "a long-term view: the compensation is real.",
        ],
        "why_miss" => &[
            "{o} had loosened the position, and this does not take advantage.",
            "{op} last error left a chance that goes unused here.",
            "the moment to profit from {op} mistake was now.",
            "the position offered more after {op} slip.",
        ],
        "why_hung" => &[
            "the pieces are no longer working together: the {piece} on {sq} can be won.",
            "the {piece} on {sq} lacks support.",
            "a piece without enough protection is a weakness, here the {piece} on {sq}.",
            "the {piece} on {sq} is not held firmly enough and can be won.",
        ],
        "why_material" => &[
            "the square {sq} cannot be held: {san2} takes the {piece}.",
            "the {piece} has too little support on {sq}, and {san2} takes it.",
            "{sq} is not a post for the {piece} yet, because of {san2}.",
            "{o} {o:control|controls} {sq}, and {san2} takes the {piece}.",
        ],
        "why_tactic" => &[
            "the arrangement of the pieces allows {san2}, which wins material.",
            "a weakness in the position becomes concrete with {san2}.",
            "the position does not bear this move, because of {san2}.",
            "{san2} exposes what was loose in the position.",
        ],
        "why_mate_in_one" => &[
            "the king has nowhere to go: {san2} is mate.",
            "king safety outweighs any plan: {san2} is mate.",
            "the squares around the king decide it: {san2} is mate.",
            "the king cannot be helped any more, and {san2} is mate.",
        ],
        "why_mate_allowed" => &[
            "the king cannot be kept safe any longer: the mate is forced.",
            "the squares around the king cannot be held, and mate follows by force.",
            "nothing else on the board matters now, because the mate is forced.",
            "the king's position cannot be held any longer.",
        ],
        "why_endgame" => &[
            "in this ending another move achieves more.",
            "the ending called for a different move.",
            "with few pieces left, each move counts, and this one gives something up.",
            "this ending could be handled more precisely.",
        ],
        "why_other" => &[
            "the move does not address what the position needs.",
            "another move did more for the position.",
            "the position called for a different move.",
            "the position gets worse, and another move would have kept it together.",
        ],
        "why_inaccuracy" => &[
            "a slight step back, nothing serious.",
            "another move gets a little more from the position.",
            "the position becomes a little less comfortable.",
            "a small concession that another move avoids.",
        ],
        "stakes_still_winning" => &[
            "The larger picture has not changed: {m} {m:are|is} winning.",
            "The position is still winning on its merits.",
            "The structure of the win remains, with a smaller margin.",
            "The advantage is large enough to absorb it.",
        ],
        "stakes_smaller_edge" => &[
            "The better position is still {m_yours}, only less clearly so.",
            "Part of the advantage dissolves, and the rest remains.",
            "{M} {m:keep|keeps} the more pleasant side of the position.",
            "The trend is unhelpful, but the edge remains.",
        ],
        "stakes_still_level" => &[
            "The position stays in balance.",
            "Neither side has an advantage yet.",
            "The equilibrium survives.",
            "It remains an even position, slightly easier for {o}.",
        ],
        "stakes_deeper" => &[
            "The position was already inferior, and it declines further.",
            "The defensive task grows.",
            "{Op} advantage becomes more lasting.",
            "One concession leads to the next.",
        ],
        "stakes_win_slips" => &[
            "A decisive advantage shrinks to a normal one.",
            "{M} {m:remain|remains} better, but the win has to be built again.",
            "The advantage loses its decisive character.",
            "The position is still favourable, no longer winning.",
        ],
        "stakes_edge_gone" => &[
            "The position returns to balance.",
            "What {m} had built up is given back.",
            "Neither side is better now.",
            "The advantage dissolves into an even game.",
        ],
        "stakes_turned" => &[
            "The better position changes sides.",
            "The roles are reversed, and {o} {o:have|has} the better game.",
            "{Mp} advantage passes to {o}.",
            "From here {o} {o:set|sets} the terms.",
        ],
        "stakes_win_to_loss" => &[
            "A winning position is turned into a losing one.",
            "Everything built up to here is given away.",
            "The position goes from won to lost.",
            "The advantage passes completely to {o}.",
        ],
        "stakes_tips" => &[
            "The balance shifts towards {o}.",
            "{O} {o:have|has} the easier position from here.",
            "The even position is gone, and {m} {m:have|has} to adapt.",
            "{O} {o:gain|gains} the more comfortable side.",
        ],
        "stakes_level_to_lost" => &[
            "An even position is given away entirely.",
            "The balance does not just shift, it collapses.",
            "From equality to a losing position.",
            "The position is now very hard to hold.",
        ],
        "stakes_worse_to_lost" => &[
            "The inferior position becomes a losing one.",
            "The defences give way after this.",
            "What could still be held now falls apart.",
            "The position is now close to lost.",
        ],
        "stakes_good_winning" => &[
            "The resulting position is winning.",
            "A winning position is the result.",
            "It confirms a winning advantage.",
            "What follows is a winning position for {m}.",
        ],
        "stakes_good_edge" => &[
            "The better position is preserved.",
            "The advantage keeps its foundation.",
            "It maintains {mp} edge.",
            "{M} {m:stay|stays} on the better side.",
        ],
        "stakes_good_holds" => &[
            "The equilibrium is preserved.",
            "The position stays in balance because of it.",
            "It keeps the game even.",
            "Balance is all the position offers, and this secures it.",
        ],
        "stakes_good_hangs_on" => &[
            "The position is still inferior, but it holds together better.",
            "It limits the damage in a difficult position.",
            "The defence gains some structure.",
            "It is the most resistant setup in a worse position.",
        ],
        "summary" => &[
            "{leader}. The character of the game changed with {san} on move {n}, and {ending}.",
            "{leader}. The position was transformed by {san} on move {n}, and {ending}.",
            "{leader}. The critical decision was {san} on move {n}, and {ending}.",
            "{leader}. The course was set by {san} on move {n}, and {ending}.",
        ],
        _ => return None,
    })
}

fn competitor(key: &str) -> Option<Pool> {
    Some(match key {
        "open_error" => &[
            "The scoreboard moves here.",
            "This one counts.",
            "Points change hands on moves like this.",
            "Here is where it costs.",
            "Check the bill on this one.",
            "A move with a price tag.",
            "This is the kind of move that decides results.",
            "Note this one down.",
            "The margin gets thinner here.",
        ],
        "open_praise" => &[
            "That is worth points.",
            "Full marks.",
            "A big move when it counts.",
            "That is how to score.",
        ],
        "lens" => &[
            "The numbers: ",
            "For the record: ",
            "Scoreboard: ",
            "On the balance sheet: ",
            "Worth knowing: ",
            "The tally: ",
        ],
        "why_best" => &[
            "best move, full value.",
            "nothing given away: the engine has no better move.",
            "job done. The {piece} on {sq} is a top choice.",
            "that is the move that pays the most here.",
            "no complaints from the engine, so on to the next one.",
            "the {piece} on {sq} keeps everything that was there to keep.",
            "the {piece} to {sq}: top value.",
            "{sq} for the {piece}, and not a point given away.",
            "the {piece} on {sq} is money in the bank.",
        ],
        "why_best_check" => &[
            "check dealt with, nothing conceded.",
            "the {piece} on {sq} gets out of check at no cost.",
            "a check, a good answer, and the game goes on.",
            "out of check with a top move.",
        ],
        "why_excellent" => &[
            "close enough to the best move to cost next to nothing.",
            "it costs next to nothing.",
            "good value: nearly the engine's first choice.",
            "the {piece} on {sq} keeps the score where it was, give or take.",
        ],
        "why_good" => &[
            "good enough to win games with.",
            "practical, at a small price.",
            "it does the job, even if the engine would shave off a little more.",
            "a fair price: it costs a sliver of evaluation.",
        ],
        "why_castled" => &[
            "king safe, rook ready. A cheap way to avoid trouble.",
            "castled in time, which saves a lot of trouble later.",
            "the king is off the open board, and that is money in the bank.",
            "practical chess: safety first.",
        ],
        "why_forced" => &[
            "the only legal move, so save the clock.",
            "one legal move. Play it and keep the time.",
            "no choice, no cost.",
            "nothing else was legal, so nothing to regret.",
        ],
        "why_great" => &[
            "the other moves all cost more, and this one pays.",
            "one move did the job, and {m} found it.",
            "that is a big saving compared with the alternatives.",
            "the {piece} to {sq} is worth clearly more than anything else here.",
        ],
        "why_brilliant" => &[
            "a sacrifice that pays for itself: {pv}.",
            "a gamble only in looks. The line is {pv}.",
            "material down, value up: {pv}.",
            "{m} {m:invest|invests} material, and {pv} collects.",
        ],
        "why_brilliant_plain" => &[
            "a sacrifice that pays for itself.",
            "a gamble only in looks: the engine backs it.",
            "material down, value up.",
            "{m} {m:invest|invests} material, and the analysis says it pays.",
        ],
        "why_miss" => &[
            "{o} offered something for free, and it went unclaimed.",
            "a gift from {o}, returned unopened.",
            "{op} mistake was worth points, and nobody collected them.",
            "that was a chance to cash in on {op} slip.",
        ],
        "why_hung" => &[
            "the {piece} on {sq} is there for the taking.",
            "an expensive one: the {piece} on {sq} can be won.",
            "the bill is a {piece}, collected on {sq}.",
            "{o} can win the {piece} on {sq}.",
        ],
        "why_material" => &[
            "the price is the {piece} on {sq}: {san2} takes it.",
            "{san2} takes the {piece} on {sq}, and that is a real cost.",
            "the {piece} on {sq} is on the bill after {san2}.",
            "{o} {o:collect|collects} the {piece} on {sq} with {san2}.",
        ],
        "why_tactic" => &[
            "{o} can cash in with {san2}.",
            "the price of this move is {san2}, which wins material.",
            "{san2} wins material, and it is there to be played.",
            "this hands {o} a profitable reply: {san2}.",
        ],
        "why_mate_in_one" => &[
            "the most expensive kind of slip: {san2} is mate.",
            "nothing else counts, because {san2} is mate.",
            "{san2} is mate, and there is no price higher than that.",
            "game over if {o} {o:see|sees} it: {san2} is mate.",
        ],
        "why_mate_allowed" => &[
            "the mate is forced from here, and that settles the score.",
            "the attack collects the full point: mate is forced.",
            "no way to bargain now, because the mate cannot be stopped.",
            "this one costs the king.",
        ],
        "why_endgame" => &[
            "endings are where half points go missing, and this gives some away.",
            "the ending was worth more than this gets from it.",
            "a cheaper route through this ending was available.",
            "the engine gets more out of this ending.",
        ],
        "why_other" => &[
            "this is a worse deal than the alternative.",
            "there was a better return on offer.",
            "the evaluation drops, and the alternative would have held it.",
            "another move simply pays more.",
        ],
        "why_inaccuracy" => &[
            "small change, but it adds up over a game.",
            "a minor expense: another move scores a bit better.",
            "a little value left on the table.",
            "not costly on its own. A few of these are.",
        ],
        "stakes_still_winning" => &[
            "Still winning, so the result is not in question yet.",
            "{M} can afford it: the position is still winning.",
            "The lead shrinks, but it is still a winning one.",
            "Still on course for the full point.",
        ],
        "stakes_smaller_edge" => &[
            "{M} {m:are|is} still ahead, by less.",
            "The lead is smaller, and still {m_yours}.",
            "Some of the lead goes. Not all of it.",
            "Still the better side to have.",
        ],
        "stakes_still_level" => &[
            "Still level, so nothing is paid for yet.",
            "The game is still roughly even.",
            "It is anybody's game.",
            "Still even, with {o} a little happier.",
        ],
        "stakes_deeper" => &[
            "{M} {m:were|was} behind already, and the gap grows.",
            "The deficit gets bigger.",
            "Coming back from here takes more work.",
            "{O} {o:extend|extends} the lead.",
        ],
        "stakes_win_slips" => &[
            "The full point is no longer in the bag, though {m} {m:are|is} ahead.",
            "From winning to merely better.",
            "{O} {o:get|gets} a second chance, with {m} still ahead.",
            "The lead is no longer decisive.",
        ],
        "stakes_edge_gone" => &[
            "The lead is gone. Level again.",
            "{Mp} lead is spent, and the score is even.",
            "Back to even, with everything still to win.",
            "{O} {o:pull|pulls} level.",
        ],
        "stakes_turned" => &[
            "The lead changes hands.",
            "{M} {m:were|was} ahead, and now {o} {o:are|is}.",
            "Ahead a move ago, behind now.",
            "{O} {o:take|takes} the lead.",
        ],
        "stakes_win_to_loss" => &[
            "A full point heads the other way.",
            "Winning before, losing after. The most expensive move there is.",
            "{M} had the point nearly in hand, and now {o} {o:do|does}.",
            "The whole result swings on this.",
        ],
        "stakes_tips" => &[
            "{O} {o:go|goes} ahead.",
            "Level before, behind after.",
            "The lead goes to {o}.",
            "{M} {m:are|is} now the one chasing.",
        ],
        "stakes_level_to_lost" => &[
            "From even to losing: a very expensive move.",
            "An even game, and now {o} {o:are|is} winning.",
            "That is close to the whole point in one move.",
            "The score was level, and now it is lopsided.",
        ],
        "stakes_worse_to_lost" => &[
            "Behind before, losing now.",
            "The last realistic chances go with it.",
            "The deficit becomes a decisive one.",
            "Saving this now takes help from {o}.",
        ],
        "stakes_good_winning" => &[
            "It leaves a winning position to cash in.",
            "The full point is in sight.",
            "{M} {m:are|is} winning after it.",
            "That is a winning lead.",
        ],
        "stakes_good_edge" => &[
            "{M} {m:stay|stays} ahead.",
            "The lead is protected.",
            "The better side is still {m_yours}.",
            "It keeps the lead intact.",
        ],
        "stakes_good_holds" => &[
            "It keeps the score level.",
            "Still even, which is worth something here.",
            "No points dropped.",
            "The balance holds, and so does the half point.",
        ],
        "stakes_good_hangs_on" => &[
            "Still behind, but still in the game.",
            "It keeps swindling chances alive.",
            "{O} still {o:have|has} to prove it.",
            "Behind on points, and making it hard to finish.",
        ],
        "time_scramble" => &[
            "{n2} seconds left, so speed was part of the decision.",
            "the clock was the second opponent here: {n2} seconds left.",
            "with {n2} seconds left, a safe move is worth more than the best one.",
            "{n2} seconds on the clock. Time trouble is part of the score.",
        ],
        "time_fast" => &[
            "{n} seconds spent. This was a position to invest in.",
            "{n} seconds for a move that deserved more.",
            "only {n} seconds went into this one.",
            "{n} seconds is a small stake for a move like this.",
        ],
        "time_slow" => &[
            "{n} seconds spent on a comfortable position. Bank that time instead.",
            "the move is right, and {n} seconds is a high price for it.",
            "{n} seconds here is time that could be useful later.",
            "good move, expensive clock: {n} seconds.",
        ],
        "summary" => &[
            "{leader}, and {ending}. The price was set by {san} on move {n}.",
            "{leader}, and {ending}. The move that mattered most was {san} on move {n}.",
            "{leader}, and {ending}. The swing to look at is {san} on move {n}.",
            "{leader}, and {ending}. The scoreboard turned with {san} on move {n}.",
        ],
        _ => return None,
    })
}
