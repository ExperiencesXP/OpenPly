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
fn loader_excludes_practice_games_via_query_without_listing_them() {
    use openply_core::archive::{Archive, GameQuery, GameRevision, GameSummary};
    use openply_core::{Game, GameAnalysis, GameId};
    use std::cell::RefCell;

    struct Spy<'a> {
        archive: &'a Archive,
        list_queries: RefCell<Vec<GameQuery>>,
        rev_queries: RefCell<Vec<GameQuery>>,
    }
    impl ArchiveReader for Spy<'_> {
        fn list(&self, query: &GameQuery) -> openply_core::Result<Vec<GameSummary>> {
            self.list_queries.borrow_mut().push(query.clone());
            self.archive.list(query)
        }
        fn list_with_revisions(
            &self,
            query: &GameQuery,
        ) -> openply_core::Result<Vec<(GameSummary, Option<GameRevision>)>> {
            self.rev_queries.borrow_mut().push(query.clone());
            self.archive.list_with_revisions(query)
        }
        fn game(&self, id: &GameId) -> openply_core::Result<Option<Game>> {
            self.archive.game(id)
        }
        fn analysis(&self, id: &GameId) -> openply_core::Result<Option<GameAnalysis>> {
            self.archive.analysis(id)
        }
        fn count(&self) -> openply_core::Result<u64> {
            self.archive.count()
        }
        fn count_matching(&self, query: &GameQuery) -> openply_core::Result<u64> {
            self.archive.count_matching(query)
        }
    }

    let archive = archive_of(12, 5);
    let practice_id = archive.list_games(&Default::default()).unwrap()[0]
        .id
        .clone();
    let mut practice = archive.get_game(&practice_id).unwrap().unwrap();
    practice.tags = vec!["Practice".to_string()];
    archive.upsert_game(&practice).unwrap();

    let spy = Spy {
        archive: &archive,
        list_queries: RefCell::new(Vec::new()),
        rev_queries: RefCell::new(Vec::new()),
    };
    let full = insights(
        &spy,
        &InsightsFilter::default(),
        AccuracyMethod::Lichess,
        NOW,
    )
    .unwrap();
    assert_eq!(full.games_considered, 11);
    assert_eq!(full.archive_total, 11);

    let white = insights(
        &spy,
        &InsightsFilter {
            color: Some(Color::White),
            ..InsightsFilter::default()
        },
        AccuracyMethod::Lichess,
        NOW,
    )
    .unwrap();
    assert_eq!(white.archive_total, 11);

    assert!(
        spy.list_queries.borrow().is_empty(),
        "loader must not call list() to fetch practice ids"
    );
    assert!(
        spy.rev_queries
            .borrow()
            .iter()
            .all(|q| q.exclude_tag.as_deref() == Some("practice"))
    );
}

#[test]
fn the_loader_reads_facts_straight_from_the_archive() {
    let archive = archive_of(40, 5);
    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.games_considered, 40);
    assert_eq!(report.archive_total, 40);
    assert_eq!(report.games_analysed, 30);
    assert_eq!(
        report.analysis_depths,
        [AnalysisDepthCount {
            depth: 12,
            games: 30,
        }]
    );
    assert_eq!(report.unanalysed_ids.len(), 10);
    assert_eq!(report.games_unattributed, 0);
    assert!(report.summary.mean_accuracy.is_some());
    assert_eq!(
        report.summary.wins + report.summary.draws + report.summary.losses,
        40
    );
}

