//! Which games and positions came from a screenshot, and so stay on this computer.
//!
//! Two records back the answer. A game is known by identity: its id, every alternate id and its
//! content ids. A position with no game behind it is known only by itself, so a matching FEN is
//! treated as screenshot-derived wherever it came from. Neither record is deleted with a game or a
//! study, so deleting and importing again does not make a position sendable.
//!
//! Every query returns a `Result`. A caller about to send a position must treat an error as a
//! refusal, never as "not from a screenshot".

use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Position};

use super::{AnalysisStudy, Archive, StudyTree, table_exists};
use crate::ids::content_ids_for_game;
use crate::pgn_tags::parse_tag_pair;
use crate::{Game, Result, START_FEN};

/// PGN header that carries the mark through an export and a later import into any archive.
pub const LOCAL_ONLY_PGN_MARKER: &str = "[OpenPlyLocalOnly \"1\"]";

/// Schema 17. A build that only knows 16 refuses the archive instead of opening it and sending
/// positions it cannot tell apart.
pub(super) const SCHEMA_V17: &str = "
    CREATE TABLE IF NOT EXISTS local_only_identities (identity TEXT PRIMARY KEY NOT NULL);
    CREATE TABLE IF NOT EXISTS local_only_positions (position TEXT PRIMARY KEY NOT NULL);";

/// Whether a line starts with tag pairs that include the mark. Several tags may share a line, lines
/// may end in LF, CRLF or a lone CR, and other programs may write other spacing or letter case:
/// whatever the importer reads as this header counts. `logic/pgnExport.ts` follows the same rule.
pub fn pgn_is_local_only(pgn: &str) -> bool {
    pgn.split(['\n', '\r']).any(|line| {
        let mut rest = line.trim_start_matches('\u{feff}').trim_start();
        while let Some(((name, value), used)) = parse_tag_pair(rest) {
            if name.eq_ignore_ascii_case("OpenPlyLocalOnly") && value.trim() == "1" {
                return true;
            }
            rest = rest[used..].trim_start();
        }
        false
    })
}

/// `pgn` with the local-only header. It goes after the first header, where a PGN reader that
/// splits games on the next tag pair still keeps it with its game.
pub fn mark_pgn_local_only(pgn: &str) -> String {
    if pgn_is_local_only(pgn) {
        return pgn.to_string();
    }
    match pgn.split_once('\n') {
        Some((first, rest)) if holds_only_tags(first) => {
            format!("{first}\n{LOCAL_ONLY_PGN_MARKER}\n{rest}")
        }
        _ => {
            let pgn = pgn.trim_start_matches('\u{feff}');
            format!("{LOCAL_ONLY_PGN_MARKER}\n\n{pgn}")
        }
    }
}

/// Moves may follow the tags on one line. A header after those would start another game.
fn holds_only_tags(line: &str) -> bool {
    let mut rest = line;
    while let Some((_, used)) = parse_tag_pair(rest) {
        rest = rest[used..].trim_start();
    }
    line.starts_with('[') && rest.is_empty()
}

/// Piece placement and side to move. Castling, en passant and move counters are written
/// differently by different tools, so leaving them out blocks slightly more rather than less.
fn position_key(fen: &str) -> Option<String> {
    let mut fields = fen
        .split(|c: char| c.is_whitespace() || c == '_')
        .filter(|field| !field.is_empty());
    let board = fields.next()?;
    let turn = fields.next().unwrap_or("w");
    Some(format!("{board} {turn}"))
}

fn identity_recorded(conn: &Connection, identity: &str) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT 1 FROM local_only_identities WHERE identity = ?1")?
        .query_row([identity], |_| Ok(()))
        .optional()?
        .is_some())
}

fn position_recorded(conn: &Connection, fen: &str) -> Result<bool> {
    let Some(key) = position_key(fen) else {
        return Ok(false);
    };
    Ok(conn
        .prepare_cached("SELECT 1 FROM local_only_positions WHERE position = ?1")?
        .query_row([key], |_| Ok(()))
        .optional()?
        .is_some())
}

fn record_identity(conn: &Connection, identity: &str) -> Result<()> {
    conn.prepare_cached("INSERT OR IGNORE INTO local_only_identities (identity) VALUES (?1)")?
        .execute([identity])?;
    Ok(())
}

fn record_positions<'a>(conn: &Connection, fens: impl IntoIterator<Item = &'a str>) -> Result<()> {
    // The standard start says nothing about any screenshot, and recording it would block every
    // opening lookup.
    let start = position_key(START_FEN);
    let mut insert =
        conn.prepare_cached("INSERT OR IGNORE INTO local_only_positions (position) VALUES (?1)")?;
    for fen in fens {
        let key = position_key(fen);
        if key != start
            && let Some(key) = key
        {
            insert.execute([key])?;
        }
    }
    Ok(())
}

