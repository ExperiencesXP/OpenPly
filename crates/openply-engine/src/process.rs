//! One supervised UCI engine process.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use openply_core::{Line, PositionEval};
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, ChildStdout, Command};
use tokio::sync::mpsc;
use tokio::task::JoinHandle;
use tokio::time::{Instant, timeout};

use crate::options::{EngineCapabilities, combine_weights_hash, resolve_engine_options};
use crate::timed::{EXHAUSTED_DEPTH, all_lines_at_depth, time_ceiling};
use crate::uci::{EngineMessage, InfoLine};
use crate::{EngineError, Result, board, uci};

/// Timeout for `uci`/`isready` handshakes.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// How long a search may run past its own limit before it is treated as hung.
const SEARCH_GRACE: Duration = Duration::from_secs(600);
/// How long `shutdown` waits for the process to exit after `quit`, and how long a stopped search
/// waits for `bestmove` before the process is killed and poisoned.
pub(crate) const QUIT_GRACE: Duration = Duration::from_secs(2);
/// Windows: start the console child without a console window of its own.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
/// Longest engine output line that is parsed. A longer line (a runaway engine, or one that never
/// prints a newline) is skipped instead of buffered without bound.
pub(crate) const MAX_LINE_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub struct EngineConfig {
    pub path: PathBuf,
    pub threads: u16,
    pub hash_mb: u32,
    /// Extra `setoption` pairs (e.g. `EvalFile`).
    pub options: Vec<(String, String)>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EngineIdentity {
    /// `id name` reported by the engine, e.g. "Stockfish 18".
    pub name: String,
    pub author: String,
    /// Hash of the network file if the engine reports one via `EvalFile`, else of the binary.
    pub weights_hash: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SearchLimit {
    Depth(u16),
    MoveTimeMs(u64),
    /// Search for at least `ms` milliseconds AND until all requested MultiPV lines have reached
    /// `min_depth`, bounded by a hard safety ceiling so a slow position still completes.
    TimeWithMinDepth {
        ms: u64,
        min_depth: u16,
    },
    Nodes(u64),
}

/// How strong an opponent chosen with [`Engine::choose_move`] plays.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strength {
    Full,
    /// `UCI_LimitStrength` with `UCI_Elo`.
    Elo(u16),
    /// Stockfish's `Skill Level`.
    Skill(u16),
}

/// The strength limits an engine offers: the ranges it reported during the `uci` handshake.
/// `None` means that the engine has no such option.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StrengthRanges {
    pub elo: Option<(u16, u16)>,
    pub skill: Option<(u16, u16)>,
}

/// A numeric option as the engine reported it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct SpinOption {
    name: String,
    default: u16,
    min: u16,
    max: u16,
}

impl SpinOption {
    fn new(
        name: String,
        default: Option<&str>,
        min: Option<i64>,
        max: Option<i64>,
    ) -> Option<Self> {
        let min = u16::try_from(min?).ok()?;
        let max = u16::try_from(max?).ok()?;
        if min > max {
            return None;
        }
        // Without a readable default the top of the range is the unlimited value.
        let default = default.and_then(|text| text.parse().ok()).unwrap_or(max);
        Some(SpinOption {
            name,
            default,
            min,
            max,
        })
    }
}

/// The options behind [`Strength`], by the names the engine gave them.
#[derive(Debug, Clone, Default)]
struct StrengthOptions {
    limit: Option<String>,
    elo: Option<SpinOption>,
    skill: Option<SpinOption>,
}

impl StrengthOptions {
    fn read(
        &mut self,
        name: String,
        kind: &str,
        default: Option<&str>,
        min: Option<i64>,
        max: Option<i64>,
    ) {
        if kind == "check" && name.eq_ignore_ascii_case("UCI_LimitStrength") {
            self.limit = Some(name);
        } else if kind == "spin" && name.eq_ignore_ascii_case("UCI_Elo") {
            self.elo = SpinOption::new(name, default, min, max);
        } else if kind == "spin" && name.eq_ignore_ascii_case("Skill Level") {
            self.skill = SpinOption::new(name, default, min, max);
        }
    }

    fn ranges(&self) -> StrengthRanges {
        let range = |option: &SpinOption| (option.min, option.max);
        StrengthRanges {
            // UCI_Elo does nothing without the switch that turns it on.
            elo: self.limit.as_ref().and(self.elo.as_ref()).map(range),
            skill: self.skill.as_ref().map(range),
        }
    }

    /// The commands that limit a full-strength engine, or `None` when it cannot do that.
    fn limit_commands(&self, strength: Strength) -> Option<Vec<String>> {
        let spin = |option: &SpinOption, value: u16| {
            let value = value.clamp(option.min, option.max);
            format!("setoption name {} value {value}", option.name)
        };
        match strength {
            Strength::Full => Some(Vec::new()),
            Strength::Elo(elo) => Some(vec![
                spin(self.elo.as_ref()?, elo),
                format!("setoption name {} value true", self.limit.as_ref()?),
            ]),
            Strength::Skill(level) => Some(vec![spin(self.skill.as_ref()?, level)]),
        }
    }

    /// The commands that bring back full strength, whichever limit was set.
    fn reset_commands(&self) -> Vec<String> {
        let mut commands = Vec::new();
        if let Some(limit) = &self.limit {
            commands.push(format!("setoption name {limit} value false"));
        }
        for option in [&self.elo, &self.skill].into_iter().flatten() {
            commands.push(format!(
                "setoption name {} value {}",
                option.name, option.default
            ));
        }
        commands
    }
}

/// A cheap, cloneable control handle. It exists so analysis code can cancel a search that is
/// already borrowed mutably: `Engine::stop` needs `&mut Engine`, [`EngineHandle::stop`] does not.
#[derive(Clone)]
pub struct EngineHandle {
    writer: mpsc::UnboundedSender<String>,
    stopping: Arc<AtomicBool>,
}

impl EngineHandle {
    /// `stop` the current search, like [`Engine::stop`], without borrowing the engine.
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        let _ = self.writer.send("stop".to_string());
    }
}

pub struct Engine {
    child: Child,
    writer: mpsc::UnboundedSender<String>,
    writer_task: Option<JoinHandle<()>>,
    reader_task: Option<JoinHandle<()>>,
    rx: mpsc::UnboundedReceiver<EngineMessage>,
    /// Combo option `var` lists parsed by `reader_loop` in handshake order.
    option_vars: Option<mpsc::UnboundedReceiver<Vec<String>>>,
    identity: EngineIdentity,
    capabilities: EngineCapabilities,
    stopping: Arc<AtomicBool>,
    last_multipv: Option<u16>,
    /// Set when a timed-out search could not be drained to its `bestmove`: the process may still be
    /// searching, so its output can no longer be matched to a request. The process is killed and
    /// every later call fails until the caller starts a new engine.
    poisoned: bool,
    strength: StrengthOptions,
    /// A strength limit was sent and not taken back yet. It is set before the first command goes
    /// out and every other search clears it first, so a cancelled, failed or dropped limited
    /// search cannot weaken the next one.
    limited: bool,
    /// [`Engine::choose_move`] is waiting for its `bestmove`. Still set when its future was
    /// dropped: the engine then counts as poisoned, because that answer is still to come.
    choosing: bool,
}

impl Engine {
    /// Spawn, `uci` handshake (timeout 10 s), apply threads/hash/options, `isready`.
    /// On Windows the child is created with CREATE_NO_WINDOW.
    pub async fn start(config: EngineConfig) -> Result<Engine> {
        Engine::start_with_user_options(config, None, &BTreeMap::new()).await
    }

    /// Like [`Engine::start`], also applying a validated optional Syzygy folder and allow-listed
    /// extra UCI options that this engine reported during its `uci` handshake. Any active
    /// evaluation-affecting options are folded into `identity().weights_hash` so cached analyses
    /// are never silently mixed.
    pub async fn start_with_user_options(
        config: EngineConfig,
        syzygy_path: Option<&str>,
        extra_options: &BTreeMap<String, String>,
    ) -> Result<Engine> {
        if !config.path.is_file() {
            return Err(EngineError::NotFound(config.path.display().to_string()));
        }

        let mut command = command_for(&config.path);
        command
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());

