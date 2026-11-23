//! Canonical move classes (docs/review-spec.md section 3). Labels shown to the user are
//! customizable; logic, storage and exports always use [`MoveClass::id`].

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MoveClass {
    Brilliant,
    Great,
    Best,
    Excellent,
    Good,
    Book,
    Inaccuracy,
    Mistake,
    Miss,
    Blunder,
    Forced,
}

impl MoveClass {
    /// Summary-table order (chess.com order, Forced last).
    pub const ALL: [MoveClass; 11] = [
        MoveClass::Brilliant,
        MoveClass::Great,
        MoveClass::Best,
        MoveClass::Excellent,
        MoveClass::Good,
        MoveClass::Book,
        MoveClass::Inaccuracy,
        MoveClass::Mistake,
        MoveClass::Miss,
        MoveClass::Blunder,
        MoveClass::Forced,
    ];

    pub fn id(self) -> &'static str {
        match self {
            MoveClass::Brilliant => "brilliant",
            MoveClass::Great => "great",
            MoveClass::Best => "best",
            MoveClass::Excellent => "excellent",
            MoveClass::Good => "good",
            MoveClass::Book => "book",
            MoveClass::Inaccuracy => "inaccuracy",
            MoveClass::Mistake => "mistake",
            MoveClass::Miss => "miss",
            MoveClass::Blunder => "blunder",
            MoveClass::Forced => "forced",
        }
    }

    pub fn from_id(id: &str) -> Option<MoveClass> {
        MoveClass::ALL.into_iter().find(|c| c.id() == id)
    }

    /// chess.com's default display name. Users may override it (settings `class_labels`).
    pub fn default_label(self) -> &'static str {
        match self {
            MoveClass::Brilliant => "Brilliant",
            MoveClass::Great => "Great",
            MoveClass::Best => "Best",
            MoveClass::Excellent => "Excellent",
            MoveClass::Good => "Good",
            MoveClass::Book => "Book",
            MoveClass::Inaccuracy => "Inaccuracy",
            MoveClass::Mistake => "Mistake",
            MoveClass::Miss => "Miss",
            MoveClass::Blunder => "Blunder",
            MoveClass::Forced => "Forced",
        }
    }

    /// Annotation glyph used in exported PGN (NAG-compatible), when one exists.
    pub fn annotation(self) -> Option<&'static str> {
        match self {
            MoveClass::Brilliant => Some("!!"),
            MoveClass::Great => Some("!"),
            MoveClass::Inaccuracy => Some("?!"),
            MoveClass::Mistake => Some("?"),
            MoveClass::Blunder => Some("??"),
            _ => None,
        }
    }

    /// Retry is offered only for errors (spec 3.1); the caller also checks a strictly better move
    /// exists.
    pub fn retry_eligible(self) -> bool {
        matches!(
            self,
            MoveClass::Inaccuracy | MoveClass::Mistake | MoveClass::Miss | MoveClass::Blunder
        )
    }

    /// Classes that make a move a "key move" (reviewed by `Next key move`).
    pub fn is_key(self) -> bool {
        matches!(
            self,
            MoveClass::Brilliant
                | MoveClass::Great
                | MoveClass::Mistake
                | MoveClass::Miss
                | MoveClass::Blunder
        )
    }

    /// Positive classes are never styled or worded as punishment.
    pub fn is_positive(self) -> bool {
        matches!(
            self,
            MoveClass::Brilliant
                | MoveClass::Great
                | MoveClass::Best
                | MoveClass::Excellent
                | MoveClass::Good
                | MoveClass::Book
        )
    }
}
