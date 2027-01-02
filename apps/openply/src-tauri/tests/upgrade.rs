//! Upgrading an archive written by 0.2.0 (schema 16, grading 16) loses nothing.
//!
//! `fixtures/openply-0.2.0.sqlite.gz` was written by the code of tag `v0.2.0`; see
//! `tools/release/upgrade/README.md`. The same checks run on any other archive with
//! `OPENPLY_UPGRADE_ARCHIVE=<file> cargo test -p openply-app --test upgrade -- --ignored --nocapture
//! an_archive_of_any_size`.

use std::collections::BTreeMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;

use openply_analysis::RULES_VERSION;
use openply_app::archive_backup::{
    apply_staged_restore, back_up_before_upgrade, finish_archive, stage_restore, staged_path,
};
use openply_app::commands::Backend;
use openply_app::engine::{EngineState, HASH_MB};
use openply_app::practice::PracticeBackend;
use openply_app::queue::{AnalyseRequest, AnalysisProgress, BoxFuture, EventSink, Runner};
use openply_app::start::{StartChoice, StartGate};
use openply_core::GameEvals;
use openply_core::archive::{Archive, SCHEMA_VERSION};
use openply_core::backup;
use openply_engine::EngineError;
use openply_engine::analyze::Progress;
use rusqlite::types::ValueRef;
use rusqlite::{Connection, OpenFlags};
use tokio::sync::{mpsc, watch};

const OLD_SCHEMA: i64 = 16;
const OLD_RULES: &str = "openply-grading-16";
/// 2026-12-20 15:30:05 UTC.
const NOW: i64 = 1_797_780_605_000;
/// What the schema after 0.2.0 adds.
const NEW_TABLES: [&str; 4] = [
    "local_only_identities",
    "local_only_positions",
    "training_baselines",
    "training_results",
];

// ---- reading an archive --------------------------------------------------------------------

/// Every table with its columns and a hash of each row, in no particular row order.
type Contents = BTreeMap<String, (Vec<String>, Vec<u64>)>;

fn read_only(path: &Path) -> Connection {
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).unwrap()
}

/// The queue rewrites these with a new time on every start.
const QUEUE_SETTINGS: &str = "'link.analysis_queue', 'analysis.queue_resume'";

fn contents(path: &Path) -> Contents {
    contents_where(path, &format!("key NOT IN ({REPAIR_MARKERS})"))
}

/// Opening an archive notes here which one-time repairs it has had.
const REPAIR_MARKERS: &str = "'maintenance.invented_think_times_cleared', \
     'maintenance.misfiled_chesscom_games_separated', \
     'maintenance.uuid_named_chesscom_games_separated'";

/// The column the first start adds to a table 0.2.0 already had. [`contents`] leaves it out, so the
/// columns 0.2.0 wrote are still compared one by one; [`upgrade_and_compare`] checks its values.
const NEW_COLUMN: (&str, &str) = ("puzzle_attempts", "rated");

/// [`contents`] without the queue's own settings, for an archive the app has started with.
fn contents_started(path: &Path) -> Contents {
    contents_where(
        path,
        &format!("key NOT IN ({REPAIR_MARKERS}) AND key NOT IN ({QUEUE_SETTINGS})"),
    )
}

fn contents_where(path: &Path, settings: &str) -> Contents {
    let conn = read_only(path);
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    tables
        .into_iter()
        .map(|table| {
            let rows = if table == "settings" {
                settings
            } else {
                "TRUE"
            };
            let mut statement = conn
                .prepare(&format!("SELECT * FROM \"{table}\" WHERE {rows}"))
                .unwrap();
            let columns: Vec<String> = statement.column_names().map(str::to_string).collect();
            let mut rows = statement.query([]).unwrap();
            let mut hashes = Vec::new();
            while let Some(row) = rows.next().unwrap() {
                let mut hasher = DefaultHasher::new();
                for (index, column) in columns.iter().enumerate() {
                    if (table.as_str(), column.as_str()) == NEW_COLUMN {
                        continue;
                    }
                    match row.get_ref(index).unwrap() {
                        ValueRef::Null => 0_u8.hash(&mut hasher),
                        ValueRef::Integer(value) => (1_u8, value).hash(&mut hasher),
                        ValueRef::Real(value) => (2_u8, value.to_bits()).hash(&mut hasher),
                        ValueRef::Text(value) => (3_u8, value).hash(&mut hasher),
                        ValueRef::Blob(value) => (4_u8, value).hash(&mut hasher),
                    }
                }
                hashes.push(hasher.finish());
            }
            hashes.sort_unstable();
            let mut columns = columns;
            columns.retain(|column| (table.as_str(), column.as_str()) != NEW_COLUMN);
            (table, (columns, hashes))
        })
        .collect()
}