#[test]
fn stored_games_supply_recurring_choices_and_exact_review_links() {
    let archive = archive_of(0, 5);
    for (id, uci, san, ep_loss) in [(71, "e2e4", "e4", 0.02), (72, "d2d4", "d4", 0.15)] {
        let (mut game, mut analysis) = queen_sortie_game(id, 4);
        game.moves.truncate(1);
        game.moves[0].uci = uci.into();
        game.moves[0].san = san.into();
        // The report replays the legal moves even if no position snapshot was imported.
        game.moves[0].fen_after.clear();
        analysis.plies.truncate(1);
        analysis.plies[0].uci = uci.into();
        analysis.plies[0].san = san.into();
        analysis.plies[0].ep_loss = ep_loss;
        archive.upsert_game(&game).unwrap();
        archive.put_analysis(&analysis).unwrap();
    }

    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.recurring_positions.len(), 1);
    let position = &report.recurring_positions[0];
    assert_eq!(position.fen, openply_core::START_FEN);
    assert_eq!(position.games, 2);
    assert_eq!(position.choices[0].san, "e4");
    assert_eq!(position.choices[1].examples[0].game_id, "chesscom:1000072");
    assert_eq!(position.choices[1].examples[0].ply, 1);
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
    let earlier = report_for(
        &archive,
        &InsightsFilter {
            until_ms: Some(T0 + 300 * DAY - 1),
            ..InsightsFilter::default()
        },
    );
    assert_eq!(earlier.games_considered + since.games_considered, 60);
    assert!(earlier.summary.peak_rating >= earlier.summary.current_rating);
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
    g.white.name = "someone-else".into();
    g.black.name = "another-opponent".into();
    archive.upsert_game(&g).unwrap();
    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.games_considered, 10);
    assert_eq!(report.games_unattributed, 1);
    assert_eq!(report.archive_total, 11);
}

#[test]
fn both_and_neither_owner_sides_are_unattributed() {
    let archive = archive_of(1, 11);
    let mut both = real_game(
        998,
        Color::White,
        GameResult::Draw,
        "draw",
        "Italian Game",
        T0,
    );
    both.black.name = "me".into();
    both.user_color = Some(Color::White);
    archive.upsert_game(&both).unwrap();
    let mut neither = real_game(
        999,
        Color::White,
        GameResult::WhiteWins,
        "won",
        "Italian Game",
        T0,
    );
    neither.white.name = "someone-else".into();
    neither.black.name = "another-opponent".into();
    neither.user_color = Some(Color::White);
    archive.upsert_game(&neither).unwrap();

    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.games_considered, 1);
    assert_eq!(report.games_unattributed, 2);
    assert_eq!(report.archive_total, 3);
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
fn move_class_counts_cover_only_the_owners_analysed_moves_in_the_filter() {
    use openply_core::{AnalysisStatus, MoveClass};

    let archive = archive_of(0, 19);
    let (game, mut analysis) = queen_sortie_game(78, 4);
    analysis.status = AnalysisStatus::Partial;
    analysis.plies[0].class = MoveClass::Book;
    analysis.plies[1].class = MoveClass::Blunder; // Opponent's move.
    analysis.plies[2].class = MoveClass::Forced;
    archive.upsert_game(&game).unwrap();
    archive.put_analysis(&analysis).unwrap();
    let (unanalysed, _) = queen_sortie_game(79, 5);
    archive.upsert_game(&unanalysed).unwrap();

    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.games_considered, 2);
    assert_eq!(report.games_partial, 1);
    assert_eq!(
        report.move_class_counts,
        [(MoveClass::Book, 1), (MoveClass::Forced, 1)].into()
    );
    let later = report_for(
        &archive,
        &InsightsFilter {
            since_ms: Some(T0 + 5 * DAY),
            ..InsightsFilter::default()
        },
    );
    assert_eq!(later.games_considered, 1);
    assert!(later.move_class_counts.is_empty());
}

