//! What each personality says in a conversation: the wording of the answers in `replies` (one move)
//! and `talk` (the whole game).
//!
//! The rules at the top of `copy.rs` and `persona.rs` apply. A personality without its own lines for a
//! key uses the Classic ones. `{san}` and `{san2}` are the moves an answer names; `{phrase}` and
//! `{ending}` are clauses about where a player stands ("you are winning").

use crate::persona::CoachPersona;

type Pool = &'static [&'static str];

/// The lines for `key`, always at least one. A key nobody wrote is a bug the tests catch.
pub(crate) fn pool(persona: CoachPersona, key: &str) -> Pool {
    let own = match persona {
        CoachPersona::Classic => None,
        CoachPersona::Mentor => mentor(key),
        CoachPersona::Tactician => tactician(key),
        CoachPersona::Strategist => strategist(key),
        CoachPersona::Competitor => competitor(key),
    };
    own.unwrap_or_else(|| shared(key))
}

/// Every key, for the tests.
#[cfg(test)]
pub(crate) const KEYS: &[&str] = &[
    "look_reply",
    "look_mate",
    "look_own_mate",
    "look_capture",
    "look_endgame",
    "look_candidate",
    "plan",
    "if_change",
    "if_slight",
    "if_same",
    "if_better",
    "if_equal",
    "if_worse",
    "threat_mate",
    "threat_capture",
    "threat_left",
    "threat_gone",
    "reply",
    "answered_yes",
    "answered_no",
    "answered_close",
    "next_safety",
    "next_tactic",
    "next_king",
    "next_endgame",
    "next_quiet",
    "next_brilliant",
    "next_great",
    "seen",
    "then_threat",
    "then_convert",
    "then_line",
    "alternatives",
    "talk_turn",
    "talk_turn_same",
    "talk_no_turn",
    "talk_high_point",
    "talk_second_point",
    "talk_share",
    "talk_phase",
    "talk_theme",
    "talk_worst",
    "talk_topic",
    "talk_else",
    "talk_replay",
    "talk_replay_best",
    "talk_same_moment",
    "talk_clock",
    "talk_clock_after",
    "talk_clock_there",
    "talk_clock_clean",
    "talk_long_think",
    "talk_comeback",
    "talk_streak",
    "talk_opening",
    "talk_preferred",
    "pos_standing",
    "pos_check",
    "pos_threat_mate",
    "pos_threat_capture",
    "pos_threat_met",
    "pos_best",
    "pos_close",
    "pos_gap",
    "pos_tried_best",
    "pos_tried_near",
    "pos_tried_same",
    "pos_tried_change",
];

