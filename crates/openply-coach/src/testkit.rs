//! Test fixtures: hand-built games and analyses, so the coach tests do not depend on the grading
//! lane's producer.

use openply_core::{
    AccuracyMethod, AccuracyReport, AnalysisStatus, BlunderCause, Color, EngineProfile, Game,
    GameAnalysis, GameEvals, GameId, GameRatings, GradingContext, Line, MoveClass, MoveRecord,
    Opening, Platform, Player, PlyAnalysis, PositionEval, Pressure, Score, SideAccuracy, Source,
    Speed, SpeedOrigin, TimeControl,
};
use shakmaty::fen::Fen;
use shakmaty::san::SanPlus;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, Chess, EnPassantMode, Position};

use crate::{CoachNote, CoachReply, Span};

/// Things one ply's script can override; everything else follows from the class band.
#[derive(Debug, Clone)]
pub(crate) struct Script {
    pub ply: u16,
    pub class: MoveClass,
    pub ep_before: f64,
    pub ep_after: f64,
    pub best_uci: Option<&'static str>,
    pub best_pv: &'static [&'static str],
    /// What the engine's move would have been graded as (rules `openply-grading-4`).
    pub best_class: Option<MoveClass>,
    pub cause: Option<BlunderCause>,
    pub mate_before: Option<i32>,
    /// The score after the move, mover's point of view, when the default derivation is wrong for
    /// the test (a mate allowed, a mate let go).
    pub score_after: Option<Score>,
    pub think_ms: Option<u64>,
    pub clock_ms: Option<u64>,
    pub pressure: Option<Pressure>,
    pub motifs: &'static [&'static str],
}

impl Script {
    pub(crate) fn new(ply: u16, class: MoveClass, ep_before: f64, ep_after: f64) -> Script {
        Script {
            ply,
            class,
            ep_before,
            ep_after,
            best_uci: None,
            best_pv: &[],
            best_class: None,
            cause: None,
            mate_before: None,
            score_after: None,
            think_ms: None,
            clock_ms: None,
            pressure: None,
            motifs: &[],
        }
    }

