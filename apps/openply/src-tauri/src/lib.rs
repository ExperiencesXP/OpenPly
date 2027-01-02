//! OpenPly desktop shell: the archive, the analysis queue, the command surface and `openply://`
//! deep links around the review UI.
//!
//! Layout:
//! * [`commands`]: the whole command surface as plain, testable methods on [`commands::Backend`].
//! * [`ipc`]: the `#[tauri::command]` wrappers over it.
//! * [`queue`]: the single analysis worker (progressive passes, grading, `analysis-progress`).
//! * [`engine`]: discovery state and the one engine process.
//! * [`bundle`]: what `get_bundle` returns, in the UI's `ReviewBundle` shape.
//! * [`settings`], [`sealed_live`], [`deeplink`]: settings store, the sealed-live opt-in and the
//!   link parser.
//! * [`cloud`]: the opt-in Lichess cloud-eval seed for the queue.
//! * [`archive_backup`]: Settings → Backup, and the restore a start applies before opening the
//!   archive.
//! * [`diagnostics`]: the log files, and what Settings → Diagnostics shows and copies.
//! * [`start`]: asks before an upgrade when the archive could not be copied first.
//!
//! The app is single-instance: a second launch (including an `openply://` click) focuses the running
//! window and the link is delivered to the webview as a `deep-link` event.

pub mod archive_backup;
pub mod bundle;
pub mod cloud;
pub mod coach_ai;
pub mod commands;
pub mod continuous;
pub mod deeplink;
pub mod diagnostics;
pub mod engine;
pub mod engine_install;
pub mod engine_path;
pub mod error;
pub mod insights;
pub mod ipc;
pub mod library_export;
mod library_organization;
pub mod link_queue;
pub mod local_cache;
pub mod maia_models;
pub mod opening_translation;
pub mod openings;
mod pgn_stream;
pub mod position_indexer;
pub mod practice;
pub mod puzzles;
pub mod queue;
pub mod review_tools;
pub mod sealed_live;
pub mod secrets;
pub mod settings;
pub mod start;
#[cfg(test)]
mod testing;
pub mod updater;
pub mod voice_models;
mod watched_pgn;
pub mod wikibooks;

#[cfg(test)]
mod local_only_tests;

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_deep_link::DeepLinkExt;

use crate::commands::Backend;
use crate::deeplink::DeepLink;
use crate::queue::{AnalysisPartial, AnalysisProgress, EventSink, QueueSnapshot};

/// Event name for analysis progress (`{gameId, pass, total, depth, status}`).
pub const EVENT_ANALYSIS_PROGRESS: &str = "analysis-progress";
/// Event name for throttled Pass-0 partial analysis hydration (`{game_id, evaluated, total}`).
pub const EVENT_ANALYSIS_PARTIAL: &str = "analysis-partial";
/// Event name for queue changes (`QueueSnapshot`: paused, active, queued, ms per position).
pub const EVENT_ANALYSIS_QUEUE: &str = "analysis-queue";
/// Event name for continuous open-game deepening status updates.
pub const EVENT_CONTINUOUS_ANALYSIS: &str = "continuous-analysis";
/// Event name for account-sync counts (`{platform, username, fetched, inserted}`).
pub const EVENT_SYNC_PROGRESS: &str = "sync-progress";
/// Event name for a validated `openply://` route.
pub const EVENT_DEEP_LINK: &str = "deep-link";
/// Event name for in-app updater status changes.
pub const EVENT_UPDATER_STATUS: &str = "updater-status";
/// Scheme the app registers.
pub const SCHEME: &str = "openply";

/// Wall clock in Unix milliseconds, the unit every stored analysis uses.
pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| i64::try_from(elapsed.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}

/// Forwards progress events to the webview.
struct WebviewEvents {
    app: AppHandle,
}

impl EventSink for WebviewEvents {
    fn analysis_progress(&self, progress: &AnalysisProgress) {
        if let Err(error) = self.app.emit(EVENT_ANALYSIS_PROGRESS, progress) {
            tracing::warn!(%error, "could not emit analysis progress");
        }
    }

    fn analysis_partial(&self, partial: &AnalysisPartial) {
        if let Err(error) = self.app.emit(EVENT_ANALYSIS_PARTIAL, partial) {
            tracing::warn!(%error, "could not emit analysis partial");
        }
    }

