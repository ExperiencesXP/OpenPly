//! Streaming annotated PGN export for the games selected in the Library.
//!
//! One game is read, rendered and written at a time, so a selection of thousands never grows
//! memory with the file. The file is staged beside the chosen destination and only renamed into
//! place after the whole export succeeded; cancelling or failing leaves the destination untouched.
//! The archive lock is taken only for the short reads of one game.

use std::collections::{HashMap, HashSet};
use std::io::{BufWriter, Write};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use openply_coach::{CoachLanguage, coach_notes_with_voice};
use openply_core::archive::mark_pgn_local_only;
use openply_import::annotate::{ExportPgnOptions, render_annotated_pgn};
use serde::{Deserialize, Serialize};

use crate::commands::Backend;
use crate::error::AppError;

/// The options shared with the single-game annotated export, without its per-game fields.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct LibraryPgnExportOptions {
    #[serde(default)]
    pub include_grades: bool,
    #[serde(default)]
    pub selected_classes: Vec<String>,
    #[serde(default)]
    pub include_evals: bool,
    #[serde(default)]
    pub include_clocks: bool,
    #[serde(default)]
    pub include_coach_notes: bool,
}

impl LibraryPgnExportOptions {
    fn for_game(&self, game_id: &str) -> ExportPgnOptions {
        ExportPgnOptions {
            game_id: game_id.to_string(),
            include_grades: self.include_grades,
            selected_classes: self.selected_classes.clone(),
            include_evals: self.include_evals,
            include_clocks: self.include_clocks,
            include_coach_notes: self.include_coach_notes,
            variations: Vec::new(),
            notes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryPgnExportProgress {
    pub done: usize,
    pub total: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryPgnExportFailure {
    pub game_id: String,
    pub error: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LibraryPgnExportResult {
    /// Games written to the file.
    pub exported: usize,
    /// How many of them were not analysed and went in as plain PGN.
    pub plain: usize,
    /// Games that could not be read, reported instead of being exported without their notes.
    pub failed: Vec<LibraryPgnExportFailure>,
    /// No file was written.
    pub cancelled: bool,
}

/// The exports that may be cancelled by their UI-chosen id.
#[derive(Default)]
pub struct ExportJobs {
    inner: Mutex<ExportJobsState>,
}

#[derive(Default)]
struct ExportJobsState {
    active: HashMap<u64, Arc<AtomicBool>>,
    cancelled: HashSet<u64>,
}

impl ExportJobs {
    fn start(&self, id: u64) -> Arc<AtomicBool> {
        let mut jobs = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        let cancel = Arc::new(AtomicBool::new(jobs.cancelled.remove(&id)));
        jobs.active.insert(id, cancel.clone());
        cancel
    }

    /// Stop the export `id`. A cancel that arrives before the export starts is still honoured.
    pub fn cancel(&self, id: u64) {
        let mut jobs = self.inner.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(cancel) = jobs.active.get(&id) {
            cancel.store(true, Ordering::Relaxed);
        } else {
            jobs.cancelled.insert(id);
        }
    }

    fn finish(&self, id: u64) {
        self.inner
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .active
            .remove(&id);
    }
}

struct JobGuard<'a> {
    jobs: &'a ExportJobs,
    id: u64,
}

impl Drop for JobGuard<'_> {
    fn drop(&mut self) {
        self.jobs.finish(self.id);
    }
}

/// Render one game with the selected options. An unanalysed game goes in as its plain editable
/// PGN; a failed read is an error so the caller can report it instead of losing its notes.
fn render_game(
    backend: &Backend,
    game_id: &str,
    options: &LibraryPgnExportOptions,
    language: CoachLanguage,
) -> Result<(String, bool), AppError> {
    let game = backend.get_game(game_id)?;
    let local_only = {
        let archive = backend.archive();
        let archive = archive.lock().unwrap_or_else(PoisonError::into_inner);
        archive.is_local_only(&game)?
    };
    let analysis = match backend.get_analysis(game_id) {
        Ok(analysis) => Some(analysis),
        Err(AppError::NotAnalysed(_)) => None,
        Err(error) => return Err(error),
    };
    let (mut pgn, analysed) = match analysis {
        Some(analysis) => {
            let coach = options.include_coach_notes.then(|| {
                let voice = backend.get_settings().coach_voice_in(language);
                coach_notes_with_voice(&game, &analysis, voice)
            });
            let rendered = render_annotated_pgn(
                &game,
                Some(&analysis),
                coach.as_deref(),
                &options.for_game(game_id),
            );
            (rendered.pgn, true)
        }
        None => (openply_import::pgn::editable_pgn(&game), false),
    };
    if local_only {
        pgn = mark_pgn_local_only(&pgn);
    }
    Ok((pgn, analysed))
}

fn cancelled_result() -> LibraryPgnExportResult {
    LibraryPgnExportResult {
        exported: 0,
        plain: 0,
        failed: Vec::new(),
        cancelled: true,
    }
}

#[allow(clippy::too_many_arguments)]
pub fn export_library_pgn(
    backend: &Backend,
    id: u64,
    ids: &[String],
    options: &LibraryPgnExportOptions,
    path: &Path,
    language: CoachLanguage,
    mut progress: impl FnMut(usize, usize),
) -> Result<LibraryPgnExportResult, AppError> {
    let cancel = backend.library_export.start(id);
    let _guard = JobGuard {
        jobs: &backend.library_export,
        id,
    };
    let total = ids.len();
    let parent = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut temp = tempfile::Builder::new()
        .prefix(".openply-export-")
        .suffix(".partial")
        .tempfile_in(parent)?;
    let mut exported = 0usize;
    let mut plain = 0usize;
    let mut failed = Vec::new();
    progress(0, total);

    {
        let mut writer = BufWriter::new(temp.as_file_mut());
        let mut wrote_any = false;
        for (index, game_id) in ids.iter().enumerate() {
            if cancel.load(Ordering::Relaxed) {
                return Ok(cancelled_result());
            }
            match render_game(backend, game_id, options, language) {
                Ok((pgn, analysed)) => {
                    let piece = pgn.trim_end_matches(['\r', '\n']);
                    if wrote_any {
                        writer.write_all(b"\n")?;
                    }
                    writer.write_all(piece.as_bytes())?;
                    writer.write_all(b"\n")?;
                    wrote_any = true;
                    exported += 1;
                    if !analysed {
                        plain += 1;
                    }
                }
                Err(error) => failed.push(LibraryPgnExportFailure {
                    game_id: game_id.clone(),
                    error: error.to_string(),
                }),
            }
            progress(index + 1, total);
        }
        if cancel.load(Ordering::Relaxed) {
            return Ok(cancelled_result());
        }
        writer.flush()?;
    }

    if cancel.load(Ordering::Relaxed) {
        return Ok(cancelled_result());
    }
    if exported == 0 {
        return Ok(LibraryPgnExportResult {
            exported: 0,
            plain: 0,
            failed,
            cancelled: false,
        });
    }
    temp.as_file().sync_all()?;
    temp.persist(path).map_err(|error| error.error)?;
    Ok(LibraryPgnExportResult {
        exported,
        plain,
        failed,
        cancelled: false,
    })
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicBool, Ordering};

    use openply_core::{GameId, archive::mark_pgn_local_only};

    use super::*;
    use crate::commands::tests::test_backend;
    use crate::testing;

    fn store(backend: &Backend, id: &str, analysed: bool) -> openply_core::Game {
        let (mut game, mut evals) = testing::analysed_fixture();
        game.id = GameId(id.to_string());
        evals.game_id = game.id.clone();
        game.alternate_ids.clear();
        game.external_id = Some(id.to_string());
        game.url = None;
        game.white.name = format!("White {id}");
        game.black.name = format!("Black {id}");
        game.pgn = format!("[Event \"{id}\"]\n\n1. f3 e5 2. g4 Qh4# 0-1\n");
        let archive = backend.archive();
        let archive = archive.lock().unwrap();
        archive.upsert_game(&game).unwrap();
        if analysed {
            let analysis = testing::grade(&game, &evals);
            archive.put_evals(&evals).unwrap();
            archive.put_analysis(&analysis).unwrap();
        }
        drop(archive);
        game
    }

    fn options() -> LibraryPgnExportOptions {
        LibraryPgnExportOptions {
            include_grades: true,
            selected_classes: Vec::new(),
            include_evals: true,
            include_clocks: true,
            include_coach_notes: true,
        }
    }

    fn partial_files(dir: &Path) -> Vec<String> {
        std::fs::read_dir(dir)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .filter(|name| name.starts_with(".openply-export-"))
            .collect()
    }

    #[test]
    fn exports_annotated_and_plain_games_in_one_streamed_file() {
        let dir = tempfile::tempdir().unwrap();
        let backend = test_backend(dir.path());
        let analysed = store(&backend, "chesscom:annotated", true);
        let plain = store(&backend, "chesscom:plain", false);
        let tables = tempfile::tempdir().unwrap();
        let dest = tables.path().join("selected.pgn");
        let mut progress = Vec::new();

        let result = export_library_pgn(
            &backend,
            7,
            &[analysed.id.0.clone(), plain.id.0.clone()],
            &options(),
            &dest,
            CoachLanguage::En,
            |done, total| progress.push((done, total)),
        )
        .unwrap();

        assert_eq!(result.exported, 2);
        assert_eq!(result.plain, 1);
        assert!(result.failed.is_empty());
        assert!(!result.cancelled);
        assert_eq!(progress, [(0, 2), (1, 2), (2, 2)]);
        assert!(partial_files(tables.path()).is_empty());
        let text = std::fs::read_to_string(&dest).unwrap();
        assert!(text.contains("[Event \"chesscom:annotated\"]"));
        assert!(text.contains("[%eval "));
        assert!(text.contains("[%clk "));
        assert!(text.contains("[Event \"chesscom:plain\"]"));
        let plain_block = text
            .split("\n\n")
            .find(|block| block.contains("chesscom:plain"))
            .unwrap();
        assert!(!plain_block.contains("[%eval "));
        assert!(!plain_block.contains("[%clk "));
        assert_eq!(
            text.matches("[Event \"").count(),
            2,
            "a blank line separates the two games"
        );
    }

    #[test]
    fn annotation_options_reach_the_streamed_file() {
        let dir = tempfile::tempdir().unwrap();
        let backend = test_backend(dir.path());
        let game = store(&backend, "chesscom:options", true);
        let tables = tempfile::tempdir().unwrap();
        let export = |name: &str, options: &LibraryPgnExportOptions| {
            let dest = tables.path().join(name);
            let result = export_library_pgn(
                &backend,
                14,
                std::slice::from_ref(&game.id.0),
                options,
                &dest,
                CoachLanguage::En,
                |_, _| {},
            )
            .unwrap();
            assert_eq!(result.exported, 1);
            std::fs::read_to_string(dest).unwrap()
        };
        let plain = export("plain.pgn", &LibraryPgnExportOptions::default());
        assert!(!plain.contains("[%eval "));
        assert!(!plain.contains("[%clk "));
        assert!(!plain.contains('{'));

        let graded = export(
            "grades.pgn",
            &LibraryPgnExportOptions {
                include_grades: true,
                ..LibraryPgnExportOptions::default()
            },
        );
        assert_ne!(graded, plain);

        let evals = export(
            "evals.pgn",
            &LibraryPgnExportOptions {
                include_evals: true,
                ..LibraryPgnExportOptions::default()
            },
        );
        assert!(evals.contains("[%eval "));
        assert!(!evals.contains("[%clk "));

        let clocks = export(
            "clocks.pgn",
            &LibraryPgnExportOptions {
                include_clocks: true,
                ..LibraryPgnExportOptions::default()
            },
        );
        assert!(clocks.contains("[%clk "));
        assert!(!clocks.contains("[%eval "));

        let notes = export(
            "notes.pgn",
            &LibraryPgnExportOptions {
                include_coach_notes: true,
                ..LibraryPgnExportOptions::default()
            },
        );
        assert!(notes.contains('{'));
        assert_ne!(notes, plain);
    }

    #[test]
    fn an_unreadable_game_is_reported_and_the_rest_still_exports() {
        let dir = tempfile::tempdir().unwrap();
        let backend = test_backend(dir.path());
        let good = store(&backend, "chesscom:good", true);
        let broken = store(&backend, "chesscom:broken", true);
        let plain = store(&backend, "chesscom:plain", false);
        rusqlite::Connection::open(dir.path().join("data").join("openply.sqlite"))
            .unwrap()
            .execute(
                "UPDATE analyses SET json = '{' WHERE game_id = ?1",
                [broken.id.as_str()],
            )
            .unwrap();
        let tables = tempfile::tempdir().unwrap();
        let dest = tables.path().join("selected.pgn");

        let result = export_library_pgn(
            &backend,
            8,
            &[
                good.id.0.clone(),
                broken.id.0.clone(),
                "chesscom:missing".to_string(),
                plain.id.0.clone(),
            ],
            &options(),
            &dest,
            CoachLanguage::En,
            |_, _| {},
        )
        .unwrap();

        assert_eq!(result.exported, 2);
        assert_eq!(result.plain, 1);
        assert_eq!(result.failed.len(), 2);
        assert_eq!(result.failed[0].game_id, "chesscom:broken");
        assert!(result.failed[0].error.contains("archive error"));
        assert_eq!(result.failed[1].game_id, "chesscom:missing");
        let text = std::fs::read_to_string(&dest).unwrap();
        assert!(text.contains("chesscom:good"));
        assert!(text.contains("chesscom:plain"));
        assert!(!text.contains("chesscom:broken"));
        assert!(!text.contains("chesscom:missing"));
    }

    #[test]
    fn a_local_only_game_keeps_the_mark_like_the_single_export() {
        let pgn =
            "[Event \"Synthetic\"]\n[White \"You\"]\n[Black \"Ben\"]\n[Result \"*\"]\n\n1. e4 *\n";
        let unmarked = openply_import::pgn::parse_pgn(pgn, None, 10)
            .remove(0)
            .unwrap();
        let marked = openply_import::pgn::parse_pgn(&mark_pgn_local_only(pgn), None, 10)
            .remove(0)
            .unwrap();
        let dir = tempfile::tempdir().unwrap();
        let backend = test_backend(dir.path());
        {
            let archive = backend.archive();
            let archive = archive.lock().unwrap();
            archive.upsert_game(&unmarked).unwrap();
            archive.upsert_game(&marked).unwrap();
        }
        let tables = tempfile::tempdir().unwrap();
        let dest = tables.path().join("selected.pgn");
        let result = export_library_pgn(
            &backend,
            9,
            std::slice::from_ref(&unmarked.id.0),
            &options(),
            &dest,
            CoachLanguage::En,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(result.exported, 1);
        let text = std::fs::read_to_string(&dest).unwrap();
        assert_eq!(text.matches("[OpenPlyLocalOnly \"1\"]").count(), 1);
    }

    #[test]
    fn cancelling_leaves_the_destination_and_no_partial_file() {
        let dir = tempfile::tempdir().unwrap();
        let backend = test_backend(dir.path());
        let one = store(&backend, "chesscom:one", true);
        let two = store(&backend, "chesscom:two", false);
        let tables = tempfile::tempdir().unwrap();
        let dest = tables.path().join("selected.pgn");
        std::fs::write(&dest, "previous export").unwrap();
        let cancelled = AtomicBool::new(false);

        let result = export_library_pgn(
            &backend,
            10,
            &[one.id.0.clone(), two.id.0.clone()],
            &options(),
            &dest,
            CoachLanguage::En,
            |done, _| {
                if done == 1 {
                    backend.cancel_library_pgn_export(10);
                    cancelled.store(true, Ordering::Relaxed);
                }
            },
        )
        .unwrap();

        assert!(cancelled.load(Ordering::Relaxed));
        assert!(result.cancelled);
        assert_eq!(result.exported, 0);
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "previous export");
        assert!(partial_files(tables.path()).is_empty());
    }

    #[test]
    fn a_cancel_before_start_and_an_empty_result_leave_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let backend = test_backend(dir.path());
        let one = store(&backend, "chesscom:one", true);
        let tables = tempfile::tempdir().unwrap();
        let dest = tables.path().join("selected.pgn");
        backend.cancel_library_pgn_export(11);
        let result = export_library_pgn(
            &backend,
            11,
            std::slice::from_ref(&one.id.0),
            &options(),
            &dest,
            CoachLanguage::En,
            |_, _| {},
        )
        .unwrap();
        assert!(result.cancelled);
        assert!(!dest.exists());

        let result = export_library_pgn(
            &backend,
            12,
            &["chesscom:missing".to_string()],
            &options(),
            &dest,
            CoachLanguage::En,
            |_, _| {},
        )
        .unwrap();
        assert_eq!(result.exported, 0);
        assert_eq!(result.failed.len(), 1);
        assert!(!dest.exists());
        assert!(partial_files(tables.path()).is_empty());
    }

    #[test]
    fn the_archive_is_free_while_games_are_written() {
        let dir = tempfile::tempdir().unwrap();
        let backend = test_backend(dir.path());
        let one = store(&backend, "chesscom:one", true);
        let two = store(&backend, "chesscom:two", false);
        let tables = tempfile::tempdir().unwrap();
        let dest = tables.path().join("selected.pgn");
        let mut progress = Vec::new();
        export_library_pgn(
            &backend,
            13,
            &[one.id.0.clone(), two.id.0.clone()],
            &options(),
            &dest,
            CoachLanguage::En,
            |done, total| {
                assert!(
                    backend.archive().try_lock().is_ok(),
                    "the archive lock is held while the export writes progress {done}/{total}"
                );
                progress.push((done, total));
            },
        )
        .unwrap();
        assert_eq!(progress, [(0, 2), (1, 2), (2, 2)]);
    }
}
