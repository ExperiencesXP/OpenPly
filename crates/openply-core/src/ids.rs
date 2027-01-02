//! Game identity, byte-compatible with OpenSkak's `src/core/ids.ts`, so a game pushed by the
//! extension, imported from an API and pasted as PGN dedupes to one record.
//!
//! Rules (port exactly, including the hash): server id from the `[Link]`/`[Site]` URL when it
//! names one (`chesscom:<digits>`, `lichess:<8 chars>`), else `pgn:<hashString(canonicalKey)>`.
//! The content key covers players, date, result, start FEN and the SAN sequence; comments, NAGs
//! and annotations are excluded. Golden cases generated from the TypeScript implementation live
//! in `spec/link/fixtures/ids/`.

use std::sync::LazyLock;

use regex::Regex;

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

/// Whether a Chess.com game URL or typed id names a live or daily game (separate numeric id spaces).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChessComGameKind {
    Live,
    Daily,
}

/// The whole segment: since December 2026 Chess.com also writes `/game/live/<uuid>`, and the digits
/// such a uuid starts with are no game number.
static CHESSCOM_GAME_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)/game/(live|daily)/(\d+)(?:/|$)").expect("valid regex"));
static CHESSCOM_UUID_PATH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)/game/(?:live|daily)/([0-9a-f]{8}(?:-[0-9a-f]{4}){3}-[0-9a-f]{12})(?:/|$)")
        .expect("valid regex")
});
static NUMERIC_SEGMENT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"/(\d{4,})/?$").expect("valid regex"));
static LICHESS_GAME_PATH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^/(?:game/)?([A-Za-z0-9]{8,12})(?:/|$)").expect("valid regex"));

/// OpenSkak's `hashString`: dependency-free 96-bit content hash rendered as 24 hex chars.
pub fn hash_string(value: &str) -> String {
    let parts = [
        hash32(value, 0x811c_9dc5),
        hash32(value, 0x9e37_79b9),
        hash32(value, 0x85eb_ca6b),
    ];
    let mut out = String::with_capacity(24);
    for part in parts {
        out.push_str(&format!("{part:08x}"));
    }
    out
}

/// OpenSkak's canonical key string for content ids.
pub fn canonical_key_string(key: &CanonicalKey) -> String {
    format!(
        "white:{}|black:{}|date:{}|result:{}|fen:{}|moves:{}",
        normalize_name(&key.white),
        normalize_name(&key.black),
        key.date,
        key.result,
        key.initial_fen,
        key.sans.join(" ")
    )
}

/// `pgn:<hash>` content id.
pub fn content_game_id(key: &CanonicalKey) -> String {
    format!("pgn:{}", hash_string(&canonical_key_string(key)))
}

/// Server reference from a `[Link]` or `[Site]` URL, if it names a chess.com or Lichess game.
pub fn link_reference(url: &str) -> Option<(Source, String)> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (host, path) = split_url(trimmed)?;

    let is_host = |domain: &str| host == domain || host.ends_with(&format!(".{domain}"));

    if is_host("chess.com") {
        if let Some(caps) = CHESSCOM_GAME_PATH.captures(&path) {
            return Some((Source::ChessCom, caps[2].to_string()));
        }
        if let Some(caps) = NUMERIC_SEGMENT.captures(&path) {
            return Some((Source::ChessCom, caps[1].to_string()));
        }
        return None;
    }

    if is_host("lichess.org") {
        if let Some(caps) = LICHESS_GAME_PATH.captures(&path) {
            return Some((Source::Lichess, caps[1].to_lowercase()));
        }
        return None;
    }

    None
}

/// Extracts `(kind, digits)` from a Chess.com `/game/live/<digits>` or `/game/daily/<digits>` URL.
pub fn chesscom_typed_link(url: &str) -> Option<(ChessComGameKind, String)> {
    let trimmed = url.trim();
    if trimmed.is_empty() {
        return None;
    }
    let (host, path) = split_url(trimmed)?;
    if host != "chess.com" && !host.ends_with(".chess.com") {
        return None;
    }
    let caps = CHESSCOM_GAME_PATH.captures(&path)?;
    let kind = if caps[1].eq_ignore_ascii_case("daily") {
        ChessComGameKind::Daily
    } else {
        ChessComGameKind::Live
    };
    Some((kind, caps[2].to_string()))
}

