//! Incremental insights: cached facts and reports must equal a fresh computation, and only games
//! whose revision changed are read again.

use std::cell::Cell;

use openply_core::archive::{Archive, GameQuery, GameRevision, GameSummary};
use openply_core::{AccuracyMethod, Color, Game, GameAnalysis, GameId, Platform};

use crate::model::*;
use crate::testarchive::*;
use crate::testkit::*;
use crate::{ArchiveReader, InsightsCache, insights, insights_cached};

const NOW: i64 = T0 + 400 * DAY;

/// The archive, counting the full-record reads the loader makes.
struct Counting<'a> {
    archive: &'a Archive,
    games: Cell<usize>,
    analyses: Cell<usize>,
}

impl<'a> Counting<'a> {
    fn new(archive: &'a Archive) -> Self {
        Counting {
            archive,
            games: Cell::new(0),
            analyses: Cell::new(0),
        }
    }

    /// Full-record reads since the last call.
    fn take(&self) -> (usize, usize) {
        (self.games.replace(0), self.analyses.replace(0))
    }
}

impl ArchiveReader for Counting<'_> {
    fn list(&self, query: &GameQuery) -> openply_core::Result<Vec<GameSummary>> {
        self.archive.list(query)
    }
    fn game(&self, id: &GameId) -> openply_core::Result<Option<Game>> {
        self.games.set(self.games.get() + 1);
        self.archive.game(id)
    }
    fn analysis(&self, id: &GameId) -> openply_core::Result<Option<GameAnalysis>> {
        self.analyses.set(self.analyses.get() + 1);
        self.archive.analysis(id)
    }
    fn count(&self) -> openply_core::Result<u64> {
        self.archive.count()
    }
    fn count_matching(&self, query: &GameQuery) -> openply_core::Result<u64> {
        self.archive.count_matching(query)
    }
    fn list_with_revisions(
        &self,
        query: &GameQuery,
    ) -> openply_core::Result<Vec<(GameSummary, Option<GameRevision>)>> {
        self.archive.list_with_revisions(query)
    }
}

fn fresh(archive: &Archive, filter: &InsightsFilter, method: AccuracyMethod) -> InsightsReport {
    insights(archive, filter, method, NOW).expect("report")
}

fn cached(
    reader: &Counting<'_>,
    cache: &InsightsCache,
    filter: &InsightsFilter,
    method: AccuracyMethod,
) -> InsightsReport {
    insights_cached(reader, filter, method, NOW, cache).expect("report")
}

fn white() -> InsightsFilter {
    InsightsFilter {
        color: Some(Color::White),
        ..InsightsFilter::default()
    }
}

#[test]
fn a_narrower_filter_reuses_every_game_it_already_derived() {
    let archive = archive_of(60, 11);
    let reader = Counting::new(&archive);
    let cache = InsightsCache::new();
    let all = InsightsFilter::default();

    assert_eq!(
        cached(&reader, &cache, &all, AccuracyMethod::Lichess),
        fresh(&archive, &all, AccuracyMethod::Lichess)
    );
    let (games, analyses) = reader.take();
    assert!(games > 0 && analyses > 0);

    // Every white game was derived for the unfiltered report: nothing is read again.
    let report = cached(&reader, &cache, &white(), AccuracyMethod::Lichess);
    assert_eq!(report, fresh(&archive, &white(), AccuracyMethod::Lichess));
    assert_eq!(reader.take(), (0, 0));
    assert_eq!(cache.stats().facts_misses, 60);
    assert_eq!(cache.stats().facts_hits, 30);
}

#[test]
fn a_repeated_filter_returns_its_report_with_a_fresh_timestamp() {
    let archive = archive_of(40, 3);
    let reader = Counting::new(&archive);
    let cache = InsightsCache::new();
    let first = insights_cached(&reader, &white(), AccuracyMethod::Lichess, NOW, &cache).unwrap();
    reader.take();
    let again =
        insights_cached(&reader, &white(), AccuracyMethod::Lichess, NOW + 5, &cache).unwrap();
    assert_eq!(again.generated_at, NOW + 5);
    assert_eq!(
        InsightsReport {
            generated_at: NOW,
            ..again
        },
        first
    );
    assert_eq!(reader.take(), (0, 0));
    assert_eq!(cache.stats().report_hits, 1);
    // The detectors did not run either: the facts cache was not consulted.
    assert_eq!(cache.stats().facts_hits, 0);
}