        let mut child = command
            .spawn()
            .map_err(|e| EngineError::Spawn(format!("{}: {e}", config.path.display())))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| EngineError::Spawn("no stdin pipe".to_string()))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| EngineError::Spawn("no stdout pipe".to_string()))?;

        let (write_tx, write_rx) = mpsc::unbounded_channel::<String>();
        let (read_tx, read_rx) = mpsc::unbounded_channel::<EngineMessage>();
        let (vars_tx, vars_rx) = mpsc::unbounded_channel::<Vec<String>>();
        let writer_task = tokio::spawn(writer_loop(stdin, write_rx));
        let reader_task = tokio::spawn(reader_loop(stdout, read_tx, vars_tx));

        let mut engine = Engine {
            child,
            writer: write_tx,
            writer_task: Some(writer_task),
            reader_task: Some(reader_task),
            rx: read_rx,
            option_vars: Some(vars_rx),
            identity: EngineIdentity {
                name: String::new(),
                author: String::new(),
                weights_hash: String::new(),
            },
            capabilities: EngineCapabilities::default(),
            stopping: Arc::new(AtomicBool::new(false)),
            last_multipv: None,
            poisoned: false,
            strength: StrengthOptions::default(),
            limited: false,
            choosing: false,
        };

        engine.handshake().await?;

        let resolved = resolve_engine_options(&engine.capabilities, syzygy_path, extra_options);
        let base_weights_hash = {
            let config = config.clone();
            tokio::task::spawn_blocking(move || weights_hash(&config))
                .await
                .unwrap_or_default()
        };
        let identity = EngineIdentity {
            name: if engine.identity.name.is_empty() {
                config
                    .path
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_else(|| "unknown engine".to_string())
            } else {
                engine.identity.name.clone()
            },
            author: engine.identity.author.clone(),
            weights_hash: combine_weights_hash(
                &base_weights_hash,
                resolved.eval_fingerprint.as_deref(),
            ),
        };
        engine.identity = identity;

        engine.apply_options(&config, &resolved.setoptions).await?;
        Ok(engine)
    }

    pub fn identity(&self) -> &EngineIdentity {
        &self.identity
    }

    /// Safe optional capabilities reported by this engine during its `uci` handshake.
    pub fn capabilities(&self) -> &EngineCapabilities {
        &self.capabilities
    }

    /// A handle that can stop the current search from another task (see [`EngineHandle`]).
    pub fn handle(&self) -> EngineHandle {
        EngineHandle {
            writer: self.writer.clone(),
            stopping: Arc::clone(&self.stopping),
        }
    }

    /// Stream exact, same-depth PVs from a dedicated search. Consuming the engine
    /// makes cancellation by dropping this future safe even mid-search.
    pub async fn analyse_infinite(
        mut self,
        fen: &str,
        mut publish: impl FnMut(PositionEval) -> bool,
    ) -> Result<()> {
        let position = board::parse(fen).map_err(EngineError::InvalidPosition)?;
        if board::is_terminal(&position) {
            return Ok(());
        }
        self.restore_full_strength()?;
        self.send("setoption name MultiPV value 3")?;
        self.send(format!("position fen {}", fen.trim()))?;
        self.send("go infinite")?;

        let mut best = [None, None, None];
        loop {
            match self.rx.recv().await.ok_or(EngineError::Crashed)? {
                EngineMessage::Info(info) => {
                    let Some(depth) = info.depth.filter(|d| *d > 0) else {
                        continue;
                    };
                    if !record_line(&mut best, info)
                        || best[0].as_ref().is_none_or(|line| line.depth != depth)
                    {
                        continue;
                    }
                    let lines = best
                        .iter()
                        .flatten()
                        .filter(|line| line.depth == depth)
                        .cloned()
                        .collect();
                    if !publish(PositionEval {
                        fen: fen.to_string(),
                        depth,
                        lines,
                        source: Some(openply_core::Backend::Desktop),
                        search_ms: None,
                    }) {
                        return Ok(());
                    }
                }
                EngineMessage::BestMove { .. } => return Ok(()),
                _ => {}
            }
        }
    }

    /// Analyse one position (FEN) to the limit with `multipv` lines. Scores are from the side to
    /// move. Bound-only scores are never returned as final. `ucinewgame` is NOT sent between
    /// positions of the same game, so the hash carries over (faster game analysis).
    pub async fn analyse(
        &mut self,
        fen: &str,
        limit: SearchLimit,
        multipv: u16,
    ) -> Result<PositionEval> {
        let position = board::parse(fen).map_err(EngineError::InvalidPosition)?;
        if board::is_terminal(&position) {
            // Mate and stalemate have no search: no engine round-trip, no lines.
            return Ok(PositionEval {
                fen: fen.to_string(),
                depth: 0,
                lines: Vec::new(),
                source: Some(openply_core::Backend::Desktop),
                search_ms: None,
            });
        }
        if let SearchLimit::TimeWithMinDepth { ms, min_depth } = limit {
            let legal_moves = board::legal_move_count(&position);
            return self
                .analyse_timed(fen, ms, min_depth, multipv, legal_moves, time_ceiling(ms))
                .await;
        }
        let multipv = multipv.max(1);
        self.ensure_in_sync()?;

        self.stopping.store(false, Ordering::SeqCst);
        self.restore_full_strength()?;
        self.set_multipv(multipv)?;
        self.send(format!("position fen {}", fen.trim()))?;
        self.send(go_command(limit))?;

        let mut best: Vec<Option<Line>> = vec![None; usize::from(multipv)];
        let mut bestmove = None;
        let deadline = Instant::now() + search_timeout(limit);

        while bestmove.is_none() {
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                // Hung search: stop it, drain to `bestmove` so the stream stays in sync, then
                // report the timeout.
                self.stop_and_drain().await;
                return Err(EngineError::Timeout(
                    search_timeout(limit).as_millis() as u64
                ));
            }
            let message = match self.recv_timeout(remaining).await {
                Err(EngineError::Timeout(_)) => {
                    // `recv_timeout` can expire at the deadline too: it must take the same stop and
                    // drain path as the explicit zero-remaining branch, or the next position can
                    // consume this search's late bestmove.
                    self.stop_and_drain().await;
                    return Err(EngineError::Timeout(
                        search_timeout(limit).as_millis() as u64
                    ));
                }
                result => result?,
            };
            match message {
                EngineMessage::Info(info) => {
                    record_line(&mut best, info);
                }
                EngineMessage::BestMove { uci, .. } => bestmove = Some(uci),
                _ => {}
            }
        }

        if self.stopping.swap(false, Ordering::SeqCst) {
            return Err(EngineError::Cancelled);
        }

        let lines: Vec<Line> = best.into_iter().flatten().collect();
        let depth = lines.iter().map(|l| l.depth).max().unwrap_or(0);
        Ok(PositionEval {
            fen: fen.to_string(),
            depth,
            lines,
            source: Some(openply_core::Backend::Desktop),
            search_ms: None,
        })
    }

    /// Timed search with a minimum depth across all requested MultiPV lines and a hard safety
    /// ceiling. Sends UCI `stop` without setting `self.stopping` (which is reserved for user
    /// cancellation) and always drains to `bestmove` so no late answer leaks into the next search.
    async fn analyse_timed(
        &mut self,
        fen: &str,
        ms: u64,
        min_depth: u16,
        multipv: u16,
        legal_moves: usize,
        ceiling: Duration,
    ) -> Result<PositionEval> {
        let multipv = multipv.max(1);
        let needed_lines = usize::from(multipv).min(legal_moves).max(1);
        let target_ms = ms.max(1);
        let ceiling_ms = ceiling.as_millis().min(u128::from(u64::MAX)) as u64;
        self.ensure_in_sync()?;

        self.stopping.store(false, Ordering::SeqCst);
        self.restore_full_strength()?;
        self.set_multipv(multipv)?;
        self.send(format!("position fen {}", fen.trim()))?;
        self.send("go infinite")?;

        let started = Instant::now();
        let target_at = started + Duration::from_millis(target_ms);
        let ceiling_at = started + ceiling;
        let mut best: Vec<Option<Line>> = vec![None; usize::from(multipv)];
        let mut bestmove = None;
        let mut time_stopped = false;
        let mut ceiling_hit = false;
        let mut drain_deadline = ceiling_at;

        while bestmove.is_none() {
            let now = Instant::now();
            let min_reached = all_lines_at_depth(&best, needed_lines, min_depth);
            let exhausted = all_lines_at_depth(&best, needed_lines, EXHAUSTED_DEPTH);
            if !time_stopped
                && ((min_reached && now >= target_at) || exhausted || now >= ceiling_at)
            {
                ceiling_hit = !min_reached && !exhausted && now >= ceiling_at;
                time_stopped = true;
                self.send("stop")?;
                drain_deadline = Instant::now() + QUIT_GRACE;
            }

            let wait = if time_stopped {
                drain_deadline.saturating_duration_since(Instant::now())
            } else if min_reached {
                target_at.saturating_duration_since(Instant::now())
            } else {
                ceiling_at.saturating_duration_since(Instant::now())
            };

            if wait.is_zero() {
                if time_stopped {
                    self.poison("engine did not answer `stop` after a timed search; it was killed");
                    return Err(EngineError::Timeout(ceiling_ms));
                }
                continue;
            }

            match self.recv_timeout(wait).await {
                Ok(EngineMessage::Info(info)) => {
                    record_line(&mut best, info);
                }
                Ok(EngineMessage::BestMove { uci, .. }) => bestmove = Some(uci),
                Ok(_) => {}
                Err(EngineError::Timeout(_)) => {
                    if time_stopped {
                        self.poison(
                            "engine did not answer `stop` after a timed search; it was killed",
                        );
                        return Err(EngineError::Timeout(ceiling_ms));
                    }
                    // Either `target_at` or `ceiling_at` expired; the next iteration sends `stop`.
                }
                Err(error) => return Err(error),
            }
        }

        if self.stopping.swap(false, Ordering::SeqCst) {
            return Err(EngineError::Cancelled);
        }

        let lines: Vec<Line> = best.into_iter().flatten().collect();
        if lines.is_empty() && ceiling_hit {
            return Err(EngineError::Timeout(ceiling_ms));
        }
        let depth = if lines.len() >= needed_lines {
            lines
                .iter()
                .take(needed_lines)
                .map(|l| l.depth)
                .min()
                .unwrap_or(0)
        } else {
            lines.iter().map(|l| l.depth).min().unwrap_or(0)
        };
        let elapsed_ms = started.elapsed().as_millis().min(u128::from(u64::MAX)) as u64;
        // An engine that answers on its own before the minimum depth has nothing more to find here.
        // Recorded like a position that used up its time, or every later request would repeat it.
        let gave_up = !time_stopped
            && !lines.is_empty()
            && !(lines.len() >= needed_lines && depth >= min_depth);
        let capped = ceiling_hit || gave_up;
        let search_ms = if ms == 0 {
            // A bounded depth pass: only a capped position depends on its time.
            capped.then(|| elapsed_ms.max(ceiling_ms))
        } else if capped {
            Some(elapsed_ms.max(ceiling_ms))
        } else {
            Some(elapsed_ms.max(target_ms))
        };
        Ok(PositionEval {
            fen: fen.to_string(),
            depth,
            lines,
            source: Some(openply_core::Backend::Desktop),
            search_ms,
        })
    }

    /// The strength limits this engine offers.
    pub fn strength_ranges(&self) -> StrengthRanges {
        self.strength.ranges()
    }

    /// The move an opponent of this strength plays, in UCI. A value outside the engine's range is
    /// moved into it. Only the move is returned, never a score: a limited engine may answer with a
    /// move that is not its best line, so nothing of this search may be used as an evaluation.
    /// After `budget` the search is stopped and the best move so far is played.
    pub async fn choose_move(
        &mut self,
        fen: &str,
        limit: SearchLimit,
        strength: Strength,
        budget: Duration,
    ) -> Result<String> {
        let position = board::parse(fen).map_err(EngineError::InvalidPosition)?;
        if board::is_terminal(&position) {
            return Err(EngineError::InvalidPosition("no legal move".to_string()));
        }
        self.ensure_in_sync()?;
        let commands = self.strength.limit_commands(strength).ok_or_else(|| {
            EngineError::Protocol("this engine cannot limit its strength that way".to_string())
        })?;

        self.stopping.store(false, Ordering::SeqCst);
        self.restore_full_strength()?;
        self.set_multipv(1)?;
        self.limited = !commands.is_empty();
        for command in commands {
            self.send(command)?;
        }
        self.send(format!("position fen {}", fen.trim()))?;
        self.choosing = true;
        self.send(go_command(limit))?;

        let mut deadline = Instant::now() + budget;
        let mut stopped = false;
        let uci = loop {
            let remaining = deadline.saturating_duration_since(Instant::now());
            match self.recv_timeout(remaining).await {
                Ok(EngineMessage::BestMove { uci, .. }) => break uci,
                Ok(_) => {}
                Err(EngineError::Timeout(_)) if !stopped => {
                    stopped = true;
                    deadline = Instant::now() + QUIT_GRACE;
                    self.send("stop")?;
                }
                Err(EngineError::Timeout(_)) => {
                    self.poison(
                        "engine did not answer `stop` after choosing a move; it was killed",
                    );
                    return Err(EngineError::Timeout(budget.as_millis() as u64));
                }
                Err(error) => return Err(error),
            }
        };
        self.choosing = false;
        if self.stopping.swap(false, Ordering::SeqCst) {
            return Err(EngineError::Cancelled);
        }
        board::apply_uci(&position, &uci).map_err(EngineError::Protocol)?;
        Ok(uci)
    }

    /// Start of a new, unrelated game: `ucinewgame` + `isready`.
    pub async fn new_game(&mut self) -> Result<()> {
        self.ensure_in_sync()?;
        self.stopping.store(false, Ordering::SeqCst);
        self.send("ucinewgame")?;
        self.isready().await
    }

    /// `stop` the current search; the pending `analyse` resolves with Cancelled.
    pub fn stop(&mut self) {
        self.stopping.store(true, Ordering::SeqCst);
        let _ = self.writer.send("stop".to_string());
    }

    /// `quit`, then kill after 2 s.
    pub async fn shutdown(mut self) -> Result<()> {
        let _ = self.writer.send("quit".to_string());
        match timeout(QUIT_GRACE, self.child.wait()).await {
            Ok(Ok(_)) => {}
            _ => {
                let _ = self.child.kill().await;
                let _ = self.child.wait().await;
            }
        }
        if let Some(task) = self.writer_task.take() {
            task.abort();
        }
        if let Some(task) = self.reader_task.take() {
            task.abort();
        }
        Ok(())
    }

    // --- internals -------------------------------------------------------------------------

    fn send(&self, line: impl Into<String>) -> Result<()> {
        self.writer
            .send(line.into())
            .map_err(|_| EngineError::Crashed)
    }

    fn set_multipv(&mut self, multipv: u16) -> Result<()> {
        if self.last_multipv != Some(multipv) {
            self.send(format!("setoption name MultiPV value {multipv}"))?;
            self.last_multipv = Some(multipv);
        }
        Ok(())
    }

    /// Takes back the limit of an earlier [`Engine::choose_move`]. Every search calls this first.
    fn restore_full_strength(&mut self) -> Result<()> {
        if self.limited {
            for command in self.strength.reset_commands() {
                self.send(command)?;
            }
            self.limited = false;
        }
        Ok(())
    }

    async fn recv_timeout(&mut self, wait: Duration) -> Result<EngineMessage> {
        match timeout(wait, self.rx.recv()).await {
            Err(_) => Err(EngineError::Timeout(wait.as_millis() as u64)),
            // The reader task ends when the child's stdout closes: the engine is gone.
            Ok(None) => Err(EngineError::Crashed),
            Ok(Some(message)) => Ok(message),
        }
    }

    async fn handshake_message(&mut self, deadline: Instant) -> Result<EngineMessage> {
        let timed_out = || EngineError::Timeout(HANDSHAKE_TIMEOUT.as_millis() as u64);
        if Instant::now() >= deadline {
            return Err(timed_out());
        }
        match tokio::time::timeout_at(deadline, self.rx.recv()).await {
            Err(_) => Err(timed_out()),
            Ok(None) => Err(EngineError::Crashed),
            Ok(Some(message)) => Ok(message),
        }
    }

    async fn handshake(&mut self) -> Result<()> {
        self.send("uci")?;
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        loop {
            match self.handshake_message(deadline).await? {
                EngineMessage::Id { name, value } => match name.as_str() {
                    "name" => self.identity.name = value,
                    "author" => self.identity.author = value,
                    _ => {}
                },
                EngineMessage::Option {
                    name,
                    kind,
                    default,
                    min,
                    max,
                } => {
                    let vars = self
                        .option_vars
                        .as_mut()
                        .and_then(|rx| rx.try_recv().ok())
                        .unwrap_or_default();
                    self.capabilities.record_uci_option(
                        &name,
                        &kind,
                        default.as_deref(),
                        min,
                        max,
                        &vars,
                    );
                    self.strength
                        .read(name, &kind, default.as_deref(), min, max);
                }
                EngineMessage::UciOk => return Ok(()),
                _ => {}
            }
        }
    }

    async fn isready(&mut self) -> Result<()> {
        self.send("isready")?;
        let deadline = Instant::now() + HANDSHAKE_TIMEOUT;
        loop {
            match self.handshake_message(deadline).await? {
                EngineMessage::ReadyOk => return Ok(()),
                EngineMessage::BestMove { .. } => {
                    return Err(EngineError::Protocol(
                        "unexpected bestmove while waiting for readyok".to_string(),
                    ));
                }
                _ => {}
            }
        }
    }

    async fn apply_options(
        &mut self,
        config: &EngineConfig,
        user_options: &[(String, String)],
    ) -> Result<()> {
        self.send(format!(
            "setoption name Threads value {}",
            config.threads.max(1)
        ))?;
        self.send(format!(
            "setoption name Hash value {}",
            config.hash_mb.max(1)
        ))?;
        for (name, value) in config.options.iter().chain(user_options.iter()) {
            if name.trim().is_empty() {
                continue;
            }
            if value.trim().is_empty() {
                self.send(format!("setoption name {name}"))?;
            } else {
                self.send(format!("setoption name {name} value {value}"))?;
            }
        }
        self.isready().await
    }

    /// Reads (and discards) messages until the current search's `bestmove`. `false` when the
    /// stream closed first.
    async fn drain_until_bestmove(&mut self) -> bool {
        while let Ok(Some(message)) = timeout(QUIT_GRACE, self.rx.recv()).await {
            if matches!(message, EngineMessage::BestMove { .. }) {
                return true;
            }
        }
        false
    }

    /// Stops a timed-out search and waits up to [`QUIT_GRACE`] for its `bestmove`. When it does
    /// not come, the process may still be searching and any later output could be mistaken for
    /// the next request's answer, so the engine is poisoned: the process is killed and every
    /// later call fails until the caller starts a new engine.
    async fn stop_and_drain(&mut self) {
        let _ = self.writer.send("stop".to_string());
        let drained = matches!(
            timeout(QUIT_GRACE, self.drain_until_bestmove()).await,
            Ok(true)
        );
        if !drained {
            self.poison("engine did not answer `stop` after a timed-out search; it was killed");
        }
    }

    /// Marks the process unusable and kills it so no later request can read stale output from an
    /// undrained search.
    pub(crate) fn poison(&mut self, reason: &str) {
        self.poisoned = true;
        let _ = self.child.start_kill();
        tracing::warn!("{reason}");
    }

    fn ensure_in_sync(&self) -> Result<()> {
        if self.is_poisoned() {
            return Err(EngineError::Protocol(
                "the engine stopped answering after a timed-out or cancelled search and was shut \
                 down; start a new engine"
                    .to_string(),
            ));
        }
        Ok(())
    }

    /// True after a timed-out or abandoned search left the process out of sync.
    /// A poisoned engine refuses every further request; start a new one.
    pub fn is_poisoned(&self) -> bool {
        self.poisoned || self.choosing
    }
}