/// The tables that differ, other than those the schema adds.
fn changed(before: &Contents, after: &Contents) -> Vec<String> {
    let mut names: Vec<&String> = before.keys().chain(after.keys()).collect();
    names.sort();
    names.dedup();
    names
        .into_iter()
        .filter(|name| before.get(*name) != after.get(*name))
        .filter(|name| before.contains_key(*name) || !NEW_TABLES.contains(&name.as_str()))
        .cloned()
        .collect()
}

fn assert_healthy(path: &Path) {
    let conn = read_only(path);
    let check: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .unwrap();
    assert_eq!(check, "ok");
    let broken = conn
        .prepare("PRAGMA foreign_key_check")
        .unwrap()
        .exists([])
        .unwrap();
    assert!(!broken, "a row points at a row that is gone");
}

fn schema(path: &Path) -> i64 {
    read_only(path)
        .query_row("PRAGMA user_version", [], |row| row.get(0))
        .unwrap()
}

// ---- the 0.2.0 archive -----------------------------------------------------------------------

fn fixture_bytes() -> Vec<u8> {
    let packed = include_bytes!("fixtures/openply-0.2.0.sqlite.gz");
    let mut bytes = Vec::new();
    std::io::copy(&mut flate2::read::GzDecoder::new(&packed[..]), &mut bytes).unwrap();
    bytes
}

fn old_archive(dir: &Path) -> PathBuf {
    let path = dir.join("openply.sqlite");
    std::fs::write(&path, fixture_bytes()).unwrap();
    path
}

fn copies(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            let name = path.file_name().unwrap().to_string_lossy();
            name.starts_with("openply-before-upgrade-") && name.ends_with(".sqlite")
        })
        .collect();
    found.sort();
    found
}

struct IdleRunner;
impl Runner for IdleRunner {
    fn analyse<'a>(
        &'a self,
        _request: AnalyseRequest<'a>,
        _progress: mpsc::UnboundedSender<Progress>,
        _cancel: watch::Receiver<bool>,
    ) -> BoxFuture<'a, Result<GameEvals, EngineError>> {
        Box::pin(async { Err(EngineError::Cancelled) })
    }
}

struct Silent;
impl EventSink for Silent {
    fn analysis_progress(&self, _progress: &AnalysisProgress) {}
}

/// What the app opens at startup, in its order (see `run` in `lib.rs`).
fn start(path: &Path) -> (Backend, PracticeBackend) {
    let backend = Backend::open(
        path,
        Arc::new(EngineState::new()),
        Box::new(IdleRunner),
        1,
        HASH_MB,
        Arc::new(Silent),
    )
    .unwrap();
    (backend, PracticeBackend::open(path).unwrap())
}