#[test]
fn a_changed_analysis_rereads_only_that_game() {
    let archive = archive_of(40, 7);
    let reader = Counting::new(&archive);
    let cache = InsightsCache::new();
    let all = InsightsFilter::default();
    cached(&reader, &cache, &all, AccuracyMethod::Lichess);
    reader.take();

    let analysed = archive
        .list_games(&GameQuery::default())
        .unwrap()
        .into_iter()
        .find(|summary| summary.analysis_depth.is_some())
        .unwrap();
    let mut analysis = archive.get_analysis(&analysed.id, None).unwrap().unwrap();
    analysis.accuracy.white.overall = Some(12.5);
    analysis.accuracy.black.overall = Some(12.5);
    archive.put_analysis(&analysis).unwrap();

    let report = cached(&reader, &cache, &all, AccuracyMethod::Lichess);
    assert_eq!(report, fresh(&archive, &all, AccuracyMethod::Lichess));
    assert_eq!(reader.take(), (1, 1));
    assert_eq!(cache.stats().report_misses, 2);
}

#[test]
fn an_identical_reimport_keeps_the_cache_warm_but_an_edit_does_not() {
    let archive = archive_of(30, 9);
    let reader = Counting::new(&archive);
    let cache = InsightsCache::new();
    let all = InsightsFilter::default();
    cached(&reader, &cache, &all, AccuracyMethod::Lichess);
    reader.take();

    let id = archive.list_games(&GameQuery::default()).unwrap()[0]
        .id
        .clone();
    let game = archive.get_game(&id).unwrap().unwrap();
    archive.upsert_game(&game).unwrap();
    cached(&reader, &cache, &all, AccuracyMethod::Lichess);
    assert_eq!(reader.take(), (0, 0), "a duplicate sync changes nothing");

    archive.set_tags(&id, &["blitz-camp".to_string()]).unwrap();
    let report = cached(&reader, &cache, &all, AccuracyMethod::Lichess);
    assert_eq!(report, fresh(&archive, &all, AccuracyMethod::Lichess));
    let (games, _) = reader.take();
    assert!(games <= 1, "only the edited game is read again");
}

#[test]
fn the_accuracy_method_and_the_owner_are_part_of_the_key() {
    let archive = archive_of(30, 13);
    let reader = Counting::new(&archive);
    let cache = InsightsCache::new();
    let all = InsightsFilter::default();
    cached(&reader, &cache, &all, AccuracyMethod::Lichess);

    let other = cached(&reader, &cache, &all, AccuracyMethod::ChessComStyle);
    assert_eq!(other, fresh(&archive, &all, AccuracyMethod::ChessComStyle));

    // No owner account: every game becomes unattributed, though no game row changed.
    archive
        .set_account_owner(Platform::ChessCom, "me", false)
        .unwrap();
    let report = cached(&reader, &cache, &all, AccuracyMethod::Lichess);
    assert_eq!(report, fresh(&archive, &all, AccuracyMethod::Lichess));
    assert_eq!(report.games_considered, 0);
    assert_eq!(report.games_unattributed, 30);
}

#[test]
fn a_reader_without_revisions_is_never_served_from_the_cache() {
    struct NoRevisions<'a>(&'a Archive);
    impl ArchiveReader for NoRevisions<'_> {
        fn list(&self, query: &GameQuery) -> openply_core::Result<Vec<GameSummary>> {
            self.0.list_games(query)
        }
        fn game(&self, id: &GameId) -> openply_core::Result<Option<Game>> {
            self.0.get_game(id)
        }
        fn analysis(&self, id: &GameId) -> openply_core::Result<Option<GameAnalysis>> {
            self.0.get_analysis(id, None)
        }
        fn count(&self) -> openply_core::Result<u64> {
            self.0.count_games(&GameQuery::default())
        }
    }
    let archive = archive_of(20, 1);
    let cache = InsightsCache::new();
    let all = InsightsFilter::default();
    for _ in 0..2 {
        let report = insights_cached(
            &NoRevisions(&archive),
            &all,
            AccuracyMethod::Lichess,
            NOW,
            &cache,
        )
        .unwrap();
        assert_eq!(report, fresh(&archive, &all, AccuracyMethod::Lichess));
    }
    assert_eq!(cache.stats().facts_hits + cache.stats().report_hits, 0);
}

