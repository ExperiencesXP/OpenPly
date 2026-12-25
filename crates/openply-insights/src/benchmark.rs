//! Run with OPENPLY_DATA_DIR set to a fresh temporary directory:
//! cargo test --release -p openply-insights benchmark::start -- --ignored --nocapture
//! Set INSIGHTS_BENCH=generate once, then omit it to measure a fresh process.

use crate::{FileInsights, InsightsFilter, testarchive::*, testkit::*};
use openply_core::archive::Archive;
use openply_core::{AccuracyMethod, Color, GameResult, LinkedAccount, MoveRecord, Platform};
use shakmaty::{Chess, EnPassantMode, Position, fen::Fen, san::SanPlus};
use std::time::Instant;

pub(crate) fn generate(archive: &Archive, n: usize) {
    archive
        .upsert_account(&LinkedAccount {
            platform: Platform::ChessCom,
            username: "me".into(),
            synced_until: None,
            last_sync_at: None,
            enabled: true,
            is_owner: true,
        })
        .unwrap();
    // Eight reproducible legal lines with synthetic grades. Vary ids and dates on each copy.
    let seeds: Vec<_> = (0..8)
        .map(|i| {
            let mut rng = Rng(1234 + i);
            let mut game = real_game(
                i as usize,
                if i % 2 == 0 {
                    Color::White
                } else {
                    Color::Black
                },
                if i % 3 == 0 {
                    GameResult::WhiteWins
                } else {
                    GameResult::BlackWins
                },
                "resignation",
                &format!("Opening {i}"),
                T0,
            );
            let mut pos = Chess::default();
            for ply in 1..=58 + i as u16 * 3 {
                let moves = pos.legal_moves();
                if moves.is_empty() {
                    break;
                }
                let mv = moves[(rng.next_f64() * moves.len() as f64) as usize];
                let san = SanPlus::from_move_and_play_unchecked(&mut pos, mv).to_string();
                game.moves.push(MoveRecord {
                    ply,
                    san,
                    uci: mv.to_uci(shakmaty::CastlingMode::Standard).to_string(),
                    fen_after: Fen::from_position(&pos, EnPassantMode::Legal).to_string(),
                    clock_ms: Some(180_000 - 1800 * u64::from(ply)),
                    think_ms: Some(3600),
                });
            }
            let mut analysis =
                real_analysis(&game, &plies(&mut rng, &Profile::default(), 0.8), 80.0);
            analysis.plies.truncate(game.moves.len());
            for (p, m) in analysis.plies.iter_mut().zip(&game.moves) {
                p.san = m.san.clone();
                p.uci = m.uci.clone();
                p.best_uci = Some(m.uci.clone());
                p.best_pv = vec![m.uci.clone()];
            }
            (game, analysis)
        })
        .collect();
    for i in 0..n {
        let (mut game, mut analysis) = seeds[i % 8].clone();
        game.external_id = Some(i.to_string());
        game.id.0 = format!("chesscom:{i}");
        game.started_at = Some(T0 + i as i64 * 3_600_000);
        analysis.game_id = game.id.clone();
        archive.upsert_game(&game).unwrap();
        archive.put_analysis(&analysis).unwrap();
    }
}

#[test]
#[ignore = "release benchmark on a disposable synthetic archive"]
fn start() {
    let dir = std::path::PathBuf::from(std::env::var_os("OPENPLY_DATA_DIR").unwrap());
    let path = dir.join("insights-benchmark.sqlite");
    let n = std::env::var("INSIGHTS_GAMES").map_or(10_000, |s| s.parse().unwrap());
    if std::env::var("INSIGHTS_BENCH").as_deref() == Ok("generate") {
        assert!(!path.exists());
        generate(&Archive::open(&path).unwrap(), n);
        println!("{} bytes", path.metadata().unwrap().len());
        return;
    }
    assert!(path.exists());
    let cache = FileInsights::new(&path);
    for (label, color) in [
        ("first", None),
        ("repeat", None),
        ("filter", Some(Color::White)),
    ] {
        let filter = InsightsFilter {
            color,
            ..Default::default()
        };
        let t = Instant::now();
        let mut scan = None;
        let mut loaded = None;
        let report = cache
            .report(&filter, AccuracyMethod::Lichess, T0, |done, total| {
                if done == 0 {
                    scan = Some(t.elapsed());
                }
                if done == total {
                    loaded = Some(t.elapsed());
                }
            })
            .unwrap();
        let elapsed = t.elapsed();
        if let (Some(scan), Some(loaded)) = (scan, loaded) {
            println!(
                "scan {scan:?}, facts {:?}, commit + report {:?}",
                loaded - scan,
                elapsed - loaded
            );
        }
        if color.is_none() {
            assert_eq!(report.games_analysed as usize, n);
        }
        let wire = serde_json::to_vec(&report).unwrap();
        println!(
            "{label} {elapsed:?}, JSON {:?} ({} bytes), {:?}",
            t.elapsed() - elapsed,
            wire.len(),
            cache.stats()
        );
    }
}