fn identities(game: &Game) -> Vec<String> {
    let mut ids = vec![game.id.0.clone()];
    ids.extend(game.alternate_ids.iter().cloned());
    ids.extend(content_ids_for_game(game));
    ids
}

fn game_positions(game: &Game) -> impl Iterator<Item = &str> {
    std::iter::once(game.initial_fen.as_str())
        .chain(game.moves.iter().map(|record| record.fen_after.as_str()))
}

pub(super) fn has_recorded_identities(conn: &Connection) -> Result<bool> {
    Ok(conn
        .prepare_cached("SELECT EXISTS (SELECT 1 FROM local_only_identities)")?
        .query_row([], |row| row.get(0))?)
}

fn applies(conn: &Connection, game: &Game) -> Result<bool> {
    if pgn_is_local_only(&game.pgn) {
        return Ok(true);
    }
    // Most archives hold no screenshot games: spare bulk imports the content hashing.
    if !has_recorded_identities(conn)? {
        return Ok(false);
    }
    for identity in identities(game) {
        if identity_recorded(conn, &identity)? {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(super) fn record_game(conn: &Connection, game: &Game) -> Result<()> {
    for identity in identities(game) {
        record_identity(conn, &identity)?;
    }
    record_positions(conn, game_positions(game))
}

/// Record `game` if it is local-only. Called for every game write and every incoming import.
pub(super) fn record_if_local_only(conn: &Connection, game: &Game) -> Result<()> {
    if applies(conn, game)? {
        record_game(conn, game)?;
    }
    Ok(())
}

/// Every position of a study, side lines included. A move that does not replay ends its branch.
fn study_positions(tree: &StudyTree) -> Vec<String> {
    let root = Fen::from_ascii(tree.fen.trim().as_bytes())
        .ok()
        .and_then(|fen| fen.into_position::<Chess>(CastlingMode::Standard).ok());
    let mut positions = vec![root];
    let mut fens = vec![tree.fen.clone()];
    for node in &tree.moves {
        let next = positions
            .get(node.parent)
            .and_then(Option::as_ref)
            .and_then(|from| {
                let uci = UciMove::from_ascii(node.uci.as_bytes()).ok()?;
                let played = uci.to_move(from).ok()?;
                from.clone().play(played).ok()
            });
        if let Some(position) = &next {
            fens.push(Fen::from_position(position, EnPassantMode::Legal).to_string());
        }
        positions.push(next);
    }
    fens
}

pub(super) fn record_study(conn: &Connection, study: &AnalysisStudy) -> Result<()> {
    if study.local_only {
        let fens = study_positions(&study.tree);
        record_positions(conn, fens.iter().map(String::as_str))?;
    }
    Ok(())
}

/// Mark what an archive from before schema 17 can still identify: saved local-only studies, and
/// practice games that started from one of their positions. A stored `origin` is not trusted here,
/// because older builds filled it in by matching FENs.
pub(super) fn backfill(conn: &Connection) -> Result<()> {
    if !table_exists(conn, "analysis_studies")? {
        return Ok(());
    }
    let studies: Vec<String> = conn
        .prepare("SELECT study FROM analysis_studies")?
        .query_map([], |row| row.get(0))?
        .collect::<std::result::Result<_, _>>()?;
    for json in studies {
        // A row that is not a study cannot be opened either, so it names no positions.
        if let Ok(study) = serde_json::from_str::<AnalysisStudy>(&json) {
            record_study(conn, &study)?;
        }
    }
    let any: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM local_only_positions)",
        [],
        |row| row.get(0),
    )?;
    if !any || !table_exists(conn, "games")? {
        return Ok(());
    }
    let practice: Vec<(String, String, String)> = conn
        .prepare("SELECT id, initial_fen, game_json FROM games WHERE platform = 'practice'")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<std::result::Result<_, _>>()?;
    for (id, initial_fen, json) in practice {
        if !position_recorded(conn, &initial_fen)? {
            continue;
        }
        record_identity(conn, &id)?;
        // An unreadable game keeps the mark on its id and does not stop the archive opening.
        if let Ok(game) = serde_json::from_str::<Game>(&json) {
            record_game(conn, &game)?;
        }
    }
    Ok(())
}

impl Archive {
    /// Remember screenshot-derived positions before they are handed to another feature.
    pub fn mark_local_only_positions(&self, fens: &[String]) -> Result<()> {
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)?;
        record_positions(&tx, fens.iter().map(String::as_str))?;
        tx.commit()?;
        Ok(())
    }

    /// Whether this game, stored or not, is known as screenshot-derived.
    pub fn is_local_only(&self, game: &Game) -> Result<bool> {
        applies(&self.conn, game)
    }

    /// [`Archive::is_local_only`] for a known primary id without deserializing `game_json` in the
    /// common case (no recorded local-only identities). Returns `Ok(None)` if the row is absent.
    pub fn is_local_only_primary(&self, id: &crate::GameId) -> Result<Option<bool>> {
        let Some(pgn): Option<String> = self
            .conn
            .prepare_cached("SELECT pgn FROM games WHERE id = ?1")?
            .query_row([id.as_str()], |row| row.get(0))
            .optional()?
        else {
            return Ok(None);
        };
        if pgn_is_local_only(&pgn) {
            return Ok(Some(true));
        }
        if !has_recorded_identities(&self.conn)? {
            return Ok(Some(false));
        }
        if identity_recorded(&self.conn, id.as_str())? {
            return Ok(Some(true));
        }
        match self.load_game(id)? {
            Some(game) => Ok(Some(self.is_local_only(&game)?)),
            None => Ok(None),
        }
    }

    /// [`Archive::is_local_only`] by id. A deleted game is still known by its recorded ids.
    pub fn is_local_only_game(&self, id: &str) -> Result<bool> {
        if identity_recorded(&self.conn, id)? {
            return Ok(true);
        }
        let Some(primary) = self.resolve_id(id)? else {
            return Ok(false);
        };
        Ok(self.is_local_only_primary(&primary)?.unwrap_or(false))
    }

    /// Whether `fen` must stay on this computer.
    ///
    /// With a `game_id` whose game reaches `fen`, that game decides: a public game may look up a
    /// position that a screenshot also showed. Without one (no id, an unknown id, or a side line
    /// the game never reached) the FEN alone cannot say where it came from, so any recorded match
    /// is local-only.
    pub fn position_is_local_only(&self, game_id: Option<&str>, fen: &str) -> Result<bool> {
        if let Some(id) = game_id {
            if self.is_local_only_game(id)? {
                return Ok(true);
            }
            if let Some(primary) = self.resolve_id(id)?
                && let Some(game) = self.load_game(&primary)?
            {
                let wanted = position_key(fen);
                if game_positions(&game).any(|known| position_key(known) == wanted) {
                    return Ok(false);
                }
            }
        }
        position_recorded(&self.conn, fen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_position_key_ignores_counters_castling_and_url_separators() {
        let key = position_key("8/8/8/4k3/8/8/4P3/4K3 w - - 0 1");
        assert_eq!(position_key("8/8/8/4k3/8/8/4P3/4K3 w KQ e3 7 40"), key);
        assert_eq!(position_key("8/8/8/4k3/8/8/4P3/4K3_w"), key);
        assert_eq!(position_key("8/8/8/4k3/8/8/4P3/4K3"), key);
        assert_ne!(position_key("8/8/8/4k3/8/8/4P3/4K3 b"), key);
        assert_eq!(position_key("   "), None);
    }

    #[test]
    fn the_marker_is_added_once_and_stays_with_its_game() {
        let marked = mark_pgn_local_only("[Event \"x\"]\n[White \"a\"]\n\n1. e4 *\n");
        assert!(marked.starts_with("[Event \"x\"]\n[OpenPlyLocalOnly \"1\"]\n"));
        assert_eq!(mark_pgn_local_only(&marked), marked);
        assert_eq!(
            mark_pgn_local_only("1. e4 *"),
            "[OpenPlyLocalOnly \"1\"]\n\n1. e4 *"
        );
        for other in [
            "[OpenPlyLocalOnly  \"1\"]",
            "[openplylocalonly\t\"1\"]",
            "\u{feff}[ OpenPlyLocalOnly \"1\" ]\r\n\r\n1. e4 *",
            "[Event \"x\"] [OpenPlyLocalOnly \"1\"] [White \"a\"]\n\n1. e4 *",
            "[OpenPlyLocalOnly \"1\"] 1. e4 *",
            "[Event \"x\"]\r[OpenPlyLocalOnly \"1\"]\r\r1. e4 *",
            "[Event \"a \\\"b\\\" ]\"][OpenPlyLocalOnly \" 1 \"",
        ] {
            assert!(pgn_is_local_only(other), "{other}");
        }
        assert!(!pgn_is_local_only("[OpenPlyLocalOnly \"0\"]"));
        assert!(!pgn_is_local_only(
            "[Event \"[OpenPlyLocalOnly \\\"1\\\"]\"]\n\n1. e4 *"
        ));
        // Moves on the tag line: the mark may not land after them.
        assert_eq!(
            mark_pgn_local_only("[Event \"x\"] 1. e4\ne5 *"),
            "[OpenPlyLocalOnly \"1\"]\n\n[Event \"x\"] 1. e4\ne5 *"
        );
        assert!(!pgn_is_local_only("{ [OpenPlyLocalOnly \"1\"] } 1. e4 *"));
    }
}
