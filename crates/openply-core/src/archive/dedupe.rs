//! Game identity resolution, Chess.com live/daily disambiguation, deletion tombstone
//! matching and incoming game record merging for [`Archive`].

use rusqlite::OptionalExtension;

use super::Archive;
use super::games::start_fen;
use super::unique;
use crate::ids::{
    ChessComGameKind, chesscom_typed_id, chesscom_typed_link, chesscom_uuid_link,
    content_ids_for_game,
};
use crate::timecontrol::{clock_differences, speed_for_platform, think_times};
use crate::{Game, GameId, GameResult, Platform, Result, Speed, SpeedOrigin};

/// Whether `deleted` is only the digits this game's uuid starts with, the id a version up to 0.3.0-4
/// gave such a game.
fn is_start_of_uuid(game: &Game, deleted: &str) -> bool {
    game.alternate_ids.iter().any(|alias| {
        alias.len() == "chesscom:".len() + 36
            && alias
                .strip_prefix(deleted)
                .is_some_and(|rest| !rest.starts_with(|next: char| next.is_ascii_digit()))
    })
}

impl Archive {
    /// Resolve any known id (primary or alternate) to the stored primary id.
    ///
    /// Also bridges pre-separation bare `chesscom:<number>` ids and typed `chesscom:daily-<number>`
    /// / `chesscom:live-<number>` ids so existing links, archives and older browser extensions keep
    /// resolving without conflating a live game with a daily game of the same number.
    pub fn resolve_id(&self, any_id: &str) -> Result<Option<GameId>> {
        if let Some(primary) = self.resolve_id_direct(any_id)? {
            return Ok(Some(primary));
        }
        let Some((kind, number)) = chesscom_typed_id(any_id) else {
            return Ok(None);
        };
        match kind {
            Some(ChessComGameKind::Daily) => {
                let bare = format!("chesscom:{number}");
                if let Some(primary) = self.resolve_id_direct(&bare)?
                    && self.chesscom_kind_of_primary(&primary)? == Some(ChessComGameKind::Daily)
                {
                    return Ok(Some(primary));
                }
                Ok(None)
            }
            Some(ChessComGameKind::Live) => {
                let bare = format!("chesscom:{number}");
                if let Some(primary) = self.resolve_id_direct(&bare)?
                    && self.chesscom_kind_of_primary(&primary)? != Some(ChessComGameKind::Daily)
                {
                    return Ok(Some(primary));
                }
                Ok(None)
            }
            None => {
                for typed in [
                    format!("chesscom:live-{number}"),
                    format!("chesscom:daily-{number}"),
                ] {
                    if let Some(primary) = self.resolve_id_direct(&typed)? {
                        return Ok(Some(primary));
                    }
                }
                Ok(None)
            }
        }
    }

    pub(super) fn primary_exists(&self, id: &str) -> Result<bool> {
        Ok(self
            .conn
            .prepare_cached("SELECT 1 FROM games WHERE id = ?1")?
            .query_row([id], |_| Ok(()))
            .optional()?
            .is_some())
    }

    pub(super) fn resolve_id_direct(&self, any_id: &str) -> Result<Option<GameId>> {
        if let Some(id) = self
            .conn
            .prepare_cached("SELECT id FROM games WHERE id = ?1")?
            .query_row([any_id], |row| row.get::<_, String>(0))
            .optional()?
        {
            return Ok(Some(GameId(id)));
        }
        let alt: Option<String> = self
            .conn
            .prepare_cached("SELECT game_id FROM game_alt_ids WHERE alt_id = ?1")?
            .query_row([any_id], |row| row.get(0))
            .optional()?;
        Ok(alt.map(GameId))
    }

