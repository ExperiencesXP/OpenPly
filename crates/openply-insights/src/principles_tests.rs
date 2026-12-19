//! The principle aggregation: counts, the n gate, halves, status and examples.

use openply_core::Color;
use openply_principles::{PrincipleId, Severity};

use crate::model::*;
use crate::principles::{aggregate, facts_for};
use crate::testkit::*;

fn violation(ply: u16, severity: Severity, ep_loss: f64) -> ViolationFacts {
    ViolationFacts {
        ply,
        san: "Qh5".into(),
        severity,
        title: "Queen out before the minor pieces".into(),
        explanation: format!("Move {ply} brings the queen out."),
        ep_loss,
    }
}

/// A game checked `observations` times for `id`, with the given violations.
fn game_with(
    id: &str,
    day: i64,
    principle: PrincipleId,
    observations: u32,
    violations: Vec<ViolationFacts>,
) -> GameFacts {
    let mut g = game(id, day, Color::White, Outcome::Win, "Italian Game");
    g.principles = vec![PrincipleFacts {
        id: principle,
        observations,
        violations,
    }];
    g
}

fn newest_first(mut games: Vec<GameFacts>) -> Vec<GameFacts> {
    games.sort_by(|a, b| b.started_at.cmp(&a.started_at).then(a.id.cmp(&b.id)));
    games
}

fn row(rows: &[PrincipleInsight], id: PrincipleId) -> &PrincipleInsight {
    rows.iter().find(|r| r.id == id).expect("row")
}

#[test]
fn no_principle_data_means_no_rows() {
    let games = vec![game("a", 0, Color::White, Outcome::Win, "Italian Game")];
    assert!(aggregate(&games, None).is_empty());
    assert!(aggregate(&[], None).is_empty());
}

#[test]
fn all_eight_rows_come_in_display_order() {
    let games = vec![game_with("a", 0, PrincipleId::Develop, 3, vec![])];
    let rows = aggregate(&games, Some(T0));
    let ids: Vec<PrincipleId> = rows.iter().map(|r| r.id).collect();
    assert_eq!(ids, PrincipleId::ALL.to_vec());
    let rooks = row(&rows, PrincipleId::Rooks);
    assert_eq!(
        (rooks.games, rooks.observations, rooks.violation_rate),
        (0, 0, None)
    );
    assert_eq!(rooks.status, Status::Emerging);
    assert_eq!(rooks.rule, PrincipleId::Rooks.rule());
}

#[test]
fn below_twenty_observations_is_emerging_and_never_a_weakness() {
    // 19 observations, 15 of them violations: still only an emerging observation.
    let games = vec![
        game_with(
            "a",
            0,
            PrincipleId::Develop,
            10,
            (0..8)
                .map(|i| violation(3 + i, Severity::Serious, 0.2))
                .collect(),
        ),
        game_with(
            "b",
            1,
            PrincipleId::Develop,
            9,
            (0..7)
                .map(|i| violation(3 + i, Severity::Serious, 0.2))
                .collect(),
        ),
    ];
    let rows = aggregate(&newest_first(games), Some(T0 + DAY));
    let r = row(&rows, PrincipleId::Develop);
    assert_eq!((r.observations, r.violations), (19, 15));
    assert_eq!(r.status, Status::Emerging);
    assert_eq!(r.kind, Kind::Observation);
    assert!(r.violation_rate.unwrap() > 0.7);
    assert_eq!(r.trend, None);
}

#[test]
fn twenty_observations_with_a_high_rate_are_an_established_weakness() {
    let games: Vec<GameFacts> = (0..5)
        .map(|i| {
            game_with(
                &format!("g{i}"),
                i,
                PrincipleId::Pawns,
                4,
                vec![violation(20 + i as u16, Severity::Lesson, 0.06)],
            )
        })
        .collect();
    let rows = aggregate(&newest_first(games), Some(T0 + 5 * DAY));
    let r = row(&rows, PrincipleId::Pawns);
    assert_eq!((r.games, r.observations, r.violations), (5, 20, 5));
    assert_eq!(r.games_with_violations, 5);
    assert_eq!(r.violation_rate, Some(0.25));
    assert_eq!(r.status, Status::Established);
    assert_eq!(r.kind, Kind::Weakness);
}