/// For a Chess.com link that names its game by uuid: the uuid, and the id versions up to 0.3.0-4
/// gave such a game, which is the digits the uuid starts with (`None` when it starts with a letter).
pub(crate) fn chesscom_uuid_link(url: &str) -> Option<(String, Option<String>)> {
    let (host, path) = split_url(url.trim())?;
    if host != "chess.com" && !host.ends_with(".chess.com") {
        return None;
    }
    let uuid = CHESSCOM_UUID_PATH.captures(&path)?[1].to_lowercase();
    let digits = uuid.bytes().take_while(u8::is_ascii_digit).count();
    let old_id = (digits > 0).then(|| format!("chesscom:{}", &uuid[..digits]));
    Some((uuid, old_id))
}

/// Parses a numeric Chess.com game id into `(explicit_kind, digits)`:
/// - `chesscom:daily-<digits>` -> `Some((Some(Daily), digits))`
/// - `chesscom:live-<digits>` -> `Some((Some(Live), digits))`
/// - `chesscom:<digits>` -> `Some((None, digits))`
///
/// UUIDs and non-Chess.com ids return `None`.
pub fn chesscom_typed_id(id: &str) -> Option<(Option<ChessComGameKind>, &str)> {
    let rest = id.strip_prefix("chesscom:")?;
    let (kind, digits) = if let Some(digits) = rest.strip_prefix("daily-") {
        (Some(ChessComGameKind::Daily), digits)
    } else if let Some(digits) = rest.strip_prefix("live-") {
        (Some(ChessComGameKind::Live), digits)
    } else {
        (None, rest)
    };
    (!digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())).then_some((kind, digits))
}

/// Identity for OpenPly imports: matches [`derive_identity`], except Chess.com `/game/daily/<digits>`
/// URLs use `chesscom:daily-<digits>` so daily and live games with the same number stay distinct.
pub fn derive_openply_identity(link: Option<&str>, key: &CanonicalKey) -> GameIdentity {
    if let Some((ChessComGameKind::Daily, number)) = link.and_then(chesscom_typed_link) {
        return GameIdentity {
            id: format!("chesscom:daily-{number}"),
            source: Source::ChessCom,
            external_id: Some(number),
            alternate_ids: vec![content_game_id(key)],
        };
    }
    derive_identity(link, key)
}

/// Full identity: server id when known, else content id; alternate ids include the content id
/// variants OpenSkak would have used (dated and undated).
///
/// A content id is reported with [`Source::Pgn`] because that is the source OpenSkak stamps on a
/// parsed PGN; callers that know the arrival channel override it (see [`crate::envelope`]).
pub fn derive_identity(link: Option<&str>, key: &CanonicalKey) -> GameIdentity {
    let content_id = content_game_id(key);
    if let Some(reference) = link.and_then(link_reference) {
        let (source, external_id) = reference;
        return GameIdentity {
            id: format!("{}:{}", source_slug(source), external_id),
            source,
            external_id: Some(external_id),
            alternate_ids: vec![content_id],
        };
    }

    GameIdentity {
        id: content_id,
        source: Source::Pgn,
        external_id: None,
        alternate_ids: Vec::new(),
    }
}

/// Content ids a stored game may also be known under (OpenSkak `contentGameIdsForStoredGame`):
/// the undated variant first, then the variant dated by the UTC day of `started_at`.
pub fn content_ids_for_game(game: &Game) -> Vec<String> {
    let mut prefix = Hasher96::new();
    prefix.push_str("white:");
    prefix.push_str(&normalize_name(&game.white.name));
    prefix.push_str("|black:");
    prefix.push_str(&normalize_name(&game.black.name));
    prefix.push_str("|date:");

    let finish_tail = |mut h: Hasher96, date: &str| -> String {
        h.push_str(date);
        h.push_str("|result:");
        h.push_str(game.result.as_pgn());
        h.push_str("|fen:");
        h.push_str(&game.initial_fen);
        h.push_str("|moves:");
        for (i, mv) in game.moves.iter().enumerate() {
            if i > 0 {
                h.push_str(" ");
            }
            h.push_str(&mv.san);
        }
        format!("pgn:{}", h.finish())
    };

    let derived = game
        .started_at
        .map(format_utc_date)
        .filter(|d| !d.is_empty());
    match derived {
        Some(date) => vec![finish_tail(prefix, ""), finish_tail(prefix, &date)],
        None => vec![finish_tail(prefix, "")],
    }
}

