//! The evaluations behind a review: finds the local Stockfish and searches every position of a
//! game with it, as the app's analysis queue does for a game analysed in one go.

use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::Arc;

use openply_analysis::recheck::recheck_indices_where;
use openply_analysis::{grade_context, grade_game};
use openply_core::{Game, GameEvals, PositionEval};
use openply_engine::analyze::{
    GameEngine, Pass, Progress, SearchFuture, analyse_game_parallel,
    recheck_positions_parallel_limit,
};
use openply_engine::budget::{HASH_MB, max_threads, pool_layout, profile_for, resolve_threads};
use openply_engine::discover::discover_filtered;
use openply_engine::process::{Engine, EngineConfig, SearchLimit};
use openply_engine::timed::{
    boundary_recheck_limit, merge_eval_preserving_depth, satisfies_limit_eval,
};
use openply_engine::trust::check_path;
use openply_engine::{EngineError, Result as EngineResult};
use tokio::sync::{Mutex, mpsc, watch};

use crate::app::Preferences;

/// Tells the client how many of how many positions are done.
pub type Report = Arc<dyn Fn(usize, usize) + Send + Sync>;

pub type EvaluateFuture<'a> = Pin<Box<dyn Future<Output = Result<GameEvals, String>> + Send + 'a>>;

/// One game to evaluate.
pub struct Request<'a> {
    pub game: &'a Game,
    pub pass: Pass,
    pub preferences: &'a Preferences,
    pub data_dir: &'a Path,
    pub report: Report,
    /// Turns true when the client cancels.
    pub cancel: watch::Receiver<bool>,
}

/// Where evaluations come from: Stockfish, or fixed ones in tests. The error is a sentence for the
/// agent and names no path.
pub trait Evaluator: Send + Sync {
    fn evaluate<'a>(&'a self, request: Request<'a>) -> EvaluateFuture<'a>;
}

const NO_ENGINE: &str = "no Stockfish was found, so the game cannot be analysed. Next steps for \
    the user: install Stockfish in OpenPly (Settings, Engine), or from stockfishchess.org, or start \
    openply-mcp with --engine and the full path to the Stockfish program";

/// The local Stockfish: the one named at the start, else the one OpenPly uses or would find.
pub struct Stockfish {
    explicit: Option<PathBuf>,
    threads: Option<u16>,
    /// Found once; looking for it starts every candidate.
    found: Mutex<Option<PathBuf>>,
}

impl Stockfish {
    pub fn new(explicit: Option<PathBuf>, threads: Option<u16>) -> Stockfish {
        Stockfish {
            explicit,
            threads,
            found: Mutex::new(None),
        }
    }

    async fn locate(&self, preferences: &Preferences, data_dir: &Path) -> Result<PathBuf, String> {
        if let Some(path) = &self.explicit {
            return if checked(path, data_dir).await {
                Ok(path.clone())
            } else {
                Err(
                    "the engine given to openply-mcp at its start cannot be used; its log says why"
                        .to_string(),
                )
            };
        }
        let mut found = self.found.lock().await;
        // Checked again before every start, as in the app.
        if let Some(path) = found.as_ref()
            && checked(path, data_dir).await
        {
            return Ok(path.clone());
        }
        let exe = std::env::current_exe().ok();
        let candidates = discover_filtered(
            preferences.engine_path.as_deref(),
            exe.as_deref().and_then(Path::parent),
            |path| allowed(path, data_dir),
        )
        .await;
        *found = candidates.into_iter().next().map(|first| first.path);
        found.clone().ok_or_else(|| NO_ENGINE.to_string())
    }

    async fn run(&self, request: Request<'_>) -> Result<GameEvals, String> {
        let Request {
            game,
            pass,
            preferences,
            data_dir,
            report,
            mut cancel,
        } = request;
        let path = tokio::select! {
            path = self.locate(preferences, data_dir) => path?,
            _ = cancel.wait_for(|cancelled| *cancelled) => return Err(failed(&EngineError::Cancelled)),
        };
        let threads = resolve_threads(self.threads.or(preferences.threads), max_threads());
        // Engines that were already started are killed when the unfinished start is dropped.
        let workers = tokio::select! {
            workers = Workers::start(&path, threads) => workers.map_err(|e| failed(&e))?,
            _ = cancel.wait_for(|cancelled| *cancelled) => return Err(failed(&EngineError::Cancelled)),
        };
        let evals = search(&workers, game, pass, preferences, report, cancel).await;
        workers.shutdown().await;
        evals.map_err(|error| failed(&error))
    }
}

impl Evaluator for Stockfish {
    fn evaluate<'a>(&'a self, request: Request<'a>) -> EvaluateFuture<'a> {
        Box::pin(self.run(request))
    }
}

fn allowed(path: &Path, data_dir: &Path) -> bool {
    check_path(path, data_dir)
        .inspect_err(|error| tracing::warn!(%error, "ignored engine path"))
        .is_ok()
}

/// [`allowed`] off the async threads: it reads all of a Stockfish that OpenPly installed.
async fn checked(path: &Path, data_dir: &Path) -> bool {
    let (path, data_dir) = (path.to_path_buf(), data_dir.to_path_buf());
    tokio::task::spawn_blocking(move || allowed(&path, &data_dir))
        .await
        .unwrap_or(false)
}

/// Details go to the log only: an engine error can name a path.
fn failed(error: &EngineError) -> String {
    if matches!(error, EngineError::Cancelled) {
        return "the analysis was cancelled".to_string();
    }
    tracing::warn!(%error, "the analysis failed");
    "Stockfish could not finish the analysis; see the log of openply-mcp, then try again or start \
     it with --engine and another Stockfish"
        .to_string()
}

