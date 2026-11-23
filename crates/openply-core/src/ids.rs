//! Game identity, byte-compatible with OpenSkak's `src/core/ids.ts`, so a game pushed by the
//! extension, imported from an API and pasted as PGN dedupes to one record.
//!
//! Rules (port exactly, including the hash): server id from the `[Link]`/`[Site]` URL when it
//! names one (`chesscom:<digits>`, `lichess:<8 chars>`), else `pgn:<hashString(canonicalKey)>`.
//! The content key covers players, date, result, start FEN and the SAN sequence; comments, NAGs
//! and annotations are excluded. Golden cases generated from the TypeScript implementation live
//! in `spec/link/fixtures/ids/`.

use crate::{Game, Source};

/// Inputs to the content hash, already normalized as OpenSkak normalizes them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CanonicalKey {
    pub white: String,
    pub black: String,
    /// `YYYY.MM.DD` as in the PGN `[Date]` header, or empty when unknown.
    pub date: String,
    pub result: String,
    pub initial_fen: String,
    pub sans: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameIdentity {
    pub id: String,
    pub source: Source,
    pub external_id: Option<String>,
    pub alternate_ids: Vec<String>,
}

/// OpenSkak's `hashString`: dependency-free 96-bit content hash rendered as 24 hex chars.
pub fn hash_string(value: &str) -> String {
    let _ = value;
    unimplemented!("lane A: port hashString/hash32 from openskak src/core/ids.ts exactly")
}

/// OpenSkak's canonical key string for content ids.
pub fn canonical_key_string(key: &CanonicalKey) -> String {
    let _ = key;
    unimplemented!("lane A")
}

/// `pgn:<hash>` content id.
pub fn content_game_id(key: &CanonicalKey) -> String {
    format!("pgn:{}", hash_string(&canonical_key_string(key)))
}

/// Server reference from a `[Link]` or `[Site]` URL, if it names a chess.com or Lichess game.
pub fn link_reference(url: &str) -> Option<(Source, String)> {
    let _ = url;
    unimplemented!("lane A")
}

/// Full identity: server id when known, else content id; alternate ids include the content id
/// variants OpenSkak would have used (dated and undated).
pub fn derive_identity(link: Option<&str>, key: &CanonicalKey) -> GameIdentity {
    let _ = (link, key);
    unimplemented!("lane A")
}

/// Content ids a stored game may also be known under (OpenSkak `contentGameIdsForStoredGame`).
pub fn content_ids_for_game(game: &Game) -> Vec<String> {
    let _ = game;
    unimplemented!("lane A")
}
