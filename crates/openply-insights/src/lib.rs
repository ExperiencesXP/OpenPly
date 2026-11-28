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

pub mod detect;
pub mod engine;
pub mod load;
pub mod model;
mod positions;
pub mod principles;
pub mod stats;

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

#[cfg(test)]
mod archive_tests;
#[cfg(test)]
mod principles_tests;
#[cfg(test)]
mod testarchive;
#[cfg(test)]
mod testkit;
#[cfg(test)]
mod tests;
