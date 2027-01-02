//! Library listing, counting, filtering, opening-search folding, sorting, revisions and
//! summary row decoding on [`Archive`].

use rusqlite::params_from_iter;
use rusqlite::types::Value;
use serde::{Deserialize, Serialize};

use super::games::{OwnerResult, OwnerSide};
use super::review::ReviewStatus;
use super::schema::index_exists;
use super::{
    ACCURACY_SQL, Archive, BEST_ANALYSIS_ORDER_A2, ORIGIN_SQL, OWNER_SIDE_SQL, SEARCH_MS_SQL,
    enum_from_text, enum_text,
};
use crate::{
    AccuracyReport, Color, GameId, GameOrigin, GameResult, Opening, Platform, Player, Result, Speed,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GameSort {
    NewestFirst,
    OldestFirst,
    /// Highest accuracy of the archive owner's side first; games without one go last. Both added
    /// sorts keep the numeric case `read_summary` uses, so a row never ranks differently from the
    /// accuracy the list shows (white's when the owning colour is unknown).
    AccuracyFirst,
    /// Highest rating of the archive owner's side in the game first; games without ratings last.
    RatingFirst,
}

/// Change counters for one listed game, for caches of facts derived from it.
///
/// Every content change to a stored game (moves, headers, tags, favourite, opening, owner
/// override) or to a stored analysis gives that row a new value from one archive-wide counter,
/// so equal revisions mean equal content. Rows written before revisions existed read 0 until
/// they next change.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GameRevision {
    pub game: i64,
    /// Revision of the analysis [`Archive::get_analysis`] returns for the game with no profile
    /// given (the same row the summary's accuracy comes from), if there is one.
    pub analysis: Option<i64>,
}

/// Filter for the game list. All fields are optional and combine with AND.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GameQuery {
    pub platform: Option<Platform>,
    pub speed: Option<Speed>,
    pub user_color: Option<Color>,
    pub result: Option<GameResult>,
    pub owner_result: Option<OwnerResult>,
    /// Case-insensitive match on either player's name.
    pub player: Option<String>,
    pub opening_eco: Option<String>,
    /// Search text for the opening. Every word must be part of the opening's name or, when it looks
    /// like one (`B`, then one or two digits), start its ECO code. Case, accents, apostrophes and
    /// Defence/Defense do not matter. Games without an opening never match.
    pub opening: Option<String>,
    /// Inclusive bounds on the opponent's rating. Games without that rating never match. When no
    /// single side is the owner's, either player's rating may match, like the `player` filter.
    pub opponent_rating_min: Option<u16>,
    pub opponent_rating_max: Option<u16>,
    pub tag: Option<String>,
    /// Extra required tags can be combined with the primary tag and the exclusion filter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub required_tags: Vec<String>,
    /// Games carrying this tag are left out (the library hides practice games by default).
    pub exclude_tag: Option<String>,
    pub favourite_only: bool,
    pub analysed_only: bool,
    #[serde(default)]
    pub unanalysed_only: bool,
    pub review_status: Option<ReviewStatus>,
    /// Inclusive lower bound on `started_at` (Unix ms). Games without a date never match.
    pub started_after: Option<i64>,
    /// Inclusive upper bound on `started_at` (Unix ms). Games without a date never match.
    pub started_before: Option<i64>,
    /// The first and last day of the same search as midnight UTC, for games of which only the date
    /// is known. They stand at midnight UTC of their date, whatever the reader's time zone is.
    pub date_only_from: Option<i64>,
    pub date_only_to: Option<i64>,
    pub sort: Option<GameSort>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
}

/// Row for list views: everything a game list needs without loading moves.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GameSummary {
    pub id: GameId,
    pub platform: Platform,
    pub white: crate::Player,
    pub black: crate::Player,
    /// Exactly one owner side, for compatibility with existing user-colour callers.
    pub user_color: Option<Color>,
    /// The full owner relationship, including the Both and Neither cases.
    pub owner_side: OwnerSide,
    pub result: GameResult,
    pub speed: Option<Speed>,
    pub time_control_raw: String,
    pub started_at: Option<i64>,
    pub ply_count: u16,
    pub opening: Option<crate::Opening>,
    /// Where a practice/play-out game was started from, when it came from another game.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<GameOrigin>,
    pub favourite: bool,
    /// Accuracy (default method) of the user's side, or white's when unknown, if analysed.
    pub accuracy: Option<f64>,
    pub analysis_depth: Option<u16>,
    /// Guaranteed timed search budget (ms) of the best stored analysis when timed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis_search_ms: Option<u64>,
    /// User's review progress state, distinct from engine analysis coverage.
    #[serde(default)]
    pub review_status: ReviewStatus,
    #[serde(default)]
    pub review_examined_count: u32,
    #[serde(default)]
    pub review_total_count: u32,
}

