//! Builds a played game and a stored grading from SAN, with per-ply class overrides, so each rule
//! can be exercised on a real position.

use openply_core::{
    AccuracyMethod, AccuracyReport, AnalysisStatus, Backend, BlunderCause, Color, DelayKind,
    EngineProfile, Game, GameAnalysis, GameId, GameRatings, GameResult, GradingContext, MoveClass,
    MoveRecord, Phase, Platform, Player, PlyAnalysis, Score, SideAccuracy, Source, SpeedOrigin,
    TimeControl,
};
use shakmaty::fen::Fen;
use shakmaty::san::San;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Position};

use crate::{GamePrinciples, PrincipleId, PrincipleResult, evaluate_with_window};

pub const FEN_START: &str = "rnbqkbnr/pppppppp/8/8/8/8/PPPPPPPP/RNBQKBNR w KQkq - 0 1";

/// One played game: moves in SAN from `fen`, grades keyed by ply.
pub struct Scenario {
    pub fen: &'static str,
    pub sans: Vec<&'static str>,
    /// `(ply, class, ep_loss)`. Every other ply is `Good` with a small loss.
    pub marks: Vec<(u16, MoveClass, f64)>,
    pub causes: Vec<(u16, BlunderCause)>,
    /// Plies the grading calls the opening (the rest is middlegame).
    pub opening_plies: u16,
    /// Plies always counted as the opening by develop, centre and castle.
    pub window: u16,
}

impl Scenario {
    pub fn opening(sans: &[&'static str]) -> Scenario {
        Scenario {
            fen: FEN_START,
            sans: sans.to_vec(),
            marks: Vec::new(),
            causes: Vec::new(),
            opening_plies: 12,
            window: 16,
        }
    }

    /// A middlegame position: the whole scenario is graded as middlegame and the opening window
    /// is empty.
    pub fn middlegame(fen: &'static str, sans: &[&'static str]) -> Scenario {
        Scenario {
            fen,
            sans: sans.to_vec(),
            marks: Vec::new(),
            causes: Vec::new(),
            opening_plies: 0,
            window: 0,
        }
    }

    pub fn mark(mut self, ply: u16, class: MoveClass) -> Scenario {
        let loss = match class {
            MoveClass::Inaccuracy => 0.06,
            MoveClass::Mistake | MoveClass::Miss => 0.15,
            MoveClass::Blunder => 0.35,
            _ => 0.01,
        };
        self.marks.push((ply, class, loss));
        self
    }

    pub fn cause(mut self, ply: u16, cause: BlunderCause) -> Scenario {
        self.causes.push((ply, cause));
        self
    }

    pub fn game(&self) -> Game {
        let fen: Fen = self.fen.parse().expect("fen");
        let mut pos: Chess = fen
            .into_position(CastlingMode::Standard)
            .expect("legal position");
        let mut moves = Vec::new();
        for (index, san) in self.sans.iter().enumerate() {
            let parsed: San = san.parse().unwrap_or_else(|_| panic!("san {san}"));
            let mv = parsed
                .to_move(&pos)
                .unwrap_or_else(|e| panic!("illegal {san} at ply {}: {e}", index + 1));
            let uci = UciMove::from_move(mv, CastlingMode::Standard).to_string();
            pos = pos.play(mv).expect("play");
            moves.push(MoveRecord {
                ply: index as u16 + 1,
                san: san.to_string(),
                uci,
                fen_after: Fen::from_position(&pos, EnPassantMode::Legal).to_string(),
                clock_ms: None,
                think_ms: None,
            });
        }
        Game {
            id: GameId("pgn:test".into()),
            alternate_ids: vec![],
            source: Source::Pgn,
            platform: Platform::Unknown,
            external_id: None,
            url: None,
            white: Player {
                name: "White".into(),
                rating: None,
                title: None,
            },
            black: Player {
                name: "Black".into(),
                rating: None,
                title: None,
            },
            user_color: Some(Color::White),
            result: GameResult::Unknown,
            termination: None,
            time_control: TimeControl {
                raw: "-".into(),
                initial_ms: 0,
                increment_ms: 0,
                delay_ms: 0,
                delay_kind: DelayKind::None,
                periods: vec![],
                daily_seconds_per_move: None,
                speed: None,
                speed_origin: SpeedOrigin::Derived,
            },
            rated: None,
            started_at: None,
            initial_fen: self.fen.to_string(),
            moves,
            opening: None,
            origin: None,
            pgn: String::new(),
            tags: vec![],
            favourite: false,
            imported_at: 0,
            updated_at: 0,
        }
    }

    pub fn analysis(&self, game: &Game) -> GameAnalysis {
        let first = game.side_to_move_at_start();
        let plies = game
            .moves
            .iter()
            .map(|m| {
                let mark = self.marks.iter().find(|(ply, ..)| *ply == m.ply);
                let (class, loss) = mark.map_or((MoveClass::Good, 0.01), |&(_, c, l)| (c, l));
                let color = if m.ply % 2 == 1 { first } else { first.other() };
                PlyAnalysis {
                    ply: m.ply,
                    color,
                    san: m.san.clone(),
                    uci: m.uci.clone(),
                    phase: if m.ply <= self.opening_plies {
                        Phase::Opening
                    } else {
                        Phase::Middlegame
                    },
                    score_before: Score::Cp(0),
                    score_after: Score::Cp(0),
                    ep_before: 0.5,
                    ep_after: 0.5 - loss,
                    ep_loss: loss,
                    class,
                    overridden_band: None,
                    turning_point: false,
                    best_uci: None,
                    best_pv: vec![],
                    ep_if_best: None,
                    think_ms: None,
                    pressure: None,
                    motifs: vec![],
                    blunder_cause: self
                        .causes
                        .iter()
                        .find(|(ply, _)| *ply == m.ply)
                        .map(|(_, c)| *c),
                    error_cause: None,
                    sacrificed_material: 0,
                    best_class: None,
                    boundary: None,
                    move_accuracy: 90.0,
                }
            })
            .collect();
        let side = SideAccuracy {
            overall: None,
            opening: None,
            middlegame: None,
            endgame: None,
        };
        let report = AccuracyReport {
            method: AccuracyMethod::Lichess,
            white: side,
            black: side,
        };
        GameAnalysis {
            game_id: game.id.clone(),
            profile: EngineProfile {
                id: "stockfish".into(),
                version: "18".into(),
                weights_hash: "w".into(),
                backend: Backend::Desktop,
                threads: 1,
                hash_mb: 16,
                skill_limit: None,
                ep_curve_version: "1".into(),
                protocol_version: 1,
            },
            grading: GradingContext {
                white_rating: None,
                black_rating: None,
                rules_version: "test".into(),
            },
            status: AnalysisStatus::Complete,
            depth: 18,
            search_ms: None,
            plies,
            accuracy: report,
            alt_accuracy: AccuracyReport {
                method: AccuracyMethod::ChessComStyle,
                ..report
            },
            ratings: GameRatings {
                white: None,
                black: None,
                method: "test".into(),
            },
            phase_starts: [None, None],
            created_at: 0,
        }
    }

    pub fn run(&self) -> GamePrinciples {
        let game = self.game();
        evaluate_with_window(&game, &self.analysis(&game), self.window)
    }
}

pub fn rule(p: &GamePrinciples, color: Color, id: PrincipleId) -> &PrincipleResult {
    let side = if color == Color::White {
        &p.white
    } else {
        &p.black
    };
    side.iter().find(|r| r.id == id).expect("rule present")
}