/// The games the last session left in the analysis queue.
fn waiting(path: &Path) -> Vec<String> {
    read_only(path)
        .prepare(
            "SELECT json_extract(job.value, '$.id')
             FROM settings, json_each(settings.value, '$.jobs') AS job
             WHERE settings.key = 'analysis.queue_resume'",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap()
}

/// Every stored analysis: (game, profile) → (status, rules version, moves graded, JSON).
fn analyses(path: &Path) -> BTreeMap<(String, String), (String, String, String, String)> {
    let conn = read_only(path);
    conn.prepare(
        "SELECT game_id, profile_id, status, json_extract(json, '$.grading.rules_version'),
                (SELECT group_concat(json_extract(value, '$.uci'), ' ')
                 FROM json_each(analyses.json, '$.plies')),
                json
         FROM analyses",
    )
    .unwrap()
    .query_map([], |row| {
        Ok((
            (row.get(0)?, row.get(1)?),
            (row.get(2)?, row.get(3)?, row.get(4)?, row.get(5)?),
        ))
    })
    .unwrap()
    .collect::<Result<_, _>>()
    .unwrap()
}

/// Copy, upgrade, start, regrade and restore the archive at `path`, comparing every table at each
/// step. Returns how long each step took.
fn upgrade_and_compare(path: &Path) -> Vec<(&'static str, f64)> {
    let mut times = Vec::new();
    let mut timed = |name, started: Instant| times.push((name, started.elapsed().as_secs_f64()));
    let before = contents(path);
    let graded_before = analyses(path);
    assert_eq!(schema(path), OLD_SCHEMA);

    let clock = Instant::now();
    let copy = back_up_before_upgrade(path, NOW)
        .unwrap()
        .expect("a copy is made before the upgrade");
    timed("copy before the upgrade", clock);
    assert_eq!(contents(&copy), before, "the copy holds every row");
    assert_eq!(schema(&copy), OLD_SCHEMA);
    assert_eq!(contents(path), before, "copying changes nothing");

    let clock = Instant::now();
    drop(Archive::open(path).unwrap());
    timed("schema upgrade", clock);
    assert_eq!(schema(path), SCHEMA_VERSION);
    assert_healthy(path);
    let upgraded = contents(path);
    assert_eq!(changed(&before, &upgraded), [] as [&str; 0]);
    let added: Vec<&str> = upgraded
        .keys()
        .filter(|name| !before.contains_key(*name))
        .map(String::as_str)
        .collect();
    assert_eq!(added, NEW_TABLES);
    assert_eq!(
        back_up_before_upgrade(path, NOW),
        Ok(None),
        "one copy is enough"
    );

    let queued = waiting(path);
    let before_start = contents_started(path);
    let clock = Instant::now();
    let (backend, practice) = start(path);
    timed("rest of the first start", clock);
    assert_eq!(
        changed(&before_start, &contents_started(path)),
        [] as [&str; 0]
    );
    // Every attempt 0.2.0 recorded changed the rating.
    let unrated: i64 = read_only(path)
        .query_row(
            "SELECT COUNT(*) FROM puzzle_attempts WHERE rated != 1",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(unrated, 0);
    let restored: Vec<String> = backend
        .analysis_queue()
        .queued
        .into_iter()
        .map(|entry| entry.id)
        .collect();
    assert_eq!(restored, queued, "games waiting for analysis still wait");

    let status = backend.grading_status().unwrap();
    assert_eq!(status.stale_count, graded_before.len());
    let clock = Instant::now();
    let mut updated = 0;
    loop {
        let report = backend.regrade_stale_games(50, &[]).unwrap();
        assert_eq!(report.failed, 0);
        updated += report.updated;
        if report.remaining == 0 {
            break;
        }
    }
    timed("regrading every game", clock);
    assert_eq!(updated, status.regradable_count);
    // Regrading writes the grades and their change counter, and nothing else.
    let expected: &[&str] = if updated == 0 {
        &[]
    } else {
        &["analyses", "revision_counter"]
    };
    assert_eq!(changed(&before_start, &contents_started(path)), expected);
    let graded_after = analyses(path);
    assert_eq!(graded_after.len(), graded_before.len());
    let mut kept = 0;
    for (key, (status, rules, moves, json)) in &graded_before {
        let (new_status, new_rules, new_moves, new_json) = &graded_after[key];
        assert_eq!((status, moves), (new_status, new_moves), "{key:?}");
        assert_eq!(rules, OLD_RULES);
        if new_rules == OLD_RULES {
            assert_eq!(
                json, new_json,
                "{key:?} has no evaluations and stays as it was"
            );
            kept += 1;
        } else {
            assert_eq!(new_rules, RULES_VERSION);
        }
    }
    assert_eq!(kept, graded_before.len() - updated);
    // The queue writes its settings from a thread of its own, which ends with the backend.
    let archive = backend.archive();
    drop((backend, practice));
    while Arc::strong_count(&archive) > 1 {
        std::thread::yield_now();
    }
    drop(archive);
    assert_healthy(path);

    // The copy goes back in like any backup, and upgrades again.
    let clock = Instant::now();
    stage_restore(path, &copy).unwrap();
    let restored = apply_staged_restore(path, NOW).unwrap();
    timed("restoring the copy", clock);
    assert!(restored.ok, "{restored:?}");
    assert!(!staged_path(path).exists());
    assert_eq!(contents(path), before);
    drop(Archive::open(path).unwrap());
    assert_eq!(changed(&before, &contents(path)), [] as [&str; 0]);
    times
}

// ---- tests -----------------------------------------------------------------------------------

#[test]
fn an_archive_from_0_2_0_upgrades_without_losing_a_row() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_archive(dir.path());
    let before = contents(&path);
    let empty: Vec<&String> = before
        .iter()
        .filter(|(_, (_, rows))| rows.is_empty())
        .map(|(name, _)| name)
        .collect();
    assert!(empty.is_empty(), "the fixture must cover {empty:?}");
    assert_eq!(waiting(&path).len(), 1);
    upgrade_and_compare(&path);
}

#[test]
fn an_archive_nobody_used_yet_upgrades_too() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_archive(dir.path());
    // What a first start of 0.2.0 leaves behind: the tables and the starter puzzles.
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch("PRAGMA foreign_keys = OFF").unwrap();
    for table in contents(&path).keys() {
        let keep = match table.as_str() {
            "revision_counter" | "sqlite_sequence" => continue,
            "puzzles" => "WHERE source != 'lichess_starter'",
            "puzzle_themes" => {
                "WHERE puzzle_id NOT IN (SELECT id FROM puzzles WHERE source = 'lichess_starter')"
            }
            _ => "",
        };
        conn.execute(&format!("DELETE FROM \"{table}\" {keep}"), [])
            .unwrap();
    }
    drop(conn);
    upgrade_and_compare(&path);
}