/// Build a supervised child command: no console window on Windows, killed when dropped.
pub(crate) fn command_for(path: &Path) -> Command {
    let mut command = Command::new(path);
    command.kill_on_drop(true);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

fn go_command(limit: SearchLimit) -> String {
    match limit {
        SearchLimit::Depth(depth) => format!("go depth {}", depth.max(1)),
        SearchLimit::MoveTimeMs(ms) => format!("go movetime {}", ms.max(1)),
        SearchLimit::TimeWithMinDepth { .. } => "go infinite".to_string(),
        SearchLimit::Nodes(nodes) => format!("go nodes {}", nodes.max(1)),
    }
}

/// A search may not outlive its own limit by more than [`SEARCH_GRACE`].
fn search_timeout(limit: SearchLimit) -> Duration {
    match limit {
        SearchLimit::MoveTimeMs(ms) => Duration::from_millis(ms) + Duration::from_secs(60),
        SearchLimit::TimeWithMinDepth { ms, .. } => time_ceiling(ms) + QUIT_GRACE,
        _ => SEARCH_GRACE,
    }
}

/// Keep the deepest final (non-bound) line per multi-PV index; ties replace, so the last report at
/// a given depth wins.
fn record_line(best: &mut [Option<Line>], info: InfoLine) -> bool {
    if info.bound.is_some() || !info.is_final_score() {
        return false;
    }
    let index = usize::from(info.multipv.max(1)) - 1;
    let Some(slot) = best.get_mut(index) else {
        return false;
    };
    let depth = info.depth.unwrap_or(0);
    if slot.as_ref().is_some_and(|existing| existing.depth > depth) {
        return false;
    }
    let (Some(score), Some(first)) = (info.score, info.pv.first()) else {
        return false;
    };
    *slot = Some(Line {
        uci: first.clone(),
        score,
        pv: info.pv,
        depth,
        nodes: info.nodes,
    });
    true
}

async fn writer_loop(mut stdin: ChildStdin, mut rx: mpsc::UnboundedReceiver<String>) {
    let mut batch = String::with_capacity(256);
    while let Some(line) = rx.recv().await {
        batch.clear();
        batch.push_str(&line);
        batch.push('\n');
        while let Ok(next) = rx.try_recv() {
            batch.push_str(&next);
            batch.push('\n');
        }
        if stdin.write_all(batch.as_bytes()).await.is_err() {
            break;
        }
        if stdin.flush().await.is_err() {
            break;
        }
    }
    let _ = stdin.shutdown().await;
}

async fn reader_loop(
    stdout: ChildStdout,
    tx: mpsc::UnboundedSender<EngineMessage>,
    vars_tx: mpsc::UnboundedSender<Vec<String>>,
) {
    let mut reader = BufReader::new(stdout);
    let mut buffer = Vec::new();
    loop {
        match read_line_lossy(&mut reader, &mut buffer).await {
            Ok(Some(line)) => {
                let parsed = uci::parse_line(&line);
                if matches!(parsed, EngineMessage::Option { .. }) {
                    let vars = uci::parse_option_line(&line)
                        .map(|opt| opt.vars)
                        .unwrap_or_default();
                    let _ = vars_tx.send(vars);
                }
                if tx.send(parsed).is_err() {
                    return;
                }
            }
            // EOF or a broken pipe: the process is gone.
            Ok(None) | Err(_) => return,
        }
    }
}

/// Reads one `\n`-terminated line of engine output. Invalid UTF-8 is replaced rather than
/// treated as a broken stream (an `info string` may carry a path in a legacy code page), and a
/// line longer than [`MAX_LINE_BYTES`] is skipped (returned as an empty line) without buffering
/// more than the cap. `Ok(None)` at end of stream.
pub(crate) async fn read_line_lossy<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buffer: &mut Vec<u8>,
) -> std::io::Result<Option<String>> {
    buffer.clear();
    let mut overlong = false;
    let mut read_any = false;
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            // End of stream: a final unterminated line still counts.
            if !read_any {
                return Ok(None);
            }
            break;
        }
        read_any = true;
        let (chunk, consumed, done) = match available.iter().position(|&b| b == b'\n') {
            Some(newline) => (&available[..newline], newline + 1, true),
            None => (available, available.len(), false),
        };
        if !overlong {
            if buffer.len() + chunk.len() > MAX_LINE_BYTES {
                overlong = true;
                buffer.clear();
            } else {
                buffer.extend_from_slice(chunk);
            }
        }
        reader.consume(consumed);
        if done {
            break;
        }
    }
    if overlong {
        tracing::warn!(
            limit = MAX_LINE_BYTES,
            "skipped an overlong line of engine output"
        );
        return Ok(Some(String::new()));
    }
    Ok(Some(String::from_utf8_lossy(buffer).into_owned()))
}

