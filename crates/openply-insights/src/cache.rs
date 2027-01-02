//! Incremental insights: per-game facts and whole reports, cached by content revision.
//!
//! Deriving a game's [`GameFacts`] means reading the full game and its analysis back from the
//! archive, deserialising both and replaying the moves (recurring positions, principles). The
//! archive stamps every game and analysis row with a revision that changes whenever its content
//! does ([`GameRevision`]), so facts derived once stay valid until that revision, the owner's
//! colour, the accuracy method or the derivation rules ([`FACTS_RULES_VERSION`]) change. A filter
//! change then reads only the games it has not seen in their current state.
//!
//! A report is a pure function of its filter and its games' facts (the generation time aside), so
//! a repeated filter over unchanged games reuses the whole report, keyed by the same revisions.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard};

use openply_core::archive::{GameRevision, GameSummary};
use openply_core::{AccuracyMethod, Color};

use crate::model::{GameFacts, InsightsFilter, InsightsReport};

/// Version of the per-game fact derivation and the report rules. Bump it whenever `load` or the
/// detectors change what they derive from the same stored game and analysis, so facts and
/// reports cached under the old rules are not reused.
/// Version 5 excludes correspondence/daily games from clock-loss denominators, unifies book-time
/// share, enforces the game-count gate on descriptive claims, retains the latest point on trend
/// downsampling, aligns conversion fallback with win rate, excludes unknown results from thrown
/// games, and carries per-split example ids.
/// Version 6 re-reads facts stored before the finer blunder causes, takes the even-pace budget from
/// the same line as Review, and rewords the centre principle.
pub const FACTS_RULES_VERSION: u32 = 6;

/// Reports kept for repeated filter/report combinations (the filters a user flips between).
pub(crate) const MAX_REPORTS: usize = 8;

/// What a game's cached facts were derived from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct FactsKey {
    revision: GameRevision,
    color: Color,
    method: AccuracyMethod,
    rules_version: u32,
    /// The number of [`openply_principles::RULES_VERSION`]: the facts hold principle violations.
    #[serde(default)]
    principles_version: u32,
}

/// The number at the end of a rules version such as `openply-principles-3`.
fn version_number(version: &str) -> u32 {
    version
        .rsplit('-')
        .next()
        .and_then(|number| number.parse().ok())
        .unwrap_or(0)
}

impl FactsKey {
    pub(crate) fn new(revision: GameRevision, color: Color, method: AccuracyMethod) -> FactsKey {
        FactsKey {
            revision,
            color,
            method,
            rules_version: FACTS_RULES_VERSION,
            principles_version: version_number(openply_principles::RULES_VERSION),
        }
    }
}

/// The games a filter selects, before any game or analysis is read: each with the owner's colour
/// and, when the reader knows revisions, the key its facts are cached under.
pub(crate) struct Listed {
    pub games: Vec<(GameSummary, Color, Option<FactsKey>)>,
    pub unattributed: u32,
    pub archive_total: u32,
    /// The filter selects every game (so the list says which cached games still exist).
    pub unfiltered: bool,
}

impl Listed {
    /// The report key for this list, or `None` when some game has no revision.
    pub(crate) fn report_key(
        &self,
        filter: &InsightsFilter,
        method: AccuracyMethod,
    ) -> Option<ReportKey> {
        let games = self
            .games
            .iter()
            .map(|(summary, _, key)| key.map(|key| (summary.id.as_str().to_string(), key)))
            .collect::<Option<Vec<_>>>()?;
        Some(ReportKey {
            filter: filter.clone(),
            method,
            rules_version: FACTS_RULES_VERSION,
            games,
            unattributed: self.unattributed,
            archive_total: self.archive_total,
        })
    }
}

/// Everything a report is computed from, except the generation time.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ReportKey {
    filter: InsightsFilter,
    method: AccuracyMethod,
    rules_version: u32,
    /// The considered games in list order, each with what its facts were derived from.
    games: Vec<(String, FactsKey)>,
    unattributed: u32,
    archive_total: u32,
}

/// How often the cache answered, for tests and diagnostics.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct CacheStats {
    pub facts_hits: u64,
    pub facts_misses: u64,
    pub report_hits: u64,
    pub report_misses: u64,
}

#[derive(Default)]
struct Inner {
    facts: HashMap<String, (FactsKey, GameFacts)>,
    /// Most recently used last.
    reports: VecDeque<(ReportKey, InsightsReport)>,
    stats: CacheStats,
}

/// Per-game facts and recent reports for one archive. Hold one per open archive for the life of
/// the process and pass it to [`crate::insights_cached`]; it is safe to share between threads.
#[derive(Default)]
pub struct InsightsCache {
    inner: Mutex<Inner>,
}

impl std::fmt::Debug for InsightsCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let inner = self.lock();
        f.debug_struct("InsightsCache")
            .field("games", &inner.facts.len())
            .field("reports", &inner.reports.len())
            .field("stats", &inner.stats)
            .finish()
    }
}

impl InsightsCache {
    pub fn new() -> InsightsCache {
        InsightsCache::default()
    }

    pub fn stats(&self) -> CacheStats {
        self.lock().stats
    }

    /// Drop everything (for example after the archive was replaced underneath).
    pub fn clear(&self) {
        let mut inner = self.lock();
        inner.facts.clear();
        inner.reports.clear();
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|error| error.into_inner())
    }

    pub(crate) fn facts(&self, id: &str, key: &FactsKey) -> Option<GameFacts> {
        let mut inner = self.lock();
        let hit = inner
            .facts
            .get(id)
            .filter(|(stored, _)| stored == key)
            .map(|(_, facts)| facts.clone());
        if hit.is_some() {
            inner.stats.facts_hits += 1;
        } else {
            inner.stats.facts_misses += 1;
        }
        hit
    }

    pub(crate) fn store_facts(&self, id: &str, key: FactsKey, facts: GameFacts) {
        self.lock().facts.insert(id.to_string(), (key, facts));
    }

    /// Keep facts only for `ids` (every game an unfiltered list returned).
    pub(crate) fn retain_facts<'a>(&self, ids: impl IntoIterator<Item = &'a str>) {
        let keep: HashSet<&str> = ids.into_iter().collect();
        self.lock().facts.retain(|id, _| keep.contains(id.as_str()));
    }

    pub(crate) fn report(&self, key: &ReportKey) -> Option<InsightsReport> {
        let mut inner = self.lock();
        match inner.reports.iter().position(|(stored, _)| stored == key) {
            Some(index) => {
                inner.stats.report_hits += 1;
                let entry = inner.reports.remove(index)?;
                let report = entry.1.clone();
                inner.reports.push_back(entry);
                Some(report)
            }
            None => {
                inner.stats.report_misses += 1;
                None
            }
        }
    }

    pub(crate) fn store_report(&self, key: ReportKey, report: InsightsReport) {
        let mut inner = self.lock();
        inner.reports.retain(|(stored, _)| *stored != key);
        while inner.reports.len() >= MAX_REPORTS {
            inner.reports.pop_front();
        }
        inner.reports.push_back((key, report));
    }
}