/// Going back to 0.2.0: close OpenPly and put the copy in place of `openply.sqlite`. The process
/// ends without closing its connections, so whatever is left of the log is replayed into the copy.
#[test]
fn the_copy_can_replace_the_archive_after_the_app_closed() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_archive(dir.path());
    let before = contents(&path);
    let copy = back_up_before_upgrade(&path, NOW).unwrap().unwrap();
    let running = start(&path);
    running.0.regrade_stale_games(50, &[]).unwrap();
    finish_archive(&path);

    // The files as they are on the disk when the process is gone.
    let after = tempfile::tempdir().unwrap();
    let place = after.path().join("openply.sqlite");
    for side in ["-wal", "-shm"] {
        let name = format!("openply.sqlite{side}");
        std::fs::copy(dir.path().join(&name), after.path().join(&name)).unwrap();
    }
    std::fs::copy(&copy, &place).unwrap();
    assert_healthy(&place);
    assert_eq!(contents(&place), before);
    drop(running);
}

#[test]
fn a_position_from_a_screenshot_is_recognised_after_the_upgrade() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_archive(dir.path());
    let archive = Archive::open(&path).unwrap();
    // 0.2.0 marked only the study. The practice game played from it is marked by the upgrade.
    let screenshot = "4k3/8/8/3q4/8/8/3R4/4K3 w - - 0 1";
    assert!(archive.position_is_local_only(None, screenshot).unwrap());
    let ids: Vec<String> = read_only(&path)
        .prepare("SELECT id FROM games WHERE platform = 'practice'")
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<Result<_, _>>()
        .unwrap();
    assert_eq!(ids.len(), 1);
    assert!(archive.is_local_only_game(&ids[0]).unwrap());
}

/// After a stop or a failed write: the archive still holds everything, whatever is named like a
/// finished copy is one, and the next start completes the upgrade.
fn assert_recovers(path: &Path, before: &Contents, what: &str) {
    assert!(changed(before, &contents(path)).is_empty(), "{what}");
    for copy in copies(path.parent().unwrap()) {
        assert_eq!(&contents(&copy), before, "{what}: {}", copy.display());
        backup::inspect_backup(&copy).unwrap();
    }
    back_up_before_upgrade(path, NOW + 60_000).unwrap();
    drop(Archive::open(path).unwrap_or_else(|error| panic!("{what}: {error}")));
    assert_eq!(schema(path), SCHEMA_VERSION);
    assert!(changed(before, &contents(path)).is_empty(), "{what}");
    assert_healthy(path);
}

const CHILD_ARCHIVE: &str = "OPENPLY_TEST_UPGRADE_CHILD";
/// Set when the user of the child process goes on without a copy.
const CHILD_WITHOUT_COPY: &str = "OPENPLY_TEST_UPGRADE_WITHOUT_COPY";

