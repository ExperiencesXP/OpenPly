//! The loader against a real SQLite archive, plus the golden snapshot.

use std::time::Instant;

use openply_core::{AccuracyMethod, Color, GameResult, Platform};

use crate::model::*;
use crate::testarchive::*;
use crate::testkit::*;
use crate::{ArchiveReader, insights};

const NOW: i64 = T0 + 400 * DAY;

fn report_for(archive: &openply_core::archive::Archive, filter: &InsightsFilter) -> InsightsReport {
    insights(archive, filter, AccuracyMethod::Lichess, NOW).expect("report")
}

#[test]
fn practice_games_stay_out_of_insights_and_the_archive_total() {
    let archive = archive_of(40, 5);
    let first = archive.list_games(&Default::default()).unwrap()[0]
        .id
        .clone();
    let mut game = archive.get_game(&first).unwrap().unwrap();
    game.tags = vec!["Practice".to_string()]; // case-insensitive match
    archive.upsert_game(&game).unwrap();
    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.games_considered, 39);
    assert_eq!(report.archive_total, 39);
    assert!(
        !report
            .claims
            .iter()
            .any(|claim| claim.game_ids.contains(&first.as_str().to_string()))
    );
}

#[test]
fn the_loader_reads_facts_straight_from_the_archive() {
    let archive = archive_of(40, 5);
    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.games_considered, 40);
    assert_eq!(report.archive_total, 40);
    assert_eq!(report.games_analysed, 30);
    assert_eq!(report.unanalysed_ids.len(), 10);
    assert_eq!(report.games_unattributed, 0);
    assert!(report.summary.mean_accuracy.is_some());
    assert_eq!(
        report.summary.wins + report.summary.draws + report.summary.losses,
        40
    );
}

#[test]
fn filters_reach_the_archive_query() {
    let archive = archive_of(60, 6);
    let white = report_for(
        &archive,
        &InsightsFilter {
            color: Some(Color::White),
            ..InsightsFilter::default()
        },
    );
    assert_eq!(white.games_considered, 30);
    assert_eq!(
        white.archive_total, 60,
        "the archive total ignores the filter"
    );
    let none = report_for(
        &archive,
        &InsightsFilter {
            platform: Some(Platform::Lichess),
            ..InsightsFilter::default()
        },
    );
    assert_eq!(none.games_considered, 0);
    let since = report_for(
        &archive,
        &InsightsFilter {
            since_ms: Some(T0 + 300 * DAY),
            ..InsightsFilter::default()
        },
    );
    assert!(since.games_considered > 0 && since.games_considered < 60);
}

#[test]
fn games_of_unknown_side_are_counted_but_not_attributed() {
    let archive = archive_of(10, 7);
    let mut g = real_game(
        999,
        Color::White,
        GameResult::WhiteWins,
        "won",
        "Italian Game",
        T0,
    );
    g.user_color = None;
    archive.upsert_game(&g).unwrap();
    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.games_considered, 10);
    assert_eq!(report.games_unattributed, 1);
    assert_eq!(report.archive_total, 11);
}

#[test]
fn losses_on_time_come_from_the_termination() {
    let archive = archive_of(80, 8);
    let report = report_for(&archive, &InsightsFilter::default());
    // About 30% of the losses are "won on time" by the opponent.
    let t = &report.trends.time;
    assert!(
        t.losses > 20 && t.losses_on_time > 3 && t.losses_on_time < t.losses,
        "{t:?}"
    );
}

#[test]
fn the_chess_com_style_accuracy_can_be_chosen() {
    let archive = archive_of(30, 9);
    let a = insights(
        &archive,
        &InsightsFilter::default(),
        AccuracyMethod::Lichess,
        NOW,
    )
    .unwrap();
    let b = insights(
        &archive,
        &InsightsFilter::default(),
        AccuracyMethod::ChessComStyle,
        NOW,
    )
    .unwrap();
    assert!(a.summary.mean_accuracy.is_some() && b.summary.mean_accuracy.is_some());
}

#[test]
fn a_few_hundred_games_compute_quickly() {
    let archive = archive_of(600, 10);
    let t = Instant::now();
    let report = report_for(&archive, &InsightsFilter::default());
    let ms = t.elapsed().as_millis();
    eprintln!(
        "insights over {} games ({} analysed): {ms} ms, {} claims",
        report.games_considered,
        report.games_analysed,
        report.claims.len()
    );
    assert_eq!(report.games_considered, 600);
    // Generous bound for a debug build on a loaded machine; release is several times faster.
    assert!(ms < 5000, "{ms} ms");
}

#[test]
fn the_golden_report_for_the_fixture_archive_is_stable() {
    let archive = archive_of(240, 42);
    let report = report_for(&archive, &InsightsFilter::default());
    let snapshot: Vec<serde_json::Value> = report
        .claims
        .iter()
        .map(|c| {
            serde_json::json!({
                "id": c.id,
                "status": c.status,
                "kind": c.kind,
                "n": c.n,
                "effect": (c.effect * 1000.0).round() / 1000.0,
                "games": c.game_ids.len(),
                "focus": c.focus_rank,
            })
        })
        .collect();
    let got = serde_json::to_string_pretty(&serde_json::json!({
        "considered": report.games_considered,
        "analysed": report.games_analysed,
        "claims": snapshot,
    }))
    .unwrap();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/golden/fixture_archive.json");
    if std::env::var("OPENPLY_UPDATE_GOLDEN").is_ok() || !path.exists() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(&path, &got).unwrap();
    }
    let want = std::fs::read_to_string(&path)
        .unwrap()
        .replace("\r\n", "\n");
    assert_eq!(
        got, want,
        "golden changed; rerun with OPENPLY_UPDATE_GOLDEN=1 if intended"
    );
}

#[test]
fn the_planted_weakness_is_found_in_the_fixture_archive() {
    let archive = archive_of(240, 42);
    let report = report_for(&archive, &InsightsFilter::default());
    assert!(
        report
            .claims
            .iter()
            .any(|c| c.id.contains("scandinavian-defense")),
        "{:?}",
        report.claims.iter().map(|c| &c.id).collect::<Vec<_>>()
    );
}

#[test]
fn the_reader_trait_is_object_safe() {
    let archive = archive_of(3, 1);
    let reader: &dyn ArchiveReader = &archive;
    assert_eq!(reader.count().unwrap(), 3);
}