/// One pass over the game, then one deeper look at the positions behind borderline grades.
async fn search(
    workers: &Workers,
    game: &Game,
    pass: Pass,
    preferences: &Preferences,
    report: Report,
    cancel: watch::Receiver<bool>,
) -> EngineResult<GameEvals> {
    let positions = game.moves.len() + 1;
    let (sender, mut progress) = mpsc::unbounded_channel();
    let passes = [pass.clone()];
    let analysis = analyse_game_parallel(
        workers.handles(),
        &workers.profile,
        game,
        &passes,
        &[],
        sender,
        cancel.clone(),
    );
    tokio::pin!(analysis);
    let mut done = 0;
    let mut evals = loop {
        tokio::select! {
            Some(message) = progress.recv() => if matches!(message, Progress::Position { .. }) {
                done += 1;
                report(done, positions);
            },
            result = &mut analysis => break result?,
        }
    };

    let Some(recheck_limit) = boundary_recheck_limit(pass.limit) else {
        return Ok(evals);
    };
    let context = grade_context(game);
    let Ok(graded) = grade_game(
        game,
        &evals,
        &context,
        &preferences.grading,
        crate::now_ms(),
    ) else {
        return Ok(evals); // The caller grades again and reports why it fails.
    };
    let indices = recheck_indices_where(&graded, &evals, false, |eval| {
        !satisfies_limit_eval(recheck_limit, eval)
    });
    let fens: Vec<String> = indices
        .iter()
        .map(|&index| evals.positions[index].fen.clone())
        .collect();
    let total = positions + fens.len();
    let deeper = recheck_positions_parallel_limit(
        workers.handles(),
        &fens,
        recheck_limit,
        pass.multipv,
        cancel,
        |done| report(positions + done + 1, total),
    )
    .await;
    match deeper {
        Ok(deeper) => {
            for (index, mut eval) in indices.into_iter().zip(deeper) {
                eval.fen = evals.positions[index].fen.clone();
                evals.positions[index] = merge_eval_preserving_depth(
                    Some(&evals.positions[index]),
                    eval,
                    usize::from(pass.multipv),
                );
            }
        }
        Err(EngineError::Cancelled) => return Err(EngineError::Cancelled),
        // As in the app, the grades of the pass stand.
        Err(error) => tracing::warn!(%error, "the check of borderline grades failed"),
    }
    Ok(evals)
}

/// The engine processes of one analysis, within the thread and memory budget.
struct Workers {
    engines: Vec<Arc<Mutex<Engine>>>,
    profile: openply_core::EngineProfile,
}

impl Workers {
    async fn start(path: &Path, threads: u16) -> EngineResult<Workers> {
        let layout = pool_layout(threads, HASH_MB);
        let mut engines = Vec::with_capacity(layout.workers);
        for _ in 0..layout.workers {
            engines.push(
                Engine::start(EngineConfig {
                    path: path.to_path_buf(),
                    threads: layout.threads_per_worker,
                    hash_mb: layout.hash_per_worker,
                    options: Vec::new(),
                })
                .await?,
            );
        }
        let profile = profile_for(engines[0].identity(), threads, HASH_MB);
        Ok(Workers {
            engines: engines
                .into_iter()
                .map(|engine| Arc::new(Mutex::new(engine)))
                .collect(),
            profile,
        })
    }

    fn handles(&self) -> Vec<Worker> {
        self.engines.iter().cloned().map(Worker).collect()
    }

    async fn shutdown(self) {
        for engine in self.engines {
            // An engine still in use is killed when its last handle is dropped.
            if let Some(engine) = Arc::into_inner(engine) {
                let _ = engine.into_inner().shutdown().await;
            }
        }
    }
}

/// An engine process shared by the two steps of [`search`].
struct Worker(Arc<Mutex<Engine>>);

impl GameEngine for Worker {
    fn new_game<'a>(&'a mut self) -> SearchFuture<'a, EngineResult<()>> {
        Box::pin(async { GameEngine::new_game(&mut *self.0.lock().await).await })
    }

    fn analyse_one<'a>(
        &'a mut self,
        fen: &'a str,
        limit: SearchLimit,
        multipv: u16,
        cancel: &'a mut watch::Receiver<bool>,
    ) -> SearchFuture<'a, EngineResult<PositionEval>> {
        Box::pin(async move {
            let mut engine = self.0.lock().await;
            GameEngine::analyse_one(&mut *engine, fen, limit, multipv, cancel).await
        })
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// A program that reads its input and never answers as an engine.
    #[cfg(windows)]
    const SILENT: &str = r"C:\Windows\System32\sort.exe";
    #[cfg(not(windows))]
    const SILENT: &str = "/bin/cat";

    #[tokio::test]
    async fn a_cancel_is_heard_while_the_engine_starts() {
        let dir = tempfile::tempdir().unwrap();
        let game = openply_import::pgn::parse_pgn("[Result \"*\"]\n\n1. e4 e5 *", None, 0)
            .remove(0)
            .unwrap();
        let stockfish = Stockfish::new(Some(PathBuf::from(SILENT)), Some(1));
        let (cancel, cancelled) = watch::channel(false);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let _ = cancel.send(true);
            std::future::pending::<()>().await;
        });
        let preferences = Preferences::default();
        let evaluated = stockfish.evaluate(Request {
            game: &game,
            pass: Pass {
                limit: SearchLimit::Depth(1),
                multipv: 1,
            },
            preferences: &preferences,
            data_dir: dir.path(),
            report: Arc::new(|_, _| {}),
            cancel: cancelled,
        });
        // The start itself gives up after ten seconds.
        let answer = tokio::time::timeout(Duration::from_secs(6), evaluated)
            .await
            .expect("the cancel ends the start");
        assert_eq!(answer.unwrap_err(), "the analysis was cancelled");
    }
}