/// Columns [`read_summary`] expects, in order (indexes 0..=17, then the origin, the analysis
/// accuracy, the owner side, the review progress and the analysis depth).
const SUMMARY_COLUMNS: &str = "g.id, g.platform, g.white_name, g.white_rating, g.white_title, \
    g.black_name, g.black_rating, g.black_title, g.user_color, g.result, g.speed, \
    g.time_control_raw, g.started_at, g.ply_count, g.opening_eco, g.opening_name, \
    g.opening_book_plies, g.favourite";

impl Archive {
    pub fn list_games(&self, query: &GameQuery) -> Result<Vec<GameSummary>> {
        let mut summaries = Vec::new();
        self.for_each_listed(query, "", |row| {
            summaries.push(read_summary(row)?);
            Ok(())
        })?;
        Ok(summaries)
    }

    /// [`Archive::list_games`] with each game's [`GameRevision`], read in the same query, so a
    /// cache of per-game derived facts can tell which games changed without loading them.
    pub fn list_games_with_revisions(
        &self,
        query: &GameQuery,
    ) -> Result<Vec<(GameSummary, GameRevision)>> {
        let mut listed = Vec::new();
        self.for_each_listed(query, ", g.revision, an.revision", |row| {
            let revision = GameRevision {
                game: row.get(26)?,
                analysis: row.get(27)?,
            };
            listed.push((read_summary(row)?, revision));
            Ok(())
        })?;
        Ok(listed)
    }

    fn list_query_sql(&self, query: &GameQuery, revisions: &str) -> Result<(String, Vec<Value>)> {
        let sort = query.sort.unwrap_or(GameSort::NewestFirst);
        let order = order_clause(sort);
        // A read-only connection cannot create the summary indexes, and SQLite refuses a hint that
        // names a missing one. The same query then reads the rows themselves.
        let hint = |index: &str| -> Result<String> {
            Ok(if index_exists(&self.conn, index)? {
                format!("INDEXED BY {index}")
            } else {
                String::new()
            })
        };
        let origin_index = hint("idx_games_origin")?;
        let summary_index = hint("idx_analyses_summary")?;
        let search_ms_index = hint("idx_analyses_search_ms")?;
        // For paged queries whose sort does not read `analyses`, select the page's rowids first
        // from `games` (using the compact covering index in sort order when possible) before
        // fetching full rows and joining `analyses`/`review_progress`/`origin`. Full-view loads
        // (`limit: None` or huge limits like `loadView`) stay on the direct query to avoid
        // materializing and sorting every row twice.
        let use_page_cte =
            sort != GameSort::AccuracyFirst && query.limit.is_some_and(|n| n <= 10_000);
        let (sql, mut params) = if use_page_cte {
            let (filter, params) = filter_clause_inner(query, false);
            let review_join = if query.review_status.is_some() {
                "LEFT JOIN review_progress rp ON rp.game_id = g.id"
            } else {
                ""
            };
            let sql = format!(
                "WITH page AS MATERIALIZED (
                     SELECT g.rowid AS rid
                     FROM games g
                     {review_join}
                     WHERE {filter}
                     ORDER BY {order}
                     LIMIT ? OFFSET ?
                 )
                 SELECT {SUMMARY_COLUMNS},
                        (SELECT {ORIGIN_SQL} FROM games og {origin_index}
                         WHERE og.id = g.id AND {ORIGIN_SQL} IS NOT NULL),
                        {ACCURACY_SQL}, {OWNER_SIDE_SQL}, rp.status, rp.examined_plies, rp.key_moments_total,
                        an.depth,
                        (SELECT {SEARCH_MS_SQL} FROM analyses as2 {search_ms_index}
                         WHERE as2.game_id = an.game_id AND as2.profile_id = an.profile_id
                           AND {SEARCH_MS_SQL} IS NOT NULL){revisions}
                 FROM page
                 JOIN games g ON g.rowid = page.rid
                 LEFT JOIN analyses an {summary_index} ON an.game_id = g.id AND an.profile_id = (
                     SELECT a2.profile_id FROM analyses a2
                     WHERE a2.game_id = g.id
                     ORDER BY {BEST_ANALYSIS_ORDER_A2}
                     LIMIT 1
                 )
                 LEFT JOIN review_progress rp ON rp.game_id = g.id
                 ORDER BY {order}"
            );
            (sql, params)
        } else {
            let (filter, params) = filter_clause(query);
            let sql = format!(
                "SELECT {SUMMARY_COLUMNS},
                        (SELECT {ORIGIN_SQL} FROM games og {origin_index}
                         WHERE og.id = g.id AND {ORIGIN_SQL} IS NOT NULL),
                        {ACCURACY_SQL}, {OWNER_SIDE_SQL}, rp.status, rp.examined_plies, rp.key_moments_total,
                        an.depth,
                        (SELECT {SEARCH_MS_SQL} FROM analyses as2 {search_ms_index}
                         WHERE as2.game_id = an.game_id AND as2.profile_id = an.profile_id
                           AND {SEARCH_MS_SQL} IS NOT NULL){revisions}
                 FROM games g
                 LEFT JOIN analyses an {summary_index} ON an.game_id = g.id AND an.profile_id = (
                     SELECT a2.profile_id FROM analyses a2
                     WHERE a2.game_id = g.id
                     ORDER BY {BEST_ANALYSIS_ORDER_A2}
                     LIMIT 1
                 )
                 LEFT JOIN review_progress rp ON rp.game_id = g.id
                 WHERE {filter}
                 ORDER BY {order}
                 LIMIT ? OFFSET ?"
            );
            (sql, params)
        };