#[derive(Clone, Copy)]
struct Hasher96([u32; 3]);

impl Hasher96 {
    fn new() -> Self {
        Self([0x811c_9dc5, 0x9e37_79b9, 0x85eb_ca6b])
    }

    fn push_str(&mut self, value: &str) {
        for unit in value.encode_utf16() {
            let u = u32::from(unit);
            for h in &mut self.0 {
                *h ^= u;
                *h = h.wrapping_mul(0x0100_0193);
            }
        }
    }

    fn finish(self) -> String {
        use std::fmt::Write;
        let mut out = String::with_capacity(24);
        for h in self.0 {
            let _ = write!(out, "{:08x}", h ^ (h >> 16));
        }
        out
    }
}

/// Canonical key of a stored game for a given date string.
#[cfg(test)]
pub(crate) fn canonical_key_for_game(game: &Game, date: &str) -> CanonicalKey {
    CanonicalKey {
        white: game.white.name.clone(),
        black: game.black.name.clone(),
        date: date.to_string(),
        result: game.result.as_pgn().to_string(),
        initial_fen: game.initial_fen.clone(),
        sans: game.moves.iter().map(|m| m.san.clone()).collect(),
    }
}

/// OpenSkak's `formatUtcDate`: `YYYY.MM.DD` in UTC, or empty when the timestamp is unusable.
pub(crate) fn format_utc_date(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    let days = ms.div_euclid(86_400_000);
    let (year, month, day) = civil_from_days(days);
    format!("{year:04}.{month:02}.{day:02}")
}

/// URL scheme slug OpenSkak uses inside the id (`chesscom:123`).
pub(crate) fn source_slug(source: Source) -> &'static str {
    match source {
        Source::ChessCom => "chesscom",
        Source::Lichess => "lichess",
        Source::Pgn => "pgn",
        Source::OpenSkak => "openskak",
    }
}

/// `Date#getUTC*` for a day count since the Unix epoch (Howard Hinnant's civil-from-days).
pub(crate) fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u32; // [0, 146096]
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = i64::from(yoe) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if month <= 2 { year + 1 } else { year };
    (year, month, day)
}

