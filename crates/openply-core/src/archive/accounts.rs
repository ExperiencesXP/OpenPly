//! Linked online accounts, incremental sync checkpoints and account-variant merging on
//! [`Archive`].

use std::collections::{BTreeMap, BTreeSet};

use rusqlite::{OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};

use super::{Archive, enum_from_text, enum_text};
use crate::{CoreError, GameId, LinkedAccount, Platform, Result};

/// Provider-specific progress, committed only after an entire successful sync.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountSyncCheckpoint {
    /// Chess.com scan start or Lichess creation cutoff, in Unix milliseconds.
    pub through_ms: i64,
    /// Case-sensitive Lichess IDs for games whose final state is still pending.
    pub pending_game_ids: BTreeSet<String>,
    /// When Lichess was first found to return nothing at all for a pending game.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub absent_since: BTreeMap<String, i64>,
}

/// The games in the library one linked account played.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AccountGames {
    /// No other linked account played these.
    pub own: Vec<GameId>,
    /// Another linked account sat on the other side.
    pub shared: Vec<GameId>,
}

impl Archive {
    /// Every game `username` played on `platform`, split by whether another linked account
    /// played it too.
    pub fn account_games(&self, platform: Platform, username: &str) -> Result<AccountGames> {
        let mut statement = self.conn.prepare(
            "SELECT g.id, EXISTS (
                 SELECT 1 FROM accounts a
                 WHERE a.platform = g.platform AND a.username != ?2 COLLATE NOCASE
                   AND lower(a.username) IN (g.white_l, g.black_l))
             FROM games g
             WHERE g.platform = ?1 AND lower(?2) IN (g.white_l, g.black_l)",
        )?;
        let rows = statement
            .query_map(rusqlite::params![enum_text(&platform)?, username], |row| {
                Ok((GameId(row.get(0)?), row.get::<_, bool>(1)?))
            })?;
        let mut games = AccountGames::default();
        for row in rows {
            let (id, shared) = row?;
            if shared {
                games.shared.push(id);
            } else {
                games.own.push(id);
            }
        }
        Ok(games)
    }

    pub fn list_accounts(&self) -> Result<Vec<LinkedAccount>> {
        let mut statement = self.conn.prepare(
            "SELECT platform, username, synced_until, last_sync_at, enabled, is_owner
             FROM accounts ORDER BY platform, username",
        )?;
        let rows = statement.query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, Option<i64>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, i64>(5)?,
            ))
        })?;
        let mut accounts = Vec::new();
        for row in rows {
            let (platform, username, synced_until, last_sync_at, enabled, is_owner) = row?;
            accounts.push(LinkedAccount {
                platform: enum_from_text(&platform)?,
                username,
                synced_until,
                last_sync_at,
                enabled: enabled != 0,
                is_owner: is_owner != 0,
            });
        }
        Ok(accounts)
    }

    pub fn upsert_account(&self, account: &LinkedAccount) -> Result<()> {
        self.conn.execute(
            "INSERT INTO accounts (platform, username, synced_until, last_sync_at, enabled, is_owner)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(platform, username COLLATE NOCASE) DO UPDATE SET
                 synced_until = COALESCE(excluded.synced_until, accounts.synced_until),
                 last_sync_at = COALESCE(excluded.last_sync_at, accounts.last_sync_at),
                 enabled = excluded.enabled",
            rusqlite::params![
                enum_text(&account.platform)?,
                account.username,
                account.synced_until,
                account.last_sync_at,
                i64::from(account.enabled),
                i64::from(account.is_owner)
            ],
        )?;
        Ok(())
    }

    /// Legacy accounts have no provider checkpoint and receive a one-time full scan.
    pub fn account_sync_checkpoint(
        &self,
        account: &LinkedAccount,
    ) -> Result<Option<AccountSyncCheckpoint>> {
        let checkpoint: Option<String> = self
            .conn
            .query_row(
                "SELECT sync_checkpoint FROM accounts WHERE platform = ?1 AND username = ?2 COLLATE NOCASE",
                rusqlite::params![enum_text(&account.platform)?, account.username],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten();
        checkpoint
            .map(|json| serde_json::from_str(&json).map_err(Into::into))
            .transpose()
    }

    /// Keep a concurrent sync's checkpoint if it has already committed from the same base.
    /// A sync of an existing account also leaves account edits and removals intact.
    pub fn save_account_sync(
        &self,
        account: &LinkedAccount,
        existing: bool,
        previous: Option<&AccountSyncCheckpoint>,
        checkpoint: &AccountSyncCheckpoint,
    ) -> Result<()> {
        let platform = enum_text(&account.platform)?;
        let checkpoint = serde_json::to_string(checkpoint)?;
        if existing {
            let previous = previous.map(serde_json::to_string).transpose()?;
            self.conn.execute(
                "UPDATE accounts SET
                     synced_until = COALESCE(MAX(synced_until, ?3), synced_until, ?3),
                     last_sync_at = ?4,
                     sync_checkpoint = ?5
                 WHERE platform = ?1 AND username = ?2 COLLATE NOCASE AND sync_checkpoint IS ?6",
                rusqlite::params![
                    platform,
                    account.username,
                    account.synced_until,
                    account.last_sync_at,
                    checkpoint,
                    previous,
                ],
            )?;
        } else {
            self.conn.execute(
                "INSERT INTO accounts
                     (platform, username, synced_until, last_sync_at, enabled, is_owner, sync_checkpoint)
                 SELECT ?1, ?2, ?3, ?4, ?5, ?6, ?7
                 WHERE NOT EXISTS (
                     SELECT 1 FROM accounts WHERE platform = ?1 AND username = ?2 COLLATE NOCASE
                 )",
                rusqlite::params![
                    platform, account.username, account.synced_until, account.last_sync_at,
                    i64::from(account.enabled), i64::from(account.is_owner), checkpoint,
                ],
            )?;
        }
        Ok(())
    }

    pub fn set_account_owner(
        &self,
        platform: Platform,
        username: &str,
        is_owner: bool,
    ) -> Result<()> {
        let changed = self.conn.execute(
            "UPDATE accounts SET is_owner = ?3
             WHERE platform = ?1 AND username = ?2 COLLATE NOCASE",
            rusqlite::params![enum_text(&platform)?, username, i64::from(is_owner)],
        )?;
        if changed == 0 {
            return Err(CoreError::NotFound(format!("{platform:?}:{username}")));
        }
        Ok(())
    }

    pub fn remove_account(&self, platform: Platform, username: &str) -> Result<()> {
        self.conn.execute(
            "DELETE FROM accounts WHERE platform = ?1 AND username = ?2 COLLATE NOCASE",
            rusqlite::params![enum_text(&platform)?, username],
        )?;
        Ok(())
    }
}

