//! A client that speaks raw JSON-RPC lines to the server over an in-memory pipe, and an engine
//! with fixed evaluations, so no test needs Stockfish.

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use openply_core::{Backend, EngineProfile, Game, GameEvals, Line, PositionEval, Score};
use openply_engine::analyze::game_positions;
use openply_mcp::engine::{EvaluateFuture, Evaluator, Request};
use openply_mcp::server::Server;
use rmcp::ServiceExt;
use serde_json::{Value, json};
use tokio::io::{
    AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines, ReadHalf, WriteHalf,
};

/// An invented game: White drops the queen on move four and is mated.
pub const PGN: &str = "[Event \"Invented evening\"]\n[Site \"?\"]\n[Date \"2026.03.01\"]\n\
    [White \"Rook Lifter\"]\n[Black \"Pawn Storm\"]\n[Result \"0-1\"]\n[WhiteElo \"1500\"]\n\
    [BlackElo \"1540\"]\n[TimeControl \"300+0\"]\n\n\
    1. e4 {[%clk 0:04:58]} e5 {[%clk 0:04:57]} 2. Qh5 Nc6 3. Bc4 Nf6 4. Qxe5+ Nxe5 5. Bb3 Bc5 \
    6. d3 Nfg4 7. Nf3 Nxf3+ 8. Kf1 Nfxh2+ 9. Kg1 Bxf2# 0-1\n";

/// Centipawns from White's side after each half-move of [`PGN`], start position first.
const WHITE_CP: [i32; 19] = [
    30, 30, 25, 20, 10, 15, 0, -900, -905, -920, -915, -930, -960, -990, -1000, -1100, -1090,
    -1300, 0,
];

/// Evaluations as an engine would give them: the scores above, a fixed better move where the game
/// went wrong, and the played move elsewhere.
pub fn evals(game: &Game) -> GameEvals {
    let fens = game_positions(game).expect("the moves are legal");
    let positions = fens
        .iter()
        .enumerate()
        .map(|(index, fen)| {
            let Some(played) = game.moves.get(index) else {
                return PositionEval {
                    fen: fen.clone(),
                    depth: 0,
                    lines: Vec::new(),
                    source: None,
                    search_ms: None,
                };
            };
            // Before 4. Qxe5+ the queen should go home.
            let best = if index == 6 {
                "h5f3"
            } else {
                played.uci.as_str()
            };
            let cp = WHITE_CP.get(index).copied().unwrap_or(0);
            let score = Score::Cp(if index % 2 == 0 { cp } else { -cp });
            let line = Line {
                uci: best.to_string(),
                score,
                pv: vec![best.to_string()],
                depth: 12,
                nodes: None,
            };
            PositionEval {
                fen: fen.clone(),
                depth: 12,
                lines: vec![line],
                source: None,
                search_ms: None,
            }
        })
        .collect();
    GameEvals {
        game_id: game.id.clone(),
        profile: EngineProfile {
            id: "stockfish".into(),
            version: "19".into(),
            weights_hash: "test".into(),
            backend: Backend::Desktop,
            threads: 2,
            hash_mb: 512,
            skill_limit: None,
            ep_curve_version: "1".into(),
            protocol_version: 1,
        },
        positions,
    }
}

/// Answers with [`evals`], or waits for a cancel when `hang` is set.
#[derive(Default)]
pub struct FixedEngine {
    pub hang: AtomicBool,
    pub cancelled: AtomicBool,
    pub calls: AtomicUsize,
    pub running: AtomicUsize,
    pub most_running: AtomicUsize,
}

impl Evaluator for FixedEngine {
    fn evaluate<'a>(&'a self, mut request: Request<'a>) -> EvaluateFuture<'a> {
        Box::pin(async move {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let running = self.running.fetch_add(1, Ordering::SeqCst) + 1;
            self.most_running.fetch_max(running, Ordering::SeqCst);
            let total = request.game.moves.len() + 1;
            (request.report)(1, total);
            if self.hang.load(Ordering::SeqCst) {
                let _ = request.cancel.wait_for(|cancelled| *cancelled).await;
                self.cancelled.store(true, Ordering::SeqCst);
                self.running.fetch_sub(1, Ordering::SeqCst);
                return Err("the analysis was cancelled".into());
            }
            tokio::time::sleep(Duration::from_millis(30)).await;
            (request.report)(total, total);
            self.running.fetch_sub(1, Ordering::SeqCst);
            Ok(evals(request.game))
        })
    }
}

pub struct Client {
    lines: Lines<BufReader<ReadHalf<DuplexStream>>>,
    writer: WriteHalf<DuplexStream>,
    next_id: u64,
}

impl Client {
    /// A client before any message was sent.
    pub fn connect(data_dir: &Path, library: bool, engine: Arc<FixedEngine>) -> Client {
        let (ours, theirs) = tokio::io::duplex(1 << 20);
        let server = Server::new(data_dir.to_path_buf(), library, engine);
        tokio::spawn(async move {
            if let Ok(running) = server.serve(tokio::io::split(theirs)).await {
                let _ = running.waiting().await;
            }
        });
        let (reader, writer) = tokio::io::split(ours);
        Client {
            lines: BufReader::new(reader).lines(),
            writer,
            next_id: 1,
        }
    }

    /// A client after the `initialize` handshake of the 2025 protocol versions.
    pub async fn start(data_dir: &Path, library: bool, engine: Arc<FixedEngine>) -> Client {
        let mut client = Client::connect(data_dir, library, engine);
        client.initialize().await;
        client
    }

    pub async fn initialize(&mut self) -> Value {
        let answer = self
            .request(
                "initialize",
                json!({
                    "protocolVersion": "2025-11-25",
                    "capabilities": {},
                    "clientInfo": { "name": "test", "version": "1" }
                }),
            )
            .await;
        self.send(json!({ "jsonrpc": "2.0", "method": "notifications/initialized" }))
            .await;
        answer
    }

    pub async fn send(&mut self, message: Value) {
        self.writer
            .write_all(format!("{message}\n").as_bytes())
            .await
            .unwrap();
    }

    /// Sends a request without waiting; the id finds its answer.
    pub async fn post(&mut self, method: &str, params: Value) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        self.send(json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params }))
            .await;
        id
    }

    pub async fn receive(&mut self) -> Value {
        let line = tokio::time::timeout(Duration::from_secs(20), self.lines.next_line())
            .await
            .expect("an answer in time")
            .unwrap()
            .expect("the server is running");
        serde_json::from_str(&line).expect("every line is one JSON message")
    }

    pub async fn request(&mut self, method: &str, params: Value) -> Value {
        let id = self.post(method, params).await;
        loop {
            let message = self.receive().await;
            if message["id"] == id {
                return message;
            }
        }
    }

    /// The result of a tool call.
    pub async fn call(&mut self, tool: &str, arguments: Value) -> Value {
        let answer = self
            .request(
                "tools/call",
                json!({ "name": tool, "arguments": arguments }),
            )
            .await;
        assert!(answer["error"].is_null(), "{answer}");
        answer["result"].clone()
    }

    /// The data of a tool call that must succeed.
    pub async fn data(&mut self, tool: &str, arguments: Value) -> Value {
        let result = self.call(tool, arguments).await;
        assert_ne!(result["isError"], true, "{result}");
        result["structuredContent"].clone()
    }

    /// The message of a tool call that must be refused.
    pub async fn refusal(&mut self, tool: &str, arguments: Value) -> String {
        let result = self.call(tool, arguments).await;
        assert_eq!(result["isError"], true, "{result}");
        result["content"][0]["text"].as_str().unwrap().to_string()
    }
}
