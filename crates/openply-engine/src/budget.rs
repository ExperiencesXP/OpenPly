//! Threads and hash for the engine, how they are split across processes, and the profile stamp an
//! analysis carries. Shared by the app and `openply-mcp`.

use openply_core::{Backend, EngineProfile};

use crate::process::EngineIdentity;

/// Hash size for the app's single engine process.
pub const HASH_MB: u32 = 512;

/// Conservative default for the single engine process. Analysis is background work: leave most
/// of the machine available for the webview and everything else the user is doing. Two threads
/// also avoids SMT/logical-core saturation on laptops. A future engine setting can raise it
/// explicitly; never default to all-but-one logical CPU.
pub fn default_threads() -> u16 {
    2
}

/// Most threads the settings may ask for: every logical core but one stays free for the UI.
pub fn max_threads() -> u16 {
    let logical = std::thread::available_parallelism().map_or(2, std::num::NonZero::get);
    max_threads_for(logical)
}

/// [`max_threads`] for a machine with `logical` logical cores.
pub fn max_threads_for(logical: usize) -> u16 {
    u16::try_from(logical.saturating_sub(1).max(1)).unwrap_or(u16::MAX)
}

/// The thread count the engine should run with: the user's setting clamped to `1..=max`, or the
/// conservative default (never more than the machine allows) when none is set.
pub fn resolve_threads(requested: Option<u16>, max: u16) -> u16 {
    let max = max.max(1);
    requested.unwrap_or_else(default_threads).clamp(1, max)
}

/// The engine's identity split into the profile's `id` and `version` fields.
pub fn identity_parts(name: &str) -> (String, String) {
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return ("engine".to_string(), "unknown".to_string());
    }
    let mut parts = trimmed.splitn(2, char::is_whitespace);
    let id = slug(parts.next().unwrap_or(trimmed));
    let version = parts
        .next()
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .unwrap_or("unknown")
        .to_string();
    (id, version)
}

/// Lowercase, with anything that is not a word character collapsed to `-`.
pub fn slug(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut last_dash = false;
    for character in name.chars() {
        if character.is_ascii_alphanumeric() {
            out.push(character.to_ascii_lowercase());
            last_dash = false;
        } else if !last_dash {
            out.push('-');
            last_dash = true;
        }
    }
    out.trim_matches('-').to_string()
}

/// The profile stamp every analysis this app produces carries.
pub fn profile_for(identity: &EngineIdentity, threads: u16, hash_mb: u32) -> EngineProfile {
    let (id, version) = identity_parts(&identity.name);
    EngineProfile {
        id,
        version,
        weights_hash: identity.weights_hash.clone(),
        backend: Backend::Desktop,
        threads,
        hash_mb,
        skill_limit: None,
        ep_curve_version: "1".to_string(),
        protocol_version: 1,
    }
}

/// Most independent engine processes the pool starts concurrently. Bounding the process count
/// keeps NNUE resident memory modest on high-core-count machines while delivering near-linear
/// throughput across positions and games.
pub const MAX_WORKERS: usize = 8;

/// How a total `(threads, hash_mb)` budget is partitioned across independent engine processes.
///
/// Running `W` 1-thread engines in parallel scales far closer to linear throughput than Stockfish
/// Lazy SMP on a single `W`-thread engine at review depths (12–24), while staying strictly within
/// the user's configured CPU thread and hash memory budget.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolLayout {
    pub workers: usize,
    pub threads_per_worker: u16,
    pub hash_per_worker: u32,
}

/// Partition `(total_threads, total_hash_mb)` across independent engine workers without exceeding
/// either budget.
pub fn pool_layout(total_threads: u16, total_hash_mb: u32) -> PoolLayout {
    let total_threads = total_threads.max(1);
    let total_hash_mb = total_hash_mb.max(1);
    let workers = usize::from(total_threads).min(MAX_WORKERS);
    let threads_per_worker = (total_threads / workers as u16).max(1);
    let hash_per_worker = (total_hash_mb / workers as u32).max(1);
    PoolLayout {
        workers,
        threads_per_worker,
        hash_per_worker,
    }
}
