//! `get_insights`: the bridge between the shell's archive and the `openply-insights` engine.
//!
//! The engine reads through [`ArchiveReader`]; here every read takes the archive lock for the
//! duration of that one read, so a long report over thousands of games never blocks the queue
//! worker or the review screen for more than a single game at a time.
//!
//! Reports are incremental: the backend keeps one [`InsightsCache`] for its archive, so a filter
//! change re-reads only games whose stored revision changed since their facts were derived, and a
//! filter over unchanged games reuses its last report.

use std::sync::{Mutex, MutexGuard};

use openply_core::archive::{Archive, GameQuery, GameRevision, GameSummary};
use openply_core::{AccuracyMethod, Game, GameAnalysis, GameId, Result as CoreResult};
use openply_insights::{ArchiveReader, InsightsCache, InsightsFilter, InsightsReport};

use crate::error::AppError;

fn lock(archive: &Mutex<Archive>) -> MutexGuard<'_, Archive> {
    archive.lock().unwrap_or_else(|error| error.into_inner())
}

/// Locks the shared archive once per read.
pub struct SharedArchive<'a>(pub &'a Mutex<Archive>);

impl ArchiveReader for SharedArchive<'_> {
    fn list(&self, query: &GameQuery) -> CoreResult<Vec<GameSummary>> {
        lock(self.0).list_games(query)
    }
    fn game(&self, id: &GameId) -> CoreResult<Option<Game>> {
        lock(self.0).get_game(id)
    }
    fn analysis(&self, id: &GameId) -> CoreResult<Option<GameAnalysis>> {
        lock(self.0).get_analysis(id, None)
    }
    fn count(&self) -> CoreResult<u64> {
        lock(self.0).count_games(&GameQuery::default())
    }
    fn list_with_revisions(
        &self,
        query: &GameQuery,
    ) -> CoreResult<Vec<(GameSummary, Option<GameRevision>)>> {
        lock(self.0).list_with_revisions(query)
    }
}

/// The report for `filter`, read with the accuracy method the user picked in settings, reusing
/// what `cache` already derived from unchanged games.
pub fn get_insights(
    archive: &Mutex<Archive>,
    cache: &InsightsCache,
    filter: &InsightsFilter,
    method: AccuracyMethod,
    now_ms: i64,
) -> Result<InsightsReport, AppError> {
    Ok(openply_insights::insights_cached(
        &SharedArchive(archive),
        filter,
        method,
        now_ms,
        cache,
    )?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use openply_core::{Color, Platform};

    #[test]
    fn an_empty_archive_reports_zero_games() {
        let archive = Mutex::new(Archive::open_in_memory().unwrap());
        let report = get_insights(
            &archive,
            &InsightsCache::new(),
            &InsightsFilter::default(),
            AccuracyMethod::Lichess,
            1,
        )
        .unwrap();
        assert_eq!(report.games_considered, 0);
        assert_eq!(report.archive_total, 0);
        assert!(report.claims.is_empty());
        assert_eq!(report.generated_at, 1);
    }

    #[test]
    fn the_fixture_game_is_counted_as_analysed_and_filters_apply() {
        let (_dir, archive, game, _analysis) = testing::archive_with_analysis();
        let archive = Mutex::new(archive);
        let cache = InsightsCache::new();
        let all = get_insights(
            &archive,
            &cache,
            &InsightsFilter::default(),
            AccuracyMethod::Lichess,
            1,
        )
        .unwrap();
        assert_eq!(all.games_considered, 1);
        assert_eq!(all.games_analysed, 1);
        assert_eq!(all.unanalysed_ids.len(), 0);
        // The fixture owner played White and lost to Fool's mate.
        assert_eq!(game.user_color, Some(Color::White));
        assert_eq!(all.summary.losses, 1);

        let black = get_insights(
            &archive,
            &cache,
            &InsightsFilter {
                color: Some(Color::Black),
                ..InsightsFilter::default()
            },
            AccuracyMethod::Lichess,
            1,
        )
        .unwrap();
        assert_eq!(black.games_considered, 0);
        assert_eq!(black.archive_total, 1);

        let lichess = get_insights(
            &archive,
            &cache,
            &InsightsFilter {
                platform: Some(Platform::Lichess),
                ..InsightsFilter::default()
            },
            AccuracyMethod::Lichess,
            1,
        )
        .unwrap();
        assert_eq!(lichess.games_considered, 0);
    }

    #[test]
    fn the_filter_deserialises_from_the_wire_shape() {
        let filter: InsightsFilter = serde_json::from_value(serde_json::json!({
            "speed": "blitz", "color": "w", "platform": "chesscom",
            "since_ms": 1700000000000i64, "tz_offset_min": -60
        }))
        .unwrap();
        assert_eq!(filter.color, Some(Color::White));
        assert_eq!(filter.tz_offset_min, Some(-60));
        let empty: InsightsFilter = serde_json::from_value(serde_json::json!({})).unwrap();
        assert_eq!(empty, InsightsFilter::default());
    }
}
