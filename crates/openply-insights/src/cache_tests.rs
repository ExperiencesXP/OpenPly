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
