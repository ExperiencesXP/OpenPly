//! PGN import, online account sync, linked account management and automatic sync intervals
//! on [`Backend`].

use std::collections::BTreeMap;
use std::sync::Arc;

use openply_core::archive::{
    AccountGames, AccountSyncCheckpoint, Archive, ImportMode, UpsertOutcome, UpsertResult,
};
use openply_core::{Game, GameId, LinkedAccount, Platform, Result as CoreResult};
use openply_import::ImportError;
use openply_import::chesscom::ChessComClient;
use openply_import::lichess::LichessClient;
use serde::{Deserialize, Serialize};

use super::{Backend, lock};
use crate::error::AppError;

/// The `sync-progress` event payload: how much of an account sync has landed so far. One event per
/// stored batch, plus a final one with the totals (which is how a sync that found nothing reports).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct SyncProgress {
    pub platform: String,
    pub username: String,
    /// Games the platform returned so far.
    pub fetched: usize,
    pub inserted: usize,
}

/// Library games a linked account played: alone, and against another linked account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct AccountGameCounts {
    pub own: usize,
    pub shared: usize,
}

/// Which games leave the library with an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RemoveGames {
    None,
    /// Games no other linked account played.
    Own,
    /// Those and the games against other linked accounts.
    All,
}

/// What `import_pgn` did, per game.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct ImportOutcome {
    /// Games the parser returned (parsed or not).
    pub parsed: usize,
    pub inserted: usize,
    pub updated: usize,
    pub duplicates: usize,
    /// The game in the archive the last one was stored as, or was recognised as.
    pub game_id: Option<String>,
    /// Retry an interrupted stream or failed write, even if the error list was truncated.
    #[serde(skip)]
    pub(crate) incomplete: bool,
    /// One line per game that could not be parsed or stored.
    pub errors: Vec<String>,
}

/// What `sync_account` did.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct SyncOutcome {
    pub platform: String,
    pub username: String,
    pub fetched: usize,
    pub inserted: usize,
    pub updated: usize,
    pub duplicates: usize,
    /// Newest `started_at` stored during this sync.
    pub synced_until: Option<i64>,
}

/// Archive setting with each linked account's automatic-sync interval in minutes, keyed by
/// [`auto_sync_key`]. An account without an entry is only synced when asked.
pub const KEY_AUTO_SYNC: &str = "accounts.auto_sync";

/// Shortest automatic-sync interval accepted, so a typo cannot hammer the platforms' APIs.
pub const AUTO_SYNC_MIN_MINUTES: u32 = 5;
/// Longest automatic-sync interval accepted (a week).
pub const AUTO_SYNC_MAX_MINUTES: u32 = 7 * 24 * 60;

/// A linked account as `list_accounts` sends it: the stored account plus its auto-sync interval.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AccountView {
    #[serde(flatten)]
    pub account: LinkedAccount,
    /// Minutes between automatic syncs (the app also syncs the account when it starts), or
    /// `None` when the account is only synced on request.
    pub auto_sync_minutes: Option<u32>,
}

/// `chesscom:alice`: the auto-sync map key, case-insensitive like the account lookups.
fn auto_sync_key(platform: Platform, username: &str) -> String {
    format!("{platform:?}:{}", username.trim()).to_lowercase()
}

/// What one batch of stored games did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StoreCounts {
    pub inserted: usize,
    pub updated: usize,
    pub duplicates: usize,
    pub failed: usize,
}

impl StoreCounts {
    pub fn total(&self) -> usize {
        self.inserted + self.updated + self.duplicates + self.failed
    }
}

impl Backend {
    // ---- import & sync -----------------------------------------------------------------------

    /// Parse and store every game in `text`. One bad game does not stop the rest.
    pub fn import_pgn(
        &self,
        text: &str,
        platform_hint: Option<Platform>,
    ) -> Result<ImportOutcome, AppError> {
        let parsed = openply_import::pgn::parse_pgn(text, platform_hint, crate::now_ms());
        Ok(self.store_parsed(parsed))
    }

    /// Account for a batch of parse results. Split out so tests exercise the store path without the
    /// PGN parser.
    pub fn store_parsed(&self, parsed: Vec<Result<Game, ImportError>>) -> ImportOutcome {
        self.store_parsed_with_mode(parsed, ImportMode::Manual)
    }

    pub(crate) fn store_parsed_with_mode(
        &self,
        parsed: Vec<Result<Game, ImportError>>,
        mode: ImportMode,
    ) -> ImportOutcome {
        let mut outcome = ImportOutcome {
            parsed: parsed.len(),
            ..ImportOutcome::default()
        };
        for result in parsed {
            match result {
                Ok(game) => match self.store_game(&game, mode) {
                    Ok(stored) => {
                        match stored.outcome {
                            UpsertOutcome::Inserted => outcome.inserted += 1,
                            UpsertOutcome::Updated => outcome.updated += 1,
                            UpsertOutcome::Duplicate => outcome.duplicates += 1,
                        }
                        outcome.game_id = Some(stored.game_id.0);
                    }
                    Err(error) => {
                        outcome.incomplete = true;
                        outcome.errors.push(error.to_string());
                    }
                },
                Err(error) => outcome.errors.push(error.to_string()),
            }
        }
        outcome
    }