    fn queue_changed(&self, snapshot: &QueueSnapshot) {
        if let Err(error) = self.app.emit(EVENT_ANALYSIS_QUEUE, snapshot) {
            tracing::warn!(%error, "could not emit the queue snapshot");
        }
    }

    fn sync_progress(&self, progress: &crate::commands::SyncProgress) {
        if let Err(error) = self.app.emit(EVENT_SYNC_PROGRESS, progress) {
            tracing::warn!(%error, "could not emit sync progress");
        }
    }

    fn continuous_status(&self, status: &crate::continuous::ContinuousStatus) {
        if let Err(error) = self.app.emit(EVENT_CONTINUOUS_ANALYSIS, status) {
            tracing::warn!(%error, "could not emit continuous analysis status");
        }
    }
}

impl updater::UpdaterSink for WebviewEvents {
    fn status_changed(&self, status: &updater::UpdaterStatus) {
        if let Err(error) = self.app.emit(EVENT_UPDATER_STATUS, status) {
            tracing::warn!(%error, "could not emit updater status");
        }
    }
}

fn focus_main(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

/// Validate and deliver one link. Invalid links are logged and dropped, never acted on. Until the
/// UI has subscribed, valid links wait in the [`deeplink::DeepLinkInbox`].
fn dispatch_link(app: &AppHandle, raw: &str) {
    match deeplink::parse(raw) {
        Ok(link) => {
            tracing::info!(route = link.route.name(), "deep link");
            let inbox = app.state::<Arc<deeplink::DeepLinkInbox>>();
            if let Some(link) = inbox.accept(link) {
                emit_link(app, &link);
            }
            focus_main(app);
        }
        Err(error) => tracing::warn!(%error, "ignored an invalid deep link"),
    }
}

fn emit_link(app: &AppHandle, link: &DeepLink) {
    if let Err(error) = app.emit(EVENT_DEEP_LINK, link) {
        tracing::warn!(%error, "could not emit the deep link");
    }
}

/// Open the archive and start everything that works on it. [`start::StartGate`] decides when.
fn open_app(
    app: &AppHandle,
    archive_path: &std::path::Path,
) -> Result<(), Box<dyn std::error::Error>> {
    // ---- archive, settings, queue ------------------------------------------------
    let (threads, hash_mb) = commands::engine_budget();
    let engine_state = Arc::new(engine::EngineState::new());
    let runner = engine::EngineRunner::new(engine_state.clone(), threads, hash_mb);
    let position_analyser = runner.position_analyser();
    let events = Arc::new(WebviewEvents { app: app.clone() });
    let backend = Arc::new(
        Backend::open(
            archive_path,
            engine_state.clone(),
            Box::new(runner),
            threads,
            hash_mb,
            events,
        )?
        .with_position_analyser(position_analyser),
    );
    // Everything that can fail comes first, so a failed start leaves nothing half open.
    let practice = Arc::new(crate::practice::PracticeBackend::open(archive_path)?);
    tracing::info!(
        archive = %archive_path.display(),
        threads,
        hash_mb,
        "OpenPly shell starting"
    );
    // Before the worker starts: jobs restored from the last session wait for an engine.
    let scan = engine_state.begin_discovery();
    if let Some(worker) = backend.worker() {
        tauri::async_runtime::spawn(worker);
    }
    app.manage(backend.clone());
    let watcher = Arc::new(watched_pgn::WatchedPgn::new(backend.clone()));
    app.manage(watcher.clone());
    let watch_handle = app.clone();
    tauri::async_runtime::spawn(watcher.run(move |update| {
        if let Err(error) = watch_handle.emit(watched_pgn::EVENT, update) {
            tracing::warn!(%error, "could not emit watched PGN update");
        }
    }));
    app.manage(Arc::new(voice_models::VoiceModels::new(
        voice_models::VoiceModels::default_root(archive_path),
    )));
    app.manage(Arc::new(maia_models::MaiaModels::new(
        maia_models::MaiaModels::default_root(archive_path),
    )));
    app.manage(Arc::new(updater::AppUpdater::new(
        updater::AppUpdater::default_root(archive_path),
        Arc::new(WebviewEvents { app: app.clone() }),
    )));
    let legacy = practice.clone();
    app.manage(practice);
    tauri::async_runtime::spawn_blocking(move || {
        if let Err(error) = legacy.backfill_origins_once() {
            tracing::warn!(%error, "could not match old practice games to their source games");
        }
    });

    // ---- engine discovery (once, in the background) -------------------------------
    let discovery = backend.clone();
    let (done, ready) = tokio::sync::watch::channel(false);
    app.manage(ready);
    tauri::async_runtime::spawn(async move {
        // Dropped on every way out of this task.
        let _scan = scan;
        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|parent| parent.to_path_buf()));
        let data_dir = discovery.data_dir();
        let explicit = discovery
            .get_settings()
            .engine_path
            .map(std::path::PathBuf::from);
        let discovered = openply_engine::discover::discover_detailed(
            explicit.as_deref(),
            exe_dir.as_deref(),
            |path| {
                engine_path::check_path(path, &data_dir)
                    .inspect_err(|error| tracing::warn!(%error, "ignored engine path"))
                    .is_ok()
            },
        )
        .await;
        let summary: Vec<String> = discovered
            .iter()
            .map(|entry| {
                format!(
                    "{} ({})",
                    entry.candidate.name,
                    entry.candidate.path.display()
                )
            })
            .collect();
        // A setup action may have completed while discovery was probing candidates.
        if discovery
            .get_settings()
            .engine_path
            .map(std::path::PathBuf::from)
            != explicit
        {
            return;
        }
        match discovery.adopt_discovered_engines(discovered) {
            Some(path) => tracing::info!(
                found = summary.len(),
                engine = %path.display(),
                candidates = ?summary,
                "engine discovered"
            ),
            None => tracing::warn!(
                "no engine discovered; analysis stays unavailable until one is installed"
            ),
        }
        let _ = done.send(true);
    });
    Ok(())
}