fn shared(key: &str) -> Pool {
    match key {
        "pos_standing" => &[
            "On this board, {phrase}.",
            "The engine's verdict: {phrase}.",
            "As things stand, {phrase}.",
        ],
        "pos_check" => &[
            "{M} {m:are|is} in check, so that comes first.",
            "The check comes first: {m} {m:have|has} to answer it before anything else.",
            "{M} {m:have|has} to deal with the check now.",
        ],
        "pos_threat_mate" => &[
            "{O} {o:are|is} threatening {san2}, which is mate.",
            "The threat is mate with {san2}.",
            "Given a free move, {o} would mate with {san2}.",
        ],
        "pos_threat_capture" => &[
            "{O} {o:are|is} threatening {san2}, taking the {piece} on {sq}.",
            "The threat is {san2}, which takes the {piece} on {sq}.",
            "Given a free move, {o} would play {san2} and take the {piece} on {sq}.",
        ],
        "pos_threat_met" => &[
            "{san} deals with it.",
            "The engine's move, {san}, takes care of that.",
            "After {san} it no longer works.",
        ],
        "pos_best" => &[
            "{san} is the engine's first choice.",
            "The engine puts {san} first.",
            "{san} is the move at the top of the engine's list.",
        ],
        "pos_close" => &[
            "{san2} is about as good.",
            "{san2} comes out about the same.",
            "There is little between it and {san2}.",
        ],
        "pos_gap" => &[
            "With the next choice, {san2}, {phrase}.",
            "The next move on the list is {san2}, and after it {phrase}.",
            "Compare it with the next choice: after {san2} {phrase}.",
        ],
        "pos_tried_best" => &[
            "{san} was the engine's own choice. After it, {phrase}.",
            "Nothing was lost: {san} is what the engine plays too, and {phrase}.",
            "{san} is the engine's first move as well. Now {phrase}.",
        ],
        "pos_tried_near" => &[
            "Not much: {san} is close to the engine's choice, {san2}, and {phrase}.",
            "{san} is nearly as good as {san2}, the engine's move. Now {phrase}.",
            "The engine prefers {san2}, but {san} is close to it, and {phrase}.",
        ],
        "pos_tried_same" => &[
            "{san} gives something away compared with {san2}, but the verdict stays the same: {phrase}.",
            "The engine prefers {san2}. After {san} the position is less good for {m}, though {phrase} either way.",
            "{san2} keeps more of the position than {san}. In both cases {phrase}.",
        ],
        "pos_tried_change" => &[
            "With {san2} {ending}. After {san}, {phrase}.",
            "It changes the verdict. With the engine's {san2} {ending}, and after {san} {phrase}.",
            "The engine's move is {san2}, and with it {ending}. After {san}, {phrase}.",
        ],
        "look_reply" => &[
            "Look for the best reply before moving on. The engine expects {san2}.",
            "Ask what {o} {o:want|wants} to do next. The engine's answer is {san2}.",
            "The reply to prepare for is {san2}.",
            "Think one move ahead: {san2} is the engine's choice for {o}.",
            "Before anything else, have an answer ready for {san2}.",
            "The engine would meet this with {san2}, so that is the move to calculate.",
        ],
        "look_mate" => &[
            "Before every move, look at each check {o} can give. Here one of them, {san2}, is mate.",
            "Look at the squares around {mp} king first. {san2} is mate here.",
            "Start with the checks: {san2} is the one that matters here.",
            "Ask which checks {o} {o:have|has} after the move. {san2} is mate.",
        ],
        "look_own_mate" => &[
            "Look at every check before anything else. {san} starts a forced mate.",
            "Go through the forcing moves first. {san} is the one that mates by force.",
            "Checks first, then captures. {san} leads to mate by force.",
            "Ask whether the king can still escape. After {san} it cannot, with best play.",
        ],
        "look_capture" => &[
            "Before letting go of a piece, look at every capture {o} {o:have|has}. {san2} is the one that costs material here.",
            "Count attackers and defenders on the squares that changed. That is how {san2} shows up.",
            "Ask what {o} can take after the move. The answer here is {san2}.",
            "Look at captures first when checking a move: {san2} wins material.",
        ],
        "look_endgame" => &[
            "In an ending, compare king moves, pawn moves and passed pawns one by one. The engine picks {san}.",
            "Look at which pawns can still advance and which king is closer. The engine's move is {san}.",
            "Fewer pieces means each move can be checked further ahead. Compare the result with {san}.",
        ],
        "look_candidate" => &[
            "Pick two or three candidate moves and compare them. {san} belongs on that list.",
            "Ask what the move improves and what it leaves behind, then compare it with {san}.",
            "Look for one more candidate before deciding. Here that was {san}.",
            "Compare the position after the move with the position after {san}.",
        ],
        "plan" => &[
            "The plan starts with {san}. The engine's line continues {pv}.",
            "{san} comes first, and the engine carries on with {pv}.",
            "From {san} the engine's line runs {pv}.",
            "The engine's plan is {san}, followed by {pv}.",
        ],
        "if_change" => &[
            "With {san} {phrase}. After the move played, {ending}.",
            "After {san} {phrase}, while after the move played {ending}.",
            "The difference is this: with {san} {phrase}, and as played {ending}.",
        ],
        "if_slight" => &[
            "{san} keeps a little more, enough that {phrase}.",
            "It is a small step up: after {san} {phrase}.",
            "Not a big difference, but a real one. With {san} {phrase}.",
        ],
        "if_same" => &[
            "The verdict stays the same with {san}: {phrase}. It just keeps more of the position.",
            "Either way {phrase}, but {san} scores better.",
            "{san} does not change who stands better, since {phrase} in both cases. It is the more accurate way.",
        ],
        "if_better" => &[
            "{san} was also better than the move played: with it {phrase}.",
            "That would have been an improvement as well. After {san} {phrase}.",
            "{san} was another good choice, and with it {phrase}.",
        ],
        "if_equal" => &[
            "{san} comes out about the same as the move played: {phrase}.",
            "That changes little. After {san} {phrase}, much as in the game.",
            "The engine sees hardly any difference between {san} and the move played, and {phrase}.",
        ],
        "if_worse" => &[
            "{san} scores lower than the move played: with it {phrase}.",
            "That gives up more. After {san} {phrase}.",
            "The move played is the better of the two, because after {san} {phrase}.",
        ],
        "threat_mate" => &[
            "{O} {o:were|was} threatening {san2}, which is mate.",
            "The threat was mate with {san2}.",
            "Given a free move, {o} would have mated with {san2}.",
        ],
        "threat_capture" => &[
            "{O} {o:were|was} threatening {san2}, taking the {piece} on {sq}.",
            "The threat was {san2}, which takes the {piece} on {sq}.",
            "Given a free move, {o} would have played {san2} and taken the {piece} on {sq}.",
        ],
        "threat_left" => &[
            "After {san} it is still there.",
            "{san} does nothing about it.",
            "It remains possible after {san}.",
        ],
        "threat_gone" => &[
            "After {san} it no longer works.",
            "{san} takes care of it.",
            "{san} puts an end to that.",
        ],
        "reply" => &[
            "The engine answers {san2} and continues {pv}.",
            "{san2} is the strongest reply, with {pv} to follow.",
            "It is {san2}, and the line goes on {pv}.",
        ],
        "answered_yes" => &[
            "Yes. {san2} was played, and that is the engine's choice too.",
            "Yes, {o} found {san2}, the best reply.",
            "It was seen: {san2} followed, just as the engine recommends.",
        ],
        "answered_no" => &[
            "No. {O} played {san2}, and after that {phrase}.",
            "It was not taken. {san2} came instead, and after that {phrase}.",
            "Not this time: {o} chose {san2}, and after it {phrase}.",
        ],
        "answered_close" => &[
            "Nearly. {san2} was not the engine's first choice, but it comes close to it.",
            "More or less: {san2} is almost as strong as the best reply.",
            "{O} played {san2}, a little short of the best reply.",
        ],
        "next_safety" => &[
            "Before letting go of the move, check each piece once: is it attacked, and is it defended often enough?",
            "Count attackers and defenders on every square the move touches, including the square the piece leaves.",
            "Look at what the moving piece was guarding. A defender that leaves is easy to forget.",
            "After choosing a move, look at the board as if it had been played. Which piece now stands alone?",
            "In an exchange, write down the order of captures and count what is left at the end.",
            "A piece that is attacked twice and defended once is a warning, even if nothing happens yet.",
        ],
        "next_tactic" => &[
            "Look at the reply before the plan: every check, every capture and every double attack {o} {o:have|has}.",
            "Pieces on the same line, the same diagonal or a knight's jump apart are the ones to check twice.",
            "When two pieces stand loose at the same time, look for the one move that attacks both.",
            "Check what every capture opens: a file, a diagonal, or the way to the king.",
            "Look for pieces that do two jobs at once. Taking one of the jobs away is often the tactic.",
            "If a line contains a check, follow it one move further than feels necessary.",
        ],
        "next_king" => &[
            "Count the squares the king can still go to. When there are only one or two, every check matters.",
            "Before a move elsewhere, go through all the checks {o} can give, even the ones that look silly.",
            "Ask which piece defends the king, and whether it stays after the move.",
            "Look at the back rank whenever a rook leaves it.",
            "Keep an eye on the pawns around the king: each one that moves leaves squares behind.",
        ],
        "next_endgame" => &[
            "With few pieces left, calculate to the end: who queens first, and which king gets there in time?",
            "In an ending, look for the most active king move and the furthest passed pawn before anything else.",
            "Compare the ending before and after every trade, because a trade cannot be taken back.",
            "Count the moves each side needs, and check who is in time.",
            "Rooks belong behind passed pawns, and kings in front of them. Start the search there.",
        ],
        "next_quiet" => &[
            "When nothing is forced, name the piece that does the least and look for a better square for it.",
            "Write down two candidate moves before choosing one. The first idea is often not the best.",
            "Ask what {op} last move changed. The answer usually points to the right area of the board.",
            "Look at the move that improves the position without giving anything away, and compare it with the plan.",
            "Check whether the move can wait. If something more urgent exists, it usually comes first.",
            "Compare what each side would do with a free move. The bigger plan deserves attention.",
        ],
        "next_brilliant" => &[
            "Look at captures and checks even when they seem to give material away, and calculate one move past the recapture.",
            "When a king or a queen has few squares, a sacrifice is worth calculating.",
            "Do not stop at the first recapture. The point of a sacrifice usually comes a move later.",
        ],
        "next_great" => &[
            "When most moves lead somewhere worse, slow down: positions with one good move look ordinary at first.",
            "Compare the candidate with the second best one. When the gap is large, the position is a critical one.",
            "Notice the moment the position becomes concrete. That is where the thinking time belongs.",
        ],
        "seen" => &[
            "Yes, with {san} on move {n2}: {m} {phrase} there as well. {ending}.",
            "Yes. {san} on move {n2} was the same kind of slip, when {m} {phrase}. {ending}.",
            "It happened with {san} on move {n2} too, when {m} {phrase}. {ending}.",
        ],
        "then_threat" => &[
            "The next idea is {san}, taking the {piece} on {sq}.",
            "Now {san} is on the cards, with the {piece} on {sq} as the target.",
            "{san} comes next if nothing is done about the {piece} on {sq}.",
        ],
        "then_convert" => &[
            "{M} {m:are|is} {n} points of material ahead, so every even trade makes the win simpler.",
            "With {n} extra points of material, trading pieces helps {m}.",
            "The extra material, {n} points, decides in the long run. Keep the pieces safe and trade when it is even.",
        ],
        "then_line" => &[
            "If {san2} comes, the engine goes on with {san}.",
            "The engine expects {san2} and then {san}.",
            "After {san2}, {san} is the move to have ready.",
        ],
        "alternatives" => &[
            "Next in line was {san}, and with it {phrase}.",
            "The engine's second choice was {san}. After that {phrase}.",
            "{san} was the closest alternative, and there {phrase}.",
        ],
        "talk_turn" => &[
            "The game turned with {san} on move {n}. Before it {phrase}; after it {ending}.",
            "On move {n}, with {san}. Until then {phrase}, and from there {ending}.",
            "{san} on move {n} was the turning point: {phrase} before it, and {ending} after it.",
        ],
        "talk_turn_same" => &[
            "{san} on move {n} moved the evaluation most, although {phrase} before it and after it.",
            "The biggest swing came with {san} on move {n}, though {phrase} on both sides of it.",
            "It was {san} on move {n}. The evaluation jumped there, even if {phrase} before and after.",
        ],
        "talk_no_turn" => &[
            "There was no one turning point. The largest step came with {san} on move {n}, and it was a small one.",
            "The game moved in small steps. The largest came with {san} on move {n}.",
            "Nothing turned it in one go. {san} on move {n} changed the evaluation most, and not by much.",
        ],
        "talk_high_point" => &[
            "The high point was {san} on move {n}.",
            "{san} on move {n} stands out as the best move of the game for {m}.",
            "Start with {san} on move {n}, the strongest moment for {m}.",
        ],
        "talk_second_point" => &[
            "{san} on move {n} belongs next to it.",
            "Add {san} on move {n} to that.",
            "{san} on move {n} was in the same class.",
        ],
        "talk_share" => &[
            "Of {mp} {n2} moves after the opening book, {n} were among the strongest available.",
            "Overall {n} of {n2} moves outside the book were strong ones.",
            "{M} played {n} strong moves out of {n2} once the book ended.",
        ],
        "talk_phase" => &[
            "{Mp} steadiest part was the {phrase}, where the moves gave away the least.",
            "The {phrase} went best: that is where {m} gave away the least.",
            "{M} played the {phrase} most accurately.",
        ],
        "talk_theme" => &[
            "One thing came up {n} times: {m} {phrase}. It happened with ",
            "{M} {phrase} {n} times, with ",
            "The same slip came back {n} times, when {m} {phrase}: ",
        ],
        "talk_worst" => &[
            "The move that cost most was {san} on move {n}.",
            "{san} on move {n} was the most expensive move of the game for {m}.",
            "Most was lost with {san} on move {n}.",
        ],
        "talk_topic" => &[
            "That makes {phrase} the thing to work on.",
            "So the topic to practise is {phrase}.",
            "If there is time for one thing, make it {phrase}.",
        ],
        "talk_else" => &[
            "The other moves that cost something were ",
            "Beyond that there were ",
            "Also worth a look: ",
        ],
        "talk_replay" => &[
            "Go back to the position before {san} on move {n} and look for something better before opening the answer.",
            "The position before {san} on move {n}. Give it a few minutes without the engine.",
            "Set up move {n}, just before {san}, and choose again.",
        ],
        "talk_replay_best" => &[
            "{san} on move {n}. Set it up and check whether the idea is still easy to find.",
            "Go back to move {n} and find {san} again, this time by calculating it to the end.",
            "The position before {san} on move {n}: it is good practice to repeat what worked.",
        ],
        "talk_same_moment" => &[
            "It is also where the game turned.",
            "The game turned there as well, which makes it count twice.",
            "That was the turning point, too.",
        ],
        "talk_clock" => &[
            "{Mp} clock dropped under half a minute at {san} on move {n}.",
            "From {san} on move {n} {m} had less than half a minute left.",
            "Time ran short at {san} on move {n}, with under half a minute left for {m}.",
        ],
        "talk_clock_after" => &[
            "{count} of the moves that cost something came after that.",
            "After that point came {count} of the costly moves.",
            "Of the costly moves, {count} came with the clock that low.",
        ],
        "talk_clock_there" => &[
            "That move cost something, but no costly move came after it.",
            "It was a costly move itself. The ones after it held up.",
            "That one was costly, and it was the last costly move.",
        ],
        "talk_clock_clean" => &[
            "No costly move came after that, so the clock did not decide anything.",
            "The moves after that held up well all the same.",
            "Even so, nothing costly happened from there on.",
        ],
        "talk_long_think" => &[
            "The clock never ran low for {m}. The longest think, {n2} seconds, went into {san} on move {n}.",
            "Not much: {m} always had time. {san} on move {n} took the longest, with {n2} seconds.",
            "There was no time trouble for {m}. The most time, {n2} seconds, was spent on {san} on move {n}.",
        ],
        "talk_comeback" => &[
            "{M} {m:were|was} losing after {san} on move {n2}. With {san2} on move {n} the game was open again.",
            "The low point was {san} on move {n2}. By {san2} on move {n} {m} {m:were|was} back in it.",
            "From a losing position after {san} on move {n2}, {m} got back into the game with {san2} on move {n}.",
        ],
        "talk_streak" => &[
            "{M} played {count} strong moves in a row, from {san} on move {n2} to {san2} on move {n}.",
            "{Mp} longest run is {count} strong moves, from {san} on move {n2} to {san2} on move {n}.",
            "From {san} on move {n2} to {san2} on move {n}, {m} did not put a foot wrong: {count} strong moves in a row.",
        ],
        "talk_opening" => &[
            "It was the {opening}, and the book ended before {san} on move {n}. At that point {phrase}.",
            "The {opening} followed the book until {san} on move {n}. When it ended, {phrase}.",
            "Theory of the {opening} lasted until {san} on move {n}, and {phrase} there.",
        ],
        "talk_preferred" => &[
            "The engine preferred {san}.",
            "{san} was the engine's choice.",
            "The stronger move was {san}.",
        ],
        _ => &[],
    }
}

