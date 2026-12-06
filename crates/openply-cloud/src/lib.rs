//! Opt-in Lichess cloud evaluations for OpenPly.
//!
//! Lichess keeps a database of positions its users have already analysed
//! (`GET /api/cloud-eval?fen=…`), and the entries are deep: the start position answers depth 75,
//! the position after 1.e4 answers depth 60 with three PVs. It is a **lookup**, not a search — a
//! position nobody analysed answers HTTP 404 — so the database is dense in openings and empty a few
//! moves into a game. That is what this crate is good for: seeding a game's early positions so the
//! local engine skips them, across many games that share the same opening moves.
//!
//! What the crate guarantees, because lichess.org depends on it:
//!
//! * one request at a time, process-wide ([`client::CloudClient`] holds a gate around each request);
//! * polite pacing, one request per second by default ([`throttle::RatePolicy`]);
//! * a 429 pauses lookups for at least a minute, and never blocks local analysis — the seeder
//!   skips rather than sleeps ([`seed::CloudSeeder`]);
//! * an identifying `User-Agent` on every request ([`client::USER_AGENT`]);
//! * every answer, including "not in the database", is cached so a position is asked about once
//!   ([`cache::EvalCache`]).
//!
//! Nothing here contacts the network unless a caller asks it to: the app turns it on from a setting
//! that is off by default, and the only positions that ever leave the machine are the FENs of the
//! positions it looks up.

pub mod cache;
pub mod cdb;
pub mod client;
pub mod eval;
pub mod seed;
pub mod throttle;
pub mod validate;

pub use cache::{CachedEntry, CachedLookup, EvalCache, MISS_TTL_MS, MemoryCache, NoCache};
pub use cdb::{CdbAll, CdbClient, CdbMove, DEFAULT_CDB_BASE_URL};
pub use client::{
    CloudClient, CloudError, DEFAULT_BASE_URL, EvalSource, Lookup, MAX_MULTIPV, USER_AGENT,
};
pub use eval::{CloudEval, CloudPv};
pub use seed::{CloudSeeder, SeedPolicy, SeedStats};
pub use throttle::{
    Clock, DEFAULT_BACKOFF_MS, DEFAULT_MIN_INTERVAL_MS, ManualClock, RateLimiter, RatePolicy,
    SystemClock,
};
pub use validate::MAX_CLOUD_DEPTH;

use openply_core::{Backend, EngineProfile};

/// Profile id of an eval that came from Lichess's cloud database rather than from a local engine.
pub const CLOUD_PROFILE_ID: &str = "lichess-cloud-eval";

/// The engine profile a cloud-only eval would carry. [`Backend::Cloud`] already exists in the core
/// profile; using it keeps cloud-derived evals identifiable without changing any stored shape.
pub fn cloud_profile(version: &str) -> EngineProfile {
    EngineProfile {
        id: CLOUD_PROFILE_ID.to_string(),
        version: version.to_string(),
        weights_hash: String::new(),
        backend: Backend::Cloud,
        threads: 0,
        hash_mb: 0,
        skill_limit: None,
        ep_curve_version: String::new(),
        protocol_version: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cloud_profile_is_stamped_as_the_cloud_backend() {
        let profile = cloud_profile("60");
        assert_eq!(profile.id, "lichess-cloud-eval");
        assert_eq!(profile.backend, Backend::Cloud);
        assert_eq!(profile.version, "60");
    }

    #[test]
    fn the_user_agent_is_the_documented_one() {
        assert_eq!(
            USER_AGENT,
            format!(
                "OpenPly/{} (+https://github.com/ExperiencesXP/OpenPly)",
                env!("CARGO_PKG_VERSION")
            )
        );
    }
}