#[test]
fn a_stored_other_cause_is_read_again_from_the_stored_lines() {
    use openply_core::{BlunderCause, MoveClass, MoveRecord};

    let archive = archive_of(0, 19);
    let mut game = real_game(
        80,
        Color::Black,
        GameResult::WhiteWins,
        "won by resignation",
        "Nimzowitsch Defence",
        T0 + 4 * DAY,
    );
    // 3...Nd4 runs into 4. c3, and the knight has nowhere to go.
    let moves = [
        ("e2e4", "e4"),
        ("e7e5", "e5"),
        ("d2d4", "d4"),
        ("b8c6", "Nc6"),
        ("d4d5", "d5"),
        ("c6d4", "Nd4"),
        ("c2c3", "c3"),
        ("g8f6", "Nf6"),
    ];
    game.moves = (1u16..)
        .zip(moves)
        .map(|(ply, (uci, san))| MoveRecord {
            ply,
            san: san.into(),
            uci: uci.into(),
            fen_after: String::new(),
            clock_ms: None,
            think_ms: None,
        })
        .collect();
    let good = PlyFacts {
        ply: 1,
        san: String::new(),
        phase: openply_core::Phase::Opening,
        class: MoveClass::Good,
        ep_before: 0.5,
        ep_after: 0.5,
        ep_loss: 0.0,
        cp_after: None,
        fen_after: None,
        think_ms: None,
        pressure: None,
        cause: None,
        motifs: Vec::new(),
    };
    let mut analysis = real_analysis(&game, &vec![good; 4], 80.0);
    for (ply, (uci, _)) in analysis.plies.iter_mut().zip(moves) {
        ply.uci = uci.into();
    }
    analysis.plies[5].class = MoveClass::Blunder;
    analysis.plies[5].blunder_cause = Some(BlunderCause::Other);
    analysis.plies[6].best_pv = ["c2c3", "g8f6", "c3d4", "f6e4"].map(String::from).to_vec();
    archive.upsert_game(&game).unwrap();
    archive.put_analysis(&analysis).unwrap();

    let filter = InsightsFilter {
        color: Some(Color::Black),
        since_ms: game.started_at,
        until_ms: game.started_at.map(|at| at + 1),
        ..InsightsFilter::default()
    };
    let report = report_for(&archive, &filter);
    let causes: Vec<_> = report
        .trends
        .causes
        .iter()
        .map(|row| (row.cause.as_str(), row.count))
        .collect();
    assert_eq!(causes, [("trapped_piece", 1)]);
}

#[test]
fn brilliant_moves_are_owner_only_and_carry_the_position() {
    let archive = archive_of(0, 19);
    let (mut game, mut analysis) = queen_sortie_game(77, 4);
    for (i, m) in game.moves.iter_mut().enumerate() {
        m.fen_after = format!("position-after-ply-{}", i + 1);
    }
    analysis.plies[0].class = openply_core::MoveClass::Brilliant;
    analysis.plies[1].class = openply_core::MoveClass::Brilliant; // opponent: excluded
    analysis.plies[2].class = openply_core::MoveClass::Great; // not an Insights Brilliant
    archive.upsert_game(&game).unwrap();
    archive.put_analysis(&analysis).unwrap();

    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.brilliants.len(), 1);
    assert_eq!(
        report.brilliants[0].class,
        openply_core::MoveClass::Brilliant
    );
    assert_eq!(report.brilliants[0].ply, 1);
    assert_eq!(report.brilliants[0].fen_after, "position-after-ply-1");
    assert!(
        report
            .brilliants
            .iter()
            .all(|m| m.game_id == game.id.as_str())
    );
    assert!(report.games.contains_key(game.id.as_str()));
}

#[test]
fn scratch_archive_conversion_and_brilliants_are_coherent() {
    let Some(path) = std::env::var_os("OPENPLY_TEST_ARCHIVE") else {
        println!("OPENPLY_TEST_ARCHIVE is not set: scratch archive coherence check skipped");
        return;
    };
    let archive = openply_core::archive::Archive::open(std::path::Path::new(&path)).unwrap();
    let report = report_for(&archive, &InsightsFilter::default());
    let c = &report.trends.conversion;
    if c.winning_games > 0 {
        let expected = c.winning_expected_points.unwrap();
        assert!((0.0..=c.winning_games as f64).contains(&expected));
        assert!((0.0..=c.winning_games as f64).contains(&c.winning_score));
        println!(
            "winning: owner {:.1}/{} ({:.1}%), engine {:.1}/{} ({:.1}%), delta {:.1}",
            c.winning_score,
            c.winning_games,
            100.0 * c.winning_score / c.winning_games as f64,
            expected,
            c.winning_games,
            100.0 * expected / c.winning_games as f64,
            c.winning_score - expected
        );
    }
    if c.losing_games > 0 {
        let expected = c.losing_expected_points.unwrap();
        assert!((0.0..=c.losing_games as f64).contains(&expected));
        assert!((0.0..=c.losing_games as f64).contains(&c.losing_saved_points));
        println!(
            "losing: owner {:.1}/{}, engine {:.1}/{}, delta {:.1}",
            c.losing_saved_points,
            c.losing_games,
            expected,
            c.losing_games,
            c.losing_saved_points - expected
        );
    }
    assert!(report.brilliants.iter().all(|m| {
        m.class == openply_core::MoveClass::Brilliant
            && report.games.contains_key(&m.game_id)
            && !m.fen_after.is_empty()
    }));
    println!(
        "scratch archive: {} considered, {} analysed, {} Brilliant moves",
        report.games_considered,
        report.games_analysed,
        report.brilliants.len()
    );
}