/// JavaScript `String.prototype.toLowerCase` on the whole value, after JavaScript-whitespace
/// trimming and collapsing. `charCodeAt` units are UTF-16, so names outside the BMP must hash
/// through the same code units — see [`hash32`].
fn normalize_name(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        if is_js_whitespace(c) {
            if !out.is_empty() && !out.ends_with(' ') {
                out.push(' ');
            }
        } else {
            out.extend(c.to_lowercase());
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

/// The characters JavaScript's `\s` matches (the ones that matter for name normalisation).
fn is_js_whitespace(c: char) -> bool {
    matches!(
        c,
        '\t' | '\n' | '\u{000B}' | '\u{000C}' | '\r' | ' ' | '\u{00A0}' | '\u{1680}' | '\u{2000}'
            ..='\u{200A}'
                | '\u{2028}'
                | '\u{2029}'
                | '\u{202F}'
                | '\u{205F}'
                | '\u{3000}'
                | '\u{FEFF}'
    )
}

/// OpenSkak's `hash32`: FNV-style 32-bit multiply-add over UTF-16 code units, avalanche-folded.
fn hash32(value: &str, seed: u32) -> u32 {
    let mut hash = seed;
    for unit in value.encode_utf16() {
        hash ^= u32::from(unit);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash ^ (hash >> 16)
}

/// Minimal `new URL(value)` for the fields `extractLinkReference` reads: host and path.
fn split_url(input: &str) -> Option<(String, String)> {
    let colon = input.find(':')?;
    let scheme = &input[..colon];
    let mut chars = scheme.chars();
    let first = chars.next()?;
    if !first.is_ascii_alphabetic() {
        return None;
    }
    if !chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.')) {
        return None;
    }

    let rest = input[colon + 1..].strip_prefix("//")?;
    let tail_start = rest.find(['/', '?', '#']).unwrap_or(rest.len());
    let authority = &rest[..tail_start];
    let tail = &rest[tail_start..];

    let host_port = authority.rsplit('@').next().unwrap_or(authority);
    let host = strip_port(host_port)?;
    if host.is_empty() || host.chars().any(|c| c.is_whitespace()) {
        return None;
    }

    let path_end = tail.find(['?', '#']).unwrap_or(tail.len());
    let path = tail[..path_end].replace('\\', "/");
    let path = if path.is_empty() {
        "/".to_string()
    } else {
        path
    };

    Some((host.to_ascii_lowercase(), path))
}

fn strip_port(host_port: &str) -> Option<&str> {
    if host_port.starts_with('[') {
        let end = host_port.find(']')?;
        let after = &host_port[end + 1..];
        if !after.is_empty() && !after.starts_with(':') {
            return None;
        }
        return Some(&host_port[..=end]);
    }
    match host_port.rfind(':') {
        Some(index) => {
            let port = &host_port[index + 1..];
            if port.is_empty() || port.chars().all(|c| c.is_ascii_digit()) {
                Some(&host_port[..index])
            } else {
                None
            }
        }
        None => Some(host_port),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{GameResult, Player, TimeControl};

    fn key() -> CanonicalKey {
        CanonicalKey {
            white: "Alice".into(),
            black: "Bob".into(),
            date: "2024.05.01".into(),
            result: "1-0".into(),
            initial_fen: crate::START_FEN.into(),
            sans: vec!["e4".into(), "e5".into()],
        }
    }

    #[test]
    fn hash_is_24_hex_chars_and_stable() {
        let hash = hash_string("game-1");
        assert_eq!(hash.len(), 24);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        assert_eq!(hash, hash_string("game-1"));
        assert_ne!(hash, hash_string("game-2"));
    }

    #[test]
    fn hash_uses_utf16_code_units() {
        // An emoji is a surrogate pair; hashing code points instead would change the id.
        assert_ne!(hash_string("Magnus 🐺"), hash_string("Magnus"));
        assert_eq!(hash_string("Magnus 🐺").len(), 24);
    }

    #[test]
    fn canonical_key_normalizes_names_only() {
        let mut upper = key();
        upper.white = "  ALICE ".into();
        upper.black = "bOb".into();
        assert_eq!(canonical_key_string(&upper), canonical_key_string(&key()));
        assert_eq!(
            canonical_key_string(&key()),
            "white:alice|black:bob|date:2024.05.01|result:1-0|fen:rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1|moves:e4 e5"
        );
    }

    #[test]
    fn content_ids_follow_the_date() {
        let mut dated = key();
        dated.date = String::new();
        assert_ne!(content_game_id(&dated), content_game_id(&key()));
        assert!(content_game_id(&key()).starts_with("pgn:"));
    }

    #[test]
    fn link_reference_recognises_documented_urls_only() {
        assert_eq!(
            link_reference("https://lichess.org/ABCD1234/white"),
            Some((Source::Lichess, "abcd1234".into()))
        );
        assert_eq!(
            link_reference("https://www.chess.com/game/daily/987654321"),
            Some((Source::ChessCom, "987654321".into()))
        );
        for path in ["live/186857487618/", "live/186857487618?move=3"] {
            assert_eq!(
                link_reference(&format!("https://www.chess.com/game/{path}")),
                Some((Source::ChessCom, "186857487618".into()))
            );
        }
        // A uuid names no game number, whatever digits it starts with.
        for uuid in [
            "1c000000-0000-11f2-8000-000000000001",
            "21097531-0000-11f2-8000-000000000003",
            "db000000-0000-11f2-8000-000000000004",
        ] {
            for kind in ["live", "daily"] {
                let link = format!("https://www.chess.com/game/{kind}/{uuid}");
                assert_eq!(link_reference(&link), None);
            }
        }
        // Lichess's export API writes [Site "https://lichess.org/game/<id>"].
        assert_eq!(
            link_reference("https://lichess.org/game/OOF6Pi6Z"),
            Some((Source::Lichess, "oof6pi6z".into()))
        );
        assert_eq!(link_reference("https://example.com/game/123456"), None);
        assert_eq!(link_reference("not a url"), None);
        assert_eq!(link_reference(""), None);
        assert_eq!(link_reference("https://lichess.org/abc"), None);
        assert_eq!(
            link_reference("https://lichess.org:443/abcd1234"),
            Some((Source::Lichess, "abcd1234".into()))
        );
    }

    #[test]
    fn identity_prefers_the_link_and_keeps_the_content_id_alternate() {
        let identity = derive_identity(Some("https://www.chess.com/game/live/123456789"), &key());
        assert_eq!(identity.id, "chesscom:123456789");
        assert_eq!(identity.source, Source::ChessCom);
        assert_eq!(identity.external_id.as_deref(), Some("123456789"));
        assert_eq!(identity.alternate_ids, vec![content_game_id(&key())]);

        let plain = derive_identity(None, &key());
        assert_eq!(plain.id, content_game_id(&key()));
        assert_eq!(plain.source, Source::Pgn);
        assert!(plain.alternate_ids.is_empty());
    }

    #[test]
    fn openply_identity_separates_chesscom_daily_and_live_with_same_number() {
        let live = derive_openply_identity(Some("https://www.chess.com/game/live/13172"), &key());
        let daily = derive_openply_identity(Some("https://www.chess.com/game/daily/13172"), &key());
        assert_eq!(live.id, "chesscom:13172");
        assert_eq!(live.external_id.as_deref(), Some("13172"));
        assert_eq!(daily.id, "chesscom:daily-13172");
        assert_eq!(daily.external_id.as_deref(), Some("13172"));
        assert_eq!(daily.alternate_ids, vec![content_game_id(&key())]);
        assert_ne!(live.id, daily.id);

        assert_eq!(
            chesscom_typed_id("chesscom:daily-13172"),
            Some((Some(ChessComGameKind::Daily), "13172"))
        );
        assert_eq!(
            chesscom_typed_id("chesscom:live-13172"),
            Some((Some(ChessComGameKind::Live), "13172"))
        );
        assert_eq!(chesscom_typed_id("chesscom:13172"), Some((None, "13172")));
        assert_eq!(
            chesscom_typed_id("chesscom:1c000000-0000-11f2-8000-000000000001"),
            None
        );
        assert_eq!(chesscom_typed_id("chesscom:"), None);
    }

    #[test]
    fn utc_dates_match_javascript() {
        assert_eq!(format_utc_date(0), "");
        assert_eq!(format_utc_date(-1), "");
        assert_eq!(format_utc_date(1_714_521_600_000), "2024.05.01");
        assert_eq!(format_utc_date(1_704_067_200_000), "2024.01.01");
        assert_eq!(format_utc_date(1_704_153_599_999), "2024.01.01");
        assert_eq!(format_utc_date(1_704_067_199_999), "2023.12.31");
        assert_eq!(format_utc_date(1_583_020_800_000), "2020.03.01");
    }

    #[test]
    fn stored_game_content_ids_cover_dated_and_undated() {
        let started_at = 1_714_521_600_000;
        let game = Game {
            id: crate::GameId("chesscom:1".into()),
            alternate_ids: vec![],
            source: Source::ChessCom,
            platform: crate::Platform::ChessCom,
            external_id: Some("1".into()),
            url: None,
            white: Player {
                name: "Alice".into(),
                rating: None,
                title: None,
            },
            black: Player {
                name: "Bob".into(),
                rating: None,
                title: None,
            },
            user_color: None,
            result: GameResult::WhiteWins,
            termination: None,
            time_control: TimeControl {
                raw: "180+2".into(),
                initial_ms: 180_000,
                increment_ms: 2_000,
                delay_ms: 0,
                delay_kind: crate::DelayKind::None,
                periods: vec![],
                daily_seconds_per_move: None,
                speed: Some(crate::Speed::Blitz),
                speed_origin: crate::SpeedOrigin::Platform,
            },
            rated: Some(true),
            started_at: Some(started_at),
            initial_fen: crate::START_FEN.into(),
            moves: vec![crate::MoveRecord {
                ply: 1,
                san: "e4".into(),
                uci: "e2e4".into(),
                fen_after: String::new(),
                clock_ms: None,
                think_ms: None,
            }],
            opening: None,
            origin: None,
            pgn: String::new(),
            tags: vec![],
            favourite: false,
            imported_at: 0,
            updated_at: 0,
        };
        let ids = content_ids_for_game(&game);
        assert_eq!(ids.len(), 2);
        assert_eq!(ids[0], content_game_id(&canonical_key_for_game(&game, "")));
        assert_eq!(
            ids[1],
            content_game_id(&canonical_key_for_game(&game, "2024.05.01"))
        );
    }
}