/// Start the shell. Blocks until the last window closes.
pub fn run() {
    diagnostics::init_logging();
    report_startup_panics();

    let built = tauri::Builder::default()
        // Registered first: the single-instance plugin must see a second launch before anything
        // else does, and it forwards the new arguments to the deep-link plugin itself.
        .plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
            tracing::info!("second instance asked for the window");
            focus_main(app);
        }))
        .plugin(tauri_plugin_deep_link::init())
        // Neural voice files for read-aloud, read by the webview's speech worker.
        .register_asynchronous_uri_scheme_protocol(
            voice_models::VOICE_SCHEME,
            |ctx, request, responder| {
                let app = ctx.app_handle().clone();
                let path = request.uri().path().to_string();
                // Model files run to hundreds of megabytes: read them off the event loop.
                std::thread::spawn(move || {
                    let voices = app.state::<Arc<voice_models::VoiceModels>>();
                    responder.respond(voice_models::serve(&voices, &path));
                });
            },
        )
        // Optional Maia-2 ONNX weights for human-like practice play, read by the Maia worker.
        .register_asynchronous_uri_scheme_protocol(
            maia_models::MAIA_SCHEME,
            |ctx, request, responder| {
                let app = ctx.app_handle().clone();
                let path = request.uri().path().to_string();
                std::thread::spawn(move || {
                    let maia = app.state::<Arc<maia_models::MaiaModels>>();
                    responder.respond(maia_models::serve(&maia, &path));
                });
            },
        )
        .setup(|app| {
            let handle = app.handle().clone();
            app.manage(Arc::new(deeplink::DeepLinkInbox::default()));

            // ---- archive, settings, queue, engine ------------------------------------------
            let gate = Arc::new(start::StartGate::prepare(
                &commands::archive_path(),
                now_ms(),
            ));
            app.manage(gate.clone());
            // Otherwise the window asks what to do first.
            if gate.failure().is_none() {
                gate.open(|archive_path| open_app(&handle, archive_path))?;
            }

            // ---- deep links ---------------------------------------------------------------
            let links = handle.clone();
            app.deep_link().on_open_url(move |event| {
                for url in event.urls() {
                    dispatch_link(&links, url.as_str());
                }
            });
            // A link that started this process is reported here rather than through the event.
            // It waits in the inbox until the webview has subscribed and asks for it.
            if let Ok(Some(urls)) = app.deep_link().get_current() {
                for url in urls {
                    dispatch_link(&handle, url.as_str());
                }
            }
            // On Windows and Linux the scheme registration is a registry/desktop entry for a built
            // binary, so development registers the configured schemes for the running executable.
            #[cfg(all(debug_assertions, any(windows, target_os = "linux")))]
            if let Err(error) = app.deep_link().register_all() {
                tracing::warn!(%error, "could not register the openply:// scheme for development");
            }

            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            start::start_status,
            start::start_choose,
            start::quit_app,
            ipc::list_games,
            ipc::count_games,
            library_organization::list_library_tags,
            library_organization::edit_library_tag,
            library_organization::set_library_favourites,
            library_organization::delete_library_games,
            library_organization::list_library_collections,
            library_organization::save_library_collection,
            ipc::get_game,
            ipc::get_analysis,
            ipc::set_favourite,
            ipc::set_game_owner_override,
            ipc::list_review_bookmarks,
            ipc::save_review_bookmarks,
            ipc::list_decision_journal,
            ipc::save_decision_entry,
            ipc::delete_decision_entry,
            ipc::record_training_result,
            ipc::import_training_baseline,
            ipc::training_totals,
            ipc::list_analysis_studies,
            ipc::save_analysis_study,
            ipc::delete_analysis_study,
            ipc::get_review_progress,
            ipc::list_review_progress,
            ipc::save_review_progress,
            ipc::reset_review_progress,
            ipc::grade_branch_move,
            ipc::get_review_seed,
            ipc::get_bundle,
            ipc::get_grading_status,
            ipc::regrade_stale_games,
            ipc::dismiss_grading_notice,
            ipc::get_settings,
            ipc::set_settings,
            ipc::get_sealed_live_warning,
            ipc::get_editable_pgn,
            ipc::save_game_pgn,
            ipc::import_pgn,
            ipc::import_pgn_url,
            ipc::sync_account,
            ipc::watched_pgn_status,
            ipc::set_watched_pgn_folder,
            ipc::list_accounts,
            ipc::set_account_auto_sync,
            ipc::add_account,
            ipc::set_account_owner,
            ipc::account_game_counts,
            ipc::remove_account,
            ipc::request_analysis,
            ipc::prioritise_analysis,
            ipc::cancel_analysis,
            ipc::request_analysis_batch,
            ipc::cancel_all_analysis,
            ipc::pause_analysis,
            ipc::resume_analysis,
            ipc::analysis_queue,
            ipc::set_review_game,
            ipc::continuous_status,
            ipc::analyse_position,
            ipc::position_talk,
            ipc::analyse_position_exact,
            ipc::analyse_infinite,
            ipc::stop_infinite,
            ipc::validate_position,
            ipc::review_cloud_eval,
            ipc::mark_local_only_positions,
            ipc::game_is_local_only,
            ipc::position_is_local_only,
            ipc::cloud_eval_fen,
            ipc::review_threat,
            ipc::explain_candidate_move,
            ipc::coach_ai_chat,
            ipc::coach_ai_list_models,
            ipc::coach_ai_test_connection,
            ipc::review_tablebase,
            ipc::review_find_position,
            ipc::export_annotated_pgn,
            ipc::pick_pgn_export_path,
            ipc::export_library_pgn,
            ipc::cancel_library_pgn_export,
            ipc::engine_status,
            ipc::stockfish_releases,
            ipc::install_stockfish,
            ipc::pick_engine_file,
            ipc::pick_compare_engine_file,
            ipc::pick_watched_pgn_folder,
            ipc::pick_update_build_folder,
            ipc::pick_syzygy_folder,
            ipc::backup_archive,
            ipc::stage_archive_restore,
            ipc::cancel_archive_restore,
            ipc::archive_backup_status,
            ipc::set_archive_restore_preferences,
            ipc::take_restored_web_preferences,
            ipc::dismiss_restore_result,
            ipc::dismiss_upgrade_notice,
            ipc::delete_upgrade_copy,
            ipc::restart_app,
            diagnostics::diagnostics_text,
            diagnostics::open_log_folder,
            ipc::compare_engines,
            ipc::install_link_host,
            ipc::uninstall_link_host,
            ipc::link_host_status,
            ipc::check_link_host,
            ipc::get_insights,
            ipc::lookup_openings,
            ipc::wikibooks_opening_description,
            wikibooks::open_external_link,
            ipc::cached_opening_translation,
            ipc::translate_opening,
            ipc::cancel_opening_translation,
            ipc::archive_opening_explorer,
            ipc::opening_explorer,
            ipc::practice_lessons,
            ipc::practice_overview,
            ipc::practice_tablebase,
            ipc::practice_judge,
            ipc::practice_best_defence,
            ipc::practice_tablebase_enabled,
            ipc::practice_set_tablebase,
            ipc::practice_record_lesson,
            ipc::practice_mine_repertoire,
            ipc::practice_import_repertoire,
            ipc::practice_repertoires,
            ipc::practice_rename_repertoire,
            ipc::practice_delete_repertoire,
            ipc::practice_add_repertoire_reply,
            ipc::practice_opening_stats,
            ipc::practice_review_move,
            ipc::practice_due_reviews,
            ipc::practice_choose_move,
            ipc::practice_engine_strength,
            ipc::practice_from_game,
            ipc::practice_finish,
            ipc::practice_predict_human_moves,
            ipc::practice_coach_move,
            ipc::practice_conversion_challenges,
            ipc::puzzle_counts,
            ipc::list_puzzles,
            ipc::woodpecker_sets,
            ipc::create_woodpecker,
            ipc::save_woodpecker,
            ipc::rename_woodpecker,
            ipc::delete_woodpecker,
            ipc::blunder_shield,
            ipc::daily_puzzle,
            ipc::generate_puzzles,
            ipc::add_training_puzzle,
            ipc::cause_training_puzzles,
            ipc::record_puzzle_attempt,
            ipc::puzzle_stats,
            ipc::puzzle_history,
            ipc::puzzle_theme_rates,
            ipc::remove_puzzle_database,
            ipc::lichess_puzzle_info,
            ipc::download_puzzle_database,
            ipc::puzzle_download_status,
            ipc::cancel_puzzle_download,
            ipc::voice_models_status,
            ipc::download_voice_model,
            ipc::cancel_voice_download,
            ipc::delete_voice_model,
            ipc::maia_models_status,
            ipc::download_maia_model,
            ipc::cancel_maia_download,
            ipc::delete_maia_model,
            ipc::updater_status,
            ipc::updater_check_prerequisites,
            ipc::updater_list_branches,
            ipc::updater_check,
            ipc::updater_start,
            ipc::updater_cancel,
            ipc::updater_install_and_restart,
            ipc::take_pending_deep_links,
        ])
        .build(tauri::generate_context!());
    let app = match built {
        Ok(app) => app,
        Err(error) => {
            tracing::error!(%error, "OpenPly could not start");
            report_startup_failure(&error.to_string(), &commands::archive_path());
            std::process::exit(1);
        }
    };
    app.run(|app, event| match event {
        tauri::RunEvent::Ready => STARTED.store(true, std::sync::atomic::Ordering::Relaxed),
        // Leaving instead of upgrading writes nothing to the archive.
        tauri::RunEvent::Exit => {
            let gate = app.try_state::<Arc<start::StartGate>>();
            if gate.is_some_and(|gate| gate.opened()) {
                if let Some(backend) = app.try_state::<Arc<Backend>>() {
                    let stopped = tauri::async_runtime::block_on(async {
                        tokio::time::timeout(SHUTDOWN_LIMIT, backend.shutdown()).await
                    });
                    if stopped.is_err() {
                        tracing::warn!("the analysis did not stop in time; closing anyway");
                    }
                }
                // Last, when nothing of ours writes to the archive any more.
                archive_backup::finish_archive(&commands::archive_path());
            }
        }
        _ => {}
    });

    tracing::info!("OpenPly shut down");
}