#[test]
fn the_reader_trait_is_object_safe() {
    let archive = archive_of(3, 1);
    let reader: &dyn ArchiveReader = &archive;
    assert_eq!(reader.count().unwrap(), 3);
}

fn queen_sortie_game(i: usize, day: i64) -> (openply_core::Game, openply_core::GameAnalysis) {
    use openply_core::{MoveClass, MoveRecord, Phase};
    let mut game = real_game(
        i,
        Color::White,
        GameResult::WhiteWins,
        "won by resignation",
        "Italian Game",
        T0 + day * DAY,
    );
    game.moves = [("e2e4", "e4"), ("e7e5", "e5"), ("d1h5", "Qh5")]
        .iter()
        .enumerate()
        .map(|(k, (uci, san))| MoveRecord {
            ply: k as u16 + 1,
            san: (*san).into(),
            uci: (*uci).into(),
            fen_after: String::new(),
            clock_ms: None,
            think_ms: None,
        })
        .collect();
    let ply = |ply: u16, class: MoveClass, loss: f64| PlyFacts {
        ply,
        san: "e4".into(),
        phase: Phase::Opening,
        class,
        ep_before: 0.5,
        ep_after: 0.5 - loss,
        ep_loss: loss,
        cp_after: None,
        fen_after: None,
        think_ms: None,
        pressure: None,
        cause: None,
        motifs: Vec::new(),
    };
    let mine = vec![
        ply(1, MoveClass::Good, 0.0),
        ply(3, MoveClass::Inaccuracy, 0.06),
    ];
    let analysis = real_analysis(&game, &mine, 80.0);
    (game, analysis)
}

#[test]
fn principles_come_from_the_owners_games_and_exclude_practice() {
    let archive = archive_of(0, 1);
    for i in 0..3 {
        let (mut game, analysis) = queen_sortie_game(i, i as i64);
        if i == 2 {
            game.tags = vec!["practice".to_string()];
        }
        archive.upsert_game(&game).unwrap();
        archive.put_analysis(&analysis).unwrap();
    }
    let report = report_for(&archive, &InsightsFilter::default());
    assert_eq!(report.games_considered, 2);
    assert_eq!(report.principles.len(), 8);
    let develop = &report.principles[0];
    assert_eq!(develop.id, openply_principles::PrincipleId::Develop);
    assert_eq!((develop.games, develop.violations), (2, 2));
    assert_eq!(
        develop.status,
        Status::Emerging,
        "two games are far below n = 20"
    );
    assert_eq!(develop.examples.len(), 2);
    assert!(
        develop
            .examples
            .iter()
            .all(|e| e.ply == 3 && e.san == "Qh5")
    );
    assert!(
        develop
            .examples
            .iter()
            .all(|e| e.game_id != "chesscom:1000002"),
        "the practice game is never an example"
    );
    // The same archive filtered to Black has no owner games, so no rows.
    let black = report_for(
        &archive,
        &InsightsFilter {
            color: Some(Color::Black),
            ..InsightsFilter::default()
        },
    );
    assert!(black.principles.is_empty());
}

#[test]
fn a_calendar_month_keeps_games_of_which_only_the_date_is_known() {
    let archive = archive_of(0, 6);
    let midnight = (T0 / DAY + 40) * DAY;
    for (i, at) in [midnight, midnight + 30 * DAY].into_iter().enumerate() {
        let game = real_game(
            i,
            Color::White,
            GameResult::WhiteWins,
            "won by checkmate",
            "Italian Game",
            at,
        );
        archive.upsert_game(&game).unwrap();
    }
    // Five hours west of UTC the month starts at 05:00 UTC of its first day, and the next one too.
    let month = InsightsFilter {
        since_ms: Some(midnight + 5 * 3_600_000),
        until_ms: Some(midnight + 30 * DAY + 5 * 3_600_000 - 1),
        date_only_from: Some(midnight),
        date_only_to: Some(midnight + 29 * DAY),
        ..InsightsFilter::default()
    };
    let report = report_for(&archive, &month);
    assert_eq!(report.games_considered, 1);
    assert_eq!(report.summary.first_game_at, Some(midnight));
}