        params.push(Value::Integer(query.limit.map(i64::from).unwrap_or(-1)));
        params.push(Value::Integer(i64::from(query.offset.unwrap_or(0))));
        Ok((sql, params))
    }

    /// `revisions` is the extra columns to select: they sit behind each row's JSON, so a list that
    /// does not need them must not pay for walking past it.
    fn for_each_listed(
        &self,
        query: &GameQuery,
        revisions: &str,
        mut each: impl FnMut(&rusqlite::Row<'_>) -> Result<()>,
    ) -> Result<()> {
        let (sql, params) = self.list_query_sql(query, revisions)?;
        let mut statement = self.conn.prepare(&sql)?;
        let mut rows = statement.query(params_from_iter(params.iter()))?;
        while let Some(row) = rows.next()? {
            each(row)?;
        }
        Ok(())
    }

    /// Games whose stored record contains `placement` (the first field of a FEN), newest first.
    ///
    /// A cheap first pass for position lookups: every game that reaches the board is included, but
    /// the text may also come from elsewhere in the record, and side to move, castling and en
    /// passant are not compared, so the caller still has to match the positions. Every importer
    /// stores FENs in canonical form; pass the placement of a normalised FEN.
    pub fn games_containing_placement(&self, placement: &str) -> Result<Vec<GameId>> {
        let order = order_clause(GameSort::NewestFirst);
        let mut statement = self.conn.prepare(&format!(
            "SELECT g.id FROM games g WHERE instr(g.game_json, ?1) > 0 ORDER BY {order}"
        ))?;
        let ids = statement.query_map([placement], |row| Ok(GameId(row.get(0)?)))?;
        Ok(ids.collect::<rusqlite::Result<_>>()?)
    }

    fn count_query_sql(&self, query: &GameQuery) -> (String, Vec<Value>) {
        // Fast path for the default unfiltered Library view (only excluding one tag, e.g. practice):
        // subtract the small tagged set from the total count instead of probing `tags` for every game.
        if let Some(tag) = only_excluded_tag(query) {
            return (
                "SELECT (SELECT COUNT(*) FROM games) - (
                     SELECT COUNT(DISTINCT t.game_id)
                     FROM tags t
                     JOIN games g ON g.id = t.game_id
                     WHERE lower(t.tag) = lower(?1)
                 )"
                .to_string(),
                vec![Value::Text(tag.to_string())],
            );
        }
        let (filter, values) = filter_clause_inner(query, false);
        let review_join = if query.review_status.is_some() {
            "LEFT JOIN review_progress rp ON rp.game_id = g.id"
        } else {
            ""
        };
        (
            format!("SELECT COUNT(*) FROM games g {review_join} WHERE {filter}"),
            values,
        )
    }

    pub fn count_games(&self, query: &GameQuery) -> Result<u64> {
        let (sql, values) = self.count_query_sql(query);
        let count: i64 = self
            .conn
            .query_row(&sql, params_from_iter(values.iter()), |row| row.get(0))?;
        Ok(count.max(0) as u64)
    }
}