/// How long closing the app may wait for a running analysis and the engines to stop.
const SHUTDOWN_LIMIT: std::time::Duration = std::time::Duration::from_secs(3);

/// Set once the window is up and the setup hook has succeeded.
static STARTED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Tauri runs the setup hook inside the event loop and panics when it fails (as it does when the
/// window can't be created), so a failed start arrives as a panic on the main thread. Show it.
fn report_startup_panics() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        default_hook(info);
        if STARTED.load(std::sync::atomic::Ordering::Relaxed)
            || std::thread::current().name() != Some("main")
        {
            return;
        }
        let payload = info.payload();
        let message = payload
            .downcast_ref::<String>()
            .map(String::as_str)
            .or_else(|| payload.downcast_ref::<&str>().copied())
            .unwrap_or("an unexpected error");
        report_startup_failure(message, &commands::archive_path());
        // Unwinding out of the event loop would abort on macOS; the user has been told.
        std::process::exit(1);
    }));
}

/// Release builds on Windows have no console, so without a dialog a failed start (an archive that
/// can't be opened, a missing WebView2) would show nothing at all.
fn report_startup_failure(error: &str, archive: &std::path::Path) {
    rfd::MessageDialog::new()
        .set_level(rfd::MessageLevel::Error)
        .set_title("OpenPly could not start")
        .set_description(startup_failure_message(error, archive))
        .set_buttons(rfd::MessageButtons::Ok)
        .show();
}