fn mentor(key: &str) -> Option<Pool> {
    Some(match key {
        "pos_standing" => &[
            "Take a moment to look at the whole board. The verdict: {phrase}.",
            "Before looking for a move, know where things are: {phrase}.",
            "Start with the big picture. Here {phrase}.",
        ],
        "look_reply" => &[
            "Get into the habit of asking what comes back. Here it is {san2}.",
            "Put yourself in the other chair for a moment: {san2} is the natural reply.",
            "One question is enough: how would {san2} be answered?",
            "Prepare for {san2}, and the next move will be easier.",
            "Take a breath and picture {san2} on the board.",
        ],
        "look_capture" => &[
            "A short question helps: what can be taken now? The answer is {san2}.",
            "Before moving, touch each piece with the eyes. That is how {san2} gets noticed in time.",
            "Try saying the reply out loud before playing. {san2} would have come up.",
            "The clue is a piece without enough help, and {san2} makes use of it.",
        ],
        "look_candidate" => &[
            "Give a second idea a chance before settling. {san} was worth that chance.",
            "What does {san} do that the move played does not? That question is the lesson.",
            "When a move feels natural, look once more. {san} was hiding behind it.",
            "Try to find a reason for {san}. Once it is clear, the pattern stays.",
        ],
        "plan" => &[
            "Begin with {san}. After that, follow the idea through {pv}.",
            "Step by step: {san} first, then {pv}.",
            "Play it through slowly: {san}, and then {pv}.",
        ],
        "if_change" => &[
            "Then {phrase}. As played, {ending}, so {san} is worth understanding.",
            "{san} makes a real difference: {phrase} with it, and {ending} without it.",
            "Picture the board after {san}: {phrase}. Compare that with the move played: {ending}.",
        ],
        "threat_capture" => &[
            "There was a question to answer first: {san2} would have taken the {piece} on {sq}.",
            "{O} had {san2} in mind, and the {piece} on {sq} was the target.",
            "Asking what {o} {o:want|wants} gives {san2}, taking the {piece} on {sq}.",
        ],
        "answered_yes" => &[
            "Yes, {san2} was found. It is a good example of how one of these gets used.",
            "Yes: {san2} came, and the engine would play it too. Remember how it looked.",
            "It was seen. {san2} is the reply to learn from here.",
        ],
        "answered_no" => &[
            "No, and that happens to everyone. {san2} was played, and then {phrase}.",
            "It slipped past {o} as well: {san2} came, and after it {phrase}.",
            "This time it went unnoticed. After {san2} {phrase}. Next time it may not.",
        ],
        "next_safety" => &[
            "Make one small habit of it: before each move, ask which piece is no longer protected.",
            "Picture the move as already played, then look for the piece that is left alone.",
            "Try the question 'what did this piece protect?' for the next ten games. It pays off quickly.",
        ],
        "next_tactic" => &[
            "Ask one question before each move: what is the most annoying reply? Then look for it.",
            "Tactics leave clues: loose pieces, a king without cover, two pieces on one line. Look for the clue, not the trick.",
            "A few puzzles on this theme every day will do more than a long session once a week.",
        ],
        "next_king" => &[
            "Give the king a thought before every plan: is there a check, and is there a way out?",
            "When pieces gather near the king, stop and look at the checks one by one.",
            "An escape square for the king costs one move and saves many worries.",
        ],
        "next_endgame" => &[
            "Endings are learned one pattern at a time. Take this one, and play it out against the engine.",
            "In an ending there is usually time. Bring the king closer before anything else and see what changes.",
            "Ask which pawn will decide the game, and let every move help or stop that pawn.",
        ],
        "next_quiet" => &[
            "When there is no clear plan, ask which piece is unhappy, and help that one.",
            "Name the goal of a move in one short sentence. If that is hard, look for another move.",
            "Leave a little time to doubt the first idea. It is the cheapest way to improve.",
        ],
        "next_brilliant" => &[
            "Trust the calculation, not the fear of giving something up. Look one move past the recapture.",
            "Keep a list of moves like this one. The same pattern will come back in another game.",
            "When something feels possible, give it a minute. Most ideas like this are rejected too early.",
        ],
        "next_great" => &[
            "Remember the feeling: the position asked for care, and care was taken. Slow down there again.",
            "Look for the moment when the easy moves stop working. That is where the good ones are found.",
            "Ask what would go wrong with the second choice. That comparison finds moves like this.",
        ],
        "seen" => &[
            "Yes, and it is useful to know: with {san} on move {n2} {m} {phrase} too. {ending}. Put the two side by side.",
            "Look back at {san} on move {n2}, where {m} {phrase} as well. {ending}.",
            "It did, with {san} on move {n2}, when {m} {phrase}. {ending}. One habit covers both.",
        ],
        "then_convert" => &[
            "With {n} extra points of material there is no hurry. Trade pieces, keep pawns, and stay safe.",
            "{M} {m:have|has} {n} points more, so simple moves are the best ones now.",
            "A lead of {n} points wants calm play. An even trade is a step towards the win.",
        ],
        "talk_turn" => &[
            "Have a look at {san} on move {n}. Before it {phrase}, and after it {ending}. That is the moment to understand.",
            "It happened on move {n}, with {san}. Up to there {phrase}; from there {ending}.",
            "The lesson of the game sits at move {n}. Before {san} {phrase}, and afterwards {ending}.",
        ],
        "talk_high_point" => &[
            "Begin with something to be glad about: {san} on move {n}.",
            "{san} on move {n} is a move to keep in mind. It worked, and it is worth knowing why.",
            "There is a lot to like, above all {san} on move {n}.",
        ],
        "talk_theme" => &[
            "There is a pattern, which is good news, because one habit can fix it. {M} {phrase} {n} times, with ",
            "Look at these together, because {m} {phrase} {n} times: ",
            "{n} moves share one theme, and that is where practice helps most. {M} {phrase} with ",
        ],
        "talk_worst" => &[
            "The most useful move to study is {san} on move {n}, because it cost the most.",
            "Take {san} on move {n}. It cost more than any other move, so it teaches more as well.",
            "One move is worth more attention than the rest: {san} on move {n}.",
        ],
        "talk_topic" => &[
            "Take one topic into the next games: {phrase}.",
            "Practise {phrase} for a while, and leave the rest for later.",
            "A small goal for next time: {phrase}.",
        ],
        "talk_replay" => &[
            "Go back to move {n}, just before {san}. Sit with it for a while, and only then look at the answer.",
            "Try move {n} again, before {san} was played. What is the first question to ask there?",
            "Replay the position before {san} on move {n}. Finding the better move alone is worth ten explanations.",
        ],
        "talk_clock" => &[
            "From {san} on move {n} {m} had under half a minute, and that makes every decision harder.",
            "The clock was down to less than half a minute at {san} on move {n}, so judge {mp} later moves kindly.",
            "At {san} on move {n} there was under half a minute left for {m}. That is when simple moves help most.",
        ],
        "talk_comeback" => &[
            "By not giving up. After {san} on move {n2} {m} {m:were|was} losing, and with {san2} on move {n} the game was open again.",
            "It took patience: {m} {m:were|was} losing after {san} on move {n2}, kept going, and got the chance around {san2} on move {n}.",
            "After {san} on move {n2} it looked lost for {m}. {M} kept going, and with {san2} on move {n} it was a game again.",
        ],
        "talk_streak" => &[
            "This deserves a compliment: {m} played {count} strong moves in a row, from {san} on move {n2} to {san2} on move {n}.",
            "Look at the stretch from {san} on move {n2} to {san2} on move {n}. {M} made {count} good decisions, one after the other.",
            "{M} played {count} strong moves in a row, starting with {san} on move {n2} and ending with {san2} on move {n}. That is what steady play looks like.",
        ],
        _ => return None,
    })
}