    /// Sync a linked account. Uses the import crate's public-API clients; each monthly batch is
    /// stored as it arrives.
    pub async fn sync_account(
        self: &Arc<Self>,
        platform: Platform,
        username: &str,
    ) -> Result<SyncOutcome, AppError> {
        self.sync_account_with_lichess_base(platform, username, None)
            .await
    }

    async fn sync_account_with_lichess_base(
        self: &Arc<Self>,
        platform: Platform,
        username: &str,
        lichess_base: Option<&str>,
    ) -> Result<SyncOutcome, AppError> {
        let username = username.trim();
        if username.is_empty() {
            return Err(AppError::Invalid("a username is required".to_string()));
        }
        if matches!(
            platform,
            Platform::Otb | Platform::Unknown | Platform::Practice
        ) {
            return Err(AppError::Invalid(
                "sync is available for chess.com and Lichess accounts".to_string(),
            ));
        }
        openply_link::redact::protect([username]);
        let existing = self.account(platform, username)?;
        let mut account = existing
            .clone()
            .unwrap_or_else(|| unlinked_sync_account(platform, username));
        let previous = lock(&self.archive).account_sync_checkpoint(&account)?;
        let now = crate::now_ms();

        let (batches, stored) = self.store_sync_batches(
            username,
            SyncOutcome {
                platform: format!("{platform:?}").to_lowercase(),
                username: username.to_string(),
                ..SyncOutcome::default()
            },
        );
        // Moved in, so that the writer ends when the last batch is in.
        let mut on_batch = move |games: Vec<Game>| {
            let _ = batches.send(games);
        };

        let fetched = match platform {
            Platform::ChessCom => {
                let previous_scan = previous.as_ref().map(|checkpoint| checkpoint.through_ms);
                ChessComClient::new()
                    .sync_finished_games(username, previous_scan, now, &mut on_batch)
                    .await
                    .map(|_| AccountSyncCheckpoint {
                        through_ms: now,
                        ..AccountSyncCheckpoint::default()
                    })
            }
            Platform::Lichess => {
                // Opt-in: ask Lichess for its own analysis so the import can seed the review, and
                // attach the optional Lichess sync token from the system keychain when saved.
                let settings = self.get_settings();
                let mut client = match lichess_base {
                    Some(base) => LichessClient::with_base_url(base),
                    None => LichessClient::new(),
                }
                .with_evals(settings.cloud_import_evals_enabled());
                if let Some(token) = settings.lichess_sync_token {
                    client = client.with_token(token);
                }
                client
                    .sync_finished_games(username, previous.as_ref(), now, &mut on_batch)
                    .await
            }
            Platform::Otb | Platform::Unknown | Platform::Practice => {
                unreachable!("rejected above")
            }
        };
        // Also after a failed download: what arrived before it is stored.
        drop(on_batch);
        let (outcome, failed) = stored
            .await
            .map_err(|error| AppError::Archive(error.to_string()))?;
        let checkpoint = fetched?;

        account.last_sync_at = Some(now);
        self.finish_account_sync(
            account,
            existing.is_some(),
            previous.as_ref(),
            checkpoint,
            &outcome,
            failed,
        )?;
        // A sync that found nothing still emits the closing totals.
        self.events.sync_progress(&SyncProgress {
            platform: outcome.platform.clone(),
            username: username.to_string(),
            fetched: outcome.fetched,
            inserted: outcome.inserted,
        });
        Ok(outcome)
    }

    pub fn list_accounts(&self) -> Result<Vec<LinkedAccount>, AppError> {
        Ok(lock(&self.archive).list_accounts()?)
    }

    /// The linked accounts with their auto-sync intervals (what the accounts screen lists).
    pub fn list_account_views(&self) -> Result<Vec<AccountView>, AppError> {
        let archive = lock(&self.archive);
        let intervals = auto_sync_map(&archive);
        Ok(archive
            .list_accounts()?
            .into_iter()
            .map(|account| {
                let key = auto_sync_key(account.platform, &account.username);
                AccountView {
                    auto_sync_minutes: intervals.get(&key).copied(),
                    account,
                }
            })
            .collect())
    }

