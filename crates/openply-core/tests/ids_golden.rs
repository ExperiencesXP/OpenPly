//! Golden identity cases generated from OpenSkak's own `src/core/ids.ts` (see
//! `spec/link/fixtures/ids/cases.json`, produced by bundling that module with esbuild and running
//! it: nothing in the case list is hand-computed).

use std::path::PathBuf;

use openply_core::ids::{
    CanonicalKey, canonical_key_string, content_game_id, content_ids_for_game, derive_identity,
    hash_string, link_reference,
};
use openply_core::{GameId, Source};
use serde::Deserialize;

mod common;

#[derive(Debug, Deserialize)]
struct Fixtures {
    #[serde(rename = "hashCases")]
    hash_cases: Vec<HashCase>,
    cases: Vec<IdentityCase>,
    #[serde(rename = "storedCases")]
    stored_cases: Vec<StoredCase>,
}

#[derive(Debug, Deserialize)]
struct HashCase {
    value: String,
    hash: String,
}

#[derive(Debug, Deserialize)]
struct IdentityCase {
    name: String,
    key: KeyInput,
    link: Option<String>,
    expected: Expected,
}

#[derive(Debug, Deserialize)]
struct KeyInput {
    white: String,
    black: String,
    date: String,
    result: String,
    #[serde(rename = "initialFen")]
    initial_fen: String,
    sans: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Expected {
    id: String,
    source: String,
    #[serde(rename = "externalId")]
    external_id: Option<String>,
    #[serde(rename = "alternateIds")]
    alternate_ids: Vec<String>,
    #[serde(rename = "canonicalKey")]
    canonical_key: String,
}

#[derive(Debug, Deserialize)]
struct StoredCase {
    name: String,
    white: String,
    black: String,
    result: String,
    #[serde(rename = "initialFen")]
    initial_fen: String,
    #[serde(rename = "ratedAt")]
    rated_at: i64,
    sans: Vec<String>,
    #[serde(rename = "contentIds")]
    content_ids: Vec<String>,
}

fn fixtures() -> Fixtures {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("spec")
        .join("link")
        .join("fixtures")
        .join("ids")
        .join("cases.json");
    let raw = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("read {}: {error}", path.display()));
    serde_json::from_str(&raw).expect("cases.json matches the fixture schema")
}

fn source_of(slug: &str) -> Source {
    match slug {
        "chesscom" => Source::ChessCom,
        "lichess" => Source::Lichess,
        "pgn" => Source::Pgn,
        other => panic!("unexpected source in fixture: {other}"),
    }
}

fn canonical(key: &KeyInput) -> CanonicalKey {
    CanonicalKey {
        white: key.white.clone(),
        black: key.black.clone(),
        date: key.date.clone(),
        result: key.result.clone(),
        initial_fen: key.initial_fen.clone(),
        sans: key.sans.clone(),
    }
}

#[test]
fn fixture_set_covers_the_required_shapes() {
    let fixtures = fixtures();
    assert!(
        fixtures.cases.len() >= 25,
        "at least 25 identity cases, found {}",
        fixtures.cases.len()
    );
    assert!(fixtures.hash_cases.len() >= 5);
    assert!(fixtures.stored_cases.len() >= 5);

    let links: Vec<&str> = fixtures
        .cases
        .iter()
        .filter_map(|case| case.link.as_deref())
        .filter(|link| !link.is_empty())
        .collect();
    assert!(links.iter().any(|link| link.contains("chess.com")));
    assert!(links.iter().any(|link| link.contains("lichess.org")));
    assert!(links.iter().any(|link| link.contains("/white")));
    assert!(links.iter().any(|link| link.contains("/black")));
    assert!(links.iter().any(|link| link.contains('?')));
    assert!(fixtures.cases.iter().any(|case| case.key.date.is_empty()));
    assert!(fixtures.cases.iter().any(|case| !case.key.white.is_ascii()));
    assert!(fixtures.cases.iter().any(|case| case.key.sans.len() > 100));
    assert!(
        fixtures
            .cases
            .iter()
            .any(|case| case.key.initial_fen != openply_core::START_FEN)
    );
}

#[test]
fn hash_string_matches_openskak() {
    for case in fixtures().hash_cases {
        assert_eq!(
            hash_string(&case.value),
            case.hash,
            "hash of {:?}",
            case.value
        );
        assert_eq!(case.hash.len(), 24);
    }
}

#[test]
fn identities_match_openskak() {
    let fixtures = fixtures();
    for case in &fixtures.cases {
        let key = canonical(&case.key);
        let identity = derive_identity(case.link.as_deref(), &key);
        assert_eq!(identity.id, case.expected.id, "id for {}", case.name);
        assert_eq!(
            identity.source,
            source_of(&case.expected.source),
            "source for {}",
            case.name
        );
        assert_eq!(
            identity.external_id, case.expected.external_id,
            "external id for {}",
            case.name
        );
        assert_eq!(
            identity.alternate_ids, case.expected.alternate_ids,
            "alternates for {}",
            case.name
        );
        assert_eq!(
            canonical_key_string(&key),
            case.expected.canonical_key,
            "canonical key for {}",
            case.name
        );
    }
}

#[test]
fn link_references_match_openskak() {
    for case in fixtures().cases {
        let Some(link) = case.link.as_deref() else {
            continue;
        };
        let expected = match &case.expected.external_id {
            Some(external_id) => Some((source_of(&case.expected.source), external_id.clone())),
            None => None,
        };
        assert_eq!(
            link_reference(link),
            expected,
            "link {:?} ({})",
            link,
            case.name
        );
    }
}

#[test]
fn stored_game_content_ids_match_openskak() {
    for case in fixtures().stored_cases {
        let mut game = common::game("chesscom:1");
        game.white.name = case.white.clone();
        game.black.name = case.black.clone();
        game.result = openply_core::GameResult::from_pgn(&case.result);
        game.initial_fen = case.initial_fen.clone();
        game.started_at = if case.rated_at > 0 {
            Some(case.rated_at)
        } else {
            None
        };
        game.moves = case
            .sans
            .iter()
            .enumerate()
            .map(|(index, san)| openply_core::MoveRecord {
                ply: index as u16 + 1,
                san: san.clone(),
                uci: String::new(),
                fen_after: String::new(),
                clock_ms: None,
                think_ms: None,
            })
            .collect();

        assert_eq!(
            content_ids_for_game(&game),
            case.content_ids,
            "stored content ids for {}",
            case.name
        );
        if case.rated_at <= 0 {
            assert_eq!(case.content_ids.len(), 1, "undated only");
        } else {
            assert_eq!(case.content_ids.len(), 2, "undated plus UTC-dated");
        }
        // The undated variant is a plain content id of the same moves.
        let undated = CanonicalKey {
            white: case.white,
            black: case.black,
            date: String::new(),
            result: case.result,
            initial_fen: case.initial_fen,
            sans: case.sans,
        };
        assert_eq!(content_game_id(&undated), case.content_ids[0]);
    }
}

#[test]
fn ids_stay_compatible_with_the_game_id_newtype() {
    let id = GameId("pgn:954f8cbe5f5f4942221167ee".to_string());
    assert_eq!(id.as_str(), "pgn:954f8cbe5f5f4942221167ee");
    assert_eq!(id.to_string(), "pgn:954f8cbe5f5f4942221167ee");
}