fn tactician(key: &str) -> Option<Pool> {
    Some(match key {
        "pos_standing" => &[
            "Here is the score: {phrase}!",
            "Quick verdict: {phrase}!",
            "Look at that, {phrase}!",
        ],
        "pos_best" => &[
            "{san}! That is the engine's first shot.",
            "Go for {san}! The engine has it on top.",
            "The move is {san}, straight from the top of the engine's list!",
        ],
        "look_reply" => &[
            "What hits back? {san2}!",
            "Forcing replies first, then the rest. The engine likes {san2}.",
            "Have an answer to {san2} loaded and ready!",
            "The reply to calculate is {san2}. Go one move deeper than that!",
            "Watch for {san2}. That is where the next fight is!",
        ],
        "look_capture" => &[
            "Checks, captures, threats, every single move! {san2} is the capture that hurts.",
            "Look at the board from the other side and grab something. {san2}!",
            "Loose pieces drop off! {san2} is the proof.",
            "Scan the captures: {san2} jumps right out!",
        ],
        "look_candidate" => &[
            "Look for the most active move on the board. {san} is a candidate!",
            "Which move asks the biggest question? The engine says {san}!",
            "Keep hunting after the first idea. {san} was there!",
            "Compare how much each move attacks, and put {san} on the list!",
        ],
        "plan" => &[
            "Fire off {san}, then {pv}!",
            "{san} first! The line runs {pv}.",
            "Here is the sequence: {san}, then {pv}!",
        ],
        "if_change" => &[
            "Big difference! With {san} {phrase}, and as played {ending}.",
            "Then {phrase}! {san} was the shot, because as played {ending}.",
            "{san}, and {phrase}! Instead {ending}.",
        ],
        "threat_capture" => &[
            "{san2} was in the air, hitting the {piece} on {sq}!",
            "Watch the {piece} on {sq}: {san2} was coming!",
            "{O} had {san2} lined up against the {piece} on {sq}!",
        ],
        "answered_yes" => &[
            "Yes! {san2} came straight back, and it is the best shot.",
            "Spotted! {san2} is exactly what the engine wanted.",
            "It was found: {san2}, right on target!",
        ],
        "answered_no" => &[
            "No! {san2} was played instead, and after that {phrase}.",
            "Missed it! After {san2} {phrase}.",
            "The shot stayed in the barrel: {san2} came, and then {phrase}!",
        ],
        "next_safety" => &[
            "Hunt for loose pieces, on both sides, every move! They are what tactics feed on.",
            "Imagine a quick raid: if {o} could move twice, what would go?",
            "Whenever a piece moves, look at what it stopped guarding. That is where the shot comes from!",
        ],
        "next_tactic" => &[
            "Checks, captures, threats, for both sides, before every move! It takes ten seconds.",
            "Draw the lines: which pieces stand on one file, one rank, one diagonal? That is where it strikes!",
            "Look two moves deep into every capture. The trick usually sits on the second one!",
        ],
        "next_king" => &[
            "Look at every check, even the crazy ones! One of them may be the end.",
            "Count the escape squares! None left means alarm.",
            "Trace the lines to the king: files, diagonals, knight jumps. An open line there comes first!",
        ],
        "next_endgame" => &[
            "Endings have tactics too! Look for promotions, checks and forks first.",
            "Count the pawn race move by move, and include the checks!",
            "Calculate, do not guess! With so few pieces the line can be seen to the end.",
        ],
        "next_quiet" => &[
            "No shot on the board? Then build one: aim another piece at the king!",
            "Ask which move creates a threat. A move with a threat beats a move without one more often than not!",
            "Look at the forcing moves first, even in a quiet position. Then the slow ones!",
        ],
        "next_brilliant" => &[
            "Look at the moves that seem impossible! Imagine a piece gone and see what opens.",
            "When the king is short of squares, look at every sacrifice near it!",
            "Do not stop at 'it can be taken'! Ask what happens after it is taken.",
        ],
        "next_great" => &[
            "Feel the tension! When everything hangs together by one move, find that move.",
            "Ask which move keeps the initiative. Often there is just one!",
            "Forcing moves first, compare the results, take the best. It takes a minute and finds a lot!",
        ],
        "seen" => &[
            "Yes! {san} on move {n2}: {m} {phrase} there too. {ending}.",
            "Seen it! It was {san} on move {n2}, when {m} {phrase}. {ending}.",
            "Same trick, move {n2}: with {san} {m} {phrase}! {ending}.",
        ],
        "then_convert" => &[
            "{n} points up! Keep the threats coming and trade when it is even.",
            "{M} {m:have|has} {n} points more on the board, so every trade shuts down a counterattack!",
            "{n} extra points! Stay alert for tricks, and swap pieces off.",
        ],
        "talk_turn" => &[
            "Move {n}, {san}! Before it {phrase}, after it {ending}.",
            "Right here: {san} on move {n}! A move earlier {phrase}, and now {ending}.",
            "Boom, {san} on move {n}! Until then {phrase}, and then {ending}.",
        ],
        "talk_high_point" => &[
            "{san} on move {n}! That is the one to show around.",
            "The highlight reel starts with {san} on move {n}!",
            "Look at {san} on move {n} again. What a moment!",
        ],
        "talk_theme" => &[
            "One trick kept working against {m}! {M} {phrase} {n} times: ",
            "{n} times the same story! {M} {phrase} with ",
            "Here is the leak: {m} {phrase} {n} times, with ",
        ],
        "talk_worst" => &[
            "{san} on move {n}! Nothing else cost {m} as much.",
            "The big one was {san} on move {n}!",
            "Go straight to {san} on move {n}, the most expensive move for {m}!",
        ],
        "talk_topic" => &[
            "Target for the next puzzles: {phrase}!",
            "Drill {phrase}, and drill it again!",
            "Sharpen one thing: {phrase}!",
        ],
        "talk_replay" => &[
            "Move {n}, just before {san}! Find the shot without help.",
            "Load the position before {san} on move {n} and hunt for something better!",
            "Back to move {n}! There was more in it than {san}.",
        ],
        "talk_clock" => &[
            "Tick, tock! At {san} on move {n} {m} had less than half a minute.",
            "Scramble time from {san} on move {n}, with under half a minute left for {m}!",
            "{Mp} clock was burning at {san} on move {n}: less than half a minute!",
        ],
        "talk_comeback" => &[
            "What a turnaround! {M} {m:were|was} losing after {san} on move {n2}, and {san2} on move {n} blew it open again.",
            "Losing after {san} on move {n2}, alive again with {san2} on move {n}: {m} kept fighting!",
            "Never count {m} out! Down after {san} on move {n2}, back with {san2} on move {n}.",
        ],
        "talk_streak" => &[
            "On fire! {M} played {count} strong moves in a row, {san} on move {n2} through {san2} on move {n}.",
            "{count} strong ones in a row for {m}! It starts with {san} on move {n2} and runs to {san2} on move {n}.",
            "From {san} on move {n2} to {san2} on move {n}, {m} hit {count} strong moves without a break!",
        ],
        _ => return None,
    })
}