    /// Turn automatic syncing of a linked account on (every `minutes`) or off (`None`). The
    /// interval is stored in the archive's settings, so it survives restarts; restoring a
    /// backup only keeps it where the account already syncs by itself. The UI runs the schedule,
    /// each run being an ordinary incremental sync.
    pub fn set_account_auto_sync(
        &self,
        platform: Platform,
        username: &str,
        minutes: Option<u32>,
    ) -> Result<(), AppError> {
        let username = username.trim();
        if let Some(minutes) = minutes
            && !(AUTO_SYNC_MIN_MINUTES..=AUTO_SYNC_MAX_MINUTES).contains(&minutes)
        {
            return Err(AppError::Invalid(format!(
                "auto-sync runs every {AUTO_SYNC_MIN_MINUTES} minutes to {} days",
                AUTO_SYNC_MAX_MINUTES / (24 * 60)
            )));
        }
        let archive = lock(&self.archive);
        let linked = archive.list_accounts()?.into_iter().any(|account| {
            account.platform == platform && account.username.eq_ignore_ascii_case(username)
        });
        if !linked {
            return Err(AppError::Invalid(format!(
                "{username} is not a linked account"
            )));
        }
        let mut intervals = auto_sync_map(&archive);
        let key = auto_sync_key(platform, username);
        match minutes {
            Some(minutes) => intervals.insert(key, minutes),
            None => intervals.remove(&key),
        };
        let value = serde_json::to_value(&intervals)
            .map_err(|error| AppError::Settings(error.to_string()))?;
        archive.set_setting(KEY_AUTO_SYNC, &value)?;
        Ok(())
    }