/// Not a test of its own: the process that the two tests below stop or starve.
#[test]
#[ignore = "started by the tests below"]
fn child_upgrades() {
    let Some(path) = std::env::var_os(CHILD_ARCHIVE).map(PathBuf::from) else {
        return;
    };
    std::fs::write(path.with_file_name("started"), "").ok();
    let gate = StartGate::prepare(&path, NOW);
    let open = |path: &Path| Archive::open(path).map(drop);
    if gate.failure().is_none() {
        gate.open(open).ok();
    } else if std::env::var_os(CHILD_WITHOUT_COPY).is_some() {
        gate.choose(StartChoice::WithoutCopy, NOW, open).ok();
    }
    std::fs::write(path.with_file_name("outcome"), "").ok();
}

fn child(program: &Path, path: &Path) -> std::process::Command {
    let mut command = std::process::Command::new(program);
    command
        .env(CHILD_ARCHIVE, path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    command
}

const CHILD_ARGS: [&str; 3] = ["--ignored", "--exact", "child_upgrades"];

#[test]
fn a_process_killed_during_the_upgrade_loses_nothing() {
    let exe = std::env::current_exe().unwrap();
    let mut interrupted = 0;
    for step in 0..24_u64 {
        let dir = tempfile::tempdir().unwrap();
        let path = old_archive(dir.path());
        let before = contents(&path);
        let mut process = child(&exe, &path).args(CHILD_ARGS).spawn().unwrap();
        while !dir.path().join("started").exists() {
            assert!(
                process.try_wait().unwrap().is_none(),
                "the child never started"
            );
            std::thread::yield_now();
        }
        std::thread::sleep(std::time::Duration::from_micros(step * 1_500));
        process.kill().ok();
        process.wait().unwrap();
        interrupted += u32::from(!dir.path().join("outcome").exists());
        assert_recovers(&path, &before, &format!("killed at step {step}"));
    }
    assert!(interrupted > 0, "every child finished before it was killed");
}

/// A limit on the size of any written file makes every write past it fail, as a full disk does:
/// first the copy, and with a smaller limit the upgrade itself.
#[cfg(unix)]
#[test]
fn writes_that_fail_during_the_upgrade_lose_nothing() {
    let exe = std::env::current_exe().unwrap();
    let mut outcomes = Vec::new();
    for blocks in [0, 1, 8, 32, 64, 128, 256, 1_024, 4_096] {
        for without_copy in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let path = old_archive(dir.path());
            let before = contents(&path);
            let bytes = std::fs::read(&path).unwrap();
            let mut process = child(Path::new("sh"), &path);
            if without_copy {
                process.env(CHILD_WITHOUT_COPY, "1");
            }
            let status = process
                // An ignored signal stays ignored in the program `exec` starts, so writes past the
                // limit answer with an error instead of ending the process.
                .args([
                    "-c",
                    "trap '' XFSZ; ulimit -f \"$1\"; shift; exec \"$@\"",
                    "sh",
                ])
                .arg(blocks.to_string())
                .arg(&exe)
                .args(CHILD_ARGS)
                .status()
                .unwrap();
            let what = format!("limit {blocks}, without a copy: {without_copy}");
            assert!(status.success(), "{what}: {status}");
            let copied = !copies(dir.path()).is_empty();
            let upgraded = schema(&path) == SCHEMA_VERSION;
            outcomes.push((copied, without_copy, upgraded));
            if !copied && !without_copy {
                assert!(!upgraded, "{what}: nobody agreed to that");
                assert!(std::fs::read(&path).unwrap() == bytes, "{what}: written to");
            }
            let leftover = std::fs::read_dir(dir.path())
                .unwrap()
                .any(|entry| entry.unwrap().path().extension() == Some("partial".as_ref()));
            assert!(!leftover, "{what}: a failed copy is removed");
            assert_recovers(&path, &before, &what);
        }
    }
    for expected in [
        (false, false, false),
        (false, true, false),
        (false, true, true),
        (true, false, true),
    ] {
        assert!(outcomes.contains(&expected), "{expected:?}: {outcomes:?}");
    }
}