#[test]
fn cache_rules_version_is_bumped_and_legacy_v1_reports_deserialize_with_defaults() {
    const {
        assert!(
            crate::FACTS_RULES_VERSION >= 2,
            "FACTS_RULES_VERSION must be bumped when derived facts or report schema change"
        );
    }

    // Build a real report, strip all v2 fields from its JSON to simulate a persisted v1 payload,
    // and verify serde migrates it cleanly with default values.
    let archive = archive_of(12, 17);
    let report = fresh(
        &archive,
        &InsightsFilter::default(),
        AccuracyMethod::Lichess,
    );
    assert!(report.skill_profile.is_some());
    assert!(report.cohort.is_some());
    assert!(report.coach_brief.is_some());

    let mut value = serde_json::to_value(&report).expect("serialize");
    let obj = value.as_object_mut().expect("json object");
    for v2_key in [
        "skill_profile",
        "cohort",
        "tactics_motifs",
        "conversion_ladder",
        "game_bands",
        "coach_brief",
    ] {
        assert!(obj.remove(v2_key).is_some(), "expected field {v2_key}");
    }

    let migrated: InsightsReport =
        serde_json::from_value(value).expect("v1 report JSON must deserialize cleanly");
    assert!(migrated.skill_profile.is_none());
    assert!(migrated.cohort.is_none());
    assert!(migrated.tactics_motifs.is_empty());
    assert!(migrated.conversion_ladder.ahead.is_empty());
    assert!(migrated.conversion_ladder.behind.is_empty());
    assert!(migrated.game_bands.is_empty());
    assert!(migrated.coach_brief.is_none());
    assert_eq!(migrated.games_considered, report.games_considered);
    assert_eq!(migrated.claims, report.claims);
}

#[test]
fn different_until_ms_values_never_collide_in_the_cache() {
    let archive = archive_of(40, 23);
    let reader = Counting::new(&archive);
    let cache = InsightsCache::new();

    // Warm the cache with an unfiltered report so all 40 games have cached facts.
    let all = InsightsFilter::default();
    let full = cached(&reader, &cache, &all, AccuracyMethod::Lichess);
    assert_eq!(full.games_considered, 40);
    reader.take();

    // An upper bound far in the future selects the exact same 40 games, yet its ReportKey differs
    // from `all` and from a second far-future `until_ms`, so it must not reuse their cached report.
    let future_a = InsightsFilter {
        until_ms: Some(NOW + 10 * DAY),
        ..InsightsFilter::default()
    };
    let future_b = InsightsFilter {
        until_ms: Some(NOW + 20 * DAY),
        ..InsightsFilter::default()
    };
    let report_a = cached(&reader, &cache, &future_a, AccuracyMethod::Lichess);
    assert_eq!(report_a.filter, future_a);
    assert_eq!(report_a.games_considered, 40);
    assert_eq!(cache.stats().report_hits, 0);
    assert_eq!(cache.stats().report_misses, 2);

    let report_b = cached(&reader, &cache, &future_b, AccuracyMethod::Lichess);
    assert_eq!(report_b.filter, future_b);
    assert_eq!(report_b.games_considered, 40);
    assert_eq!(cache.stats().report_hits, 0);
    assert_eq!(cache.stats().report_misses, 3);
    // All per-game facts were already cached from `full`, so no archive records are re-read.
    assert_eq!(reader.take(), (0, 0));

    // Repeating `future_a` hits the cache and preserves `future_a.until_ms`.
    let report_a_again = cached(&reader, &cache, &future_a, AccuracyMethod::Lichess);
    assert_eq!(report_a_again.filter, future_a);
    assert_eq!(cache.stats().report_hits, 1);

    // Narrowing with an earlier `until_ms` yields a different, smaller report and equals fresh.
    let earlier = InsightsFilter {
        until_ms: Some(T0 + 250 * DAY - 1),
        ..InsightsFilter::default()
    };
    let report_earlier = cached(&reader, &cache, &earlier, AccuracyMethod::Lichess);
    assert_eq!(
        report_earlier,
        fresh(&archive, &earlier, AccuracyMethod::Lichess)
    );
    assert!(report_earlier.games_considered > 0 && report_earlier.games_considered < 40);
    assert_eq!(cache.stats().report_misses, 4);
    assert_eq!(reader.take(), (0, 0));

    // Calling `earlier` must not evict facts for games after `until_ms` (`unfiltered == false`).
    let later = InsightsFilter {
        since_ms: Some(T0 + 250 * DAY),
        ..InsightsFilter::default()
    };
    let report_later = cached(&reader, &cache, &later, AccuracyMethod::Lichess);
    assert_eq!(
        report_later,
        fresh(&archive, &later, AccuracyMethod::Lichess)
    );
    assert_eq!(
        report_earlier.games_considered + report_later.games_considered,
        40
    );
    assert_eq!(reader.take(), (0, 0));
}