fn startup_failure_message(error: &str, archive: &std::path::Path) -> String {
    let error = error.strip_prefix("Failed to setup app: ").unwrap_or(error);
    let error = error
        .strip_prefix("error encountered during setup hook: ")
        .unwrap_or(error);
    format!(
        "{error}\n\nYour games are stored in {}.\n\nIf another program has that file open, close it and start OpenPly again. If this keeps happening, report it at https://github.com/ExperiencesXP/OpenPly/issues, include this message and attach the log files from {}.",
        archive.display(),
        archive.with_file_name("logs").display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_startup_failure_message_names_the_error_and_the_archive() {
        let archive = std::path::Path::new("/data/openply.sqlite");
        let message = startup_failure_message(
            "error encountered during setup hook: archive: file is not a database",
            archive,
        );
        assert!(
            message.starts_with("archive: file is not a database\n\n"),
            "{message}"
        );
        assert!(message.contains("/data/openply.sqlite"), "{message}");
        assert!(message.contains(&archive.with_file_name("logs").display().to_string()));
        let message = startup_failure_message(
            "Failed to setup app: error encountered during setup hook: archive: locked",
            archive,
        );
        assert!(message.starts_with("archive: locked\n\n"), "{message}");
        let message = startup_failure_message("WebView2 is not installed", archive);
        assert!(
            message.starts_with("WebView2 is not installed\n\n"),
            "{message}"
        );
    }

    #[test]
    fn now_is_in_unix_milliseconds() {
        let now = now_ms();
        // Later than 2024-01-01 and before 2100: a millisecond clock, not seconds.
        assert!(now > 1_704_067_200_000, "{now}");
        assert!(now < 4_102_444_800_000, "{now}");
    }

    #[test]
    fn voice_wasm_is_reachable_under_the_app_csp() {
        // The speech worker fetches its ONNX Runtime WebAssembly from the app's own asset origin.
        // Without 'self' in connect-src, WebView2 blocks that fetch and `InferenceSession.create`
        // never resolves: every neural voice stays at "Loading ... into memory".
        let csp = include_str!("../tauri.conf.json");
        assert!(
            csp.contains("connect-src 'self'"),
            "connect-src must allow the app's own assets (the speech worker's .wasm): {csp}"
        );
    }

    #[test]
    fn the_event_names_are_the_ones_the_ui_subscribes_to() {
        assert_eq!(EVENT_ANALYSIS_PROGRESS, "analysis-progress");
        assert_eq!(EVENT_ANALYSIS_PARTIAL, "analysis-partial");
        assert_eq!(EVENT_ANALYSIS_QUEUE, "analysis-queue");
        assert_eq!(EVENT_CONTINUOUS_ANALYSIS, "continuous-analysis");
        assert_eq!(EVENT_SYNC_PROGRESS, "sync-progress");
        assert_eq!(EVENT_DEEP_LINK, "deep-link");
        assert_eq!(EVENT_UPDATER_STATUS, "updater-status");
        assert_eq!(SCHEME, "openply");
    }
}