/// A game without a time of day is stored at midnight UTC of its date. A game that really began in
/// that second counts as one, which moves it by a day at most.
const DATE_ONLY_SQL: &str = "g.started_at % 86400000 = 0";

/// SQL for the archive owner's accuracy on a row: the stored default-method accuracy of the one
/// owned side. Both and Neither keep the old unknown-side behaviour and use White. [`read_summary`]
/// applies the same fallback in Rust, so a row never ranks differently from the accuracy it shows.
const OWN_ACCURACY_SQL: &str = "CASE WHEN %OWNER_SIDE% = 'black' \
    THEN json_extract(%ACCURACY%, '$.black.overall') \
    ELSE json_extract(%ACCURACY%, '$.white.overall') END";

/// SQL for the archive owner's rating in a game. Both and Neither use White, matching the previous
/// unknown-side fallback rather than inventing an owner rating for an ambiguous game.
const OWN_RATING_SQL: &str =
    "CASE WHEN %OWNER_SIDE% = 'black' THEN g.black_rating ELSE g.white_rating END";

fn own_value_sql(template: &str) -> String {
    template
        .replace("%OWNER_SIDE%", OWNER_SIDE_SQL)
        .replace("%ACCURACY%", ACCURACY_SQL)
}

/// ORDER BY for a [`GameSort`]. Rows the sort cannot rank (no analysis, no rating, no date) go
/// last, then descend, then the id, so successive pages never repeat or drop a game.
/// In SQLite, `NULL` sorts smallest, so `DESC` places `NULL` last without a leading `IS NULL` term,
/// allowing `NewestFirst` to scan `idx_games_search` directly in order.
fn order_clause(sort: GameSort) -> String {
    let newest = "g.started_at DESC, g.id ASC";
    match sort {
        GameSort::NewestFirst => newest.to_string(),
        GameSort::OldestFirst => "(g.started_at IS NULL), g.started_at ASC, g.id ASC".to_string(),
        GameSort::AccuracyFirst => {
            let accuracy = own_value_sql(OWN_ACCURACY_SQL);
            format!("{accuracy} DESC, g.started_at DESC, g.id ASC")
        }
        GameSort::RatingFirst => {
            let rating = own_value_sql(OWN_RATING_SQL);
            format!("{rating} DESC, g.started_at DESC, g.id ASC")
        }
    }
}

/// Returns the excluded tag when `query` has no filter other than `exclude_tag`.
fn only_excluded_tag(query: &GameQuery) -> Option<&str> {
    let tag = query.exclude_tag.as_deref()?;
    let has_other_filter = query.platform.is_some()
        || query.speed.is_some()
        || query.user_color.is_some()
        || query.result.is_some()
        || query.owner_result.is_some()
        || query
            .player
            .as_deref()
            .is_some_and(|p| !p.trim().is_empty())
        || query.opening_eco.as_deref().is_some_and(|e| !e.is_empty())
        || !opening_words(query.opening.as_deref().unwrap_or_default()).is_empty()
        || query.opponent_rating_min.is_some()
        || query.opponent_rating_max.is_some()
        || query.tag.as_deref().is_some_and(|t| !t.is_empty())
        || query.required_tags.iter().any(|t| !t.is_empty())
        || query.favourite_only
        || query.analysed_only
        || query.unanalysed_only
        || query.review_status.is_some()
        || query.started_after.is_some()
        || query.started_before.is_some();
    (!has_other_filter).then_some(tag)
}

/// WHERE clause plus bound values for every [`GameQuery`] filter.
fn filter_clause(query: &GameQuery) -> (String, Vec<Value>) {
    filter_clause_inner(query, true)
}