#[test]
fn twenty_clean_observations_are_a_strength() {
    let games: Vec<GameFacts> = (0..5)
        .map(|i| game_with(&format!("g{i}"), i, PrincipleId::Castle, 4, vec![]))
        .collect();
    let rows = aggregate(&newest_first(games), Some(T0 + 5 * DAY));
    let r = row(&rows, PrincipleId::Castle);
    assert_eq!(r.violation_rate, Some(0.0));
    assert_eq!(r.kind, Kind::Strength);
    assert_eq!(r.status, Status::Established);
    assert!(r.examples.is_empty());
    // Eighteen clean observations are not yet a strength.
    let few: Vec<GameFacts> = (0..3)
        .map(|i| game_with(&format!("g{i}"), i, PrincipleId::Castle, 6, vec![]))
        .collect();
    let rows = aggregate(&newest_first(few), Some(T0 + 5 * DAY));
    assert_eq!(row(&rows, PrincipleId::Castle).kind, Kind::Observation);
}

#[test]
fn the_halves_compare_the_newer_games_with_the_older_ones() {
    // Ten games, newest first after sorting: days 5..10 are the newer half.
    let games: Vec<GameFacts> = (0..10)
        .map(|i| {
            let older = i < 5;
            let violations = if older {
                vec![
                    violation(10, Severity::Lesson, 0.06),
                    violation(12, Severity::Lesson, 0.06),
                ]
            } else {
                vec![]
            };
            game_with(&format!("g{i}"), i, PrincipleId::Trades, 4, violations)
        })
        .collect();
    let rows = aggregate(&newest_first(games), Some(T0 + 10 * DAY));
    let r = row(&rows, PrincipleId::Trades);
    assert_eq!((r.recent_observations, r.previous_observations), (20, 20));
    assert_eq!(r.recent_rate, Some(0.0));
    assert_eq!(r.previous_rate, Some(0.5));
    assert_eq!(r.trend, Some(Trend::Improving));
    assert_eq!(r.violation_rate, Some(0.25));
}

#[test]
fn a_worsening_and_a_steady_trend_need_enough_observations_in_both_halves() {
    let make = |newer_violations: usize| -> Vec<PrincipleInsight> {
        let games: Vec<GameFacts> = (0..10)
            .map(|i| {
                let newer = i >= 5;
                let n = if newer { newer_violations } else { 1 };
                game_with(
                    &format!("g{i}"),
                    i,
                    PrincipleId::Rooks,
                    4,
                    (0..n)
                        .map(|k| violation(20 + k as u16, Severity::Lesson, 0.06))
                        .collect(),
                )
            })
            .collect();
        aggregate(&newest_first(games), Some(T0 + 10 * DAY))
    };
    assert_eq!(
        row(&make(3), PrincipleId::Rooks).trend,
        Some(Trend::Worsening)
    );
    assert_eq!(row(&make(1), PrincipleId::Rooks).trend, Some(Trend::Steady));
    // Two games of four observations each: far below ten per half.
    let two = vec![
        game_with("a", 0, PrincipleId::Rooks, 4, vec![]),
        game_with(
            "b",
            1,
            PrincipleId::Rooks,
            4,
            vec![violation(20, Severity::Lesson, 0.06)],
        ),
    ];
    let rows = aggregate(&newest_first(two), Some(T0 + 2 * DAY));
    assert_eq!(row(&rows, PrincipleId::Rooks).trend, None);
}

#[test]
fn a_weakness_that_closed_in_the_newer_games_is_resolved() {
    let games: Vec<GameFacts> = (0..10)
        .map(|i| {
            let older = i < 5;
            game_with(
                &format!("g{i}"),
                i,
                PrincipleId::Activity,
                4,
                if older {
                    vec![
                        violation(20, Severity::Lesson, 0.06),
                        violation(24, Severity::Lesson, 0.06),
                    ]
                } else {
                    vec![]
                },
            )
        })
        .collect();
    let rows = aggregate(&newest_first(games), Some(T0 + 10 * DAY));
    assert_eq!(row(&rows, PrincipleId::Activity).status, Status::Resolved);
}

#[test]
fn a_pattern_not_seen_for_ninety_days_is_stale() {
    let games = vec![game_with(
        "a",
        0,
        PrincipleId::Develop,
        25,
        (0..10)
            .map(|i| violation(3 + i, Severity::Lesson, 0.06))
            .collect(),
    )];
    let fresh = aggregate(&games, Some(T0 + 30 * DAY));
    assert_eq!(
        row(&fresh, PrincipleId::Develop).status,
        Status::Established
    );
    let old = aggregate(&games, Some(T0 + 200 * DAY));
    assert_eq!(row(&old, PrincipleId::Develop).status, Status::Stale);
}

