//! What this server reads from OpenPly's database, opened read-only. Without `--library` that is
//! the few settings below and nothing else: no games, no accounts, no keys.

use std::path::{Path, PathBuf};

use openply_analysis::cause::refresh_blunder_causes;
use openply_analysis::{
    GradeOptions, RULES_VERSION, grade::boundary_margin_ep, grade_context, grade_game,
};
use openply_coach::CoachVoice;
use openply_core::archive::{Archive, GameQuery, GameSort, GameSummary};
use openply_core::setting_keys::{
    KEY_ACCURACY_METHOD, KEY_ANALYSIS_LIMIT_MODE, KEY_BOUNDARY_MARGIN, KEY_COACH_ADDRESSING,
    KEY_COACH_DETAIL, KEY_COACH_PERSONA, KEY_ENGINE_DEPTHS, KEY_ENGINE_PATH, KEY_ENGINE_THREADS,
    KEY_ENGINE_TIME_LIMITS, KEY_TURNING_POINT_LAYER,
};
use openply_core::{CoreError, Game, GameAnalysis, GameId, GameResult};
use openply_engine::ladder::{AnalysisLimitMode, EngineDepths, EngineTimeLimits};
use serde::de::DeserializeOwned;

/// The tag of games against the computer, which the app's library hides too.
const PRACTICE: &str = "practice";

/// Rows read at a time while looking for games that may be shown.
const PAGE: u32 = 50;

/// The settings that make a review here the same as in the app. Defaults without the app.
#[derive(Debug, Clone, Default)]
pub struct Preferences {
    pub engine_path: Option<PathBuf>,
    pub threads: Option<u16>,
    pub limit_mode: AnalysisLimitMode,
    pub depths: EngineDepths,
    pub time_limits: EngineTimeLimits,
    pub grading: GradeOptions,
    pub voice: CoachVoice,
}

impl Preferences {
    pub fn load(data_dir: &Path) -> Preferences {
        let path = archive_path(data_dir);
        if !path.is_file() {
            return Preferences::default();
        }
        match Archive::open_visitor(&path) {
            Ok(archive) => Preferences::read(&archive),
            Err(error) => {
                tracing::warn!(%error, "OpenPly's settings are not readable; using the defaults");
                Preferences::default()
            }
        }
    }

    fn read(archive: &Archive) -> Preferences {
        let grading = GradeOptions::default();
        Preferences {
            engine_path: setting::<String>(archive, KEY_ENGINE_PATH)
                .filter(|path| !path.is_empty())
                .map(PathBuf::from),
            threads: setting(archive, KEY_ENGINE_THREADS),
            limit_mode: setting(archive, KEY_ANALYSIS_LIMIT_MODE).unwrap_or_default(),
            depths: setting(archive, KEY_ENGINE_DEPTHS).unwrap_or_default(),
            time_limits: setting::<EngineTimeLimits>(archive, KEY_ENGINE_TIME_LIMITS)
                .map(EngineTimeLimits::sanitized)
                .unwrap_or_default(),
            grading: GradeOptions {
                accuracy_method: setting(archive, KEY_ACCURACY_METHOD)
                    .unwrap_or(grading.accuracy_method),
                turning_points: setting(archive, KEY_TURNING_POINT_LAYER)
                    .unwrap_or(grading.turning_points),
                boundary_margin_ep: boundary_margin_ep(setting(archive, KEY_BOUNDARY_MARGIN)),
            },
            voice: CoachVoice {
                addressing: setting(archive, KEY_COACH_ADDRESSING).unwrap_or_default(),
                persona: setting(archive, KEY_COACH_PERSONA).unwrap_or_default(),
                detail: setting(archive, KEY_COACH_DETAIL).unwrap_or_default(),
                ..CoachVoice::default()
            },
        }
    }
}

fn setting<T: DeserializeOwned>(archive: &Archive, key: &str) -> Option<T> {
    let value = archive.get_setting(key).ok().flatten()?;
    serde_json::from_value(value).ok()
}

fn archive_path(data_dir: &Path) -> PathBuf {
    data_dir.join("openply.sqlite")
}

/// The game library, for a server started with `--library`.
pub struct Library(Archive);

impl Library {
    /// The error is a sentence for the agent and names no path.
    pub fn open(data_dir: &Path) -> Result<Library, String> {
        let path = archive_path(data_dir);
        if !path.is_file() {
            return Err("there is no OpenPly library on this computer yet".to_string());
        }
        match Archive::open_visitor(&path) {
            Ok(archive) => Ok(Library(archive)),
            Err(error @ CoreError::SchemaTooNew { .. }) => Err(format!(
                "the OpenPly library was written by a newer OpenPly than this openply-mcp, so it \
                 was left alone; update openply-mcp ({error})"
            )),
            Err(error @ CoreError::Invalid(_)) => Err(format!(
                "the OpenPly library is from an older OpenPly than this openply-mcp, and this \
                 server never changes it; start OpenPly once to update it ({error})"
            )),
            Err(error) => Err(unreadable(&error)),
        }
    }

    /// Up to `limit` finished games from `offset` on that may leave this computer, newest first,
    /// and the offset to go on from.
    pub fn list(
        &self,
        mut query: GameQuery,
        mut offset: u32,
        limit: usize,
    ) -> Result<(Vec<GameSummary>, Option<u32>), String> {
        // Practice games are hidden in the app's library too.
        query.exclude_tag = Some(PRACTICE.to_string());
        query.sort = Some(GameSort::NewestFirst);
        query.limit = Some(PAGE);
        let mut found = Vec::new();
        loop {
            query.offset = Some(offset);
            let rows = self
                .0
                .list_games(&query)
                .map_err(|error| unreadable(&error))?;
            let last = rows.len() < PAGE as usize;
            for row in rows {
                if row.result != GameResult::Unknown && !self.is_local_only(&row.id)? {
                    if found.len() == limit {
                        return Ok((found, Some(offset)));
                    }
                    found.push(row);
                }
                offset = offset.saturating_add(1);
            }
            if last {
                return Ok((found, None));
            }
        }
    }