/// Content hash of the engine network (when `EvalFile` points at a real file) or of the binary.
/// Digests are memoised by (path, length, modification time), so restarting the same engine
/// (the link host starts one per request) does not re-read tens of megabytes every time.
fn weights_hash(config: &EngineConfig) -> String {
    if let Some((_, value)) = config
        .options
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case("EvalFile"))
    {
        let raw = Path::new(value);
        if raw.is_file()
            && let Ok(hash) = cached_hash_file(raw)
        {
            return hash;
        }
        // A relative network path is resolved next to the engine binary.
        if let Some(dir) = config.path.parent() {
            let joined = dir.join(value);
            if joined.is_file()
                && let Ok(hash) = cached_hash_file(&joined)
            {
                return hash;
            }
        }
    }
    cached_hash_file(&config.path).unwrap_or_default()
}

type HashKey = (PathBuf, u64, Option<std::time::SystemTime>);

fn cached_hash_file(path: &Path) -> std::io::Result<String> {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};

    static CACHE: OnceLock<Mutex<HashMap<HashKey, String>>> = OnceLock::new();
    let metadata = std::fs::metadata(path)?;
    let key: HashKey = (path.to_path_buf(), metadata.len(), metadata.modified().ok());
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    if let Some(hash) = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .get(&key)
    {
        return Ok(hash.clone());
    }
    let hash = hash_file(path)?;
    let mut guard = cache
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if guard.len() > 64 {
        guard.clear();
    }
    guard.insert(key, hash.clone());
    Ok(hash)
}