/// Keep the spelling of the first link and combine progress across its case variants.
/// An unfinished Lichess game may be known to just one of the concurrent scans.
pub(super) fn merge_account_variants(tx: &Transaction<'_>) -> Result<()> {
    let mut statement = tx.prepare(
        "SELECT MIN(rowid), MAX(synced_until), MAX(last_sync_at), MAX(enabled), MAX(is_owner),
                json_group_array(sync_checkpoint) FILTER (WHERE sync_checkpoint IS NOT NULL)
         FROM accounts GROUP BY platform, username COLLATE NOCASE HAVING COUNT(*) > 1",
    )?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        let checkpoints: Vec<String> = serde_json::from_str(&row.get::<_, String>(5)?)?;
        let mut merged: Option<AccountSyncCheckpoint> = None;
        for json in checkpoints {
            let Ok(next) = serde_json::from_str::<AccountSyncCheckpoint>(&json) else {
                // A corrupt checkpoint must not prevent startup. Fall back to a full scan.
                merged = None;
                break;
            };
            if let Some(current) = &mut merged {
                current.through_ms = current.through_ms.max(next.through_ms);
                current.pending_game_ids.extend(next.pending_game_ids);
            } else {
                merged = Some(next);
            }
        }
        tx.execute(
            "UPDATE accounts SET synced_until = ?2, last_sync_at = ?3, enabled = ?4,
             is_owner = ?5, sync_checkpoint = ?6 WHERE rowid = ?1",
            rusqlite::params![
                row.get::<_, i64>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, Option<i64>>(2)?,
                row.get::<_, bool>(3)?,
                row.get::<_, bool>(4)?,
                merged
                    .map(|checkpoint| serde_json::to_string(&checkpoint))
                    .transpose()?
            ],
        )?;
    }
    tx.execute_batch(
        "DELETE FROM accounts WHERE rowid NOT IN
             (SELECT MIN(rowid) FROM accounts GROUP BY platform, username COLLATE NOCASE);
         CREATE UNIQUE INDEX IF NOT EXISTS accounts_identity
             ON accounts(platform, username COLLATE NOCASE);",
    )?;
    Ok(())
}