fn strategist(key: &str) -> Option<Pool> {
    Some(match key {
        "pos_standing" => &[
            "Weighing everything up, {phrase}.",
            "On balance, {phrase}.",
            "Taken as a whole, {phrase}.",
        ],
        "look_reply" => &[
            "Consider what {o} {o:want|wants} from the position. {san2} is the move that serves it.",
            "The position now invites {san2}. Decide how to meet it.",
            "A plan only works if it survives the reply, which here is {san2}.",
            "Think about where the pieces go after {san2}.",
            "{san2} is the move that fits {op} position best.",
        ],
        "look_capture" => &[
            "Look at which pieces protect each other. The chain had a gap, and {san2} goes through it.",
            "A position holds together through its defenders. {san2} shows which one was missing.",
            "Before improving a piece, make sure the others can spare it. {san2} is the reason.",
            "Coordination comes first: {san2} works because the pieces do not support each other.",
        ],
        "look_candidate" => &[
            "Ask which piece could do more. The engine's answer is {san}.",
            "Compare what the two moves leave behind on the board. {san} leaves the better position.",
            "Think in terms of squares and pawns, and {san} becomes a natural candidate.",
            "What does the position need? The engine suggests {san}.",
        ],
        "plan" => &[
            "The idea begins with {san} and unfolds with {pv}.",
            "First {san}, and the pieces find their places after {pv}.",
            "The position calls for {san}. From there it develops with {pv}.",
        ],
        "if_change" => &[
            "The game takes another course: with {san} {phrase}, whereas as played {ending}.",
            "{san} leads to a different kind of position, one where {phrase}. As played, {ending}.",
            "Then {phrase}. The move played leads elsewhere, and there {ending}.",
        ],
        "threat_capture" => &[
            "{O} {o:were|was} aiming at the {piece} on {sq}, with {san2} to follow.",
            "The pressure was on the {piece} on {sq}, and {san2} would have used it.",
            "{Op} pieces were pointed at {sq}: {san2} would have taken the {piece}.",
        ],
        "answered_yes" => &[
            "Yes. {san2} is the consistent reply, and the engine agrees.",
            "It was understood: {san2} followed, which is what the position asked for.",
            "{O} answered with {san2}, the move that fits best.",
        ],
        "answered_no" => &[
            "No. {san2} followed a different idea, and after it {phrase}.",
            "The chance went by: {san2} was played, and then {phrase}.",
            "{O} went another way with {san2}, after which {phrase}.",
        ],
        "next_safety" => &[
            "See the pieces as a network. Before one moves, ask who takes over its duties.",
            "Keep the pieces in contact with each other. A piece on its own needs a reason to be there.",
            "Improve the least protected piece first, and the tactics against it disappear.",
        ],
        "next_tactic" => &[
            "Tactics grow out of loose coordination. Ask which two pieces depend on the same defender.",
            "Before a quiet move, look at the open lines and what stands on them.",
            "When the pieces come into contact, put the plan aside for one move and calculate.",
        ],
        "next_king" => &[
            "The pawns in front of the king are its house. Ask what each pawn move there opens.",
            "Compare how many pieces attack the king with how many defend it. The balance tells when to act.",
            "Secure the king before starting something on the other side of the board.",
        ],
        "next_endgame" => &[
            "In endings the king is a strong piece. Plan its route before moving anything else.",
            "Think in schemes: where should the king and the pawns stand in five moves?",
            "Decide which pawns matter, and trade the ones that do not.",
        ],
        "next_quiet" => &[
            "Look at the pawn structure. It says on which side of the board the play belongs.",
            "Find the worst placed piece and give it a better square. That is a plan in itself.",
            "Ask what the position will look like in five moves, and choose the move that leads there.",
        ],
        "next_brilliant" => &[
            "Material is one part of a position. Weigh it against active pieces and an open king.",
            "When every piece is better placed than its counterpart, look for the break that proves it.",
            "A sacrifice is a trade: ask what the material buys, and whether it lasts.",
        ],
        "next_great" => &[
            "Moments like this come when the structure is about to change. Notice the tension early.",
            "Ask what each candidate does to the whole position, not only to one piece.",
            "When both sides have a plan, the move that serves one and stops the other stands out.",
        ],
        "seen" => &[
            "It did. With {san} on move {n2} {m} {phrase} as well. {ending}. It is a theme of this game.",
            "Yes, and it connects: at {san} on move {n2} {m} {phrase} too. {ending}.",
            "The same weakness showed with {san} on move {n2}, when {m} {phrase}. {ending}.",
        ],
        "then_convert" => &[
            "With {n} points more, the plan is to simplify: fewer pieces, same advantage.",
            "The extra {n} points weigh more as the board empties, so even trades favour {m}.",
            "{M} can now play for the ending. A lead of {n} points grows with every trade.",
        ],
        "talk_turn" => &[
            "With {san} on move {n} the game changed its course. Until then {phrase}, and afterwards {ending}.",
            "The position became a different one at move {n}, with {san}. Before that {phrase}; after that {ending}.",
            "Follow the game up to {san} on move {n}. So far {phrase}. From there on {ending}.",
        ],
        "talk_high_point" => &[
            "The best idea of the game was {san} on move {n}.",
            "{san} on move {n} shows good understanding of the position.",
            "Everything came together with {san} on move {n}.",
        ],
        "talk_theme" => &[
            "One weakness runs through the game: {m} {phrase} {n} times, with ",
            "The errors have something in common. {M} {phrase} {n} times: ",
            "Seen as a whole, one theme returns {n} times. {M} {phrase} with ",
        ],
        "talk_worst" => &[
            "The position suffered most from {san} on move {n}.",
            "{san} on move {n} left the deepest mark on {mp} position.",
            "What {m} had built up was damaged most by {san} on move {n}.",
        ],
        "talk_topic" => &[
            "In the long run, {phrase} will bring the most.",
            "A plan for the coming weeks: {phrase}.",
            "The part of the game to develop is {phrase}.",
        ],
        "talk_replay" => &[
            "Return to the position before {san} on move {n}, and decide on a plan before deciding on a move.",
            "Study move {n}, just before {san}. Which piece wants a better square there?",
            "The position before {san} on move {n} is rich enough to think about for a while.",
        ],
        "talk_clock" => &[
            "From {san} on move {n} {m} had under half a minute, which leaves no room for plans.",
            "Time became part of the position at {san} on move {n}: less than half a minute for {m}.",
            "The thinking time had been used up by {san} on move {n}, with under half a minute left for {m}.",
        ],
        "talk_comeback" => &[
            "By rebuilding. The position was losing for {m} after {san} on move {n2}, and by {san2} on move {n} it was playable again.",
            "{Mp} position held together after {san} on move {n2}, although it was losing, and {san2} on move {n} restored it.",
            "Between {san} on move {n2} and {san2} on move {n}, {m} turned a losing position into a playable one.",
        ],
        "talk_streak" => &[
            "From {san} on move {n2} to {san2} on move {n} {m} followed one thread: {count} strong moves in a row.",
            "The most consistent phase runs from {san} on move {n2} to {san2} on move {n}, with {count} strong moves in a row for {m}.",
            "{M} played {count} moves in a row that fit the position, {san} on move {n2} being the first and {san2} on move {n} the last.",
        ],
        _ => return None,
    })
}