    pub(super) fn chesscom_kind_of_primary(
        &self,
        primary: &GameId,
    ) -> Result<Option<ChessComGameKind>> {
        if let Some((Some(kind), _)) = chesscom_typed_id(primary.as_str()) {
            return Ok(Some(kind));
        }
        let row: Option<(Option<String>, Option<String>, Option<i64>)> = self
            .conn
            .prepare_cached("SELECT url, speed, daily_seconds FROM games WHERE id = ?1")?
            .query_row([primary.as_str()], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        let Some((url, speed, daily_seconds)) = row else {
            return Ok(None);
        };
        Ok(chesscom_kind_from_fields(
            url.as_deref(),
            speed.as_deref(),
            daily_seconds,
        ))
    }

    /// Whether a version up to 0.3.0-4 took the primary id from the digits its uuid starts with.
    fn is_named_after_uuid(&self, primary: &GameId) -> Result<bool> {
        if !primary.as_str().starts_with("chesscom:") {
            return Ok(false);
        }
        let url: Option<String> = self
            .conn
            .prepare_cached("SELECT url FROM games WHERE id = ?1")?
            .query_row([primary.as_str()], |row| row.get(0))
            .optional()?
            .flatten();
        Ok(url
            .and_then(|url| chesscom_uuid_link(&url))
            .is_some_and(|(_, old_id)| old_id.as_deref() == Some(primary.as_str())))
    }

    fn is_other_chesscom_kind(
        &self,
        incoming_kind: Option<ChessComGameKind>,
        candidate: &GameId,
    ) -> Result<bool> {
        let Some(incoming_kind) = incoming_kind else {
            return Ok(false);
        };
        Ok(self
            .chesscom_kind_of_primary(candidate)?
            .is_some_and(|stored_kind| stored_kind != incoming_kind))
    }

    /// Primary id the incoming game dedupes to, checking its own id then every alternate in
    /// both directions (`games.id`, `game_alt_ids.alt_id`).
    /// Match the same incoming identities as find_existing. Do not infer extra matches
    /// from undated move sequences shared by distinct games between the same players.
    pub(super) fn deleted_identity(&self, game: &Game) -> Result<Option<GameId>> {
        let mut lookup = self
            .conn
            .prepare_cached("SELECT game_id FROM deleted_game_ids WHERE id = ?1")?;
        let public = public_id(game.id.as_str());
        let incoming_kind = game_chesscom_kind(game);
        let typed = typed_chesscom_candidate(game.id.as_str(), incoming_kind);
        // A bare `chesscom:<n>` daily incoming (e.g. OpenSkak envelope) checks its typed daily id
        // and content/uuid aliases rather than bare `chesscom:<n>`, so deleting a live game never
        // blocks a daily game with the same number.
        let primary_probe = match (chesscom_typed_id(game.id.as_str()), incoming_kind) {
            (Some((None, _)), Some(ChessComGameKind::Daily)) => None,
            _ => Some(&game.id.0),
        };
        for id in primary_probe
            .into_iter()
            .chain(&typed)
            .chain(&public)
            .chain(&game.alternate_ids)
        {
            if let Some(deleted) = lookup
                .query_row([id], |row| row.get(0).map(GameId))
                .optional()?
                && (is_start_of_uuid(game, deleted.as_str())
                    || !is_other_server_game(game, deleted.as_str(), &[]))
            {
                return Ok(Some(deleted));
            }
        }
        self.under_longer_link(
            "SELECT game_id FROM deleted_game_ids
             WHERE id > ?1 AND id < ?1 || '{' AND length(id) = 20",
            game,
        )
    }

    /// A game stored under a player's own Lichess link by a version that did not add the public id
    /// to it. `sql` selects among ids that extend the public one by four characters.
    fn under_longer_link(&self, sql: &str, game: &Game) -> Result<Option<GameId>> {
        let id = game.id.as_str();
        if !id
            .strip_prefix("lichess:")
            .is_some_and(|number| number.len() == 8)
        {
            return Ok(None);
        }
        Ok(self
            .conn
            .prepare_cached(sql)?
            .query_row([id], |row| row.get(0).map(GameId))
            .optional()?)
    }

    pub(super) fn find_existing(&self, game: &Game) -> Result<Option<GameId>> {
        // A game stored under its public Lichess id also answers to a player's longer link; a
        // Chess.com game also checks its typed `daily-` / `live-` id when arriving with a bare id.
        let public = public_id(game.id.as_str());
        let incoming_kind = game_chesscom_kind(game);
        let typed = typed_chesscom_candidate(game.id.as_str(), incoming_kind);
        for known in std::iter::once(&game.id.0)
            .chain(&typed)
            .chain(&public)
            .chain(&game.alternate_ids)
        {
            let Some(id) = self.resolve_id(known)? else {
                continue;
            };
            if self.is_other_chesscom_kind(incoming_kind, &id)? {
                continue;
            }
            if id == game.id {
                return Ok(Some(id));
            }
            // Two games with the same players, moves and result share a content id, but a server
            // never gives two ids to one game. An id made from a uuid's first digits is no server id.
            let server_id = match server_game(id.as_str()) {
                Some(_) if !self.is_named_after_uuid(&id)? => id.as_str(),
                _ => "",
            };
            let aliases = if server_id.is_empty() {
                self.load_game(&id)?
                    .map(|stored| stored.alternate_ids)
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            if !is_other_server_game(game, server_id, &aliases) {
                return Ok(Some(id));
            }
        }
        self.under_longer_link(
            "SELECT id FROM games WHERE id > ?1 AND id < ?1 || '{' AND length(id) = 20",
            game,
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum ServerGame {
    ChessCom {
        kind: Option<ChessComGameKind>,
        number: String,
    },
    Lichess(String),
}

impl ServerGame {
    fn conflicts_with(&self, other: &ServerGame) -> bool {
        match (self, other) {
            (
                ServerGame::ChessCom {
                    kind: k1,
                    number: n1,
                },
                ServerGame::ChessCom {
                    kind: k2,
                    number: n2,
                },
            ) => n1 != n2 || matches!((k1, k2), (Some(a), Some(b)) if a != b),
            (ServerGame::Lichess(a), ServerGame::Lichess(b)) => a != b,
            _ => true,
        }
    }
}

/// The platform and game number of a server id. Content ids and Chess.com uuids have none.
pub(super) fn server_game(id: &str) -> Option<ServerGame> {
    if let Some((kind, number)) = chesscom_typed_id(id) {
        return Some(ServerGame::ChessCom {
            kind,
            number: number.to_string(),
        });
    }
    let (platform, number) = id.split_once(':')?;
    match platform {
        // A player's own link carries four more characters than the public id.
        "lichess" if !number.is_empty() => Some(ServerGame::Lichess(
            number.chars().take(8).collect::<String>().to_lowercase(),
        )),
        _ => None,
    }
}

/// The public form of a server id that is written differently, such as a player's own Lichess link.
pub(super) fn public_id(id: &str) -> Option<String> {
    match server_game(id) {
        Some(ServerGame::Lichess(number)) => {
            let public = format!("lichess:{number}");
            (public != id).then_some(public)
        }
        _ => None,
    }
}

fn chesscom_kind_from_fields(
    url: Option<&str>,
    speed: Option<&str>,
    daily_seconds: Option<i64>,
) -> Option<ChessComGameKind> {
    if let Some((kind, _)) = url.and_then(chesscom_typed_link) {
        return Some(kind);
    }
    if daily_seconds.is_some() || matches!(speed, Some("daily" | "correspondence")) {
        return Some(ChessComGameKind::Daily);
    }
    if matches!(
        speed,
        Some("ultrabullet" | "bullet" | "blitz" | "rapid" | "classical")
    ) {
        return Some(ChessComGameKind::Live);
    }
    None
}

pub(super) fn game_chesscom_kind(game: &Game) -> Option<ChessComGameKind> {
    for id in std::iter::once(game.id.as_str()).chain(game.alternate_ids.iter().map(String::as_str))
    {
        if let Some((Some(kind), _)) = chesscom_typed_id(id) {
            return Some(kind);
        }
    }
    if let Some((kind, _)) = game.url.as_deref().and_then(chesscom_typed_link) {
        return Some(kind);
    }
    if game.platform == Platform::ChessCom || game.id.as_str().starts_with("chesscom:") {
        if game.time_control.is_correspondence() {
            return Some(ChessComGameKind::Daily);
        }
        if matches!(
            game.time_control.speed,
            Some(
                Speed::UltraBullet | Speed::Bullet | Speed::Blitz | Speed::Rapid | Speed::Classical
            )
        ) {
            return Some(ChessComGameKind::Live);
        }
    }
    None
}

/// For a bare `chesscom:<n>` incoming game whose kind is known, its typed `chesscom:daily-<n>`
/// or `chesscom:live-<n>` counterpart.
fn typed_chesscom_candidate(id: &str, kind: Option<ChessComGameKind>) -> Option<String> {
    let (None, number) = chesscom_typed_id(id)? else {
        return None;
    };
    Some(match kind? {
        ChessComGameKind::Daily => format!("chesscom:daily-{number}"),
        ChessComGameKind::Live => format!("chesscom:live-{number}"),
    })
}

/// If `id` is a typed `chesscom:daily-<n>` or `chesscom:live-<n>`, returns the bare `chesscom:<n>`
/// that must not be stored as an alternate id on a typed row (to keep live and daily apart).
pub(super) fn bare_chesscom_alias(id: &str) -> Option<String> {
    let (Some(_), number) = chesscom_typed_id(id)? else {
        return None;
    };
    Some(format!("chesscom:{number}"))
}

pub(super) fn is_bare_chesscom_number(id: &str, number: &str) -> bool {
    matches!(chesscom_typed_id(id), Some((None, n)) if n == number)
}

/// Whether the servers' own ids say that `game` is not the game stored as `id` and `aliases`.
fn is_other_server_game(game: &Game, id: &str, aliases: &[String]) -> bool {
    fn first(id: &str, aliases: &[String]) -> Option<ServerGame> {
        std::iter::once(id)
            .chain(aliases.iter().map(String::as_str))
            .find_map(server_game)
    }
    match (
        first(game.id.as_str(), &game.alternate_ids),
        first(id, aliases),
    ) {
        (Some(incoming), Some(stored)) => incoming.conflicts_with(&stored),
        _ => false,
    }
}

/// New records always carry the content ids OpenSkak would derive, so a later link-less paste
/// of the same game dedupes even when the original arrived with a server id.
pub(super) fn normalize_for_insert(game: &Game) -> Game {
    let mut stored = game.clone();
    let bare_self = bare_chesscom_alias(stored.id.as_str());
    let alternates = stored
        .alternate_ids
        .iter()
        .cloned()
        .chain(public_id(game.id.as_str()))
        .chain(content_ids_for_game(game));
    stored.alternate_ids = unique(alternates)
        .into_iter()
        .filter(|id| id != stored.id.as_str() && bare_self.as_deref() != Some(id.as_str()))
        .collect();
    stored.tags = unique(stored.tags.iter().cloned());
    stored
}

pub(super) fn merge_alternates(stored: &mut Game, incoming: &Game) -> bool {
    let bare_self = bare_chesscom_alias(stored.id.as_str());
    let stored_public = public_id(stored.id.as_str());
    let incoming_public = public_id(incoming.id.as_str());
    let content_ids = content_ids_for_game(incoming);

    // Fast path for duplicate re-imports: if every candidate alias is already stored (or filtered
    // out) and `stored.alternate_ids` itself is already clean, skip cloning and rebuilding.
    let is_excluded =
        |id: &str| id.is_empty() || id == stored.id.as_str() || bare_self.as_deref() == Some(id);
    let stored_clean = {
        let mut clean = true;
        for (i, id) in stored.alternate_ids.iter().enumerate() {
            if is_excluded(id) || stored.alternate_ids[..i].iter().any(|prev| prev == id) {
                clean = false;
                break;
            }
        }
        clean
    };
    if stored_clean {
        let any_new = stored_public
            .iter()
            .chain(std::iter::once(&incoming.id.0))
            .chain(&incoming_public)
            .chain(&incoming.alternate_ids)
            .chain(&content_ids)
            .any(|id| !is_excluded(id) && !stored.alternate_ids.iter().any(|s| s == id));
        if !any_new {
            return false;
        }
    }

    let mut alternates: Vec<String> = stored.alternate_ids.clone();
    alternates.extend(stored_public);
    alternates.push(incoming.id.0.clone());
    alternates.extend(incoming_public);
    alternates.extend(incoming.alternate_ids.iter().cloned());
    alternates.extend(content_ids);
    let merged = unique(alternates)
        .into_iter()
        .filter(|id| id != stored.id.as_str() && bare_self.as_deref() != Some(id.as_str()))
        .collect::<Vec<_>>();
    if merged == stored.alternate_ids {
        return false;
    }
    stored.alternate_ids = merged;
    true
}

/// Fills fields the stored copy lacks from the incoming copy.
/// Returns `(changed, tags_changed, alternates_changed, before_if_analysis_inputs_changed)` so
/// duplicate no-op imports and metadata-only merges skip cloning `Game` and recomputing grades.
pub(super) fn merge_missing_tracking(
    stored: &mut Game,
    incoming: &Game,
) -> (bool, bool, bool, Option<Game>) {
    let alts_changed = merge_alternates(stored, incoming);
    let mut changed = alts_changed;
    let mut before: Option<Game> = None;

    // Moves are only ever taken from a copy that is recognisably the same game: an id match alone
    // comes from untrusted `[Link]`/`[Site]` headers or envelope ids.
    let same_game = same_game_frame(stored, incoming);
    let covers_stored = stored.moves.len() <= incoming.moves.len()
        && incoming
            .moves
            .iter()
            .take(stored.moves.len())
            .zip(stored.moves.iter())
            .all(|(new, old)| new.san == old.san);
    if same_game
        && covers_stored
        && stored.result == GameResult::Unknown
        && incoming.result != GameResult::Unknown
    {
        // A resignation or timeout can finish the game without adding a move.
        stored.result = incoming.result;
        changed = true;
    }
    if same_game && covers_stored && stored.moves.len() < incoming.moves.len() {
        before.get_or_insert_with(|| stored.clone());
        // A truncated (or empty) copy gains the rest of the game; clocks come with the moves, and
        // so do the PGN text and the result, so the record stays self-consistent.
        let mut moves = incoming.moves.clone();
        for (new, old) in moves.iter_mut().zip(&stored.moves) {
            new.clock_ms = new.clock_ms.or(old.clock_ms);
            new.think_ms = new.think_ms.or(old.think_ms);
        }
        stored.moves = moves;
        if !incoming.pgn.trim().is_empty() {
            stored.pgn = incoming.pgn.clone();
        }
        changed = true;
    } else if !same_game {
        // Not provably the same game: keep the stored moves and clocks untouched.
    } else {
        let mut will_mutate_moves = false;
        for (index, old) in stored.moves.iter().enumerate() {
            let Some(new) = incoming.moves.get(index) else {
                continue;
            };
            if new.san != old.san {
                break;
            }
            if (old.clock_ms.is_none() && new.clock_ms.is_some())
                || (old.think_ms.is_none() && new.think_ms.is_some())
                || (old.uci.is_empty() && !new.uci.is_empty())
                || (old.fen_after.is_empty() && !new.fen_after.is_empty())
            {
                will_mutate_moves = true;
                break;
            }
        }
        if will_mutate_moves {
            before.get_or_insert_with(|| stored.clone());
            for (index, old) in stored.moves.iter_mut().enumerate() {
                let Some(new) = incoming.moves.get(index) else {
                    continue;
                };
                if new.san != old.san {
                    // Later moves can have the same SAN in different positions.
                    break;
                }
                if old.clock_ms.is_none() && new.clock_ms.is_some() {
                    old.clock_ms = new.clock_ms;
                    changed = true;
                }
                if old.think_ms.is_none() && new.think_ms.is_some() {
                    old.think_ms = new.think_ms;
                    changed = true;
                }
                if old.uci.is_empty() && !new.uci.is_empty() {
                    old.uci = new.uci.clone();
                    changed = true;
                }
                if old.fen_after.is_empty() && !new.fen_after.is_empty() {
                    old.fen_after = new.fen_after.clone();
                    changed = true;
                }
            }
        }
    }

    // A copy that only knew the date was stored at midnight UTC: take the time of day. That date
    // may have been a local one, which is a day off in UTC for a game played around midnight.
    const DAY_MS: i64 = 86_400_000;
    if same_game
        && let (Some(old), Some(new)) = (stored.started_at, incoming.started_at)
        && old.rem_euclid(DAY_MS) == 0
        && new.rem_euclid(DAY_MS) != 0
        && (old - DAY_MS..old + 2 * DAY_MS).contains(&new)
    {
        stored.started_at = Some(new);
        changed = true;
    }

    if same_game {
        // Without its players or platform a game cannot be found by searching or filtering.
        let unnamed = |name: &str| matches!(name.trim(), "" | "?");
        for (old, new) in [
            (&mut stored.white, &incoming.white),
            (&mut stored.black, &incoming.black),
        ] {
            if unnamed(&old.name) && !unnamed(&new.name) {
                old.name = new.name.clone();
                changed = true;
            }
        }
        if stored.platform == Platform::Unknown
            && matches!(incoming.platform, Platform::ChessCom | Platform::Lichess)
        {
            stored.platform = incoming.platform;
            changed = true;
        }
        if will_merge_time_control(stored, incoming) {
            before.get_or_insert_with(|| stored.clone());
            changed |= merge_time_control(stored, incoming);
        }
    }

    if stored.white.rating.is_none() && incoming.white.rating.is_some() {
        before.get_or_insert_with(|| stored.clone());
        stored.white.rating = incoming.white.rating;
        changed = true;
    }
    if stored.black.rating.is_none() && incoming.black.rating.is_some() {
        before.get_or_insert_with(|| stored.clone());
        stored.black.rating = incoming.black.rating;
        changed = true;
    }
    if stored.white.title.is_none() && incoming.white.title.is_some() {
        stored.white.title = incoming.white.title.clone();
        changed = true;
    }
    if stored.black.title.is_none() && incoming.black.title.is_some() {
        stored.black.title = incoming.black.title.clone();
        changed = true;
    }
    if fill_option(&mut stored.url, &incoming.url)
        | fill_option(&mut stored.external_id, &incoming.external_id)
        | fill_option(&mut stored.termination, &incoming.termination)
        | fill_option(&mut stored.user_color, &incoming.user_color)
        | fill_option(&mut stored.started_at, &incoming.started_at)
        | fill_option(&mut stored.rated, &incoming.rated)
    {
        changed = true;
    }
    if stored.opening.is_none() && incoming.opening.is_some() {
        stored.opening = incoming.opening.clone();
        changed = true;
    } else if let Some(next) = incoming.opening.as_ref()
        && next.book_version.is_some()
        && stored
            .opening
            .as_ref()
            .and_then(|old| old.book_version.as_deref())
            != next.book_version.as_deref()
    {
        // A fresh classification is not "missing" data: it replaces empty legacy names and older
        // book revisions while leaving platform-header-only records untouched.
        stored.opening = incoming.opening.clone();
        changed = true;
    }
    if fill_option(&mut stored.origin, &incoming.origin) {
        changed = true;
    }
    if stored.pgn.trim().is_empty() && !incoming.pgn.trim().is_empty() {
        stored.pgn = incoming.pgn.clone();
        changed = true;
    }

    let mut tags_changed = false;
    let needs_tag_merge = incoming
        .tags
        .iter()
        .any(|t| !t.is_empty() && !stored.tags.iter().any(|s| s == t))
        || stored
            .tags
            .iter()
            .enumerate()
            .any(|(i, t)| t.is_empty() || stored.tags[..i].iter().any(|prev| prev == t));
    if needs_tag_merge {
        let tags = unique(
            stored
                .tags
                .iter()
                .cloned()
                .chain(incoming.tags.iter().cloned()),
        );
        if tags != stored.tags {
            stored.tags = tags;
            tags_changed = true;
            changed = true;
        }
    }

    (changed, tags_changed, alts_changed, before)
}

fn will_merge_time_control(stored: &Game, incoming: &Game) -> bool {
    let old = &stored.time_control;
    let new = &incoming.time_control;
    if !old.is_known() && new.is_known() {
        return true;
    }
    let coarser = matches!(
        (old.speed, new.speed),
        (Some(Speed::UltraBullet), Some(Speed::Bullet))
            | (Some(Speed::Correspondence), Some(Speed::Daily))
    );
    new.speed.is_some()
        && new.speed_origin == SpeedOrigin::Platform
        && (old.speed.is_none() || old.speed_origin == SpeedOrigin::Derived)
        && matches!(incoming.platform, Platform::ChessCom | Platform::Lichess)
        && incoming.platform == stored.platform
        && !coarser
}

/// The game as the grader sees it. It derives a missing think time from the clocks itself, and of
/// the speed it only asks whether the game was played by correspondence. Filling in either leaves
/// an analysis valid.
pub(super) fn as_graded(game: &Game) -> Game {
    let mut graded = game.clone();
    let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
    let derived = think_times(&clocks, game.side_to_move_at_start(), &game.time_control);
    for (record, think) in graded.moves.iter_mut().zip(derived) {
        record.think_ms = record.think_ms.or(think);
    }
    graded.time_control.speed = game
        .time_control
        .is_correspondence()
        .then_some(Speed::Correspondence);
    graded.time_control.speed_origin = SpeedOrigin::Derived;
    graded
}

/// Take a control the stored copy does not know, and the platform's own speed over a derived one.
fn merge_time_control(stored: &mut Game, incoming: &Game) -> bool {
    let old = &stored.time_control;
    let new = &incoming.time_control;
    if !old.is_known() && new.is_known() {
        let mut control = new.clone();
        if old.speed.is_some() && old.speed_origin == SpeedOrigin::Platform {
            control.speed = old.speed;
            control.speed_origin = SpeedOrigin::Platform;
        } else if control.speed_origin == SpeedOrigin::Derived {
            control.speed = speed_for_platform(&control, stored.platform).or(new.speed);
        }
        stored.time_control = control;
        refresh_think_times(stored);
        return true;
    }
    // The extension's envelope has no word for these two and sends the nearest one.
    let coarser = matches!(
        (old.speed, new.speed),
        (Some(Speed::UltraBullet), Some(Speed::Bullet))
            | (Some(Speed::Correspondence), Some(Speed::Daily))
    );
    if new.speed.is_some()
        && new.speed_origin == SpeedOrigin::Platform
        && (old.speed.is_none() || old.speed_origin == SpeedOrigin::Derived)
        && matches!(incoming.platform, Platform::ChessCom | Platform::Lichess)
        && incoming.platform == stored.platform
        && !coarser
    {
        stored.time_control.speed = new.speed;
        stored.time_control.speed_origin = SpeedOrigin::Platform;
        return true;
    }
    false
}

/// Think times for a control that just became known. Recorded ones stay, except those that are what
/// earlier versions worked out from the clocks as if the game had started at 0:00.
fn refresh_think_times(game: &mut Game) {
    let clocks: Vec<Option<u64>> = game.moves.iter().map(|record| record.clock_ms).collect();
    let first = game.side_to_move_at_start();
    let invented = clock_differences(&clocks, first, 0, 0);
    let derived = think_times(&clocks, first, &game.time_control);
    for ((record, think), invented) in game.moves.iter_mut().zip(derived).zip(invented) {
        if record.think_ms.is_none() || record.think_ms == invented {
            record.think_ms = think;
        }
    }
}

/// Whether `incoming` can be the same game as `stored` beyond sharing an id: the same start
/// position, the same players (case- and whitespace-insensitive; an unknown `?` name matches
/// anything) and compatible results (an unfinished `*` copy matches any result).
fn same_game_frame(stored: &Game, incoming: &Game) -> bool {
    fn start_key(game: &Game) -> String {
        start_fen(game)
            .split_ascii_whitespace()
            .take(3)
            .collect::<Vec<_>>()
            .join(" ")
    }
    fn same_player(a: &str, b: &str) -> bool {
        let norm = |name: &str| {
            name.split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
                .to_lowercase()
        };
        let (a, b) = (norm(a), norm(b));
        a.is_empty() || b.is_empty() || a == "?" || b == "?" || a == b
    }
    start_key(stored) == start_key(incoming)
        && same_player(&stored.white.name, &incoming.white.name)
        && same_player(&stored.black.name, &incoming.black.name)
        && (stored.result == incoming.result
            || stored.result == GameResult::Unknown
            || incoming.result == GameResult::Unknown)
}

fn fill_option<T: Clone>(target: &mut Option<T>, incoming: &Option<T>) -> bool {
    if target.is_none() && incoming.is_some() {
        *target = incoming.clone();
        true
    } else {
        false
    }
}
