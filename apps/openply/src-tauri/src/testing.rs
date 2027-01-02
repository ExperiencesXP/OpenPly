//! Fixtures shared by the app crate's unit tests: one real short game (Fool's mate), synthetic
//! engine evals for it, the real grading pipeline over those evals, and a temp archive holding the
//! result. Test-only.

use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::archive::Archive;
use openply_core::{
    Backend, Color, DelayKind, EngineProfile, Game, GameAnalysis, GameEvals, GameId, GameResult,
    GradingContext, Line, LinkedAccount, MoveRecord, Platform, Player, PositionEval, Score, Source,
    Speed, SpeedOrigin, TimeControl,
};
use openply_engine::analyze::game_positions;

pub const WHITE: &str = "Thibault";
pub const BLACK: &str = "example_player";

pub fn now_ms() -> i64 {
    1_763_000_000_000
}

pub fn profile() -> EngineProfile {
    EngineProfile {
        id: "stockfish".into(),
        version: "18".into(),
        weights_hash: "test-weights".into(),
        backend: Backend::Desktop,
        threads: 2,
        hash_mb: 512,
        skill_limit: None,
        ep_curve_version: "1".into(),
        protocol_version: 1,
    }
}

/// Fool's mate: 1. f3 e5 2. g4 Qh4#. Four plies, a real mate, real FENs.
pub fn game() -> Game {
    let moves = [
        (
            "f3",
            "f2f3",
            "rnbqkbnr/pppppppp/8/8/8/5P2/PPPPP1PP/RNBQKBNR b KQkq - 0 1",
        ),
        (
            "e5",
            "e7e5",
            "rnbqkbnr/pppp1ppp/8/4p3/8/5P2/PPPPP1PP/RNBQKBNR w KQkq - 0 2",
        ),
        (
            "g4",
            "g2g4",
            "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2",
        ),
        (
            "Qh4#",
            "d8h4",
            "rnb1kbnr/pppp1ppp/8/4p3/6Pq/5P2/PPPPP2P/RNBQKBNR w KQkq - 1 3",
        ),
    ];
    let clock = [178_000u64, 177_500, 174_000, 173_200];
    Game {
        id: GameId("chesscom:147216241252".into()),
        alternate_ids: vec!["pgn:0123456789abcdef".into()],
        source: Source::ChessCom,
        platform: Platform::ChessCom,
        external_id: Some("147216241252".into()),
        url: Some("https://www.chess.com/game/live/147216241252".into()),
        white: Player {
            name: WHITE.into(),
            rating: Some(1500),
            title: None,
        },
        black: Player {
            name: BLACK.into(),
            rating: Some(1600),
            title: None,
        },
        user_color: Some(Color::White),
        result: GameResult::BlackWins,
        termination: Some("Thibault won by checkmate".into()),
        time_control: TimeControl {
            raw: "180+0".into(),
            initial_ms: 180_000,
            increment_ms: 0,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: Vec::new(),
            daily_seconds_per_move: None,
            speed: Some(Speed::Blitz),
            speed_origin: SpeedOrigin::Platform,
        },
        rated: Some(true),
        started_at: Some(now_ms() - 600_000),
        initial_fen: openply_core::START_FEN.to_string(),
        moves: moves
            .iter()
            .enumerate()
            .map(|(index, (san, uci, fen_after))| MoveRecord {
                ply: index as u16 + 1,
                san: (*san).into(),
                uci: (*uci).into(),
                fen_after: (*fen_after).into(),
                clock_ms: clock.get(index).copied(),
                think_ms: clock.get(index).map(|_| 1_200),
            })
            .collect(),
        opening: None,
        origin: None,
        pgn: "[Event \"Test\"]\n\n1. f3 e5 2. g4 Qh4# 0-1\n".into(),
        tags: vec!["mate".into()],
        favourite: false,
        imported_at: now_ms(),
        updated_at: now_ms(),
    }
}