fn competitor(key: &str) -> Option<Pool> {
    Some(match key {
        "pos_standing" => &[
            "The scoreboard says it: {phrase}.",
            "Know the score first: {phrase}.",
            "Where the points are heading: {phrase}.",
        ],
        "look_reply" => &[
            "Assume the best reply: {san2}. Plan for that one.",
            "{san2} is what a strong player would answer. Be ready.",
            "Do not spend a point on a surprise: {san2} is coming.",
            "The critical reply is {san2}. Everything else is a bonus.",
            "Budget some time for {san2}.",
        ],
        "look_capture" => &[
            "Check the price before moving: {san2} is what it costs.",
            "Points go this way. Look for {san2} and moves like it before anything else.",
            "Material decides most games. {san2} takes some.",
            "A five-second check of the captures finds {san2}.",
        ],
        "look_candidate" => &[
            "Compare two moves, not one with nothing. The other was {san}.",
            "The better result was behind {san}. Ask what it does.",
            "One more candidate costs seconds and saves points. Here it was {san}.",
            "{san} scores higher. Find out why, and it is worth points next time.",
        ],
        "plan" => &[
            "{san}, then {pv}. That is the efficient way.",
            "The winning percentage is in {san}, followed by {pv}.",
            "Play {san} and go on with {pv}.",
        ],
        "if_change" => &[
            "That is the price of this move: with {san} {phrase}, and as played {ending}.",
            "With {san} {phrase}. The scoreboard after the move played: {ending}.",
            "{san} was worth it: {phrase}. As played, {ending}.",
        ],
        "threat_capture" => &[
            "There was a bill on the table: {san2}, for the {piece} on {sq}.",
            "{O} {o:were|was} about to cash in with {san2}, taking the {piece} on {sq}.",
            "At stake was the {piece} on {sq}, with {san2} next.",
        ],
        "answered_yes" => &[
            "Yes. {san2}, and the points were collected.",
            "Yes: {san2} was played, the best on offer.",
            "{O} did not let it go. {san2} is the top reply.",
        ],
        "answered_no" => &[
            "No. {san2} was played, and after that {phrase}. A free pass.",
            "Not cashed in: {san2}, and then {phrase}.",
            "{O} left it on the table with {san2}. After that {phrase}.",
        ],
        "next_safety" => &[
            "Run the same check every time: my move, the captures, what is left unguarded. It is worth more points than any opening.",
            "Loose pieces decide a lot of games. Spend five seconds per move on them.",
            "If a piece has no defender, that is a debt. Pay it before starting something new.",
        ],
        "next_tactic" => &[
            "When the position gets sharp, that is where the clock should go. Save time elsewhere.",
            "Assume {o} {o:see|sees} everything. If the move still stands, play it.",
            "One forcing reply overlooked can cost a whole point. Check them first, every time.",
        ],
        "next_king" => &[
            "Nothing costs more than the king. Look at the checks before counting pawns.",
            "Rule for tight games: no move without a look at the back rank and the open lines.",
            "If the king has one escape square, treat it as an emergency.",
        ],
        "next_endgame" => &[
            "Half points are won and lost in endings. Learn the basic ones and stop guessing.",
            "Keep some time for the ending. Accuracy counts double there.",
            "Before each trade, ask whether the ending is a win, a draw or a loss. Then decide.",
        ],
        "next_quiet" => &[
            "In a quiet position, take the move that keeps the most options and costs the least time.",
            "If two moves look equal, pick the one that is easier to play next.",
            "Small edges add up. Look for the move that gives {o} the harder decision.",
        ],
        "next_brilliant" => &[
            "Calculate the return before paying. If the line pays back, do it without hesitation.",
            "Chances like this decide games. When the king is short of squares, take the time to look.",
            "Check the worst case first. If that is acceptable, the sacrifice is a good bet.",
        ],
        "next_great" => &[
            "Know when a move is worth the time. This was one of those moments.",
            "When the second choice costs points, spend the clock. That is what it is for.",
            "Critical positions are few. Recognise them, and the result follows.",
        ],
        "seen" => &[
            "Yes, paid for once already: {san} on move {n2}, when {m} {phrase}. {ending}.",
            "Second entry on the bill. With {san} on move {n2} {m} {phrase} too. {ending}.",
            "Yes. See {san} on move {n2}, when {m} {phrase}. {ending}.",
        ],
        "then_convert" => &[
            "{n} points up. Trade down and take the result.",
            "{M} {m:lead|leads} by {n} points of material. No adventures, just trades.",
            "A lead of {n} points is enough. Simplify and watch the clock.",
        ],
        "talk_turn" => &[
            "The result was decided around move {n}, with {san}. Before it {phrase}; after it {ending}.",
            "{san}, move {n}. Going in, {phrase}. Coming out, {ending}.",
            "Look at the score around {san} on move {n}: {phrase} before, and {ending} after.",
        ],
        "talk_high_point" => &[
            "The most valuable move was {san} on move {n}.",
            "{san} on move {n} earned its keep.",
            "Best return of the game: {san} on move {n}.",
        ],
        "talk_theme" => &[
            "The points went the same way {n} times. {M} {phrase} with ",
            "One leak, {n} payments: {m} {phrase} with ",
            "Close this one first. {M} {phrase} {n} times: ",
        ],
        "talk_worst" => &[
            "The biggest item on the bill is {san} on move {n}.",
            "{san} on move {n} cost {m} more than any other move.",
            "Start where it hurt most: {san} on move {n}.",
        ],
        "talk_topic" => &[
            "Best return on training time: {phrase}.",
            "Fix {phrase} first. The rest can wait.",
            "The cheapest way to more points is {phrase}.",
        ],
        "talk_replay" => &[
            "Move {n}, just before {san}. That position was worth the most, so play it again.",
            "Replay move {n} instead of {san}, with a clock running.",
            "The one with the most points in it: the position before {san} on move {n}.",
        ],
        "talk_clock" => &[
            "At {san} on move {n} {m} had under half a minute left. From there the clock had a say in every move.",
            "Half a minute is not much, and {m} had less than that from {san} on move {n}.",
            "The time budget ran out at {san} on move {n}, with less than half a minute left for {m}.",
        ],
        "talk_comeback" => &[
            "{M} {m:were|was} losing after {san} on move {n2}, stayed in it, and had real chances again with {san2} on move {n}.",
            "The point looked gone after {san} on move {n2}. With {san2} on move {n} {m} got back into the running.",
            "It pays to make them prove it: losing after {san} on move {n2}, back in contention with {san2} on move {n}. That was {m}.",
        ],
        "talk_streak" => &[
            "{count} strong moves in a row for {m}, {san} on move {n2} to {san2} on move {n}. That is winning form.",
            "The most productive stretch for {m}: {count} strong moves, from {san} on move {n2} to {san2} on move {n}.",
            "{san} on move {n2} to {san2} on move {n}, {count} strong moves for {m} with next to nothing given away.",
        ],
        _ => return None,
    })
}