    pub fn add_account(
        &self,
        platform: Platform,
        username: &str,
    ) -> Result<LinkedAccount, AppError> {
        let username = username.trim();
        if username.is_empty() {
            return Err(AppError::Invalid("a username is required".to_string()));
        }
        if matches!(
            platform,
            Platform::Otb | Platform::Unknown | Platform::Practice
        ) {
            return Err(AppError::Invalid(
                "accounts are chess.com or Lichess accounts".to_string(),
            ));
        }
        openply_link::redact::protect([username]);
        if let Some(existing) = self.account(platform, username)? {
            return Ok(existing);
        }
        let account = LinkedAccount {
            platform,
            username: username.to_string(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        };
        {
            let archive = lock(&self.archive);
            archive.upsert_account(&account)?;
        }
        Ok(account)
    }

    pub fn set_account_owner(
        &self,
        platform: Platform,
        username: &str,
        is_owner: bool,
    ) -> Result<(), AppError> {
        lock(&self.archive).set_account_owner(platform, username.trim(), is_owner)?;
        Ok(())
    }

    /// How many games in the library removing this account could take along.
    pub fn account_game_counts(
        &self,
        platform: Platform,
        username: &str,
    ) -> Result<AccountGameCounts, AppError> {
        let games = lock(&self.archive).account_games(platform, username.trim())?;
        Ok(AccountGameCounts {
            own: games.own.len(),
            shared: games.shared.len(),
        })
    }

    /// Unlink an account and remove the games the user chose. Returns the removed games' ids.
    /// The games go first: if that fails the account is still there to try again.
    pub fn remove_account(
        &self,
        platform: Platform,
        username: &str,
        remove: RemoveGames,
    ) -> Result<Vec<GameId>, AppError> {
        let games = match remove {
            RemoveGames::None => AccountGames::default(),
            RemoveGames::Own | RemoveGames::All => {
                lock(&self.archive).account_games(platform, username.trim())?
            }
        };
        let mut removed = games.own;
        self.cancel_analysis_batch(&removed);
        self.delete_games_by(&removed, Archive::delete_games_for_unlink)?;
        if remove == RemoveGames::All {
            // The other account stays linked; its next sync must not bring these back.
            self.cancel_analysis_batch(&games.shared);
            self.delete_with_insights(&games.shared)?;
            removed.extend(games.shared);
        }
        let archive = lock(&self.archive);
        archive.remove_account(platform, username.trim())?;
        // A re-linked account starts with auto-sync off, like any new link.
        let mut intervals = auto_sync_map(&archive);
        if intervals
            .remove(&auto_sync_key(platform, username))
            .is_some()
        {
            let value = serde_json::to_value(&intervals)
                .map_err(|error| AppError::Settings(error.to_string()))?;
            archive.set_setting(KEY_AUTO_SYNC, &value)?;
        }
        Ok(removed)
    }

    fn finish_account_sync(
        &self,
        mut account: LinkedAccount,
        existing: bool,
        previous: Option<&AccountSyncCheckpoint>,
        checkpoint: AccountSyncCheckpoint,
        outcome: &SyncOutcome,
        failed: usize,
    ) -> Result<(), AppError> {
        if failed != 0 {
            return Err(AppError::Archive(format!(
                "could not store {failed} synced games"
            )));
        }
        account.synced_until = account.synced_until.max(outcome.synced_until);
        lock(&self.archive).save_account_sync(&account, existing, previous, &checkpoint)?;
        Ok(())
    }

    fn account(
        &self,
        platform: Platform,
        username: &str,
    ) -> Result<Option<LinkedAccount>, AppError> {
        let archive = lock(&self.archive);
        Ok(archive.list_accounts()?.into_iter().find(|account| {
            account.platform == platform && account.username.eq_ignore_ascii_case(username)
        }))
    }

    fn store_game(&self, game: &Game, mode: ImportMode) -> CoreResult<UpsertResult> {
        let res = lock(&self.archive).import_game(game, mode)?;
        if res.outcome != UpsertOutcome::Duplicate {
            self.position_index.notify_changed([res.game_id.0.clone()]);
        }
        Ok(res)
    }

    fn store_games(&self, games: &[Game]) -> StoreCounts {
        let mut counts = StoreCounts::default();
        for game in games {
            match self
                .store_game(game, ImportMode::Automatic)
                .map(|stored| stored.outcome)
            {
                Ok(UpsertOutcome::Inserted) => counts.inserted += 1,
                Ok(UpsertOutcome::Updated) => counts.updated += 1,
                Ok(UpsertOutcome::Duplicate) => counts.duplicates += 1,
                Err(error) => {
                    tracing::warn!(game = %game.id, error = %error, "could not store a synced game");
                    counts.failed += 1;
                }
            }
        }
        counts
    }

    /// Store the batches of one sync on the blocking pool, in the order they are sent. Ends with
    /// the totals and the number of games that could not be stored once the sender is dropped.
    fn store_sync_batches(
        self: &Arc<Self>,
        username: &str,
        mut outcome: SyncOutcome,
    ) -> (
        std::sync::mpsc::Sender<Vec<Game>>,
        tokio::task::JoinHandle<(SyncOutcome, usize)>,
    ) {
        let (sender, batches) = std::sync::mpsc::channel::<Vec<Game>>();
        let backend = Arc::clone(self);
        let username = username.to_string();
        let stored = tokio::task::spawn_blocking(move || {
            let mut failed = 0;
            for games in batches {
                failed += backend.report_sync_batch(&username, &games, &mut outcome);
            }
            (outcome, failed)
        });
        (sender, stored)
    }

    /// Store one synced batch and report the running totals, so the import screen can count along.
    fn report_sync_batch(
        &self,
        username: &str,
        games: &[Game],
        outcome: &mut SyncOutcome,
    ) -> usize {
        let counts = self.store_games(games);
        outcome.record(counts);
        if let Some(newest) = games.iter().filter_map(|game| game.started_at).max() {
            outcome.synced_until = Some(outcome.synced_until.map_or(newest, |s| s.max(newest)));
        }
        self.events.sync_progress(&SyncProgress {
            platform: outcome.platform.clone(),
            username: username.to_string(),
            fetched: outcome.fetched,
            inserted: outcome.inserted,
        });
        counts.failed
    }
}

fn unlinked_sync_account(platform: Platform, username: &str) -> LinkedAccount {
    LinkedAccount {
        platform,
        username: username.to_string(),
        synced_until: None,
        last_sync_at: None,
        enabled: true,
        // Only the own-accounts screen's add_account path opts a new identity in.
        is_owner: false,
    }
}

impl SyncOutcome {
    fn record(&mut self, counts: StoreCounts) {
        self.fetched += counts.total();
        self.inserted += counts.inserted;
        self.updated += counts.updated;
        self.duplicates += counts.duplicates;
    }
}

/// The stored auto-sync intervals. An unreadable entry reads as "no account auto-syncs" rather
/// than failing the accounts screen.
fn auto_sync_map(archive: &Archive) -> BTreeMap<String, u32> {
    archive
        .get_setting(KEY_AUTO_SYNC)
        .ok()
        .flatten()
        .and_then(|value| serde_json::from_value(value).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::super::tests::{
        IdleRunner, Recorded, Silent, archive_in, backend, backend_listening, stays_responsive,
    };
    use super::*;
    use crate::engine::EngineState;
    use crate::testing;
    use openply_core::archive::OwnerSide;
    use openply_core::{Color, GameId, MoveRecord};

    #[tokio::test]
    async fn synced_batches_are_stored_off_the_async_thread_and_counted() {
        let (_dir, backend) = backend();
        let backend = Arc::new(backend);
        let (batches, stored) = backend.store_sync_batches("Me", SyncOutcome::default());
        let first = testing::game();
        let mut second = first.clone();
        second.id = GameId("chesscom:another".into());
        second.external_id = None;
        second.url = None;
        second.alternate_ids = Vec::new();
        let (outcome, failed) = stays_responsive(&backend, async {
            batches.send(vec![first]).unwrap();
            batches.send(vec![second]).unwrap();
            drop(batches);
            stored.await.unwrap()
        })
        .await;
        assert_eq!(failed, 0);
        assert_eq!(outcome.fetched, 2);
    }

    #[test]
    fn import_accounts_for_parsed_games_without_the_parser() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        let outcome = backend.store_parsed(vec![
            Ok(game.clone()),
            Ok(game.clone()),
            Err(ImportError::Format("not a game".to_string())),
        ]);
        assert_eq!(outcome.parsed, 3);
        assert_eq!(outcome.inserted, 1);
        assert_eq!(outcome.duplicates, 1);
        assert_eq!(outcome.updated, 0);
        assert_eq!(outcome.errors.len(), 1);
        assert_eq!(outcome.game_id.as_deref(), Some(game.id.as_str()));
        assert_eq!(backend.list_games(None).unwrap().len(), 1);

        // A copy known under another id names the game that is in the archive.
        let mut copy = game.clone();
        copy.id = GameId("pgn:another-copy".into());
        copy.alternate_ids = vec![game.id.0.clone()];
        let outcome = backend.store_parsed(vec![Ok(copy)]);
        assert_eq!(outcome.game_id.as_deref(), Some(game.id.as_str()));
    }

    #[test]
    fn syncing_a_deleted_game_is_a_successful_no_op() {
        let (_dir, backend) = backend();
        let (game, _) = testing::analysed_fixture();
        backend.store_games(std::slice::from_ref(&game));
        lock(&backend.archive)
            .delete_games(std::slice::from_ref(&game.id))
            .unwrap();
        let counts = backend.store_games(&[game]);
        assert_eq!(
            (counts.inserted, counts.duplicates, counts.failed),
            (0, 1, 0)
        );
        assert_eq!(backend.count_games(Default::default()).unwrap(), 0);
    }

    #[test]
    fn a_richer_copy_of_a_stored_game_counts_as_updated() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        backend.store_parsed(vec![Ok(game.clone())]);
        let mut richer = game.clone();
        richer.moves.truncate(2);
        richer.moves[0].clock_ms = None;
        let outcome = backend.store_parsed(vec![Ok(richer)]);
        assert_eq!(outcome.updated, 1, "{outcome:?}");
        let stored = backend.get_game(game.id.as_str()).unwrap();
        assert_eq!(stored.moves.len(), 4);
        assert_eq!(stored.pgn, game.pgn);
    }

