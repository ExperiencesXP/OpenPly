use std::path::{Path, PathBuf};

use openply_core::{Backend, EngineProfile, Game, GameEvals};
use openply_engine::EngineError;
use openply_engine::analyze::{Pass, analyse_game, default_passes};
use openply_engine::process::{Engine, EngineConfig, SearchLimit};
use tokio::sync::{mpsc, watch};

use crate::io::{game_dirs, read_json, write_json};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalOptions {
    pub depth: Option<u16>,
    pub multipv: Option<u16>,
    pub threads: u16,
    pub engine: Option<PathBuf>,
    pub force: bool,
}

impl Default for EvalOptions {
    fn default() -> Self {
        Self {
            depth: None,
            multipv: None,
            threads: 2,
            engine: None,
            force: false,
        }
    }
}

impl EvalOptions {
    pub fn pass(&self) -> Result<Pass, String> {
        if self.depth == Some(0) || self.multipv == Some(0) {
            return Err("--depth and --multipv must be greater than zero".to_string());
        }
        let standard = default_passes()
            .into_iter()
            .find(|pass| pass.limit == SearchLimit::Depth(18) && pass.multipv == 3)
            .ok_or_else(|| "openply_engine has no standard depth-18 MultiPV-3 pass".to_string())?;
        let SearchLimit::Depth(standard_depth) = standard.limit else {
            return Err("openply_engine standard pass is not depth-limited".to_string());
        };
        Ok(Pass {
            limit: SearchLimit::Depth(self.depth.unwrap_or(standard_depth)),
            multipv: self.multipv.unwrap_or(standard.multipv),
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvalRow {
    pub game: String,
    pub status: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EvalSummary {
    pub rows: Vec<EvalRow>,
}

pub async fn eval_corpus(root: &Path, options: &EvalOptions) -> Result<EvalSummary, String> {
    let pass = options.pass()?;
    if options.threads == 0 || options.threads > 2 {
        return Err("--threads must be 1 or 2 for the parity evaluator".to_string());
    }
    let mut summary = EvalSummary::default();
    let mut pending = Vec::new();
    for dir in game_dirs(root)? {
        let name = dir_name(&dir);
        if dir.join("evals.json").is_file() && !options.force {
            summary.rows.push(EvalRow {
                game: name,
                status: "kept".to_string(),
            });
            continue;
        }
        let game: Game = read_json(&dir.join("game.json"))?;
        pending.push((dir, name, game));
    }
    if pending.is_empty() {
        return Ok(summary);
    }

    let engine_path = options
        .engine
        .clone()
        .or_else(|| std::env::var_os("OPENPLY_TEST_STOCKFISH").map(PathBuf::from))
        .or_else(|| std::env::var_os("OPENPLY_STOCKFISH").map(PathBuf::from))
        .ok_or_else(|| {
            "no Stockfish path: pass --engine or set OPENPLY_TEST_STOCKFISH/OPENPLY_STOCKFISH"
                .to_string()
        })?;
    let hash_mb = 512;
    let config = EngineConfig {
        path: engine_path,
        threads: options.threads,
        hash_mb,
        options: Vec::new(),
    };
    let mut engine = Engine::start(config.clone())
        .await
        .map_err(|error| format!("cannot start Stockfish: {error}"))?;
    let profile = engine_profile(&engine, options.threads, hash_mb);
    let total = pending.len();
    for (index, (dir, name, game)) in pending.into_iter().enumerate() {
        let SearchLimit::Depth(depth) = pass.limit else {
            return Err("parity evaluation requires a depth limit".to_string());
        };
        println!(
            "eval [{}/{}] {name}: depth {depth}, MultiPV {}, threads {}",
            index + 1,
            total,
            pass.multipv,
            options.threads
        );
        let mut result = analyse_one_game(&mut engine, &profile, &game, &pass).await;
        if matches!(result, Err(EngineError::Crashed)) {
            // A crashed Stockfish cannot be reused: start a fresh process and retry this game
            // once. A second crash is reported to the caller.
            eprintln!(
                "eval {name}: Stockfish exited unexpectedly; restarting it and retrying once"
            );
            let _ = engine.shutdown().await;
            engine = Engine::start(config.clone())
                .await
                .map_err(|error| format!("cannot restart Stockfish: {error}"))?;
            result = analyse_one_game(&mut engine, &profile, &game, &pass).await;
        }
        let evals = match result {
            Ok(evals) => evals,
            Err(error) => {
                let _ = engine.shutdown().await;
                return Err(format!("{name}: Stockfish analysis failed: {error}"));
            }
        };
        if let Err(error) = write_json(&dir.join("evals.json"), &evals) {
            let _ = engine.shutdown().await;
            return Err(error);
        }
        println!("eval {name}: wrote {} positions", evals.positions.len());
        summary.rows.push(EvalRow {
            game: name,
            status: format!("evaluated depth {depth}"),
        });
    }
    engine
        .shutdown()
        .await
        .map_err(|error| format!("cannot stop Stockfish: {error}"))?;
    Ok(summary)
}

/// One single-pass analysis of `game` with no seeds, progress or cancellation.
async fn analyse_one_game(
    engine: &mut Engine,
    profile: &EngineProfile,
    game: &Game,
    pass: &Pass,
) -> Result<GameEvals, EngineError> {
    let (progress, _receiver) = mpsc::unbounded_channel();
    let (_cancel_sender, cancel) = watch::channel(false);
    analyse_game(
        engine,
        profile,
        game,
        std::slice::from_ref(pass),
        &[],
        progress,
        cancel,
    )
    .await
}

fn dir_name(dir: &Path) -> String {
    dir.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| dir.display().to_string())
}

fn engine_profile(engine: &Engine, threads: u16, hash_mb: u32) -> EngineProfile {
    let identity = engine.identity();
    let mut parts = identity.name.trim().splitn(2, char::is_whitespace);
    let id = parts
        .next()
        .filter(|id| !id.is_empty())
        .unwrap_or("engine")
        .to_ascii_lowercase();
    let version = parts
        .next()
        .map(str::trim)
        .filter(|version| !version.is_empty())
        .unwrap_or("unknown")
        .to_string();
    EngineProfile {
        id,
        version,
        weights_hash: identity.weights_hash.clone(),
        backend: Backend::Desktop,
        threads,
        hash_mb,
        skill_limit: None,
        ep_curve_version: "1".to_string(),
        protocol_version: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_pass_is_the_apps_depth_18_multipv_3_pass() {
        let pass = EvalOptions::default().pass().expect("standard pass");
        assert_eq!(pass.limit, SearchLimit::Depth(18));
        assert_eq!(pass.multipv, 3);
    }

    #[tokio::test]
    async fn existing_evals_are_skipped_without_starting_an_engine() {
        let root = std::env::var_os("TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(std::env::temp_dir)
            .join(format!("openply-parity-eval-skip-{}", std::process::id()));
        let dir = root.join("game");
        std::fs::create_dir_all(&dir).expect("corpus directory");
        std::fs::write(dir.join("labels.json"), "{}").expect("labels");
        std::fs::write(dir.join("evals.json"), "complete").expect("evals");
        let summary = eval_corpus(&root, &EvalOptions::default())
            .await
            .expect("nothing to evaluate");
        assert_eq!(summary.rows[0].status, "kept");
        let _ = std::fs::remove_dir_all(root);
    }
}