    fn is_local_only(&self, id: &GameId) -> Result<bool, String> {
        self.0
            .is_local_only_game(id.as_str())
            .map_err(|error| unreadable(&error))
    }

    /// A finished game with its stored analysis, if it has one.
    pub fn game(
        &self,
        id: &str,
        grading: &GradeOptions,
    ) -> Result<(Game, Option<GameAnalysis>), String> {
        let missing = || {
            "no game with this id may be shown; list_games gives the ids that can be used"
                .to_string()
        };
        let id = GameId(id.trim().to_string());
        let mut game = self
            .0
            .get_game(&id)
            .map_err(|error| unreadable(&error))?
            .ok_or_else(missing)?;
        // The same answer as for an unknown id: whether such a game exists stays private too.
        let practice = game
            .tags
            .iter()
            .any(|tag| tag.eq_ignore_ascii_case(PRACTICE));
        if practice
            || self
                .0
                .is_local_only(&game)
                .map_err(|error| unreadable(&error))?
        {
            return Err(missing());
        }
        if game.result == GameResult::Unknown {
            return Err("the game has no final result, so it is not finished".to_string());
        }
        let analysis = self.analysis(&game, grading)?;
        game.pgn = without_local_paths(&game.pgn);
        // The link is written as a header when the PGN has none.
        game.url = game
            .url
            .filter(|url| url.starts_with("https://") || url.starts_with("http://"));
        Ok((game, analysis))
    }

    /// The analysis as the app's review reads it, regraded when it predates the current rules.
    /// The app also stores that regrade; here it only lives for this answer.
    fn analysis(
        &self,
        game: &Game,
        grading: &GradeOptions,
    ) -> Result<Option<GameAnalysis>, String> {
        let stored = self
            .0
            .get_analysis(&game.id, None)
            .map_err(|error| unreadable(&error))?;
        let Some(mut analysis) = stored else {
            return Ok(None);
        };
        if analysis.grading.rules_version != RULES_VERSION
            && let Ok(Some(evals)) = self.0.get_evals(&game.id, Some(&analysis.profile.id))
            && let Ok(regraded) =
                grade_game(game, &evals, &grade_context(game), grading, crate::now_ms())
        {
            analysis = regraded;
        }
        refresh_blunder_causes(game, &mut analysis);
        Ok(Some(analysis))
    }
}

/// Details go to the log only: a database error can name a path.
fn unreadable(error: &CoreError) -> String {
    tracing::warn!(%error, "could not read the library");
    "the OpenPly library could not be read; see the log of openply-mcp".to_string()
}

/// Some chess programs write the file a game came from into a header. Those lines stay here.
fn without_local_paths(pgn: &str) -> String {
    const CHESS_FILES: [&str; 8] = [
        ".pgn", ".cbh", ".cbv", ".cbf", ".si4", ".si5", ".scid", ".txt",
    ];
    let is_path = |line: &str| {
        let value = line.split_once('"').map_or("", |(_, value)| value);
        let drive = value.as_bytes();
        let name = value.trim_end_matches([']', '"', ' ']).to_ascii_lowercase();
        let is_url = name.starts_with("https://") || name.starts_with("http://");
        value.contains(":\\")
            || value.contains("\\\\")
            || value.contains("file:")
            || value.starts_with(['/', '~'])
            || value.starts_with("./")
            || value.starts_with("../")
            || (!is_url && CHESS_FILES.iter().any(|end| name.ends_with(end)))
            || (drive.len() > 2 && drive[0].is_ascii_alphabetic() && drive[1..3] == *b":/")
    };
    let mut in_headers = true;
    // Stored text is kept as it came: it may start with a byte order mark or end lines with \r.
    pgn.trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .split(['\n', '\r'])
        .filter(|line| {
            in_headers &= line.trim().is_empty() || line.trim_start().starts_with('[');
            !(in_headers && is_path(line))
        })
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_byte_order_mark_or_old_line_ends_do_not_hide_a_local_path() {
        for pgn in [
            "\u{feff}[Event \"x\"]\n[File \"C:\\Users\\someone\\a.pgn\"]\n\n1. e4 *",
            "[Event \"x\"]\r[File \"C:\\Users\\someone\\a.pgn\"]\r\r1. e4 *",
            "[Event \"x\"]\r\n[File \"C:\\Users\\someone\\a.pgn\"]\r\n\r\n1. e4 *",
        ] {
            assert_eq!(without_local_paths(pgn), "[Event \"x\"]\n\n1. e4 *");
        }
    }

    #[test]
    fn headers_that_name_a_local_file_are_dropped() {
        let pgn = "[Event \"Club night\"]\n[Source \"C:\\\\Users\\\\someone\\\\games.pgn\"]\n\
                   [File \"/home/someone/games.pgn\"]\n[Origin \"D:/chess/a.pgn\"]\n\
                   [Source \"../games/someone\"]\n[Source \"someone\\games.PGN\"]\n\
                   [Site \"https://lichess.org/abcd1234\"]\n[Result \"1/2-1/2\"]\n\n1. e4 1/2-1/2";
        assert_eq!(
            without_local_paths(pgn),
            "[Event \"Club night\"]\n[Site \"https://lichess.org/abcd1234\"]\n\
             [Result \"1/2-1/2\"]\n\n1. e4 1/2-1/2"
        );
    }
}