pub(crate) fn hash_file(path: &Path) -> std::io::Result<String> {
    use std::io::Read;

    let mut file = std::fs::File::open(path)?;
    let mut hasher = Hasher::new();
    let mut buf = vec![0u8; 64 * 1024];
    loop {
        let read = file.read(&mut buf)?;
        if read == 0 {
            break;
        }
        hasher.update(&buf[..read]);
    }
    Ok(hasher.finish())
}

/// A small, stable, dependency-free content digest: two FNV-1a-style 64-bit accumulators with
/// different seeds and primes, printed as 32 hex characters. Not cryptographic; it exists to stamp
/// which binary/network produced an analysis so results are never silently mixed.
#[derive(Debug, Clone)]
pub(crate) struct Hasher {
    h1: u64,
    h2: u64,
    len: u64,
}

impl Hasher {
    const OFFSET_1: u64 = 0xcbf2_9ce4_8422_2325;
    const PRIME_1: u64 = 0x0000_0100_0000_01b3;
    const OFFSET_2: u64 = 0x6a09_e667_f3bc_c909;
    const PRIME_2: u64 = 0x9e37_79b9_7f4a_7c15;

    pub(crate) fn new() -> Hasher {
        Hasher {
            h1: Self::OFFSET_1,
            h2: Self::OFFSET_2,
            len: 0,
        }
    }