    #[test]
    fn a_new_move_record_is_not_invented_by_the_store() {
        let (_dir, backend) = backend();
        let (mut game, _evals) = testing::analysed_fixture();
        game.moves.push(MoveRecord {
            ply: 5,
            san: "Kf2".to_string(),
            uci: "e1f2".to_string(),
            fen_after: String::new(),
            clock_ms: None,
            think_ms: None,
        });
        backend.store_parsed(vec![Ok(game.clone())]);
        let stored = backend.get_game(game.id.as_str()).unwrap();
        assert_eq!(stored.moves.len(), 5, "the archive stores what it is given");
    }

    #[test]
    fn synced_batches_are_counted_as_they_arrive() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        let counts = backend.store_games(&[game.clone(), game.clone()]);
        assert_eq!(counts.inserted, 1);
        assert_eq!(counts.updated, 0);
        assert_eq!(counts.duplicates, 1);
        assert_eq!(counts.total(), 2);

        let mut outcome = SyncOutcome::default();
        outcome.record(counts);
        outcome.record(counts);
        assert_eq!(outcome.fetched, 4);
        assert_eq!(outcome.inserted, 2);
        assert_eq!(outcome.duplicates, 2);
        assert_eq!(backend.list_games(None).unwrap().len(), 1);
    }

    #[test]
    fn relinking_returns_the_stored_account_with_its_progress() {
        let (_dir, backend) = backend();
        let mut account = backend.add_account(Platform::Lichess, "Alice").unwrap();
        account.synced_until = Some(42);
        account.last_sync_at = Some(64);
        account.enabled = false;
        lock(&backend.archive).upsert_account(&account).unwrap();
        assert_eq!(
            backend.add_account(Platform::Lichess, " aLICE ").unwrap(),
            account
        );
        assert_eq!(backend.list_accounts().unwrap(), [account]);
        backend
            .remove_account(Platform::Lichess, "ALICE", RemoveGames::None)
            .unwrap();
        assert!(backend.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn accounts_are_added_listed_and_removed() {
        let (_dir, backend) = backend();
        assert!(backend.list_accounts().unwrap().is_empty());
        let account = backend
            .add_account(Platform::ChessCom, "  example_player ")
            .unwrap();
        assert_eq!(account.username, "example_player");
        assert_eq!(backend.list_accounts().unwrap().len(), 1);
        assert!(matches!(
            backend.add_account(Platform::Unknown, "someone"),
            Err(AppError::Invalid(_))
        ));
        assert!(matches!(
            backend.add_account(Platform::ChessCom, "   "),
            Err(AppError::Invalid(_))
        ));
        backend
            .remove_account(Platform::ChessCom, "example_player", RemoveGames::None)
            .unwrap();
        assert!(backend.list_accounts().unwrap().is_empty());
    }

    #[test]
    fn auto_sync_is_stored_per_account_and_listed_with_it() {
        let (_dir, backend) = backend();
        backend.add_account(Platform::ChessCom, "Alice").unwrap();
        backend.add_account(Platform::Lichess, "Bob").unwrap();
        let interval = |backend: &Backend, name: &str| {
            backend
                .list_account_views()
                .unwrap()
                .into_iter()
                .find(|view| view.account.username == name)
                .unwrap()
                .auto_sync_minutes
        };
        assert_eq!(interval(&backend, "Alice"), None);

        backend
            .set_account_auto_sync(Platform::ChessCom, " alice ", Some(60))
            .unwrap();
        assert_eq!(interval(&backend, "Alice"), Some(60));
        assert_eq!(interval(&backend, "Bob"), None, "only the chosen account");

        let json = serde_json::to_value(&backend.list_account_views().unwrap()[0]).unwrap();
        assert_eq!(json["username"], "Alice", "the account's fields stay flat");
        assert_eq!(json["auto_sync_minutes"], 60);

        assert!(matches!(
            backend.set_account_auto_sync(Platform::ChessCom, "Alice", Some(1)),
            Err(AppError::Invalid(_))
        ));
        assert!(matches!(
            backend.set_account_auto_sync(Platform::Lichess, "nobody", Some(60)),
            Err(AppError::Invalid(_))
        ));

        backend
            .set_account_auto_sync(Platform::ChessCom, "Alice", None)
            .unwrap();
        assert_eq!(interval(&backend, "Alice"), None);

        backend
            .set_account_auto_sync(Platform::Lichess, "Bob", Some(15))
            .unwrap();
        backend
            .remove_account(Platform::Lichess, "Bob", RemoveGames::None)
            .unwrap();
        backend.add_account(Platform::Lichess, "Bob").unwrap();
        assert_eq!(
            interval(&backend, "Bob"),
            None,
            "a re-link starts with auto-sync off"
        );
    }

    /// Alice and Bob are both linked: one game between them, one each against a stranger.
    fn two_linked_accounts() -> (tempfile::TempDir, Backend, Vec<Game>) {
        let (dir, backend) = backend();
        for name in ["Alice", "Bob"] {
            backend.add_account(Platform::ChessCom, name).unwrap();
        }
        let (fixture, _) = testing::analysed_fixture();
        let games: Vec<Game> = [
            ("1", "alice", "Bob"),
            ("2", "Alice", "Stranger"),
            ("3", "Stranger", "Bob"),
        ]
        .into_iter()
        .map(|(number, white, black)| {
            let mut game = fixture.clone();
            game.id = GameId(format!("chesscom:live-{number}"));
            game.alternate_ids = Vec::new();
            game.platform = Platform::ChessCom;
            game.external_id = Some(number.into());
            game.url = None;
            game.started_at = Some(1_700_000_000_000 + number.parse::<i64>().unwrap() * 86_400_000);
            game.white.name = white.into();
            game.black.name = black.into();
            game
        })
        .collect();
        assert_eq!(backend.store_games(&games).inserted, 3);
        (dir, backend, games)
    }

    fn stored(backend: &Backend, games: &[Game]) -> Vec<bool> {
        let archive = lock(&backend.archive);
        games
            .iter()
            .map(|game| archive.get_game(&game.id).unwrap().is_some())
            .collect()
    }

    #[test]
    fn removing_an_account_takes_only_the_chosen_games() {
        for (remove, left) in [
            (RemoveGames::None, [true, true, true]),
            (RemoveGames::Own, [true, false, true]),
            (RemoveGames::All, [false, false, true]),
        ] {
            let (_dir, backend, games) = two_linked_accounts();
            let counts = backend
                .account_game_counts(Platform::ChessCom, "ALICE")
                .unwrap();
            assert_eq!(counts, AccountGameCounts { own: 1, shared: 1 });
            assert_eq!(
                backend
                    .account_game_counts(Platform::Lichess, "Alice")
                    .unwrap(),
                AccountGameCounts { own: 0, shared: 0 },
                "the same name on another site is someone else"
            );
            let removed = backend
                .remove_account(Platform::ChessCom, "alice", remove)
                .unwrap();
            assert_eq!(stored(&backend, &games), left, "{remove:?}");
            assert_eq!(removed.len(), left.iter().filter(|kept| !**kept).count());
            assert!(
                backend
                    .account(Platform::ChessCom, "Alice")
                    .unwrap()
                    .is_none()
            );

            // Linking again brings back its own games; one shared with Bob stays deleted, or
            // Bob's next sync would undo the removal.
            backend.store_games(&games);
            let shared_back = remove != RemoveGames::All;
            assert_eq!(
                stored(&backend, &games),
                [shared_back, true, true],
                "{remove:?}"
            );
        }
    }

    #[test]
    fn a_sync_batch_reports_the_newest_game_start() {
        let (_dir, backend) = backend();
        let (game, _evals) = testing::analysed_fixture();
        let mut older = game.clone();
        older.started_at = Some(1_700_000_000_000);
        let mut newer = game;
        newer.started_at = Some(1_700_000_600_000);
        let mut outcome = SyncOutcome::default();
        backend.report_sync_batch("alice", &[newer, older.clone()], &mut outcome);
        assert_eq!(outcome.synced_until, Some(1_700_000_600_000));
        backend.report_sync_batch("alice", &[older], &mut outcome);
        assert_eq!(
            outcome.synced_until,
            Some(1_700_000_600_000),
            "never moves back"
        );
        backend.report_sync_batch("alice", &[], &mut outcome);
        assert_eq!(outcome.synced_until, Some(1_700_000_600_000));
    }

    #[test]
    fn failed_batch_storage_leaves_the_sync_checkpoint_eligible_for_retry() {
        let (_dir, backend) = backend();
        let mut account = backend.add_account(Platform::Lichess, "Alice").unwrap();
        let previous = AccountSyncCheckpoint {
            through_ms: 1_700_000_000_000,
            pending_game_ids: ["LateAbCd".into()].into(),
            ..AccountSyncCheckpoint::default()
        };
        lock(&backend.archive)
            .save_account_sync(&account, true, None, &previous)
            .unwrap();
        account.last_sync_at = Some(1_700_600_000_000);
        let next = AccountSyncCheckpoint {
            through_ms: 1_700_599_700_000,
            ..AccountSyncCheckpoint::default()
        };
        let outcome = SyncOutcome::default();
        assert!(
            backend
                .finish_account_sync(
                    account.clone(),
                    true,
                    Some(&previous),
                    next.clone(),
                    &outcome,
                    1,
                )
                .is_err()
        );
        assert_eq!(
            lock(&backend.archive)
                .account_sync_checkpoint(&account)
                .unwrap(),
            Some(previous.clone())
        );
        backend
            .finish_account_sync(
                account.clone(),
                true,
                Some(&previous),
                next.clone(),
                &outcome,
                0,
            )
            .unwrap();
        assert_eq!(
            lock(&backend.archive)
                .account_sync_checkpoint(&account)
                .unwrap(),
            Some(next)
        );
    }

    #[test]
    fn account_owner_flag_is_editable_and_new_sync_only_accounts_are_not_owned() {
        let (_dir, backend) = backend();
        let owned = backend.add_account(Platform::ChessCom, "Alice").unwrap();
        assert!(owned.is_owner);
        backend
            .set_account_owner(Platform::ChessCom, "alice", false)
            .unwrap();
        assert!(!backend.list_accounts().unwrap()[0].is_owner);

        let existing = backend
            .account(Platform::ChessCom, "ALICE")
            .unwrap()
            .unwrap();
        assert!(
            !existing.is_owner,
            "sync preserves the existing account's flag"
        );
        let scouting = unlinked_sync_account(Platform::ChessCom, "Opponent");
        assert!(
            !scouting.is_owner,
            "a direct sync is not an own-account link"
        );
    }

    #[test]
    fn pasted_pgn_matches_owner_accounts_on_the_site_platform() {
        let (_dir, backend) = backend();
        backend.add_account(Platform::ChessCom, "Alice").unwrap();
        let outcome = backend
            .import_pgn(
                "[Event \"Live Chess\"]\n[Site \"https://www.chess.com/game/live/123\"]\n[White \"aLiCe\"]\n[Black \"Bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 1-0",
                None,
            )
            .unwrap();
        assert_eq!(outcome.errors, Vec::<String>::new());
        let items = backend.list_games(None).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].owner_side, OwnerSide::White);
        assert_eq!(items[0].user_color, Some(Color::White));
    }

    #[test]
    fn sync_batches_report_running_counts() {
        let dir = tempfile::tempdir().unwrap();
        let events = Arc::new(Recorded::default());
        let backend = backend_listening(&archive_in(dir.path()), events.clone());

        let (game, _evals) = testing::analysed_fixture();
        let mut outcome = SyncOutcome {
            platform: "chesscom".to_string(),
            username: "example_player".to_string(),
            ..SyncOutcome::default()
        };
        backend.report_sync_batch("example_player", std::slice::from_ref(&game), &mut outcome);
        backend.report_sync_batch("example_player", std::slice::from_ref(&game), &mut outcome);

        let seen = lock(&events.sync).clone();
        assert_eq!(seen.len(), 2, "one event per stored batch: {seen:?}");
        assert_eq!(
            seen[0],
            SyncProgress {
                platform: "chesscom".to_string(),
                username: "example_player".to_string(),
                fetched: 1,
                inserted: 1,
            }
        );
        assert_eq!(seen[1].fetched, 2);
        assert_eq!(seen[1].inserted, 1, "the second copy is a duplicate");
        assert_eq!(outcome.fetched, 2);
        assert_eq!(outcome.duplicates, 1);
        assert_eq!(backend.list_games(None).unwrap().len(), 1);
    }

    #[test]
    fn the_sync_event_payload_is_the_shape_the_ui_reads() {
        let json = serde_json::to_value(SyncProgress {
            platform: "lichess".to_string(),
            username: "Thibault".to_string(),
            fetched: 12,
            inserted: 3,
        })
        .unwrap();
        assert_eq!(
            json,
            serde_json::json!({
                "platform": "lichess",
                "username": "Thibault",
                "fetched": 12,
                "inserted": 3
            })
        );
    }

    #[tokio::test]
    async fn lichess_sync_uses_keychain_token_when_set_and_handles_removal_and_rejection() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::TcpListener;

        const FAKE_TOKEN: &str = "test-lichess-sync-token-42";
        const BAD_TOKEN: &str = "test-lichess-revoked-token-99";
        const GAME_LINE: &str = r#"{"id":"AbCdEfGh","rated":true,"variant":"standard","speed":"blitz","createdAt":1795458521054,"status":"resign","players":{"white":{"user":{"name":"alice"},"rating":1700},"black":{"user":{"name":"bob"},"rating":1680}},"pgn":"[Event \"Rated blitz game\"]\n[Site \"https://lichess.org/AbCdEfGh\"]\n[White \"alice\"]\n[Black \"bob\"]\n[Result \"1-0\"]\n\n1. e4 e5 2. Nf3 Nc6 1-0\n"}"#;

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_auth: Arc<Mutex<Vec<Option<String>>>> = Arc::default();
        let seen_for_server = Arc::clone(&seen_auth);
        let server = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let seen = Arc::clone(&seen_for_server);
                tokio::spawn(async move {
                    let mut buf = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => buf.extend_from_slice(&chunk[..n]),
                        }
                    }
                    let head = String::from_utf8_lossy(&buf);
                    let target = head
                        .lines()
                        .next()
                        .and_then(|l| l.split_whitespace().nth(1))
                        .unwrap_or("");
                    let auth = head.lines().find_map(|line| {
                        let (name, value) = line.split_once(':')?;
                        name.eq_ignore_ascii_case("authorization")
                            .then(|| value.trim().to_string())
                    });
                    seen.lock().unwrap().push(auth.clone());

                    let (status, body) = if auth.as_deref() == Some(&format!("Bearer {BAD_TOKEN}"))
                    {
                        ("401 Unauthorized", String::new())
                    } else if target.contains("finished=false") {
                        ("200 OK", String::new())
                    } else {
                        ("200 OK", format!("{GAME_LINE}\n"))
                    };
                    let reply = format!(
                        "HTTP/1.1 {status}\r\nContent-Type: application/x-ndjson\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                        body.len()
                    );
                    let _ = socket.write_all(reply.as_bytes()).await;
                    let _ = socket.flush().await;
                });
            }
        });

        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("openply.sqlite");
        let store = Arc::new(crate::secrets::MemoryStore::default());
        let backend = Arc::new(
            Backend::open_with_vault(
                &db,
                Arc::new(EngineState::new()),
                Box::new(IdleRunner),
                1,
                16,
                Arc::new(Silent),
                crate::secrets::SecretVault::with_store(Box::new(store.clone())),
            )
            .unwrap(),
        );
        let base = format!("http://{addr}");

        // 1. Sync without a token works as before and sends no Authorization header.
        let outcome = backend
            .sync_account_with_lichess_base(Platform::Lichess, "alice", Some(&base))
            .await
            .unwrap();
        assert_eq!(outcome.inserted, 1);
        assert!(
            seen_auth
                .lock()
                .unwrap()
                .drain(..)
                .all(|auth| auth.is_none())
        );

        // 2. Rejects whitespace in a pasted token without saving it.
        let mut bad_format = backend.get_settings();
        bad_format.lichess_sync_token = Some("lip_has space".into());
        assert!(backend.set_settings(bad_format, None).is_err());
        assert_eq!(store.value(crate::settings::KEY_LICHESS_SYNC_TOKEN), None);

        // 3. Saving a token stores it only in the keychain and sends it on Lichess sync.
        let mut settings = backend.get_settings();
        settings.lichess_sync_token = Some(FAKE_TOKEN.into());
        backend.set_settings(settings, None).unwrap();
        assert_eq!(
            store
                .value(crate::settings::KEY_LICHESS_SYNC_TOKEN)
                .as_deref(),
            Some(FAKE_TOKEN)
        );
        assert!(
            !String::from_utf8_lossy(&std::fs::read(&db).unwrap()).contains(FAKE_TOKEN),
            "token must never be written into openply.sqlite"
        );
        backend
            .sync_account_with_lichess_base(Platform::Lichess, "alice", Some(&base))
            .await
            .unwrap();
        let headers: Vec<_> = seen_auth.lock().unwrap().drain(..).collect();
        assert!(!headers.is_empty());
        assert!(
            headers
                .iter()
                .all(|auth| auth.as_deref() == Some(&format!("Bearer {FAKE_TOKEN}")))
        );

        // 4. An invalid or revoked token yields a clear error without leaking the token.
        let mut revoked = backend.get_settings();
        revoked.lichess_sync_token = Some(BAD_TOKEN.into());
        backend.set_settings(revoked, None).unwrap();
        let err = backend
            .sync_account_with_lichess_base(Platform::Lichess, "alice", Some(&base))
            .await
            .unwrap_err();
        let msg = err.to_string();
        assert!(msg.contains("invalid or revoked"), "{msg}");
        assert!(!msg.contains(BAD_TOKEN), "{msg}");
        seen_auth.lock().unwrap().clear();

        // 5. Removing the token deletes it from the keychain and resumes anonymous sync.
        let mut cleared = backend.get_settings();
        cleared.lichess_sync_token = Some(String::new());
        backend.set_settings(cleared, None).unwrap();
        assert_eq!(store.value(crate::settings::KEY_LICHESS_SYNC_TOKEN), None);
        backend
            .sync_account_with_lichess_base(Platform::Lichess, "alice", Some(&base))
            .await
            .unwrap();
        assert!(
            seen_auth
                .lock()
                .unwrap()
                .drain(..)
                .all(|auth| auth.is_none())
        );

        server.abort();
    }
}
