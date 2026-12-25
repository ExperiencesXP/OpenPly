//! Grammatical player references for the coach: "you" / "your opponent", neutral "White" / "Black",
//! or the players' own usernames.

use openply_core::{Color, Game};
use serde::{Deserialize, Serialize};

/// How the coach refers to the two players in move notes and the game summary.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CoachAddressing {
    /// Call the archive owner "you" and the other player "your opponent".
    /// Falls back to "White" / "Black" when neither or both sides are the owner (`game.user_color == None`).
    #[default]
    You,
    /// Always use neutral "White" and "Black" for both players.
    Colors,
    /// Use both players' names from the game, falling back to "White" / "Black" if blank or ambiguous.
    Names,
}

/// What the coach calls a player. Languages differ in the grammar of each.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum ActorKind {
    You,
    Opponent,
    White,
    Black,
    /// A player's own name, written as it is.
    #[default]
    Name,
}

/// Grammatical forms for one side of the board.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Actor {
    pub kind: ActorKind,
    /// True only when referring to the player in second person ("you").
    pub is_you: bool,
    /// Mid-sentence subject/object form: `"you"`, `"your opponent"`, `"White"`, `"Morphy"`.
    pub lower: String,
    /// Sentence-initial subject form: `"You"`, `"Your opponent"`, `"White"`, `"Morphy"`.
    pub cap: String,
    /// Mid-sentence possessive determiner: `"your"`, `"your opponent's"`, `"White's"`, `"Morphy's"`.
    pub poss_lower: String,
    /// Sentence-initial possessive determiner: `"Your"`, `"Your opponent's"`, `"White's"`, `"Morphy's"`.
    pub poss_cap: String,
    /// Predicative possessive pronoun (`"the advantage was …"`): `"yours"`, `"your opponent's"`, `"White's"`, `"Morphy's"`.
    pub pred_poss: String,
}

impl Actor {
    pub(crate) fn you() -> Self {
        Self {
            kind: ActorKind::You,
            is_you: true,
            lower: "you".to_string(),
            cap: "You".to_string(),
            poss_lower: "your".to_string(),
            poss_cap: "Your".to_string(),
            pred_poss: "yours".to_string(),
        }
    }

    pub(crate) fn opponent() -> Self {
        Self {
            kind: ActorKind::Opponent,
            is_you: false,
            lower: "your opponent".to_string(),
            cap: "Your opponent".to_string(),
            poss_lower: "your opponent's".to_string(),
            poss_cap: "Your opponent's".to_string(),
            pred_poss: "your opponent's".to_string(),
        }
    }

    pub(crate) fn color(side: Color) -> Self {
        let (kind, name) = match side {
            Color::White => (ActorKind::White, "White"),
            Color::Black => (ActorKind::Black, "Black"),
        };
        Self {
            kind,
            ..Self::named(name)
        }
    }

    pub(crate) fn named(name: &str) -> Self {
        if name.eq_ignore_ascii_case("you") {
            return Self::you();
        }
        let poss = if name.ends_with('\'') || name.ends_with('’') {
            name.to_string()
        } else {
            format!("{name}'s")
        };
        Self {
            kind: ActorKind::Name,
            is_you: false,
            lower: name.to_string(),
            cap: name.to_string(),
            poss_lower: poss.clone(),
            poss_cap: poss.clone(),
            pred_poss: poss,
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.lower.is_empty()
    }

    pub(crate) fn verb<'a>(&self, second_person: &'a str, third_singular: &'a str) -> &'a str {
        if self.is_you {
            second_person
        } else {
            third_singular
        }
    }
}

/// Resolved actors for White and Black for one game and addressing mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Perspective {
    pub white: Actor,
    pub black: Actor,
}

impl Perspective {
    pub(crate) fn for_game(game: &Game, addressing: CoachAddressing) -> Self {
        match addressing {
            CoachAddressing::You => match game.user_color {
                Some(Color::White) => Self {
                    white: Actor::you(),
                    black: Actor::opponent(),
                },
                Some(Color::Black) => Self {
                    white: Actor::opponent(),
                    black: Actor::you(),
                },
                None => Self::colors(),
            },
            CoachAddressing::Colors => Self::colors(),
            CoachAddressing::Names => {
                let w = usable_name(&game.white.name);
                let b = usable_name(&game.black.name);
                if let (Some(wn), Some(bn)) = (w, b)
                    && wn.eq_ignore_ascii_case(bn)
                {
                    return Self::colors();
                }
                Self {
                    white: w
                        .map(Actor::named)
                        .unwrap_or_else(|| Actor::color(Color::White)),
                    black: b
                        .map(Actor::named)
                        .unwrap_or_else(|| Actor::color(Color::Black)),
                }
            }
        }
    }

    pub(crate) fn colors() -> Self {
        Self {
            white: Actor::color(Color::White),
            black: Actor::color(Color::Black),
        }
    }

    pub(crate) fn of(&self, color: shakmaty::Color) -> &Actor {
        match color {
            shakmaty::Color::White => &self.white,
            shakmaty::Color::Black => &self.black,
        }
    }

    pub(crate) fn of_core(&self, color: Color) -> &Actor {
        match color {
            Color::White => &self.white,
            Color::Black => &self.black,
        }
    }
}

fn usable_name(raw: &str) -> Option<&str> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed == "?"
        || trimmed == "-"
        || trimmed.eq_ignore_ascii_case("unknown")
        || trimmed.eq_ignore_ascii_case("n/a")
    {
        return None;
    }
    Some(trimmed)
}
