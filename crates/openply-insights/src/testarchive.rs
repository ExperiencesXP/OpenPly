//! A real in-memory SQLite archive of synthetic games, for the loader and golden tests.

use openply_core::archive::Archive;
use openply_core::{
    AccuracyMethod, AccuracyReport, AnalysisStatus, Backend, Color, DelayKind, EngineProfile, Game,
    GameAnalysis, GameId, GameRatings, GameResult, GradingContext, LinkedAccount, MoveClass, Phase,
    Platform, Player, PlyAnalysis, Score, SideAccuracy, Source, Speed, SpeedOrigin, TimeControl,
};

use crate::model::PlyFacts;
use crate::testkit::*;

pub fn real_game(
    i: usize,
    color: Color,
    result: GameResult,
    termination: &str,
    opening: &str,
    started_at: i64,
) -> Game {
    let me = Player {
        name: "me".into(),
        rating: Some(1500),
        title: None,
    };
    let them = Player {
        name: format!("opp{i}"),
        rating: Some(1480),
        title: None,
    };
    let (white, black) = if color == Color::White {
        (me, them)
    } else {
        (them, me)
    };
    Game {
        id: GameId(format!("chesscom:{}", 1_000_000 + i)),
        alternate_ids: vec![],
        source: Source::ChessCom,
        platform: Platform::ChessCom,
        external_id: Some((1_000_000 + i).to_string()),
        url: None,
        white,
        black,
        user_color: Some(color),
        result,
        termination: Some(termination.into()),
        time_control: TimeControl {
            raw: "180+0".into(),
            initial_ms: 180_000,
            increment_ms: 0,
            delay_ms: 0,
            delay_kind: DelayKind::None,
            periods: vec![],
            daily_seconds_per_move: None,
            speed: Some(Speed::Blitz),
            speed_origin: SpeedOrigin::Platform,
        },
        rated: Some(true),
        started_at: Some(started_at),
        initial_fen: openply_core::START_FEN.into(),
        moves: vec![],
        opening: Some(openply_core::Opening::new(
            Some("B01".into()),
            opening.into(),
            Some(6),
        )),
        origin: None,
        pgn: format!("[Event \"t{i}\"]\n\n*\n"),
        tags: vec![],
        favourite: false,
        imported_at: started_at,
        updated_at: started_at,
    }
}

pub fn real_analysis(game: &Game, mine: &[PlyFacts], accuracy: f64) -> GameAnalysis {
    let color = game.user_color.unwrap_or(Color::White);
    let profile = EngineProfile {
        id: "stockfish".into(),
        version: "18".into(),
        weights_hash: "w".into(),
        backend: Backend::Desktop,
        threads: 2,
        hash_mb: 64,
        skill_limit: None,
        ep_curve_version: "1".into(),
        protocol_version: 1,
    };
    let ply = |n: u16, c: Color, f: Option<&PlyFacts>| PlyAnalysis {
        ply: n,
        color: c,
        san: "e4".into(),
        uci: "e2e4".into(),
        phase: f.map_or(Phase::Middlegame, |f| f.phase),
        score_before: Score::Cp(0),
        score_after: Score::Cp(0),
        ep_before: f.map_or(0.5, |f| f.ep_before),
        ep_after: f.map_or(0.5, |f| f.ep_after),
        ep_loss: f.map_or(0.0, |f| f.ep_loss),
        class: f.map_or(MoveClass::Good, |f| f.class),
        overridden_band: None,
        turning_point: false,
        best_uci: None,
        best_pv: vec![],
        ep_if_best: None,
        think_ms: f.and_then(|f| f.think_ms),
        pressure: f.and_then(|f| f.pressure),
        motifs: vec![],
        blunder_cause: f.and_then(|f| f.cause),
        error_cause: None,
        sacrificed_material: 0,
        best_class: None,
        boundary: None,
        move_accuracy: 90.0,
    };
    let mut plies = Vec::new();
    for (k, m) in mine.iter().enumerate() {
        let k = k as u16;
        let (mine_ply, theirs_ply) = if color == Color::White {
            (2 * k + 1, 2 * k + 2)
        } else {
            (2 * k + 2, 2 * k + 1)
        };
        let a = ply(mine_ply, color, Some(m));
        let b = ply(theirs_ply, color.other(), None);
        if color == Color::White {
            plies.push(a);
            plies.push(b);
        } else {
            plies.push(b);
            plies.push(a);
        }
    }
    let side = |acc: f64| SideAccuracy {
        overall: Some(acc),
        opening: Some(acc),
        middlegame: Some(acc),
        endgame: Some(acc),
    };
    let report = |method| AccuracyReport {
        method,
        white: side(if color == Color::White {
            accuracy
        } else {
            70.0
        }),
        black: side(if color == Color::Black {
            accuracy
        } else {
            70.0
        }),
    };
    GameAnalysis {
        game_id: game.id.clone(),
        profile,
        grading: GradingContext {
            white_rating: game.white.rating,
            black_rating: game.black.rating,
            rules_version: "test".into(),
        },
        status: AnalysisStatus::Complete,
        depth: 12,
        search_ms: None,
        plies,
        accuracy: report(AccuracyMethod::Lichess),
        alt_accuracy: report(AccuracyMethod::ChessComStyle),
        ratings: GameRatings {
            white: None,
            black: None,
            method: "t".into(),
        },
        phase_starts: [None, None],
        created_at: game.imported_at,
    }
}

/// An in-memory archive of `n` games over roughly a year, three in four analysed.
pub fn archive_of(n: usize, seed: u64) -> Archive {
    let archive = Archive::open_in_memory().expect("archive");
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "me".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .expect("owner account");
    let mut rng = Rng(seed);
    let openings = [
        "Italian Game",
        "Sicilian Defense",
        "French Defense",
        "Queen's Gambit",
        "London System",
        "Scandinavian Defense",
    ];
    for i in 0..n {
        let color = if i % 2 == 0 {
            Color::White
        } else {
            Color::Black
        };
        let name = openings[i % openings.len()];
        // The Scandinavian is the planted weak spot; the rest are even.
        let p_win = if name == "Scandinavian Defense" {
            0.08
        } else {
            0.5
        };
        let won = rng.chance(p_win);
        let (result, termination) = match (won, color) {
            (true, Color::White) => (GameResult::WhiteWins, "won by checkmate"),
            (true, Color::Black) => (GameResult::BlackWins, "won by checkmate"),
            (false, Color::White) => (
                GameResult::BlackWins,
                if rng.chance(0.3) {
                    "won on time"
                } else {
                    "won by resignation"
                },
            ),
            (false, Color::Black) => (
                GameResult::WhiteWins,
                if rng.chance(0.3) {
                    "won on time"
                } else {
                    "won by resignation"
                },
            ),
        };
        let day = (i * 365 / n.max(1)) as i64;
        let game = real_game(
            i,
            color,
            result,
            termination,
            name,
            T0 + day * DAY + (i as i64 % 24) * 3_600_000,
        );
        archive.upsert_game(&game).expect("insert");
        if i % 4 != 3 {
            let profile = Profile {
                accuracy: 70.0 + (i as f64 / n as f64) * 8.0,
                ..Profile::default()
            };
            let mine = plies(&mut rng, &profile, 0.5);
            archive
                .put_analysis(&real_analysis(&game, &mine, profile.accuracy))
                .expect("analysis");
        }
    }
    archive
}