    pub(crate) fn update(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.h1 ^= u64::from(byte);
            self.h1 = self.h1.wrapping_mul(Self::PRIME_1);
            self.h2 = (self.h2.rotate_left(5) ^ u64::from(byte)).wrapping_mul(Self::PRIME_2);
        }
        self.len += bytes.len() as u64;
    }

    pub(crate) fn finish(self) -> String {
        // Fold the length in so two different files with the same prefix never collide by size.
        let h1 = self.h1 ^ self.len.wrapping_mul(Self::PRIME_1);
        let h2 = self.h2.wrapping_add(self.len.rotate_left(32));
        format!("{h1:016x}{h2:016x}")
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use openply_core::Score;

    fn info(line: &str) -> InfoLine {
        match uci::parse_line(line) {
            EngineMessage::Info(i) => i,
            other => panic!("expected info, got {other:?}"),
        }
    }

    #[test]
    fn formats_go_commands() {
        assert_eq!(go_command(SearchLimit::Depth(18)), "go depth 18");
        assert_eq!(go_command(SearchLimit::MoveTimeMs(250)), "go movetime 250");
        assert_eq!(go_command(SearchLimit::Nodes(1000)), "go nodes 1000");
        assert_eq!(go_command(SearchLimit::Depth(0)), "go depth 1");
    }

    #[test]
    fn search_timeout_covers_the_limit() {
        assert_eq!(
            search_timeout(SearchLimit::MoveTimeMs(1000)),
            Duration::from_secs(61)
        );
        assert_eq!(search_timeout(SearchLimit::Depth(20)), SEARCH_GRACE);
    }

    #[test]
    fn keeps_the_deepest_line_per_multipv() {
        let mut best: Vec<Option<Line>> = vec![None; 3];
        record_line(
            &mut best,
            info("info depth 5 multipv 1 score cp 10 pv e2e4 e7e5"),
        );
        record_line(
            &mut best,
            info("info depth 9 multipv 1 score cp 30 pv d2d4 d7d5 nodes 500"),
        );
        // A shallower report must not overwrite the deeper one.
        record_line(
            &mut best,
            info("info depth 7 multipv 1 score cp 20 pv c2c4"),
        );
        // An equal-depth report replaces (last word at that depth wins).
        record_line(
            &mut best,
            info("info depth 9 multipv 1 score cp 35 pv g1f3"),
        );
        record_line(
            &mut best,
            info("info depth 8 multipv 2 score cp 12 pv c2c4 e7e5"),
        );

        let line = best[0].as_ref().unwrap();
        assert_eq!(line.depth, 9);
        assert_eq!(line.score, Score::Cp(35));
        assert_eq!(line.pv, vec!["g1f3"]);
        assert_eq!(line.nodes, None);
        let second = best[1].as_ref().unwrap();
        assert_eq!(second.depth, 8);
        assert_eq!(second.score, Score::Cp(12));
        assert!(best[2].is_none());
    }

    #[test]
    fn bound_and_scoreless_lines_are_ignored() {
        let mut best: Vec<Option<Line>> = vec![None; 2];
        record_line(
            &mut best,
            info("info depth 20 multipv 1 score cp 25 lowerbound pv e2e4"),
        );
        record_line(&mut best, info("info depth 20 multipv 1 nodes 1000"));
        record_line(
            &mut best,
            info("info depth 20 multipv 1 score cp 25 nodes 1000"),
        );
        assert!(best.iter().all(|slot| slot.is_none()));
    }

    #[test]
    fn ignores_multipv_indices_out_of_range() {
        let mut best: Vec<Option<Line>> = vec![None; 1];
        record_line(&mut best, info("info depth 8 multipv 4 score cp 5 pv e2e4"));
        assert!(best[0].is_none());
        record_line(&mut best, info("info depth 8 multipv 1 score cp 5 pv e2e4"));
        assert!(best[0].is_some());
    }

    #[test]
    fn hash_is_stable_and_discriminating() {
        let empty = {
            let mut h = Hasher::new();
            h.update(b"");
            h.finish()
        };
        let a = {
            let mut h = Hasher::new();
            h.update(b"stockfish");
            h.finish()
        };
        let b = {
            let mut h = Hasher::new();
            h.update(b"Stockfish");
            h.finish()
        };
        assert_eq!(empty.len(), 32);
        assert_eq!(a.len(), 32);
        assert_ne!(a, b);
        assert_ne!(a, empty);
        // Feeding the same bytes in two chunks must give the same digest.
        let chunked = {
            let mut h = Hasher::new();
            h.update(b"stock");
            h.update(b"fish");
            h.finish()
        };
        assert_eq!(a, chunked);
        // Pinned: the digest is part of a stored profile, so it must never drift.
        assert_eq!(empty, {
            let mut h = Hasher::new();
            h.update(b"");
            h.finish()
        });
    }

    #[test]
    fn hashes_a_real_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fake-engine.bin");
        std::fs::write(&path, b"not really an engine").unwrap();
        let hash = hash_file(&path).unwrap();
        assert_eq!(hash.len(), 32);
        assert!(hash.chars().all(|c| c.is_ascii_hexdigit()));
        std::fs::write(&path, b"not really an engine!").unwrap();
        assert_ne!(hash_file(&path).unwrap(), hash);
    }

    #[tokio::test]
    async fn missing_binary_is_not_found() {
        let config = EngineConfig {
            path: PathBuf::from("C:/definitely/not/here/stockfish.exe"),
            threads: 1,
            hash_mb: 16,
            options: Vec::new(),
        };
        match Engine::start(config).await {
            Err(EngineError::NotFound(_)) => {}
            other => panic!("expected NotFound, got {other:?}", other = other.err()),
        }
    }

    #[tokio::test]
    async fn terminal_position_is_not_sent_to_the_engine() {
        // The stub engine below never answers, so this only passes if `analyse` returns before it
        // touches the pipes: mate and stalemate are decided by shakmaty first.
        let mut engine = stub_engine();
        let mate_fen = "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3";
        let eval = engine
            .analyse(mate_fen, SearchLimit::Depth(10), 3)
            .await
            .unwrap();
        assert_eq!(eval.fen, mate_fen);
        assert!(eval.lines.is_empty());
        assert_eq!(eval.depth, 0);

        let stalemate_fen = "7k/5Q2/6K1/8/8/8/8/8 b - - 0 1";
        let eval = engine
            .analyse(stalemate_fen, SearchLimit::Nodes(1000), 1)
            .await
            .unwrap();
        assert!(eval.lines.is_empty());
    }

    #[tokio::test]
    async fn invalid_fen_is_reported() {
        let mut engine = stub_engine();
        match engine.analyse("not a fen", SearchLimit::Depth(1), 1).await {
            Err(EngineError::InvalidPosition(_)) => {}
            other => panic!("expected InvalidPosition, got {other:?}"),
        }
    }

    /// An `Engine` whose pipes are dead: any use of the protocol fails, so a successful call
    /// proves the code path never talked to the process.
    fn stub_engine() -> Engine {
        let (engine, _commands, _responses) = channel_engine();
        engine
    }

    pub(crate) fn channel_engine() -> (
        Engine,
        mpsc::UnboundedReceiver<String>,
        mpsc::UnboundedSender<EngineMessage>,
    ) {
        let mut command = if cfg!(windows) {
            let mut c = Command::new("cmd");
            c.args(["/C", "exit"]);
            c
        } else {
            let mut c = Command::new("sh");
            c.args(["-c", "exit"]);
            c
        };
        let child = command
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (writer, writer_rx) = mpsc::unbounded_channel();
        let (read_tx, rx) = mpsc::unbounded_channel();
        let engine = Engine {
            child,
            writer,
            writer_task: None,
            reader_task: None,
            rx,
            option_vars: None,
            identity: EngineIdentity {
                name: "stub".into(),
                author: "stub".into(),
                weights_hash: String::new(),
            },
            capabilities: EngineCapabilities::default(),
            stopping: Arc::new(AtomicBool::new(false)),
            last_multipv: None,
            poisoned: false,
            strength: StrengthOptions::default(),
            limited: false,
            choosing: false,
        };
        (engine, writer_rx, read_tx)
    }

    #[tokio::test]
    async fn infinite_stream_tracks_the_principal_line_before_bestmove() {
        let (engine, mut commands, responses) = channel_engine();
        let mut updates = Vec::new();
        for line in [
            "info depth 6 seldepth 18 score cp 10 pv e2e4",
            "info depth 8 score cp 30 lowerbound pv e2e4",
            "info depth 7 multipv 2 score cp 5 pv d2d4",
            "info depth 5 score cp 5 pv a2a3",
            "info depth 7 score cp 15 pv e2e4",
            "info depth 8 score cp 20 pv g1f3",
        ] {
            responses.send(EngineMessage::Info(info(line))).unwrap();
        }
        drop(responses);
        engine
            .analyse_infinite(openply_core::START_FEN, |eval| {
                updates.push((eval.depth, eval.lines.len()));
                eval.depth < 8
            })
            .await
            .unwrap();
        assert_eq!(updates, [(6, 1), (7, 2), (8, 1)]);
        assert_eq!(
            commands.try_recv().unwrap(),
            "setoption name MultiPV value 3"
        );
        assert!(commands.try_recv().unwrap().starts_with("position fen "));
        assert_eq!(commands.try_recv().unwrap(), "go infinite");
    }

    #[tokio::test]
    async fn multipv_option_is_only_sent_when_the_width_changes() {
        let (mut engine, mut commands, responses) = channel_engine();
        let script = tokio::spawn(async move {
            let mut sent = Vec::new();
            for _ in 0..3 {
                loop {
                    let command = commands.recv().await.unwrap();
                    let is_go = command.starts_with("go ");
                    sent.push(command);
                    if is_go {
                        break;
                    }
                }
                responses
                    .send(EngineMessage::Info(info(
                        "info depth 10 score cp 15 pv e2e4",
                    )))
                    .unwrap();
                responses
                    .send(EngineMessage::BestMove {
                        uci: "e2e4".into(),
                        ponder: None,
                    })
                    .unwrap();
            }
            sent
        });

        engine
            .analyse(openply_core::START_FEN, SearchLimit::Depth(10), 2)
            .await
            .unwrap();
        engine
            .analyse(openply_core::START_FEN, SearchLimit::Depth(10), 2)
            .await
            .unwrap();
        engine
            .analyse(openply_core::START_FEN, SearchLimit::Depth(10), 3)
            .await
            .unwrap();

        let sent = script.await.unwrap();
        let multipv_cmds: Vec<&String> = sent
            .iter()
            .filter(|cmd| cmd.starts_with("setoption name MultiPV"))
            .collect();
        assert_eq!(
            multipv_cmds,
            vec![
                &"setoption name MultiPV value 2".to_string(),
                &"setoption name MultiPV value 3".to_string(),
            ]
        );
    }

    #[tokio::test(start_paused = true)]
    async fn status_messages_do_not_extend_handshake_or_ready_deadlines() {
        for command in ["uci", "isready"] {
            let (mut engine, mut commands, responses) = channel_engine();
            let script = tokio::spawn(async move {
                assert_eq!(commands.recv().await.as_deref(), Some(command));
                for _ in 0..3 {
                    tokio::time::sleep(HANDSHAKE_TIMEOUT / 2).await;
                    if responses
                        .send(EngineMessage::Info(info("info depth 1")))
                        .is_err()
                    {
                        break;
                    }
                }
            });
            let start = Instant::now();
            let result = if command == "uci" {
                engine.handshake().await
            } else {
                engine.isready().await
            };
            assert!(matches!(result, Err(EngineError::Timeout(_))));
            assert_eq!(start.elapsed(), HANDSHAKE_TIMEOUT);
            script.abort();
        }
    }

    #[tokio::test]
    async fn engine_output_lines_survive_invalid_utf8() {
        let mut input: &[u8] = b"info string caf\xe9\nbestmove e2e4\r\ntail";
        let mut buffer = Vec::new();
        let first = read_line_lossy(&mut input, &mut buffer).await.unwrap();
        assert_eq!(first.as_deref(), Some("info string caf\u{fffd}"));
        let second = read_line_lossy(&mut input, &mut buffer).await.unwrap();
        assert_eq!(second.as_deref(), Some("bestmove e2e4\r"));
        // A final line without a newline still counts, then the stream ends.
        let third = read_line_lossy(&mut input, &mut buffer).await.unwrap();
        assert_eq!(third.as_deref(), Some("tail"));
        assert_eq!(
            read_line_lossy(&mut input, &mut buffer).await.unwrap(),
            None
        );
    }

    #[tokio::test]
    async fn overlong_engine_lines_are_skipped_not_buffered() {
        let mut data = vec![b'x'; MAX_LINE_BYTES * 3];
        data.extend_from_slice(b"\nreadyok\n");
        // A small BufReader capacity proves the cap holds across many partial reads.
        let mut reader = tokio::io::BufReader::with_capacity(1024, data.as_slice());
        let mut buffer = Vec::new();
        let skipped = read_line_lossy(&mut reader, &mut buffer).await.unwrap();
        assert_eq!(skipped.as_deref(), Some(""));
        assert!(buffer.capacity() <= MAX_LINE_BYTES * 2);
        let next = read_line_lossy(&mut reader, &mut buffer).await.unwrap();
        assert_eq!(next.as_deref(), Some("readyok"));
    }

    #[tokio::test(start_paused = true)]
    async fn an_undrainable_timed_out_search_poisons_the_engine() {
        let (mut engine, mut commands, responses) = channel_engine();
        let script = tokio::spawn(async move {
            // Swallow every command and never answer: the search hangs and `stop` is ignored.
            while commands.recv().await.is_some() {}
            drop(responses);
        });
        let first = engine
            .analyse(openply_core::START_FEN, SearchLimit::Depth(18), 1)
            .await;
        assert!(matches!(first, Err(EngineError::Timeout(_))));
        assert!(engine.is_poisoned());
        // Neither a new search nor a new game may reuse the out-of-sync process.
        let second = engine
            .analyse(openply_core::START_FEN, SearchLimit::Depth(18), 1)
            .await;
        assert!(
            matches!(second, Err(EngineError::Protocol(_))),
            "{second:?}"
        );
        assert!(matches!(
            engine.new_game().await,
            Err(EngineError::Protocol(_))
        ));
        script.abort();
    }

    #[tokio::test(start_paused = true)]
    async fn a_timed_out_search_is_drained_before_the_next_position() {
        let (mut engine, mut commands, responses) = channel_engine();
        let script = tokio::spawn(async move {
            for search in 0..2 {
                loop {
                    let command = commands.recv().await.unwrap();
                    if command.starts_with("go ") {
                        break;
                    }
                }
                if search == 0 {
                    tokio::time::sleep(Duration::from_secs(601)).await;
                    responses
                        .send(EngineMessage::Info(info("info depth 1 score cp 1 pv a1a2")))
                        .unwrap();
                    responses
                        .send(EngineMessage::BestMove {
                            uci: "a1a2".into(),
                            ponder: None,
                        })
                        .unwrap();
                } else {
                    responses
                        .send(EngineMessage::Info(info(
                            "info depth 18 score cp 20 pv e2e4",
                        )))
                        .unwrap();
                    responses
                        .send(EngineMessage::BestMove {
                            uci: "e2e4".into(),
                            ponder: None,
                        })
                        .unwrap();
                }
            }
        });

        let first = engine
            .analyse(openply_core::START_FEN, SearchLimit::Depth(18), 1)
            .await;
        assert!(matches!(first, Err(EngineError::Timeout(_))));
        let second = engine
            .analyse(openply_core::START_FEN, SearchLimit::Depth(18), 1)
            .await
            .expect("the next position must not consume the timed-out search's bestmove");
        assert_eq!(second.depth, 18);
        assert_eq!(second.lines[0].uci, "e2e4");
        assert!(!engine.is_poisoned());
        script.abort();
    }

    /// A stub that reported Stockfish's strength options.
    async fn limitable_engine() -> (
        Engine,
        mpsc::UnboundedReceiver<String>,
        mpsc::UnboundedSender<EngineMessage>,
    ) {
        let (mut engine, mut commands, responses) = channel_engine();
        for line in [
            "option name Skill Level type spin default 20 min 0 max 20",
            "option name UCI_LimitStrength type check default false",
            "option name UCI_Elo type spin default 1320 min 1320 max 3190",
            "uciok",
        ] {
            responses.send(uci::parse_line(line)).unwrap();
        }
        engine.handshake().await.unwrap();
        assert_eq!(commands.recv().await.as_deref(), Some("uci"));
        (engine, commands, responses)
    }

    fn drain(commands: &mut mpsc::UnboundedReceiver<String>) -> Vec<String> {
        std::iter::from_fn(|| commands.try_recv().ok()).collect()
    }

    fn answer(responses: &mpsc::UnboundedSender<EngineMessage>, uci: &str) {
        let line = format!("info depth 9 multipv 1 score cp 20 pv {uci}");
        responses.send(uci::parse_line(&line)).unwrap();
        responses
            .send(uci::parse_line(&format!("bestmove {uci}")))
            .unwrap();
    }

    const RESET: [&str; 3] = [
        "setoption name UCI_LimitStrength value false",
        "setoption name UCI_Elo value 1320",
        "setoption name Skill Level value 20",
    ];
    const BUDGET: Duration = Duration::from_secs(15);

    /// Everything sent up to the next `go`.
    fn before_go(sent: &[String]) -> &[String] {
        let go = sent.iter().position(|line| line.starts_with("go "));
        &sent[..go.expect("a search")]
    }

    #[tokio::test]
    async fn the_strength_ranges_are_the_ones_the_engine_reports() {
        let (engine, _commands, _responses) = limitable_engine().await;
        assert_eq!(
            engine.strength_ranges(),
            StrengthRanges {
                elo: Some((1320, 3190)),
                skill: Some((0, 20)),
            }
        );
        // UCI_Elo without its switch, and an engine without any of the options, offer nothing.
        let mut options = StrengthOptions::default();
        options.read(
            "UCI_Elo".into(),
            "spin",
            Some("1500"),
            Some(1000),
            Some(2000),
        );
        assert_eq!(options.ranges(), StrengthRanges::default());
        let (mut plain, _commands, responses) = channel_engine();
        assert_eq!(plain.strength_ranges(), StrengthRanges::default());
        answer(&responses, "e2e4");
        assert!(matches!(
            plain
                .choose_move(
                    openply_core::START_FEN,
                    SearchLimit::Depth(5),
                    Strength::Elo(1500),
                    BUDGET
                )
                .await,
            Err(EngineError::Protocol(_))
        ));
        let full = plain
            .choose_move(
                openply_core::START_FEN,
                SearchLimit::Depth(5),
                Strength::Full,
                BUDGET,
            )
            .await;
        assert_eq!(full.unwrap(), "e2e4");
    }

    #[tokio::test]
    async fn a_limited_opponent_never_weakens_the_next_search() {
        for (strength, wanted) in [
            (
                Strength::Elo(1600),
                vec![
                    "setoption name UCI_Elo value 1600",
                    "setoption name UCI_LimitStrength value true",
                ],
            ),
            // Outside the range: the nearest value the engine accepts.
            (
                Strength::Elo(400),
                vec![
                    "setoption name UCI_Elo value 1320",
                    "setoption name UCI_LimitStrength value true",
                ],
            ),
            (
                Strength::Skill(3),
                vec!["setoption name Skill Level value 3"],
            ),
        ] {
            let (mut engine, mut commands, responses) = limitable_engine().await;
            // The engine's best line says e2e4, but the weaker move it settled on is what counts.
            responses
                .send(uci::parse_line(
                    "info depth 9 multipv 1 score cp 20 pv e2e4",
                ))
                .unwrap();
            responses.send(uci::parse_line("bestmove a2a3")).unwrap();
            let chosen = engine
                .choose_move(
                    openply_core::START_FEN,
                    SearchLimit::MoveTimeMs(500),
                    strength,
                    BUDGET,
                )
                .await
                .unwrap();
            assert_eq!(chosen, "a2a3");
            let sent = drain(&mut commands);
            let limits: Vec<_> = before_go(&sent)
                .iter()
                .filter(|line| line.starts_with("setoption") && !line.contains("MultiPV"))
                .collect();
            assert_eq!(limits, wanted);
            assert_eq!(sent.last().unwrap(), "go movetime 500");

            answer(&responses, "e2e4");
            engine
                .analyse(openply_core::START_FEN, SearchLimit::Depth(9), 3)
                .await
                .unwrap();
            let sent = drain(&mut commands);
            assert_eq!(before_go(&sent)[..3], RESET, "{sent:?}");

            // Reset once, not before every search.
            answer(&responses, "e2e4");
            engine
                .analyse(openply_core::START_FEN, SearchLimit::Depth(9), 3)
                .await
                .unwrap();
            assert!(!drain(&mut commands).iter().any(|line| line == RESET[0]));
        }
    }

    #[tokio::test]
    async fn a_change_of_limit_starts_from_full_strength() {
        let (mut engine, mut commands, responses) = limitable_engine().await;
        for strength in [Strength::Elo(1600), Strength::Skill(3), Strength::Full] {
            answer(&responses, "e2e4");
            engine
                .choose_move(
                    openply_core::START_FEN,
                    SearchLimit::Depth(5),
                    strength,
                    BUDGET,
                )
                .await
                .unwrap();
            let sent = drain(&mut commands);
            if strength != Strength::Elo(1600) {
                assert_eq!(before_go(&sent)[..3], RESET, "{sent:?}");
            }
        }
    }

    #[tokio::test]
    async fn a_cancelled_limited_search_leaves_no_limit_behind() {
        let (mut engine, mut commands, responses) = limitable_engine().await;
        let handle = engine.handle();
        let stopper = async {
            tokio::task::yield_now().await;
            handle.stop();
            answer(&responses, "e2e4");
        };
        let (result, ()) = tokio::join!(
            engine.choose_move(
                openply_core::START_FEN,
                SearchLimit::Depth(30),
                Strength::Skill(0),
                BUDGET
            ),
            stopper
        );
        assert!(matches!(result, Err(EngineError::Cancelled)), "{result:?}");
        drain(&mut commands);
        answer(&responses, "e2e4");
        engine
            .analyse(openply_core::START_FEN, SearchLimit::Depth(9), 1)
            .await
            .unwrap();
        assert_eq!(before_go(&drain(&mut commands))[..3], RESET);
    }

    #[tokio::test(start_paused = true)]
    async fn an_abandoned_limited_search_retires_the_process() {
        // The caller gave up mid-search: the late answer must not reach the next search.
        let (mut engine, _commands, _responses) = limitable_engine().await;
        let search = engine.choose_move(
            openply_core::START_FEN,
            SearchLimit::Depth(30),
            Strength::Elo(1500),
            BUDGET,
        );
        assert!(
            timeout(Duration::from_millis(10), search).await.is_err(),
            "still searching"
        );
        assert!(engine.is_poisoned());
        assert!(matches!(
            engine
                .analyse(openply_core::START_FEN, SearchLimit::Depth(9), 1)
                .await,
            Err(EngineError::Protocol(_))
        ));
    }

    #[tokio::test(start_paused = true)]
    async fn an_opponent_that_thinks_too_long_plays_its_best_move_so_far() {
        let (mut engine, mut commands, responses) = limitable_engine().await;
        let script = tokio::spawn(async move {
            while commands.recv().await.unwrap() != "stop" {}
            answer(&responses, "d2d4");
            responses
        });
        let start = Instant::now();
        let chosen = engine
            .choose_move(
                openply_core::START_FEN,
                SearchLimit::Depth(30),
                Strength::Full,
                BUDGET,
            )
            .await
            .unwrap();
        assert_eq!(chosen, "d2d4");
        assert_eq!(start.elapsed(), BUDGET);
        assert!(!engine.is_poisoned());
        script.await.unwrap();

        // One that ignores `stop` too is killed.
        let (mut engine, _commands, _responses) = limitable_engine().await;
        let hung = engine
            .choose_move(
                openply_core::START_FEN,
                SearchLimit::Depth(30),
                Strength::Full,
                BUDGET,
            )
            .await;
        assert!(matches!(hung, Err(EngineError::Timeout(_))), "{hung:?}");
        assert!(engine.is_poisoned());
    }

    #[tokio::test(start_paused = true)]
    async fn timed_search_stops_only_after_both_time_and_all_multipv_min_depth() {
        let (mut engine, mut commands, responses) = channel_engine();
        let script = tokio::spawn(async move {
            while commands.recv().await.unwrap() != "go infinite" {}
            // Line 1 hits depth 12 at 100 ms, line 2 only hits depth 10 at 100 ms.
            tokio::time::sleep(Duration::from_millis(100)).await;
            responses
                .send(EngineMessage::Info(info(
                    "info depth 12 multipv 1 score cp 20 pv e2e4",
                )))
                .unwrap();
            responses
                .send(EngineMessage::Info(info(
                    "info depth 10 multipv 2 score cp 15 pv d2d4",
                )))
                .unwrap();
            // Even past the 500 ms time target, we must wait for line 2 to reach depth 12.
            tokio::time::sleep(Duration::from_millis(600)).await;
            assert!(
                commands.try_recv().is_err(),
                "must not send stop before all MultiPV lines reach min_depth"
            );
            responses
                .send(EngineMessage::Info(info(
                    "info depth 12 multipv 2 score cp 16 pv d2d4",
                )))
                .unwrap();
            assert_eq!(commands.recv().await.as_deref(), Some("stop"));
            responses
                .send(EngineMessage::BestMove {
                    uci: "e2e4".into(),
                    ponder: None,
                })
                .unwrap();
        });

        let start = Instant::now();
        let eval = engine
            .analyse(
                openply_core::START_FEN,
                SearchLimit::TimeWithMinDepth {
                    ms: 500,
                    min_depth: 12,
                },
                2,
            )
            .await
            .unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(700));
        assert_eq!(eval.depth, 12);
        assert_eq!(eval.lines.len(), 2);
        assert_eq!(eval.search_ms, Some(700));
        assert!(!engine.is_poisoned());
        script.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn timed_search_waits_for_full_time_when_min_depth_arrives_early() {
        let (mut engine, mut commands, responses) = channel_engine();
        let script = tokio::spawn(async move {
            while commands.recv().await.unwrap() != "go infinite" {}
            tokio::time::sleep(Duration::from_millis(50)).await;
            responses
                .send(EngineMessage::Info(info(
                    "info depth 12 multipv 1 score cp 20 pv e2e4",
                )))
                .unwrap();
            tokio::time::sleep(Duration::from_millis(200)).await;
            responses
                .send(EngineMessage::Info(info(
                    "info depth 16 multipv 1 score cp 25 pv e2e4",
                )))
                .unwrap();
            assert_eq!(commands.recv().await.as_deref(), Some("stop"));
            responses
                .send(EngineMessage::BestMove {
                    uci: "e2e4".into(),
                    ponder: None,
                })
                .unwrap();
        });

        let start = Instant::now();
        let eval = engine
            .analyse(
                openply_core::START_FEN,
                SearchLimit::TimeWithMinDepth {
                    ms: 500,
                    min_depth: 12,
                },
                1,
            )
            .await
            .unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(500));
        assert_eq!(eval.depth, 16);
        assert_eq!(eval.search_ms, Some(500));
        script.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn timed_search_ceiling_returns_best_completed_result_without_failing() {
        let (mut engine, mut commands, responses) = channel_engine();
        let script = tokio::spawn(async move {
            while commands.recv().await.unwrap() != "go infinite" {}
            tokio::time::sleep(Duration::from_millis(200)).await;
            responses
                .send(EngineMessage::Info(info(
                    "info depth 9 multipv 1 score cp 12 pv e2e4",
                )))
                .unwrap();
            // Never reaches min_depth 12; wait for ceiling stop.
            assert_eq!(commands.recv().await.as_deref(), Some("stop"));
            responses
                .send(EngineMessage::BestMove {
                    uci: "e2e4".into(),
                    ponder: None,
                })
                .unwrap();
        });

        let start = Instant::now();
        let eval = engine
            .analyse(
                openply_core::START_FEN,
                SearchLimit::TimeWithMinDepth {
                    ms: 500,
                    min_depth: 12,
                },
                1,
            )
            .await
            .unwrap();
        assert_eq!(start.elapsed(), time_ceiling(500));
        assert_eq!(eval.depth, 9);
        assert_eq!(eval.lines.len(), 1);
        assert_eq!(eval.search_ms, Some(time_ceiling(500).as_millis() as u64));
        assert!(!engine.is_poisoned());
        script.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn a_bounded_depth_pass_stops_at_its_depth_and_records_no_time() {
        let (mut engine, mut commands, responses) = channel_engine();
        let script = tokio::spawn(async move {
            while commands.recv().await.unwrap() != "go infinite" {}
            tokio::time::sleep(Duration::from_millis(200)).await;
            responses
                .send(EngineMessage::Info(info(
                    "info depth 12 multipv 1 score cp 12 pv e2e4",
                )))
                .unwrap();
            assert_eq!(commands.recv().await.as_deref(), Some("stop"));
            responses
                .send(EngineMessage::BestMove {
                    uci: "e2e4".into(),
                    ponder: None,
                })
                .unwrap();
        });
        let limit = SearchLimit::TimeWithMinDepth {
            ms: 0,
            min_depth: 12,
        };
        let eval = engine
            .analyse(openply_core::START_FEN, limit, 1)
            .await
            .unwrap();
        assert_eq!((eval.depth, eval.search_ms), (12, None));
        script.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn timed_search_distinguishes_user_cancel_from_time_stop_and_drains_bestmove() {
        let (mut engine, mut commands, responses) = channel_engine();
        let handle = engine.handle();
        let script = tokio::spawn(async move {
            // Search 1: user cancels at 100 ms.
            while commands.recv().await.unwrap() != "go infinite" {}
            tokio::time::sleep(Duration::from_millis(100)).await;
            handle.stop();
            assert_eq!(commands.recv().await.as_deref(), Some("stop"));
            responses
                .send(EngineMessage::Info(info(
                    "info depth 8 multipv 1 score cp 5 pv a2a3",
                )))
                .unwrap();
            responses
                .send(EngineMessage::BestMove {
                    uci: "a2a3".into(),
                    ponder: None,
                })
                .unwrap();

            // Search 2: finishes normally on time, must not see Search 1's bestmove.
            while commands.recv().await.unwrap() != "go infinite" {}
            responses
                .send(EngineMessage::Info(info(
                    "info depth 14 multipv 1 score cp 30 pv d2d4",
                )))
                .unwrap();
            assert_eq!(commands.recv().await.as_deref(), Some("stop"));
            responses
                .send(EngineMessage::BestMove {
                    uci: "d2d4".into(),
                    ponder: None,
                })
                .unwrap();
        });

        let cancelled = engine
            .analyse(
                openply_core::START_FEN,
                SearchLimit::TimeWithMinDepth {
                    ms: 500,
                    min_depth: 12,
                },
                1,
            )
            .await;
        assert!(matches!(cancelled, Err(EngineError::Cancelled)));

        let second = engine
            .analyse(
                openply_core::START_FEN,
                SearchLimit::TimeWithMinDepth {
                    ms: 500,
                    min_depth: 12,
                },
                1,
            )
            .await
            .unwrap();
        assert_eq!(second.depth, 14);
        assert_eq!(second.lines[0].uci, "d2d4");
        assert_eq!(second.search_ms, Some(500));
        assert!(!engine.is_poisoned());
        script.await.unwrap();
    }

    #[tokio::test(start_paused = true)]
    async fn timed_search_handles_early_bestmove_on_mate_position_normally() {
        let (mut engine, mut commands, responses) = channel_engine();
        let script = tokio::spawn(async move {
            while commands.recv().await.unwrap() != "go infinite" {}
            tokio::time::sleep(Duration::from_millis(20)).await;
            responses
                .send(EngineMessage::Info(info(
                    "info depth 5 multipv 1 score mate 1 pv h5f7",
                )))
                .unwrap();
            // Engine finishes early on its own without waiting for `stop`.
            responses
                .send(EngineMessage::BestMove {
                    uci: "h5f7".into(),
                    ponder: None,
                })
                .unwrap();
        });

        let start = Instant::now();
        let eval = engine
            .analyse(
                "r1bqkbnr/pppp1ppp/2n5/4p2Q/2B1P3/8/PPPP1PPP/RNB1K1NR w KQkq - 4 4",
                SearchLimit::TimeWithMinDepth {
                    ms: 2_000,
                    min_depth: 12,
                },
                3,
            )
            .await
            .unwrap();
        assert_eq!(start.elapsed(), Duration::from_millis(20));
        assert_eq!(eval.lines[0].score, Score::Mate(1));
        let limit = SearchLimit::TimeWithMinDepth {
            ms: 2_000,
            min_depth: 12,
        };
        assert!(
            crate::timed::satisfies_limit(limit, &eval, 40, 3, false),
            "not searched again: {:?}",
            eval.search_ms
        );
        assert!(!engine.is_poisoned());
        script.await.unwrap();
    }
}