#[test]
fn examples_are_one_per_game_serious_first_and_at_most_three() {
    let games: Vec<GameFacts> = (0..6)
        .map(|i| {
            let mut v = vec![violation(5, Severity::Lesson, 0.06)];
            if i == 2 {
                v.push(violation(9, Severity::Serious, 0.31));
            }
            if i == 4 {
                v.push(violation(11, Severity::Serious, 0.18));
            }
            game_with(&format!("g{i}"), i, PrincipleId::KingSafety, 4, v)
        })
        .collect();
    let rows = aggregate(&newest_first(games), Some(T0 + 6 * DAY));
    let r = row(&rows, PrincipleId::KingSafety);
    assert_eq!(r.examples.len(), 3);
    assert_eq!(
        r.examples
            .iter()
            .map(|e| (e.game_id.as_str(), e.ply))
            .collect::<Vec<_>>(),
        vec![("g2", 9), ("g4", 11), ("g5", 5)]
    );
    let ids: std::collections::HashSet<&str> =
        r.examples.iter().map(|e| e.game_id.as_str()).collect();
    assert_eq!(ids.len(), 3, "one example per game");
    assert_eq!(r.examples[0].started_at, Some(T0 + 2 * DAY));
    assert!(!r.examples[0].explanation.is_empty());
}

#[test]
fn the_report_carries_the_rows_and_the_example_games_get_labels() {
    let games: Vec<GameFacts> = (0..5)
        .map(|i| {
            game_with(
                &format!("g{i}"),
                i,
                PrincipleId::Develop,
                4,
                vec![violation(3, Severity::Serious, 0.2)],
            )
        })
        .collect();
    let report = compute_default(games);
    assert_eq!(report.principles.len(), 8);
    let develop = row(&report.principles, PrincipleId::Develop);
    assert_eq!(develop.examples.len(), 3);
    for example in &develop.examples {
        assert!(
            report.games.contains_key(&example.game_id),
            "{}",
            example.game_id
        );
    }
    let json = serde_json::to_value(&report).unwrap();
    assert_eq!(json["principles"][0]["id"], "develop");
    assert_eq!(json["principles"][0]["kind"], "weakness");
    assert_eq!(json["principles"][4]["id"], "king_safety");
}

#[test]
fn facts_for_keeps_only_the_owners_side_of_a_real_game() {
    use openply_core::{MoveClass, MoveRecord};
    let archive = crate::testarchive::archive_of(1, 1);
    let id = archive.list_games(&Default::default()).unwrap()[0]
        .id
        .clone();
    let mut game = archive.get_game(&id).unwrap().unwrap();
    game.initial_fen = openply_core::START_FEN.into();
    game.moves = ["e2e4", "e7e5", "d1h5"]
        .iter()
        .zip(["e4", "e5", "Qh5"])
        .enumerate()
        .map(|(i, (uci, san))| MoveRecord {
            ply: i as u16 + 1,
            san: san.into(),
            uci: (*uci).into(),
            fen_after: String::new(),
            clock_ms: None,
            think_ms: None,
        })
        .collect();
    let mine = vec![
        PlyFacts {
            ply: 1,
            san: "e4".into(),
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
        },
        PlyFacts {
            ply: 3,
            san: "Qh5".into(),
            phase: openply_core::Phase::Opening,
            class: MoveClass::Inaccuracy,
            ep_before: 0.5,
            ep_after: 0.44,
            ep_loss: 0.06,
            cp_after: None,
            fen_after: None,
            think_ms: None,
            pressure: None,
            cause: None,
            motifs: Vec::new(),
        },
    ];
    let analysis = crate::testarchive::real_analysis(&game, &mine, 80.0);
    let white = facts_for(&game, &analysis, Color::White);
    let develop = white.iter().find(|p| p.id == PrincipleId::Develop).unwrap();
    assert_eq!(develop.violations.len(), 1);
    assert_eq!(develop.violations[0].ply, 3);
    assert_eq!(develop.violations[0].san, "Qh5");
    let black = facts_for(&game, &analysis, Color::Black);
    let develop = black.iter().find(|p| p.id == PrincipleId::Develop).unwrap();
    assert!(develop.violations.is_empty());
}
