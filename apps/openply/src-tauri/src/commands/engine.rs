//! Engine discovery adoption, managed Stockfish installation, engine status reporting and
//! side-by-side engine comparison commands on [`Backend`].

use std::path::{Path, PathBuf};
use std::time::Duration;

use openply_core::PositionEval;
use openply_engine::discover::Candidate;
use openply_engine::process::{Engine, EngineConfig, SearchLimit};
use serde::Serialize;

use super::{Backend, lock};
use crate::engine::{EngineStatus, max_threads, resolve_threads};
use crate::error::AppError;

/// Engine status plus what the queue is doing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EngineReport {
    #[serde(flatten)]
    pub engine: EngineStatus,
    pub configured_unavailable: bool,
    pub queued: usize,
    pub active: Option<String>,
    #[serde(default)]
    pub continuous_active: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EngineComparisonSide {
    pub path: String,
    pub name: String,
    pub eval: PositionEval,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct EngineComparison {
    pub fen: String,
    pub depth: u16,
    pub a: EngineComparisonSide,
    pub b: EngineComparisonSide,
}

/// Run one short-lived comparison engine. On timeout, dropping the future drops `Engine`, whose
/// `Drop` implementation kills the child. On every completed search, shut the child down explicitly.
async fn run_engine_once(
    path: PathBuf,
    fen: String,
    depth: u16,
    threads: u16,
    hash_mb: u32,
) -> Result<EngineComparisonSide, AppError> {
    let attempt = async {
        let mut engine = Engine::start(EngineConfig {
            path: path.clone(),
            threads,
            hash_mb,
            options: Vec::new(),
        })
        .await
        .map_err(|error| AppError::Engine(format!("{}: {}", path.display(), error)))?;
        let reported_name = engine.identity().name.trim();
        let name = if reported_name.is_empty() {
            path.file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Unknown engine".to_string())
        } else {
            reported_name.to_string()
        };
        let eval = engine.analyse(&fen, SearchLimit::Depth(depth), 3).await;
        Ok::<_, AppError>((engine, name, eval))
    };

    match tokio::time::timeout(Duration::from_secs(60), attempt).await {
        Err(_) => Err(AppError::Engine(format!("{}: timed out", path.display()))),
        Ok(Err(error)) => Err(error),
        Ok(Ok((engine, name, eval))) => {
            let _ = engine.shutdown().await;
            let eval =
                eval.map_err(|error| AppError::Engine(format!("{}: {}", path.display(), error)))?;
            Ok(EngineComparisonSide {
                path: path.to_string_lossy().into_owned(),
                name,
                eval,
            })
        }
    }
}

impl Backend {
    // ---- engine & link host ------------------------------------------------------------------

    /// Persist the first discovery only. A missing configured engine may be back on the
    /// next launch, so the first available alternative is a session-only fallback.
    pub fn adopt_engine(&self, candidates: Vec<Candidate>) -> Option<PathBuf> {
        self.engine.set_candidates(candidates);
        self.finish_adopt_engine()
    }

    /// Like [`adopt_engine`], also retaining the safe UCI capabilities each discovered engine
    /// reported during its startup `uci` probe.
    pub fn adopt_discovered_engines(
        &self,
        discovered: Vec<openply_engine::discover::DiscoveredCandidate>,
    ) -> Option<PathBuf> {
        self.engine.set_discovered(discovered);
        self.finish_adopt_engine()
    }

    fn finish_adopt_engine(&self) -> Option<PathBuf> {
        let save = self.settings.begin_save();
        let mut settings = self.get_settings();
        if let Some(path) = settings.engine_path.as_deref().filter(|s| !s.is_empty()) {
            if self.engine.is_candidate(Path::new(path)) {
                self.engine.choose(Some(PathBuf::from(path)));
            }
        } else if let Some(chosen) = self.engine.chosen() {
            settings.engine_path = Some(chosen.to_string_lossy().into_owned());
            if let Err(error) = self.settings.apply(&save, settings) {
                tracing::warn!(%error, "could not record the discovered engine path");
            }
        }
        self.engine.chosen()
    }

    pub async fn stockfish_releases(
        &self,
        check: bool,
    ) -> Result<Vec<crate::engine_install::Release>, AppError> {
        crate::engine_install::releases(&self.data_dir(), check).await
    }

    /// Install a Stockfish release, or switch to it when it is already installed.
    pub async fn install_stockfish(
        &self,
        version: &str,
        build_id: &str,
        report: impl Fn(crate::engine_install::Progress),
    ) -> Result<EngineReport, AppError> {
        let _guard = self
            .install_gate
            .try_lock()
            .map_err(|_| AppError::Engine("Stockfish installation already in progress".into()))?;
        let candidate =
            crate::engine_install::install(&self.data_dir(), version, build_id, report).await?;
        if let Ok((_, caps)) = crate::engine_path::probe_with_capabilities(&candidate.path).await {
            self.engine.set_capabilities(candidate.path.clone(), caps);
        }
        self.activate_installed(candidate)
    }

    fn activate_installed(&self, candidate: Candidate) -> Result<EngineReport, AppError> {
        {
            let save = self.settings.begin_save();
            let mut settings = self.get_settings();
            settings.engine_path = Some(candidate.path.to_string_lossy().into_owned());
            self.settings.apply(&save, settings)?;
        }
        self.engine.activate(candidate);
        Ok(self.engine_status())
    }

    pub fn engine_status(&self) -> EngineReport {
        let engine = self.engine.status(
            self.engine.reported_threads().unwrap_or(self.threads),
            self.hash_mb,
        );
        let configured_unavailable =
            self.get_settings()
                .engine_path
                .as_deref()
                .is_some_and(|path| {
                    !path.is_empty()
                        && engine.path.as_deref().map(Path::new) != Some(Path::new(path))
                });
        let state = self.queue.state();
        let state = lock(&state);
        EngineReport {
            engine,
            configured_unavailable,
            queued: state.pending(),
            active: state.active().map(str::to_string),
            continuous_active: self.continuous.is_active(),
        }
    }

    /// Analyse one position with two independent engines at the same search budget.
    ///
    /// The second engine is the saved comparison engine (or one the discovery scan found). Any
    /// other path is refused: the webview never names a program to run that settings have not
    /// checked (see [`crate::engine_path`]). Comparisons run one at a time.
    pub async fn compare_engines(
        &self,
        fen: &str,
        depth: u16,
        secondary_path: Option<&str>,
    ) -> Result<EngineComparison, AppError> {
        let depth = depth.clamp(1, 40);
        let primary = self.engine.chosen().ok_or_else(|| {
            AppError::Engine(
                "No primary engine is configured. Choose one in Settings → Engine.".to_string(),
            )
        })?;
        let settings = self.settings.get();
        let stored = settings
            .engine_compare_path
            .as_deref()
            .map(str::trim)
            .filter(|path| !path.is_empty());
        let requested = secondary_path
            .map(str::trim)
            .filter(|path| !path.is_empty())
            .or(stored)
            .ok_or_else(|| {
                AppError::Engine(
                    "No comparison engine is configured. Add one in Settings → Engine.".to_string(),
                )
            })?;
        let secondary = PathBuf::from(requested);
        if !self.engine.is_candidate(&secondary) && stored != Some(requested) {
            return Err(AppError::Engine(
                "Save this comparison engine in Settings → Engine before comparing with it."
                    .to_string(),
            ));
        }
        let _permit = self
            .compare_gate
            .acquire()
            .await
            .map_err(|error| AppError::Engine(error.to_string()))?;
        let _interactive = self.engine.begin_interactive();
        let (primary, secondary) = tokio::try_join!(
            crate::engine_path::checked_launch(primary, self.data_dir()),
            crate::engine_path::checked_launch(secondary, self.data_dir())
        )?;
        let threads = resolve_threads(settings.engine_threads, max_threads());
        let hash_mb = self.hash_mb;
        let (a, b) = tokio::join!(
            run_engine_once(primary, fen.to_string(), depth, threads, hash_mb),
            run_engine_once(secondary, fen.to_string(), depth, threads, hash_mb),
        );
        Ok(EngineComparison {
            fen: fen.to_string(),
            depth,
            a: a?,
            b: b?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{archive_in, backend, backend_at, with_fixture_game};
    use super::*;
    use crate::engine::HASH_MB;
    use openply_core::START_FEN;

    #[tokio::test]
    async fn comparison_requires_a_primary_engine() {
        let (_dir, backend) = backend();
        let error = backend
            .compare_engines(START_FEN, 18, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("primary engine"), "{error}");
    }

    #[tokio::test]
    async fn comparison_refuses_an_engine_path_settings_have_not_saved() {
        let (_dir, backend) = backend();
        backend
            .engine
            .choose(Some(PathBuf::from("C:/fake/engine.exe")));
        let error = backend
            .compare_engines(START_FEN, 18, Some("/bin/sh"))
            .await
            .unwrap_err();
        assert!(
            error.to_string().contains("Save this comparison engine"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn comparison_requires_a_secondary_engine_before_spawning() {
        let (_dir, backend) = backend();
        backend
            .engine
            .choose(Some(PathBuf::from("C:/fake/engine.exe")));
        let error = backend
            .compare_engines(START_FEN, 18, None)
            .await
            .unwrap_err();
        assert!(error.to_string().contains("comparison engine"), "{error}");
    }

    #[test]
    fn engine_comparison_serializes_the_exact_wire_keys() {
        let eval = PositionEval {
            fen: START_FEN.to_string(),
            depth: 18,
            lines: Vec::new(),
            source: None,
            search_ms: None,
        };
        let side = |path: &str, name: &str| EngineComparisonSide {
            path: path.to_string(),
            name: name.to_string(),
            eval: eval.clone(),
        };
        let comparison = EngineComparison {
            fen: START_FEN.to_string(),
            depth: 18,
            a: side("C:/Chess/stockfish.exe", "Stockfish"),
            b: side("C:/Chess/lc0.exe", "Lc0"),
        };
        let json = serde_json::to_value(comparison).unwrap();
        let mut keys = json.as_object().unwrap().keys().collect::<Vec<_>>();
        keys.sort();
        assert_eq!(keys, ["a", "b", "depth", "fen"]);
        let mut side_keys = json["a"].as_object().unwrap().keys().collect::<Vec<_>>();
        side_keys.sort();
        assert_eq!(side_keys, ["eval", "name", "path"]);
    }

    #[test]
    fn the_engine_report_says_what_is_running_and_what_is_queued() {
        let (_dir, backend, game) = with_fixture_game();
        backend.request_analysis(game.id.as_str(), None).unwrap();
        let report = backend.engine_status();
        assert!(!report.engine.running);
        assert_eq!(report.engine.threads, resolve_threads(None, max_threads()));
        assert_eq!(report.engine.hash_mb, HASH_MB);
        assert_eq!(report.queued, 1);
        assert_eq!(report.active, None);
        let json = serde_json::to_value(&report).unwrap();
        assert_eq!(json["queued"], 1);
        assert_eq!(json["hash_mb"], 512);
    }

    fn candidate(path: &str, name: &str) -> Candidate {
        Candidate {
            path: PathBuf::from(path),
            name: name.to_string(),
        }
    }

    #[tokio::test]
    async fn installation_activates_and_persists_only_after_success() {
        let (dir, backend) = backend();
        let original = candidate("/chess/old", "Previous engine");
        backend.adopt_engine(vec![original.clone()]);
        assert!(
            backend
                .install_stockfish("19", "../unknown", |_| panic!("unexpected download"))
                .await
                .is_err()
        );
        assert!(
            backend
                .install_stockfish("../19", "linux-x86-64-universal", |_| panic!(
                    "unexpected download"
                ))
                .await
                .is_err()
        );
        assert_eq!(backend.engine.chosen(), Some(original.path));

        let installed = candidate("/data/managed_engines/stockfish", "Stockfish 18");
        let report = backend.activate_installed(installed.clone()).unwrap();
        assert_eq!(backend.engine.chosen(), Some(installed.path));
        assert_eq!(report.engine.candidates.len(), 2);
        assert_eq!(report.engine.candidates[0].name, "Stockfish 18");
        drop(backend);
        let reopened = backend_at(&archive_in(dir.path()));
        assert_eq!(reopened.get_settings().engine_path, report.engine.path);
    }

    #[test]
    fn discovery_records_the_engine_it_chose_in_the_settings() {
        let (_dir, backend) = backend();
        assert_eq!(backend.get_settings().engine_path, None);
        let chosen = backend.adopt_engine(vec![candidate("C:/sf/stockfish.exe", "Stockfish 19")]);
        assert_eq!(chosen, Some(PathBuf::from("C:/sf/stockfish.exe")));
        assert_eq!(
            backend.get_settings().engine_path.as_deref(),
            Some("C:/sf/stockfish.exe"),
            "the settings must report what will run"
        );
        assert_eq!(
            backend.engine_status().engine.path.as_deref(),
            Some("C:/sf/stockfish.exe")
        );
    }

    #[test]
    fn a_configured_engine_wins_over_the_first_candidate() {
        let (_dir, backend) = backend();
        let mut settings = backend.get_settings();
        settings.engine_path = Some("C:/other/stockfish.exe".to_string());
        backend.set_settings(settings, None).unwrap();

        let chosen = backend.adopt_engine(vec![
            candidate("C:/sf/stockfish.exe", "Stockfish 19"),
            candidate("C:/other/stockfish.exe", "Stockfish 18"),
        ]);
        assert_eq!(chosen, Some(PathBuf::from("C:/other/stockfish.exe")));
        assert_eq!(
            backend.get_settings().engine_path.as_deref(),
            Some("C:/other/stockfish.exe")
        );
    }

    #[test]
    fn a_missing_configured_engine_returns_after_restart_with_or_without_a_fallback() {
        for fallback in [true, false] {
            let (dir, backend) = backend();
            let saved = candidate("C:/drive/stockfish.exe", "Stockfish 18");
            let other = candidate("C:/sf/stockfish.exe", "Stockfish 19");
            backend.adopt_engine(vec![saved.clone()]);
            let path = backend.adopt_engine(if fallback {
                vec![other.clone()]
            } else {
                vec![]
            });
            assert_eq!(path, fallback.then(|| other.path.clone()));
            assert!(backend.engine_status().configured_unavailable);
            assert_eq!(
                backend.get_settings().engine_path.as_deref(),
                saved.path.to_str()
            );
            drop(backend);

            let reopened = backend_at(&archive_in(dir.path()));
            assert_eq!(
                reopened.adopt_engine(vec![other, saved.clone()]),
                Some(saved.path)
            );
            assert!(!reopened.engine_status().configured_unavailable);
        }
    }
}