#[cfg(unix)]
#[test]
fn an_archive_in_a_read_only_folder_loses_nothing() {
    use std::os::unix::fs::PermissionsExt;

    use openply_app::archive_backup::CopyFailureReason;

    let elsewhere = tempfile::tempdir().unwrap();
    let before = contents(&old_archive(elsewhere.path()));
    for crashed in [false, true] {
        let dir = tempfile::tempdir().unwrap();
        let path = old_archive(dir.path());
        if crashed {
            // 0.2.0 was killed, so its write-ahead log and shared memory are still there.
            for side in ["openply.sqlite-wal", "openply.sqlite-shm"] {
                std::fs::write(dir.path().join(side), "").unwrap();
            }
        }
        let mode = |mode| {
            std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(mode)).unwrap();
        };
        mode(0o555);
        if std::fs::write(dir.path().join("probe"), "").is_ok() {
            mode(0o755);
            eprintln!("skipped: this user (root?) can write to a read-only folder");
            return;
        }
        let gate = StartGate::prepare(&path, NOW);
        let failure = gate.failure().expect("the user is asked");
        let opened = gate
            .choose(StartChoice::WithoutCopy, NOW, |path| {
                Archive::open(path).map(drop)
            })
            .is_ok();
        mode(0o755);
        assert_eq!(failure.reason, CopyFailureReason::NotWritable);
        // SQLite can write to the archive only when both files exist already.
        assert_eq!(opened, crashed);
        let expected = if crashed { SCHEMA_VERSION } else { OLD_SCHEMA };
        assert_eq!(schema(&path), expected);
        assert_recovers(&path, &before, "read-only folder");
    }
}

#[test]
fn an_upgraded_0_2_0_archive_indexes_and_finds_positions_without_altering_the_archive() {
    let dir = tempfile::tempdir().unwrap();
    let path = old_archive(dir.path());
    drop(Archive::open(&path).unwrap());
    let before = contents_started(&path);

    let (backend, _practice) = start(&path);
    let found = backend
        .review_find_position(openply_core::START_FEN, None, Some(100))
        .unwrap();
    assert!(found.index_complete);
    assert!(found.total_games > 0);
    assert_eq!(found.indexed_games, found.total_games);
    assert!(found.total_matches > 0);
    // The 0.2.0 fixture also has a practice game started from a custom screenshot position.
    let custom = backend
        .review_find_position("4k3/8/8/3q4/8/8/3R4/4K3 w - - 0 1", None, Some(100))
        .unwrap();
    assert!(custom.total_matches >= 1);

    let sidecar = openply_core::position_index::sidecar_path(&path);
    assert!(sidecar.is_file(), "sidecar position index should exist");
    drop((backend, _practice));

    assert_eq!(changed(&before, &contents_started(&path)), [] as [&str; 0]);
    assert_healthy(&path);
}

#[test]
#[ignore = "started by tools/release/upgrade/full-disk.sh"]
fn the_interrupted_archive_recovers() {
    let path = PathBuf::from(std::env::var_os("OPENPLY_TEST_UPGRADED").unwrap());
    let original = PathBuf::from(std::env::var_os("OPENPLY_TEST_ORIGINAL").unwrap());
    println!(
        "copy kept: {}, schema {}",
        !copies(path.parent().unwrap()).is_empty(),
        schema(&path)
    );
    assert_recovers(&path, &contents(&original), "full disk");
    println!("every row is there, and the next start finishes the upgrade");
}

#[test]
#[ignore = "needs OPENPLY_UPGRADE_ARCHIVE; see tools/release/upgrade/README.md"]
fn an_archive_of_any_size() {
    let source = std::env::var_os("OPENPLY_UPGRADE_ARCHIVE").expect("OPENPLY_UPGRADE_ARCHIVE");
    let source = PathBuf::from(source);
    // Work on a copy: the archive given is never written to.
    let dir = tempfile::tempdir_in(source.parent().unwrap()).unwrap();
    let path = dir.path().join("openply.sqlite");
    backup::copy_database(&source, &path).unwrap();
    let rows: usize = contents(&path).values().map(|(_, rows)| rows.len()).sum();
    let bytes = std::fs::metadata(&path).unwrap().len();
    println!("{} MB, {rows} rows", bytes / 1_000_000);
    for (step, seconds) in upgrade_and_compare(&path) {
        println!("{step}: {seconds:.2} s");
    }
}