/// When `wrap_search` is true, search clauses run in a `rowid IN (...)` subquery so outer queries
/// that also read non-indexed columns from `games` still evaluate search conditions on
/// `idx_games_search` alone. When false (for `count_games` and the `page` CTE), `g` only needs
/// indexed columns so clauses apply directly and can scan `idx_games_search` in order.
fn filter_clause_inner(query: &GameQuery, wrap_search: bool) -> (String, Vec<Value>) {
    let mut clauses: Vec<String> = Vec::new();
    let mut values: Vec<Value> = Vec::new();

    if let Some(platform) = query.platform {
        clauses.push("g.platform = ?".into());
        values.push(Value::Text(enum_text(&platform).unwrap_or_default()));
    }
    if let Some(speed) = query.speed {
        clauses.push("g.speed = ?".into());
        values.push(Value::Text(enum_text(&speed).unwrap_or_default()));
    }
    if let Some(color) = query.user_color {
        clauses.push(format!("{OWNER_SIDE_SQL} = ?"));
        values.push(Value::Text(match color {
            Color::White => "white".into(),
            Color::Black => "black".into(),
        }));
    }
    if let Some(result) = query.result {
        clauses.push("g.result = ?".into());
        values.push(Value::Text(result.as_pgn().to_string()));
    }
    if let Some(result) = query.owner_result {
        let clause = match result {
            OwnerResult::Win => format!(
                "(({OWNER_SIDE_SQL} = 'white' AND g.result = '1-0') OR \
                  ({OWNER_SIDE_SQL} = 'black' AND g.result = '0-1'))"
            ),
            OwnerResult::Loss => format!(
                "(({OWNER_SIDE_SQL} = 'white' AND g.result = '0-1') OR \
                  ({OWNER_SIDE_SQL} = 'black' AND g.result = '1-0'))"
            ),
            OwnerResult::Draw => format!(
                "(({OWNER_SIDE_SQL} = 'white' OR {OWNER_SIDE_SQL} = 'black') \
                  AND g.result = '1/2-1/2')"
            ),
            OwnerResult::Both => format!("{OWNER_SIDE_SQL} = 'both'"),
            OwnerResult::Neither => format!("{OWNER_SIDE_SQL} = 'neither'"),
            OwnerResult::Mine => format!("{OWNER_SIDE_SQL} IN ('white', 'black', 'both')"),
        };
        clauses.push(clause);
    }
    if let Some(player) = query
        .player
        .as_deref()
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let pattern = format!("%{}%", escape_like(&player.to_lowercase()));
        clauses.push("(g.white_l LIKE ? ESCAPE '\\' OR g.black_l LIKE ? ESCAPE '\\')".into());
        values.push(Value::Text(pattern.clone()));
        values.push(Value::Text(pattern));
    }
    if let Some(eco) = query.opening_eco.as_deref().filter(|eco| !eco.is_empty()) {
        clauses.push("upper(g.opening_eco) = upper(?)".into());
        values.push(Value::Text(eco.to_string()));
    }
    for tag in query
        .tag
        .iter()
        .chain(&query.required_tags)
        .filter(|tag| !tag.is_empty())
    {
        clauses.push("g.id IN (SELECT t.game_id FROM tags t WHERE lower(t.tag) = lower(?))".into());
        values.push(Value::Text(tag.clone()));
    }
    if let Some(tag) = &query.exclude_tag {
        clauses.push(
            "g.id NOT IN (SELECT t.game_id FROM tags t WHERE lower(t.tag) = lower(?) AND t.game_id IS NOT NULL)"
                .into(),
        );
        values.push(Value::Text(tag.to_string()));
    }
    if query.favourite_only {
        clauses.push("g.favourite = 1".into());
    }
    if query.analysed_only {
        clauses.push("EXISTS (SELECT 1 FROM analyses a WHERE a.game_id = g.id)".into());
    }
    if query.unanalysed_only {
        clauses.push("NOT EXISTS (SELECT 1 FROM analyses a WHERE a.game_id = g.id)".into());
    }
    if let Some(status) = query.review_status {
        match status {
            ReviewStatus::Unreviewed => {
                clauses.push("(rp.status IS NULL OR rp.status = 'unreviewed')".into());
            }
            ReviewStatus::InReview => {
                clauses.push("rp.status = 'in_review'".into());
            }
            ReviewStatus::Reviewed => {
                clauses.push("rp.status = 'reviewed'".into());
            }
        }
    }
    let (mut search, mut search_values) = search_clauses(query);
    // The dates go wherever the search is, or alone to the date index.
    let (dates, date_values) = if !wrap_search || search.is_empty() {
        (&mut clauses, &mut values)
    } else {
        (&mut search, &mut search_values)
    };
    if let Some(after) = query.started_after {
        let day = query.date_only_from.unwrap_or(after);
        // The first bound is the wider one, for the index.
        dates.push(format!(
            "g.started_at >= ? AND g.started_at >= CASE WHEN {DATE_ONLY_SQL} THEN ? ELSE ? END"
        ));
        date_values.extend([after.min(day), day, after].map(Value::Integer));
    }
    if let Some(before) = query.started_before {
        let day = query.date_only_to.unwrap_or(before);
        dates.push(format!(
            "g.started_at <= ? AND g.started_at <= CASE WHEN {DATE_ONLY_SQL} THEN ? ELSE ? END"
        ));
        date_values.extend([before.max(day), day, before].map(Value::Integer));
    }
    if !search.is_empty() {
        if wrap_search {
            // Found in idx_games_search alone, so only the rows of matching games are read.
            clauses.push(format!(
                "g.rowid IN (SELECT g.rowid FROM games g WHERE {})",
                search.join(" AND ")
            ));
        } else {
            clauses.append(&mut search);
        }
        values.append(&mut search_values);
    }

    let filter = if clauses.is_empty() {
        "1 = 1".to_string()
    } else {
        clauses.join(" AND ")
    };
    (filter, values)
}