    pub(crate) fn best(mut self, uci: &'static str, pv: &'static [&'static str]) -> Script {
        self.best_uci = Some(uci);
        self.best_pv = pv;
        self
    }

    pub(crate) fn best_class(mut self, class: MoveClass) -> Script {
        self.best_class = Some(class);
        self
    }

    pub(crate) fn cause(mut self, cause: BlunderCause) -> Script {
        self.cause = Some(cause);
        self
    }

    pub(crate) fn mate(mut self, moves: i32) -> Script {
        self.mate_before = Some(moves);
        self
    }

    pub(crate) fn score_after(mut self, score: Score) -> Script {
        self.score_after = Some(score);
        self
    }

    pub(crate) fn clock(mut self, think_ms: u64, clock_ms: u64) -> Script {
        self.think_ms = Some(think_ms);
        self.clock_ms = Some(clock_ms);
        self
    }

    pub(crate) fn pressure(mut self, pressure: Pressure) -> Script {
        self.pressure = Some(pressure);
        self
    }
}

fn time_control() -> TimeControl {
    TimeControl {
        raw: "600+0".to_string(),
        initial_ms: 600_000,
        increment_ms: 0,
        delay_ms: 0,
        delay_kind: openply_core::DelayKind::None,
        periods: Vec::new(),
        daily_seconds_per_move: None,
        speed: Some(Speed::Rapid),
        speed_origin: SpeedOrigin::Platform,
    }
}

fn engine_profile() -> EngineProfile {
    EngineProfile {
        id: "stockfish".to_string(),
        version: "17".to_string(),
        weights_hash: "test".to_string(),
        backend: openply_core::Backend::Desktop,
        threads: 1,
        hash_mb: 16,
        skill_limit: None,
        ep_curve_version: "lichess-v1".to_string(),
        protocol_version: 1,
    }
}

fn empty_accuracy() -> AccuracyReport {
    let side = SideAccuracy {
        overall: None,
        opening: None,
        middlegame: None,
        endgame: None,
    };
    AccuracyReport {
        method: AccuracyMethod::Lichess,
        white: side,
        black: side,
    }
}

/// Plays a SAN list from the start position and records the game.
pub(crate) fn game_from_san(id: &str, sans: &[&str]) -> Game {
    game_from_fen_san(id, openply_core::START_FEN, sans)
}

/// Plays a SAN list from an arbitrary position and records the game.
pub(crate) fn game_from_fen_san(id: &str, fen: &str, sans: &[&str]) -> Game {
    let mut pos: Chess = Fen::from_ascii(fen.as_bytes())
        .expect("FEN")
        .into_position(CastlingMode::Standard)
        .expect("legal FEN");
    let mut moves = Vec::new();
    for (index, san) in sans.iter().enumerate() {
        let parsed = SanPlus::from_ascii(san.as_bytes())
            .unwrap_or_else(|error| panic!("bad SAN {san}: {error}"));
        let mv = parsed
            .san
            .to_move(&pos)
            .unwrap_or_else(|error| panic!("illegal SAN {san}: {error}"));
        let uci = UciMove::from_standard(mv).to_string();
        let next = pos.clone().play(mv).unwrap();
        moves.push(MoveRecord {
            ply: index as u16 + 1,
            san: san.to_string(),
            uci,
            fen_after: Fen::from_position(&next, EnPassantMode::Legal).to_string(),
            clock_ms: None,
            think_ms: None,
        });
        pos = next;
    }
    Game {
        id: GameId(id.to_string()),
        alternate_ids: Vec::new(),
        source: Source::ChessCom,
        platform: Platform::ChessCom,
        external_id: None,
        url: None,
        white: Player {
            name: "Morphy".to_string(),
            rating: Some(1800),
            title: None,
        },
        black: Player {
            name: "Allies".to_string(),
            rating: Some(1750),
            title: None,
        },
        user_color: Some(Color::White),
        result: openply_core::GameResult::WhiteWins,
        termination: Some("Normal".to_string()),
        time_control: time_control(),
        rated: Some(false),
        started_at: None,
        initial_fen: fen.to_string(),
        moves,
        opening: Some(Opening::new(
            Some("C41".to_string()),
            "Philidor Defense".to_string(),
            Some(6),
        )),
        origin: None,
        pgn: String::new(),
        tags: Vec::new(),
        favourite: false,
        imported_at: 0,
        updated_at: 0,
    }
}

/// A graded analysis: scripted plies as given, everything else Best at the carrying score.
pub(crate) fn analysis_for(game: &Game, scripts: &[Script]) -> GameAnalysis {
    let mut white_ep = 0.5_f64;
    let mut plies = Vec::new();
    for record in &game.moves {
        let mover = game.mover_of(record.ply);
        let script = scripts.iter().find(|s| s.ply == record.ply);
        let ep_before = match script {
            Some(s) => s.ep_before,
            None => mover_ep(white_ep, mover),
        };
        let ep_after = match script {
            Some(s) => s.ep_after,
            None => mover_ep(white_ep, mover),
        };
        if script.is_some() {
            white_ep = if mover == Color::White {
                ep_after
            } else {
                1.0 - ep_after
            };
        }
        let class = script.map(|s| s.class).unwrap_or(MoveClass::Best);
        let score_before = match script.and_then(|s| s.mate_before) {
            Some(moves) => Score::Mate(moves),
            None => Score::Cp(((2.0 * ep_before - 1.0) * 400.0).round() as i32),
        };
        let score_after = match (
            script.and_then(|s| s.score_after),
            script.and_then(|s| s.mate_before),
        ) {
            (Some(score), _) => score,
            (None, Some(moves)) => Score::Mate((moves - 1).max(1)),
            (None, None) => Score::Cp(((2.0 * ep_after - 1.0) * 400.0).round() as i32),
        };
        let best_uci = script.and_then(|s| s.best_uci).map(str::to_string);
        let best_pv: Vec<String> = script
            .map(|s| s.best_pv.iter().map(|u| u.to_string()).collect())
            .unwrap_or_default();
        let ep_loss = (ep_before - ep_after).max(0.0);
        plies.push(PlyAnalysis {
            ply: record.ply,
            color: mover,
            san: record.san.clone(),
            uci: record.uci.clone(),
            phase: if record.ply <= 10 {
                openply_core::Phase::Opening
            } else if record.ply <= 26 {
                openply_core::Phase::Middlegame
            } else {
                openply_core::Phase::Endgame
            },
            score_before,
            score_after,
            ep_before,
            ep_after,
            ep_loss,
            class,
            overridden_band: None,
            turning_point: false,
            best_uci,
            best_pv,
            ep_if_best: Some(ep_before),
            think_ms: script.and_then(|s| s.think_ms),
            pressure: script.and_then(|s| s.pressure),
            motifs: script
                .map(|s| s.motifs.iter().map(|m| m.to_string()).collect())
                .unwrap_or_default(),
            blunder_cause: script.and_then(|s| s.cause),
            error_cause: None,
            sacrificed_material: 0,
            best_class: script.and_then(|s| s.best_class),
            boundary: None,
            move_accuracy: (100.0 - ep_loss * 300.0).max(0.0),
        });
    }
    GameAnalysis {
        game_id: game.id.clone(),
        profile: engine_profile(),
        grading: GradingContext {
            white_rating: game.white.rating,
            black_rating: game.black.rating,
            rules_version: "test".to_string(),
        },
        status: AnalysisStatus::Complete,
        depth: 16,
        search_ms: None,
        plies,
        accuracy: empty_accuracy(),
        alt_accuracy: empty_accuracy(),
        ratings: GameRatings {
            white: Some(1800),
            black: Some(1750),
            method: "test".to_string(),
        },
        phase_starts: [Some(11), Some(27)],
        created_at: 0,
    }
}

/// Copies the clock data from the scripts into the game records. The analysis carries think time
/// but not the clock, so the clock has to live on the game.
pub(crate) fn apply_clocks(game: &mut Game, scripts: &[Script]) {
    for record in &mut game.moves {
        if let Some(script) = scripts.iter().find(|s| s.ply == record.ply) {
            record.think_ms = script.think_ms.or(record.think_ms);
            record.clock_ms = script.clock_ms.or(record.clock_ms);
        }
    }
}

fn mover_ep(white_ep: f64, mover: Color) -> f64 {
    if mover == Color::White {
        white_ep
    } else {
        1.0 - white_ep
    }
}

/// The Opera game (Morphy, Paris 1858), 17 moves.
pub(crate) fn opera_game() -> Game {
    game_from_san(
        "chesscom:opera",
        &[
            "e4", "e5", "Nf3", "d6", "d4", "Bg4", "dxe5", "Bxf3", "Qxf3", "dxe5", "Bc4", "Nf6",
            "Qb3", "Qe7", "Nc3", "c6", "Bg5", "b5", "Nxb5", "cxb5", "Bxb5+", "Nbd7", "O-O-O",
            "Rd8", "Rxd7", "Rxd7", "Rd1", "Qe6", "Bxd7+", "Nxd7", "Qb8+", "Nxb8", "Rd8#",
        ],
    )
}

/// A hand-built grading of the Opera game: an early slip, the b5 blunder, and the two finishes.
pub(crate) fn opera_analysis(game: &Game) -> GameAnalysis {
    analysis_for(
        game,
        &[
            Script::new(6, MoveClass::Good, 0.50, 0.48),
            Script::new(12, MoveClass::Inaccuracy, 0.52, 0.45),
            Script::new(16, MoveClass::Book, 0.60, 0.60),
            Script::new(18, MoveClass::Blunder, 0.42, 0.16)
                .best("h7h6", &["h7h6", "g5f6", "e7f6"])
                .clock(2_500, 480_000)
                .pressure(Pressure::Low),
            Script::new(19, MoveClass::Brilliant, 0.80, 0.82)
                .best("c3b5", &["c3b5", "c6b5", "c4b5"]),
            Script::new(20, MoveClass::Best, 0.18, 0.18),
            Script::new(31, MoveClass::Brilliant, 0.95, 0.95)
                .best("b3b8", &["b3b8", "d7b8", "d1d8"]),
            Script::new(33, MoveClass::Best, 1.0, 1.0),
        ],
    )
}

/// What [`plain`] can read: finished spans, or a sentence that has no language yet.
pub(crate) trait Readable {
    fn read(&self) -> String;
}

impl Readable for [Span] {
    fn read(&self) -> String {
        self.iter()
            .map(|span| match span {
                Span::Text { text } => text.clone(),
                Span::Move { san, .. } => san.clone(),
                Span::Square { text, .. } => text.clone(),
                Span::Eval { text } => text.clone(),
            })
            .collect::<String>()
    }
}

impl Readable for Vec<Span> {
    fn read(&self) -> String {
        self.as_slice().read()
    }
}

impl Readable for crate::prose::Prose {
    fn read(&self) -> String {
        self.english().read()
    }
}

/// All the text of a span list, for assertions. A sentence without a language reads in English.
pub(crate) fn plain(text: &(impl Readable + ?Sized)) -> String {
    text.read()
}

/// Whether `text` states every one of `facts`. A fact is a square, a piece or a word such as
/// "passed"; `|` separates the ways a wording can put it, so a test pins what a note says and not
/// how it says it. A fact that opens the text may have its capital letter there.
pub(crate) fn says(text: &str, facts: &[&str]) -> bool {
    let opens = |way: &str| {
        let mut letters = way.chars();
        letters.next().is_some_and(|first| {
            text.strip_prefix(first.to_ascii_uppercase())
                .is_some_and(|rest| rest.starts_with(letters.as_str()))
        })
    };
    facts
        .iter()
        .all(|fact| fact.split('|').any(|way| text.contains(way) || opens(way)))
}

/// Every answer of a conversation with its depth, parents first.
pub(crate) fn walk<'a>(replies: &'a [CoachReply], visit: &mut impl FnMut(&'a CoachReply, usize)) {
    fn step<'a>(
        replies: &'a [CoachReply],
        depth: usize,
        visit: &mut impl FnMut(&'a CoachReply, usize),
    ) {
        for reply in replies {
            visit(reply, depth);
            step(&reply.next, depth + 1, visit);
        }
    }
    step(replies, 1, visit);
}

/// All the text of a note, section by section.
pub(crate) fn note_text(note: &CoachNote) -> String {
    let mut text = plain(&note.headline);
    text.push_str(&plain(&note.why));
    text.push_str(&plain(&note.better));
    text.push_str(&plain(&note.time));
    text.push_str(&plain(&note.aside));
    walk(&note.replies, &mut |reply, _| {
        text.push_str(&plain(&reply.answer));
    });
    for row in &note.deeper {
        text.push_str(&plain(row));
    }
    text
}

/// One of the real games the UI preview ships, with its stored engine lines, graded as the app grades
/// it.
pub(crate) fn preview_game(number: u8) -> (Game, GameAnalysis, GameEvals) {
    let path = format!(
        "{}/../../apps/openply/ui/fixtures/game-{number}.json",
        env!("CARGO_MANIFEST_DIR")
    );
    let json: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap();
    let plies = json["plies"].as_array().unwrap();
    let sans: Vec<&str> = plies.iter().map(|p| p["san"].as_str().unwrap()).collect();
    let mut game = game_from_san(&format!("lichess:preview-{number}"), &sans);
    let seconds = json["headers"]["TimeControl"].as_str().unwrap();
    game.time_control.initial_ms =
        seconds.split('+').next().unwrap().parse::<u64>().unwrap() * 1000;
    game.termination = json["headers"]["Termination"].as_str().map(str::to_string);
    game.result = match json["headers"]["Result"].as_str().unwrap() {
        "1-0" => openply_core::GameResult::WhiteWins,
        "0-1" => openply_core::GameResult::BlackWins,
        _ => openply_core::GameResult::Draw,
    };
    for (record, ply) in game.moves.iter_mut().zip(plies) {
        record.clock_ms = ply["clockMs"].as_u64();
        record.think_ms = ply["thinkMs"].as_u64();
    }
    let score = |line: &serde_json::Value| match line["mate"].as_i64() {
        Some(mate) => Score::Mate(mate as i32),
        None => Score::Cp(line["cp"].as_i64().unwrap_or(0) as i32),
    };
    let mut positions: Vec<PositionEval> = plies
        .iter()
        .map(|ply| {
            let fen = ply["fenBefore"].as_str().unwrap().to_string();
            let start = crate::motifs::parse_position(&fen).unwrap();
            let lines = ply["lines"].as_array().unwrap().iter().map(|line| {
                let mut at = start.clone();
                let mut pv = Vec::new();
                for san in line["pvSan"].as_array().unwrap() {
                    let san = SanPlus::from_ascii(san.as_str().unwrap().as_bytes()).unwrap();
                    let mv = san.san.to_move(&at).unwrap();
                    pv.push(UciMove::from_standard(mv).to_string());
                    at = at.play(mv).unwrap();
                }
                Line {
                    uci: line["uci"].as_str().unwrap().to_string(),
                    score: score(line),
                    pv,
                    depth: 16,
                    nodes: None,
                }
            });
            PositionEval {
                lines: lines.collect(),
                fen,
                depth: 16,
                source: None,
                search_ms: None,
            }
        })
        .collect();
    let last = plies.last().unwrap();
    let after = score(&last["evalAfter"]).negate();
    positions.push(PositionEval {
        fen: last["fenAfter"].as_str().unwrap().to_string(),
        depth: 16,
        lines: vec![Line {
            uci: String::new(),
            score: after,
            pv: Vec::new(),
            depth: 16,
            nodes: None,
        }],
        source: None,
        search_ms: None,
    });
    let evals = GameEvals {
        game_id: game.id.clone(),
        profile: engine_profile(),
        positions,
    };
    let context = GradingContext {
        white_rating: game.white.rating,
        black_rating: game.black.rating,
        rules_version: openply_analysis::RULES_VERSION.to_string(),
    };
    let analysis = openply_analysis::grade_game(
        &game,
        &evals,
        &context,
        &openply_analysis::GradeOptions::default(),
        0,
    )
    .unwrap();
    (game, analysis, evals)
}
