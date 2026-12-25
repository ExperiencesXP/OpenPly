//! Deterministic insights over the archive: claims with their evidence games, intervals and
//! false-discovery control, trend series for the charts, and a short "work on next" list ranked
//! by estimated rating impact.
//!
//! Design rules (ported from OpenSkak's insights engine, design.md section 12):
//!
//! * no claim is `established` below n = 20 observations in 20 games;
//! * every claim lists the games it stands on, so the UI can always answer "show me the games";
//! * claims are compared against an explicit baseline (the player's own other games, or what the
//!   engine's expected-points curve says), never an invented population number;
//! * every claim that could be established goes through Benjamini-Hochberg at q = 0.05, so a
//!   backlog pass of dozens of detectors does not emit noise;
//! * lifecycle: emerging -> established -> resolved, with stale decay;
//! * positive detectors are the mirror of the negative ones (strengths are reported too).

pub mod cache;
pub mod cohort;
pub mod detect;
pub mod engine;
mod file;
pub use file::FileInsights;
pub mod load;
pub mod model;
mod positions;
pub mod principles;
pub mod stats;

pub use cache::{CacheStats, FACTS_RULES_VERSION, InsightsCache};
pub use engine::{Meta, compute};
pub use load::{ArchiveReader, Loaded, load, query_for};
pub use model::*;

use openply_core::AccuracyMethod;

/// Read the archive and compute the report in one go.
pub fn insights(
    reader: &dyn ArchiveReader,
    filter: &InsightsFilter,
    method: AccuracyMethod,
    generated_at: i64,
) -> openply_core::Result<InsightsReport> {
    let loaded = load(reader, filter, method)?;
    Ok(compute(
        loaded.games,
        filter,
        Meta {
            generated_at,
            archive_total: loaded.archive_total,
            unattributed: loaded.unattributed,
        },
    ))
}

/// [`insights`], incrementally: the per-game facts of games whose revision, owner colour and
/// accuracy method are unchanged come from `cache` instead of being read and derived again, and a
/// filter whose games are all unchanged since it was last computed returns that report (with a
/// fresh `generated_at`) without running the detectors. Identical to [`insights`] otherwise.
pub fn insights_cached(
    reader: &dyn ArchiveReader,
    filter: &InsightsFilter,
    method: AccuracyMethod,
    generated_at: i64,
    cache: &InsightsCache,
) -> openply_core::Result<InsightsReport> {
    let listed = load::list(reader, filter, method)?;
    let report_key = listed.report_key(filter, method);
    if let Some(key) = &report_key
        && let Some(mut report) = cache.report(key)
    {
        report.generated_at = generated_at;
        return Ok(report);
    }
    let loaded = load::materialise(reader, listed, method, Some(cache))?;
    let report = compute(
        loaded.games,
        filter,
        Meta {
            generated_at,
            archive_total: loaded.archive_total,
            unattributed: loaded.unattributed,
        },
    );
    if let Some(key) = report_key {
        cache.store_report(key, report.clone());
    }
    Ok(report)
}

#[cfg(test)]
mod archive_tests;
#[cfg(test)]
mod cache_tests;
#[cfg(test)]
mod principles_tests;
#[cfg(test)]
mod supercoach_tests;
#[cfg(test)]
mod testarchive;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod benchmark;