/// Spellings that make no difference in an opening search: the accents used in opening names, both
/// apostrophes, and Defence for Defense. Applied to the lower-case name and the search text alike.
const OPENING_FOLDS: [(&str, &str); 12] = [
    ("'", ""),
    ("\u{2019}", ""),
    ("ü", "u"),
    ("ö", "o"),
    ("ó", "o"),
    ("ø", "o"),
    ("ä", "a"),
    ("á", "a"),
    ("é", "e"),
    ("ć", "c"),
    ("č", "c"),
    ("defence", "defense"),
];

/// The words of an opening search: letters and digits only, so none needs escaping in a LIKE.
fn opening_words(text: &str) -> Vec<String> {
    let folded = OPENING_FOLDS
        .iter()
        .fold(text.to_lowercase(), |text, (from, to)| {
            text.replace(from, to)
        });
    folded
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(str::to_string)
        .collect()
}

pub(super) fn folded_opening_sql() -> String {
    OPENING_FOLDS
        .iter()
        .fold("lower(g.opening_name)".to_string(), |sql, (from, to)| {
            format!("replace({sql}, '{}', '{to}')", from.replace('\'', "''"))
        })
}

fn is_eco_prefix(word: &str) -> bool {
    matches!(word.as_bytes(), [b'a'..=b'e', digits @ ..]
        if matches!(digits.len(), 1 | 2) && digits.iter().all(u8::is_ascii_digit))
}

/// The opening and opponent rating searches: conditions on columns of `idx_games_search` only.
fn search_clauses(query: &GameQuery) -> (Vec<String>, Vec<Value>) {
    let mut clauses = Vec::new();
    let mut values = Vec::new();
    for word in opening_words(query.opening.as_deref().unwrap_or_default()) {
        let name = format!("{} LIKE ?", folded_opening_sql());
        values.push(Value::Text(format!("%{word}%")));
        if is_eco_prefix(&word) {
            clauses.push(format!("({name} OR g.opening_eco LIKE ?)"));
            values.push(Value::Text(format!("{word}%")));
        } else {
            clauses.push(name);
        }
    }
    if query.opponent_rating_min.is_some() || query.opponent_rating_max.is_some() {
        let within = |column: &str| {
            let min = query.opponent_rating_min.unwrap_or(0);
            let max = query.opponent_rating_max.unwrap_or(u16::MAX);
            format!("{column} BETWEEN {min} AND {max}")
        };
        let (white, black) = (within("g.white_rating"), within("g.black_rating"));
        // If both sides are within range (or neither is), owner derivation is skipped altogether.
        clauses.push(format!(
            "(({white} AND {black}) OR (({white} OR {black}) AND CASE {OWNER_SIDE_SQL} \
             WHEN 'white' THEN {black} WHEN 'black' THEN {white} ELSE 1 END))"
        ));
    }
    (clauses, values)
}