/// Synthetic engine output for [`game`]: every played move is the engine's first choice, at depth
/// 12, so grading runs the real pipeline over a real game. The final (mate) position has no line,
/// which the grader tolerates because it is terminal.
pub fn evals(game: &Game) -> GameEvals {
    let fens = game_positions(game).expect("fixture moves are legal");
    let positions = fens
        .iter()
        .enumerate()
        .map(|(index, fen)| {
            let terminal = index + 1 == fens.len();
            let lines = if terminal {
                Vec::new()
            } else {
                let uci = game
                    .moves
                    .get(index)
                    .map(|record| record.uci.clone())
                    .unwrap_or_default();
                vec![Line {
                    uci: uci.clone(),
                    score: Score::Cp(25),
                    pv: vec![uci],
                    depth: 12,
                    nodes: None,
                }]
            };
            PositionEval {
                fen: fen.clone(),
                depth: if terminal { 0 } else { 12 },
                lines,
                source: None,
                search_ms: None,
            }
        })
        .collect();
    GameEvals {
        game_id: game.id.clone(),
        profile: profile(),
        positions,
    }
}

pub fn analysed_fixture() -> (Game, GameEvals) {
    let game = game();
    let evals = evals(&game);
    (game, evals)
}

pub fn context(game: &Game) -> GradingContext {
    GradingContext {
        white_rating: game.white.rating,
        black_rating: game.black.rating,
        rules_version: RULES_VERSION.to_string(),
    }
}

/// Grade the fixture through the real grading crate.
pub fn grade(game: &Game, evals: &GameEvals) -> GameAnalysis {
    grade_game(
        game,
        evals,
        &context(game),
        &GradeOptions::default(),
        now_ms(),
    )
    .expect("the fixture game grades")
}

/// An archive last opened by 0.2.0 with one damaged page. Opening it works, and a whole copy fails.
pub fn uncopyable_archive(dir: &std::path::Path) -> std::path::PathBuf {
    let path = dir.join("openply.sqlite");
    drop(Archive::open(&path).expect("open archive"));
    let conn = rusqlite::Connection::open(&path).expect("open archive");
    conn.execute_batch(
        "CREATE TABLE damaged (x); INSERT INTO damaged VALUES (zeroblob(100000));
         PRAGMA user_version = 16;",
    )
    .expect("add a table");
    let (page, size): (u32, u32) = conn
        .query_row(
            "SELECT rootpage, page_size FROM sqlite_master, pragma_page_size
             WHERE name = 'damaged'",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .expect("find its page");
    drop(conn);
    let mut bytes = std::fs::read(&path).expect("read archive");
    let (page, size) = (page as usize, size as usize);
    bytes[(page - 1) * size..page * size].fill(0xff);
    std::fs::write(&path, bytes).expect("damage the page");
    path
}

/// Damages every stored record of `table`, so that reading one fails.
pub fn damage_records(archive: &std::path::Path, table: &str) {
    let changed = rusqlite::Connection::open(archive)
        .expect("open archive")
        .execute(&format!("UPDATE {table} SET json = '{{'"), [])
        .expect("damage the records");
    assert!(changed > 0, "{table} holds a record");
}

/// An archive containing the fixture game, its evals and its graded analysis.
pub fn archive_with_analysis() -> (tempfile::TempDir, Archive, Game, GameAnalysis) {
    let dir = tempfile::tempdir().expect("temp dir");
    let archive = Archive::open(&dir.path().join("openply.sqlite")).expect("open archive");
    let (game, evals) = analysed_fixture();
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: WHITE.into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .expect("store owner account");
    archive.upsert_game(&game).expect("store game");
    archive.put_evals(&evals).expect("store evals");
    let analysis = grade(&game, &evals);
    archive.put_analysis(&analysis).expect("store analysis");
    (dir, archive, game, analysis)
}
