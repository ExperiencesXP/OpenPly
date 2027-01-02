//! Insights uses separate read-only connections. No report work holds the queue's archive lock.

use crate::{commands::Backend, error::AppError};
use openply_core::{GameId, archive::Archive};
use openply_insights::{InsightsFilter, InsightsReport};

impl Backend {
    pub(crate) fn insights_with_progress(
        &self,
        filter: Option<InsightsFilter>,
        progress: impl FnMut(usize, usize) + Send,
    ) -> Result<InsightsReport, AppError> {
        Ok(self.insights_cache.report(
            &filter.unwrap_or_default(),
            self.get_settings().accuracy_method,
            crate::now_ms(),
            progress,
        )?)
    }

    pub(crate) fn delete_with_insights(&self, ids: &[GameId]) -> Result<usize, AppError> {
        self.delete_games_by(ids, Archive::delete_games)
    }

    /// Delete with one of the archive's two ways and drop what is derived from the games.
    pub(crate) fn delete_games_by(
        &self,
        ids: &[GameId],
        delete: impl FnOnce(&Archive, &[GameId]) -> openply_core::Result<usize>,
    ) -> Result<usize, AppError> {
        let archive = self.archive();
        let (deleted, primary) = {
            let archive = archive.lock().unwrap_or_else(|e| e.into_inner());
            // Resolve alternate ids while the archive still knows them.
            let mut primary = Vec::with_capacity(ids.len());
            for id in ids {
                if let Some(id) = archive.resolve_id(id.as_str())? {
                    primary.push(id);
                }
            }
            (delete(&archive, &primary)?, primary)
        };
        if deleted > 0 {
            self.insights_cache.forget(&primary);
            self.position_index
                .notify_changed(primary.iter().map(|id| id.0.clone()));
        }
        Ok(deleted)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing;
    use openply_core::{AccuracyMethod, Color, Platform};
    use openply_insights::FileInsights;

    #[test]
    fn an_empty_archive_reports_zero_games() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("openply.sqlite");
        let _archive = Archive::open(&path).unwrap();
        let report = FileInsights::new(&path)
            .report(
                &InsightsFilter::default(),
                AccuracyMethod::Lichess,
                1,
                |_, _| {},
            )
            .unwrap();
        assert_eq!(report.games_considered, 0);
        assert_eq!(report.archive_total, 0);
        assert!(report.claims.is_empty());
        assert_eq!(report.generated_at, 1);
    }

    #[test]
    fn the_fixture_game_is_counted_as_analysed_and_filters_apply() {
        let (dir, _archive, game, _analysis) = testing::archive_with_analysis();
        let cache = FileInsights::new(&dir.path().join("openply.sqlite"));
        let all = cache
            .report(
                &InsightsFilter::default(),
                AccuracyMethod::Lichess,
                1,
                |_, _| {},
            )
            .unwrap();
        assert_eq!(all.games_considered, 1);
        assert_eq!(all.games_analysed, 1);
        assert_eq!(all.unanalysed_ids.len(), 0);
        // The fixture owner played White and lost to Fool's mate.
        assert_eq!(game.user_color, Some(Color::White));
        assert_eq!(all.summary.losses, 1);

        let black = cache
            .report(
                &InsightsFilter {
                    color: Some(Color::Black),
                    ..InsightsFilter::default()
                },
                AccuracyMethod::Lichess,
                1,
                |_, _| {},
            )
            .unwrap();
        assert_eq!(black.games_considered, 0);
        assert_eq!(black.archive_total, 1);

        let lichess = cache
            .report(
                &InsightsFilter {
                    platform: Some(Platform::Lichess),
                    ..InsightsFilter::default()
                },
                AccuracyMethod::Lichess,
                1,
                |_, _| {},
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