fn escape_like(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('%', "\\%")
        .replace('_', "\\_")
}

fn read_summary(row: &rusqlite::Row<'_>) -> Result<GameSummary> {
    let platform: String = row.get(1)?;
    let white_rating: Option<i64> = row.get(3)?;
    let white_title: Option<String> = row.get(4)?;
    let black_rating: Option<i64> = row.get(6)?;
    let black_title: Option<String> = row.get(7)?;
    let _stored_user_color: Option<String> = row.get(8)?;
    let result: String = row.get(9)?;
    let speed: Option<String> = row.get(10)?;
    let ply_count: i64 = row.get(13)?;
    let opening_eco: Option<String> = row.get(14)?;
    let opening_name: Option<String> = row.get(15)?;
    let opening_book_plies: Option<i64> = row.get(16)?;
    let favourite: i64 = row.get(17)?;
    let origin_json: Option<String> = row.get(18)?;
    let accuracy_json: Option<String> = row.get(19)?;
    let owner_side: String = row.get(20)?;
    let review_status_raw: Option<String> = row.get(21)?;
    let examined_plies_raw: Option<String> = row.get(22)?;
    let key_moments_total: Option<i64> = row.get(23)?;
    let analysis_depth: Option<u16> = row.get(24)?;
    let analysis_search_ms: Option<i64> = row.get(25)?;

    let owner_side: OwnerSide = enum_from_text(&owner_side)?;
    let user_color = match owner_side {
        OwnerSide::White => Some(Color::White),
        OwnerSide::Black => Some(Color::Black),
        OwnerSide::Both | OwnerSide::Neither => None,
    };
    let opening = opening_name.map(|name| {
        Opening::new(
            opening_eco,
            name,
            opening_book_plies.map(|plies| plies.clamp(0, i64::from(u16::MAX)) as u16),
        )
    });

    // An analysis whose accuracy cannot be read is listed as not analysed.
    let report = accuracy_json.and_then(|json| serde_json::from_str::<AccuracyReport>(&json).ok());
    let accuracy = report.as_ref().and_then(|report| {
        let side = match user_color.unwrap_or(Color::White) {
            Color::White => report.white,
            Color::Black => report.black,
        };
        side.overall
    });

    let review_status = review_status_raw
        .as_deref()
        .and_then(|raw| enum_from_text::<ReviewStatus>(raw).ok())
        .unwrap_or(ReviewStatus::Unreviewed);
    let review_examined_count = examined_plies_raw
        .as_deref()
        .and_then(|raw| serde_json::from_str::<Vec<u32>>(raw).ok())
        .map(|plies| plies.len() as u32)
        .unwrap_or(0);
    let review_total_count = key_moments_total.unwrap_or(0).max(0) as u32;

    Ok(GameSummary {
        id: GameId(row.get(0)?),
        platform: enum_from_text(&platform)?,
        white: Player {
            name: row.get(2)?,
            rating: white_rating.map(|rating| rating.clamp(0, i64::from(u16::MAX)) as u16),
            title: white_title,
        },
        black: Player {
            name: row.get(5)?,
            rating: black_rating.map(|rating| rating.clamp(0, i64::from(u16::MAX)) as u16),
            title: black_title,
        },
        user_color,
        owner_side,
        result: GameResult::from_pgn(&result),
        speed: speed.map(|speed| enum_from_text(&speed)).transpose()?,
        time_control_raw: row.get(11)?,
        started_at: row.get(12)?,
        ply_count: ply_count.clamp(0, i64::from(u16::MAX)) as u16,
        opening,
        origin: origin_json.and_then(|raw| serde_json::from_str::<GameOrigin>(&raw).ok()),
        favourite: favourite != 0,
        accuracy,
        analysis_depth: report.and(analysis_depth),
        analysis_search_ms: report
            .and(analysis_search_ms)
            .and_then(|ms| u64::try_from(ms).ok()),
        review_status,
        review_examined_count,
        review_total_count,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rusqlite::Connection;

    fn query_plan(conn: &Connection, sql: &str, params: &[Value]) -> Vec<String> {
        let mut stmt = conn.prepare(&format!("EXPLAIN QUERY PLAN {sql}")).unwrap();
        stmt.query_map(params_from_iter(params.iter()), |row| {
            row.get::<_, String>(3)
        })
        .unwrap()
        .map(std::result::Result::unwrap)
        .collect()
    }

    #[test]
    fn paged_newest_oldest_and_search_queries_use_covering_indexes_without_sorting_games() {
        let archive = Archive::open_in_memory().unwrap();
        let default_library = GameQuery {
            exclude_tag: Some("practice".into()),
            sort: Some(GameSort::NewestFirst),
            limit: Some(100),
            offset: Some(0),
            ..GameQuery::default()
        };
        let (sql, params) = archive.list_query_sql(&default_library, "").unwrap();
        let plan = query_plan(&archive.conn, &sql, &params);
        let page_end = plan
            .iter()
            .position(|step| step == "SCAN page")
            .expect("page CTE materialized");
        let page_plan = &plan[..page_end];
        assert!(
            page_plan
                .iter()
                .any(|step| step.contains("COVERING INDEX idx_games_search")),
            "expected idx_games_search in page plan: {page_plan:?}"
        );
        assert!(
            !page_plan
                .iter()
                .any(|step| step.contains("USE TEMP B-TREE FOR ORDER BY")),
            "paged newest-first must not sort all games: {page_plan:?}"
        );

        let oldest = GameQuery {
            sort: Some(GameSort::OldestFirst),
            ..default_library.clone()
        };
        let (sql, params) = archive.list_query_sql(&oldest, "").unwrap();
        let plan = query_plan(&archive.conn, &sql, &params);
        let page_end = plan
            .iter()
            .position(|step| step == "SCAN page")
            .expect("page CTE materialized");
        let page_plan = &plan[..page_end];
        assert!(
            page_plan
                .iter()
                .any(|step| step.contains("COVERING INDEX idx_games_oldest")),
            "expected idx_games_oldest in oldest page plan: {page_plan:?}"
        );
        assert!(
            !page_plan
                .iter()
                .any(|step| step.contains("USE TEMP B-TREE FOR ORDER BY")),
            "paged oldest-first must not sort all games: {page_plan:?}"
        );

        let broad_rating = GameQuery {
            opponent_rating_min: Some(1100),
            opponent_rating_max: Some(2300),
            ..default_library.clone()
        };
        let (sql, params) = archive.list_query_sql(&broad_rating, "").unwrap();
        let plan = query_plan(&archive.conn, &sql, &params);
        let page_end = plan
            .iter()
            .position(|step| step == "SCAN page")
            .expect("page CTE materialized");
        let page_plan = &plan[..page_end];
        assert!(
            page_plan
                .iter()
                .any(|step| step.contains("COVERING INDEX idx_games_search")),
            "expected idx_games_search for broad rating page: {page_plan:?}"
        );
        assert!(
            !page_plan
                .iter()
                .any(|step| step.contains("USE TEMP B-TREE FOR ORDER BY")),
            "broad rating page must stream in index order: {page_plan:?}"
        );

        let (count_sql, count_params) = archive.count_query_sql(&default_library);
        let count_plan = query_plan(&archive.conn, &count_sql, &count_params);
        assert!(
            count_plan
                .iter()
                .any(|step| step.contains("idx_tags_lower_tag")),
            "default library count should subtract tagged rows via idx_tags_lower_tag: {count_plan:?}"
        );
        assert!(
            !count_plan
                .iter()
                .any(|step| step.contains("review_progress")),
            "count without review_status must not join review_progress: {count_plan:?}"
        );

        let (rating_count_sql, rating_count_params) = archive.count_query_sql(&broad_rating);
        let rating_count_plan = query_plan(&archive.conn, &rating_count_sql, &rating_count_params);
        assert!(
            rating_count_plan
                .iter()
                .any(|step| step.contains("COVERING INDEX idx_games_search")),
            "broad rating count should stay on idx_games_search: {rating_count_plan:?}"
        );
        assert!(
            !rating_count_plan
                .iter()
                .any(|step| step.contains("INTEGER PRIMARY KEY")),
            "broad rating count must not look up games table rows: {rating_count_plan:?}"
        );
    }
}
