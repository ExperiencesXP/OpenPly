//! Detector and engine tests over synthetic archives.

use openply_core::{Color, Platform};

use crate::model::*;
use crate::testkit::*;

fn opening_games(
    prefix: &str,
    name: &str,
    color: Color,
    n: usize,
    wins: usize,
    day0: i64,
) -> Vec<GameFacts> {
    results(n, wins)
        .into_iter()
        .enumerate()
        .map(|(i, o)| game(&format!("{prefix}{i}"), day0 + i as i64, color, o, name))
        .collect()
}

fn id(prefix: &str, i: usize) -> String {
    format!("{prefix}{i}")
}

// ---- openings ----------------------------------------------------------------------------

#[test]
fn a_poor_opening_is_established_with_its_evidence_games() {
    let mut games = opening_games("scan", "Scandinavian Defense", Color::White, 40, 10, 0);
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        55,
        0,
    ));
    let report = compute_default(games);
    let c = claim(&report, "openings:result:w:scandinavian-defense").expect("claim");
    assert_eq!(c.status, Status::Established);
    assert_eq!(c.kind, Kind::Weakness);
    assert_eq!(c.n, 40);
    assert_eq!(
        c.game_ids.len(),
        40,
        "every game the claim stands on is listed"
    );
    assert!(c.game_ids.iter().all(|g| g.starts_with("scan")));
    assert!((c.value.unwrap() - 0.25).abs() < 1e-9);
    assert!((c.baseline.unwrap() - 0.55).abs() < 1e-9);
    assert!(c.ci_high < 0.0, "the whole interval is below zero: {c:?}");
    assert!(c.q_value.unwrap() < 0.05);
    assert!(!c.example_ids.is_empty() && c.example_ids.iter().all(|e| c.game_ids.contains(e)));
    // Examples of a weakness are losses.
    let lost: std::collections::HashSet<_> = (0..40)
        .filter(|i| results(40, 10)[*i] == Outcome::Loss)
        .map(|i| id("scan", i))
        .collect();
    assert!(c.example_ids.iter().all(|e| lost.contains(e)));
    assert!(
        c.body.contains("25%") && c.body.contains("40 games"),
        "{}",
        c.body
    );
    assert!(c.impact.as_ref().unwrap().rating_points > 0.0);
}

#[test]
fn a_strong_opening_is_reported_as_a_strength() {
    let mut games = opening_games("lon", "London System", Color::Black, 40, 30, 0);
    games.extend(opening_games(
        "rest",
        "Sicilian Defense",
        Color::Black,
        100,
        50,
        0,
    ));
    let report = compute_default(games);
    let c = claim(&report, "openings:result:b:london-system").expect("claim");
    assert_eq!(c.kind, Kind::Strength);
    assert_eq!(c.status, Status::Established);
    assert!(c.action.is_empty(), "strengths carry no homework");
}

#[test]
fn an_opening_that_scores_like_the_rest_makes_no_claim() {
    let mut games = opening_games("a", "Italian Game", Color::White, 40, 20, 0);
    games.extend(opening_games("b", "Ruy Lopez", Color::White, 100, 50, 0));
    let report = compute_default(games);
    assert!(
        report.claims.iter().all(|c| !c.id.starts_with("openings:")),
        "{:?}",
        report.claims
    );
}

#[test]
fn below_twenty_games_a_claim_stays_emerging_and_says_how_many_more() {
    let mut games = opening_games("few", "Scandinavian Defense", Color::White, 8, 1, 90);
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        60,
        0,
    ));
    let report = compute_default(games);
    let c =
        claim(&report, "openings:result:w:scandinavian-defense").expect("promising claim is shown");
    assert_eq!(c.status, Status::Emerging);
    assert_eq!(c.n, 8);
    assert_eq!(c.needs_more, 12);
    assert!(
        report
            .claims
            .iter()
            .all(|c| c.n >= MIN_ESTABLISHED_N || c.status != Status::Established)
    );
}

#[test]
fn an_unremarkable_small_sample_is_not_shown_at_all() {
    let mut games = opening_games("few", "Scandinavian Defense", Color::White, 8, 4, 0);
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        55,
        0,
    ));
    let report = compute_default(games);
    assert!(claim(&report, "openings:result:w:scandinavian-defense").is_none());
}

#[test]
fn screening_many_openings_of_pure_noise_establishes_nothing() {
    // 30 openings of 20 games each, every one scoring 45-55% by chance alone.
    let mut rng = Rng(7);
    let mut games = Vec::new();
    for o in 0..30 {
        let name = format!("Opening Number {o}");
        for i in 0..20 {
            let outcome = if rng.chance(0.5) {
                Outcome::Win
            } else {
                Outcome::Loss
            };
            games.push(game(
                &format!("n{o}-{i}"),
                (o * 20 + i) as i64,
                Color::White,
                outcome,
                &name,
            ));
        }
    }
    let report = compute_default(games);
    let established = report
        .claims
        .iter()
        .filter(|c| c.status == Status::Established)
        .count();
    assert_eq!(
        established, 0,
        "false discoveries slipped through: {:?}",
        report.claims
    );
}

#[test]
fn a_real_effect_survives_screening_among_noise() {
    let mut rng = Rng(11);
    let mut games = Vec::new();
    for o in 0..20 {
        let name = format!("Opening Number {o}");
        for i in 0..20 {
            let outcome = if rng.chance(0.5) {
                Outcome::Win
            } else {
                Outcome::Loss
            };
            games.push(game(
                &format!("n{o}-{i}"),
                (o * 20 + i) as i64,
                Color::White,
                outcome,
                &name,
            ));
        }
    }
    games.extend(opening_games(
        "bad",
        "Grob Attack",
        Color::White,
        30,
        3,
        370,
    ));
    let report = compute_default(games);
    let est: Vec<_> = report
        .claims
        .iter()
        .filter(|c| c.status == Status::Established)
        .map(|c| c.id.as_str())
        .collect();
    assert_eq!(est, vec!["openings:result:w:grob-attack"]);
}

#[test]
fn a_weakness_that_went_away_is_resolved() {
    // Lost the Scandinavian for 25 games, then scored 60% over the next 25.
    let mut games: Vec<GameFacts> = results(25, 4)
        .into_iter()
        .enumerate()
        .map(|(i, o)| {
            game(
                &format!("old{i}"),
                i as i64,
                Color::White,
                o,
                "Scandinavian Defense",
            )
        })
        .collect();
    games.extend(results(25, 15).into_iter().enumerate().map(|(i, o)| {
        game(
            &format!("new{i}"),
            100 + i as i64,
            Color::White,
            o,
            "Scandinavian Defense",
        )
    }));
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        120,
        66,
        0,
    ));
    let report = compute_default(games);
    let c = claim(&report, "openings:result:w:scandinavian-defense").expect("claim");
    assert_eq!(c.status, Status::Resolved, "{c:?}");
    assert!(c.body.contains("no longer holds"));
    assert!(c.action.is_empty());
}

#[test]
fn evidence_that_stopped_long_ago_goes_stale() {
    // The bad opening was last played 200 days before the newest game.
    let mut games = opening_games("scan", "Scandinavian Defense", Color::White, 40, 8, 0);
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        55,
        300,
    ));
    let report = compute_default(games);
    let c = claim(&report, "openings:result:w:scandinavian-defense").expect("claim");
    assert_eq!(c.status, Status::Stale);
    assert!(c.impact.is_none(), "a stale claim is not homework");
}

#[test]
fn results_by_opening_include_variations_and_single_game_tails() {
    let games = vec![
        game(
            "najdorf-win",
            0,
            Color::White,
            Outcome::Win,
            "Sicilian Defense: Najdorf Variation",
        ),
        game(
            "najdorf-loss",
            1,
            Color::White,
            Outcome::Loss,
            "Sicilian Defense: Najdorf Variation",
        ),
        game(
            "dragon-draw",
            2,
            Color::White,
            Outcome::Draw,
            "Sicilian Defense: Dragon Variation",
        ),
        game(
            "italian-win",
            3,
            Color::Black,
            Outcome::Win,
            "Italian Game: Giuoco Piano",
        ),
    ];
    let report = compute_default(games);
    let rows = &report.trends.openings;
    let find = |family: &str, color: Color, variation: Option<&str>| {
        rows.iter()
            .find(|row| {
                row.family == family && row.color == color && row.variation.as_deref() == variation
            })
            .unwrap_or_else(|| panic!("missing {family} {color:?} {variation:?}: {rows:?}"))
    };

    let family = find("Sicilian Defense", Color::White, None);
    assert_eq!(family.name, "Sicilian Defense");
    assert_eq!(
        (family.games, family.wins, family.draws, family.losses),
        (3, 1, 1, 1)
    );
    assert_eq!(family.score, 0.5);
    assert_eq!(family.game_ids.len(), 3);

    let najdorf = find("Sicilian Defense", Color::White, Some("Najdorf Variation"));
    assert_eq!(najdorf.name, "Sicilian Defense: Najdorf Variation");
    assert_eq!((najdorf.games, najdorf.wins, najdorf.losses), (2, 1, 1));
    assert_eq!(najdorf.game_ids.len(), 2);
    assert!(
        najdorf
            .example_ids
            .iter()
            .all(|id| najdorf.game_ids.contains(id))
    );

    let dragon = find("Sicilian Defense", Color::White, Some("Dragon Variation"));
    assert_eq!((dragon.games, dragon.draws, dragon.score), (1, 1, 0.5));
    assert_eq!(dragon.game_ids, vec!["dragon-draw"]);

    let italian = find("Italian Game", Color::Black, None);
    assert_eq!((italian.games, italian.wins, italian.score), (1, 1, 1.0));
    assert_eq!(italian.game_ids, vec!["italian-win"]);
    let piano = find("Italian Game", Color::Black, Some("Giuoco Piano"));
    assert_eq!(piano.game_ids, vec!["italian-win"]);
}

// ---- phases ------------------------------------------------------------------------------

fn analysed_set(
    n: usize,
    profile: &Profile,
    seed: u64,
    id_prefix: &str,
    day0: i64,
) -> Vec<GameFacts> {
    let mut rng = Rng(seed);
    results(n, n / 2)
        .into_iter()
        .enumerate()
        .map(|(i, o)| {
            analysed(
                game(
                    &format!("{id_prefix}{i}"),
                    day0 + i as i64,
                    Color::White,
                    o,
                    "Italian Game",
                ),
                &mut rng,
                profile,
            )
        })
        .collect()
}

#[test]
fn a_weak_endgame_is_found_from_the_players_own_phase_levels() {
    let profile = Profile {
        error: [0.02, 0.05, 0.20],
        ..Profile::default()
    };
    let report = compute_default(analysed_set(40, &profile, 3, "g", 0));
    let c = claim(&report, "phases:accuracy:endgame").expect("claim");
    assert_eq!(c.kind, Kind::Weakness);
    assert_eq!(c.status, Status::Established);
    assert_eq!(c.unit, Unit::AccuracyPoints);
    assert!(c.effect < -5.0, "{}", c.effect);
    assert!(c.impact.as_ref().is_some_and(|i| i.rating_points > 0.0));
    let o = claim(&report, "phases:accuracy:opening").expect("the mirror is reported too");
    assert_eq!(o.kind, Kind::Strength);
}

#[test]
fn even_phases_produce_no_phase_claim() {
    let profile = Profile {
        error: [0.06, 0.06, 0.06],
        ..Profile::default()
    };
    let report = compute_default(analysed_set(40, &profile, 5, "g", 0));
    assert!(report.claims.iter().all(|c| c.family != Family::Phases));
}

// ---- errors and time ---------------------------------------------------------------------

#[test]
fn errors_that_cluster_on_a_low_clock_are_found() {
    let profile = Profile {
        low_clock: 0.4,
        low_clock_extra: 0.30,
        ..Profile::default()
    };
    let report = compute_default(analysed_set(60, &profile, 9, "g", 0));
    let c = claim(&report, "errors:pressure:low_clock").expect("claim");
    assert_eq!(c.kind, Kind::Weakness);
    assert_eq!(c.status, Status::Established);
    assert!(c.value.unwrap() > c.baseline.unwrap() + 0.15);
    assert!(c.body.contains("low clock"));
}

#[test]
fn a_flat_error_rate_across_the_clock_makes_no_pressure_claim() {
    let report = compute_default(analysed_set(60, &Profile::default(), 13, "g", 0));
    assert!(claim(&report, "errors:pressure:low_clock").is_none());
}

#[test]
fn hung_pieces_are_reported_as_a_descriptive_cause() {
    let profile = Profile {
        error: [0.05, 0.12, 0.12],
        ..Profile::default()
    };
    let report = compute_default(analysed_set(40, &profile, 17, "g", 0));
    let c = claim(&report, "errors:cause:hung_piece").expect("claim");
    assert_eq!(c.basis, Basis::Descriptive);
    assert_eq!(c.status, Status::Established);
    assert!(
        (c.value.unwrap() - 1.0).abs() < 1e-9,
        "all synthetic blunders are hung pieces"
    );
    assert!(c.p_value.is_none(), "a counted fact has no p-value");
}

#[test]
fn losing_on_the_clock_is_called_out_with_the_games() {
    let mut games = Vec::new();
    let mut rng = Rng(21);
    for i in 0..30 {
        let mut g = game(
            &format!("l{i}"),
            i,
            Color::White,
            Outcome::Loss,
            "Italian Game",
        );
        g.lost_on_time = i % 2 == 0;
        games.push(analysed(g, &mut rng, &Profile::default()));
    }
    for i in 0..30 {
        games.push(game(
            &format!("w{i}"),
            40 + i,
            Color::White,
            Outcome::Win,
            "Italian Game",
        ));
    }
    let report = compute_default(games);
    let c = claim(&report, "time:flag:losses").expect("claim");
    assert_eq!(c.n, 30);
    assert_eq!(c.game_ids.len(), 15);
    assert_eq!(c.status, Status::Established);
    assert!(c.body.starts_with("15 of your 30 losses"));
    assert_eq!(report.trends.time.losses_on_time, 15);
}

#[test]
fn a_handful_of_flags_is_not_a_pattern() {
    let mut games = Vec::new();
    for i in 0..30 {
        let mut g = game(
            &format!("l{i}"),
            i,
            Color::White,
            Outcome::Loss,
            "Italian Game",
        );
        g.lost_on_time = i < 3;
        games.push(g);
    }
    assert!(claim(&compute_default(games), "time:flag:losses").is_none());
}

// ---- conversion --------------------------------------------------------------------------

fn winning_game(id: &str, day: i64, outcome: Outcome) -> GameFacts {
    let mut rng = Rng(day as u64 + 1);
    let mut g = analysed(
        game(id, day, Color::White, outcome, "Italian Game"),
        &mut rng,
        &Profile::default(),
    );
    // Force a clearly winning stretch of two moves.
    if let Some(a) = g.analysis.as_mut() {
        for p in a.plies.iter_mut().skip(10).take(3) {
            p.ep_before = 0.85;
            p.ep_after = 0.85;
        }
    }
    g
}

#[test]
fn throwing_away_winning_positions_is_a_weakness_against_the_engine_curve() {
    let games: Vec<GameFacts> = results(40, 22)
        .into_iter()
        .enumerate()
        .map(|(i, o)| winning_game(&format!("c{i}"), i as i64, o))
        .collect();
    let report = compute_default(games);
    let c = claim(&report, "conversion:winning:score").expect("claim");
    assert_eq!(c.kind, Kind::Weakness);
    assert_eq!(c.status, Status::Established);
    assert!((c.baseline.unwrap() - 0.85).abs() < 1e-9);
    assert!(c.impact.as_ref().unwrap().rating_points > 0.0);
    assert_eq!(report.trends.conversion.winning_games, 40);
    assert_eq!(report.trends.conversion.winning_won, 22);
    assert_eq!(report.trends.conversion.winning_score, 22.0);
    let expected = report.trends.conversion.winning_expected_points.unwrap();
    assert!((expected - 34.0).abs() < 1e-9);
    assert!(expected <= report.trends.conversion.winning_games as f64);
}

#[test]
fn converting_as_expected_is_no_finding() {
    let games: Vec<GameFacts> = results(40, 34)
        .into_iter()
        .enumerate()
        .map(|(i, o)| winning_game(&format!("c{i}"), i as i64, o))
        .collect();
    let report = compute_default(games);
    assert!(claim(&report, "conversion:winning:score").is_none());
}

// ---- splits and trends -------------------------------------------------------------------

#[test]
fn the_weaker_colour_is_named_once() {
    let mut games = opening_games("w", "Italian Game", Color::White, 60, 36, 0);
    games.extend(opening_games(
        "b",
        "Sicilian Defense",
        Color::Black,
        60,
        18,
        0,
    ));
    let report = compute_default(games);
    let colour: Vec<_> = report
        .claims
        .iter()
        .filter(|c| c.id.starts_with("splits:color"))
        .collect();
    assert_eq!(colour.len(), 1, "{colour:?}");
    assert_eq!(colour[0].id, "splits:color:b");
    assert_eq!(colour[0].kind, Kind::Weakness);
}

#[test]
fn an_accuracy_climb_is_reported_as_a_strength() {
    let mut rng = Rng(31);
    let mut games = Vec::new();
    for i in 0..60 {
        let profile = Profile {
            accuracy: 70.0 + i as f64 * 0.25,
            ..Profile::default()
        };
        games.push(analysed(
            game(
                &format!("g{i}"),
                i,
                Color::White,
                if i % 2 == 0 {
                    Outcome::Win
                } else {
                    Outcome::Loss
                },
                "Italian Game",
            ),
            &mut rng,
            &profile,
        ));
    }
    let report = compute_default(games);
    let c = claim(&report, "trends:accuracy:blitz").expect("claim");
    assert_eq!(c.kind, Kind::Strength);
    assert_eq!(c.status, Status::Established);
    assert!(c.effect > 10.0 && c.effect < 20.0, "{}", c.effect);
    assert_eq!(report.trends.accuracy[0].speed, "blitz");
    assert_eq!(report.trends.accuracy[0].points.len(), 60);
    assert!(
        report.trends.accuracy[0].points[59].rolling > report.trends.accuracy[0].points[0].rolling
    );
}

#[test]
fn a_rating_drop_is_described() {
    let mut games = Vec::new();
    for i in 0..40 {
        let mut g = game(
            &format!("g{i}"),
            i,
            Color::White,
            Outcome::Win,
            "Italian Game",
        );
        g.user_rating = Some(1600 - (i as u16) * 4);
        games.push(g);
    }
    let report = compute_default(games);
    let c = claim(&report, "trends:rating:blitz").expect("claim");
    assert_eq!(c.kind, Kind::Weakness);
    assert_eq!(c.unit, Unit::RatingPoints);
    assert!(c.effect < -100.0);
}

// ---- the report --------------------------------------------------------------------------

#[test]
fn the_focus_list_ranks_established_weaknesses_by_rating_impact() {
    let mut games = opening_games("scan", "Scandinavian Defense", Color::White, 40, 10, 0);
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        55,
        0,
    ));
    let report = compute_default(games);
    assert!(!report.focus.is_empty());
    let first = &report.focus[0];
    assert_eq!(first.rank, 1);
    assert_eq!(first.claim_id, "openings:result:w:scandinavian-defense");
    assert!(first.rating_points.unwrap() > 0.0);
    assert!(!first.action.is_empty());
    let c = claim(&report, &first.claim_id).unwrap();
    assert_eq!(c.focus_rank, Some(1));
    for pair in report.focus.windows(2) {
        assert!(pair[0].rating_points >= pair[1].rating_points);
    }
}

#[test]
fn no_family_takes_more_than_two_focus_slots() {
    let mut games = Vec::new();
    for (k, name) in ["A Opening", "B Opening", "C Opening", "D Opening"]
        .iter()
        .enumerate()
    {
        games.extend(opening_games(
            &format!("bad{k}-"),
            name,
            Color::White,
            30,
            6,
            0,
        ));
    }
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        60,
        0,
    ));
    let report = compute_default(games);
    let openings = report
        .focus
        .iter()
        .filter(|f| f.claim_id.starts_with("openings:"))
        .count();
    assert!(openings <= 2, "{:?}", report.focus);
}

#[test]
fn the_report_counts_games_and_lists_the_unanalysed_ones() {
    let mut rng = Rng(1);
    let mut games = vec![
        analysed(
            game("a1", 1, Color::White, Outcome::Win, "Italian Game"),
            &mut rng,
            &Profile::default(),
        ),
        game("u1", 2, Color::White, Outcome::Loss, "Italian Game"),
        game("u2", 3, Color::Black, Outcome::Draw, "Sicilian Defense"),
    ];
    let mut partial = analysed(
        game("p1", 4, Color::White, Outcome::Win, "Italian Game"),
        &mut rng,
        &Profile::default(),
    );
    partial.analysis.as_mut().unwrap().partial = true;
    games.push(partial);
    let report = compute_default(games);
    assert_eq!(report.games_considered, 4);
    assert_eq!(report.games_analysed, 2);
    assert_eq!(report.games_partial, 1);
    assert_eq!(
        report.unanalysed_ids,
        vec!["u2".to_string(), "u1".to_string()],
        "newest first"
    );
    assert_eq!(
        (
            report.summary.wins,
            report.summary.draws,
            report.summary.losses
        ),
        (2, 1, 1)
    );
    assert!(
        report.claims.is_empty(),
        "four games say nothing: {:?}",
        report.claims.iter().map(|c| &c.id).collect::<Vec<_>>()
    );
}

#[test]
fn an_empty_archive_gives_an_empty_report() {
    let report = compute_default(vec![]);
    assert_eq!(report.games_considered, 0);
    assert!(report.claims.is_empty() && report.focus.is_empty());
    assert!(report.trends.accuracy.is_empty());
    assert_eq!(report.summary.score, None);
}

#[test]
fn the_report_does_not_depend_on_input_order() {
    let mut games = opening_games("scan", "Scandinavian Defense", Color::White, 40, 10, 0);
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        55,
        0,
    ));
    let a = compute_default(games.clone());
    games.reverse();
    let b = compute_default(games);
    assert_eq!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&b).unwrap()
    );
}

#[test]
fn every_claim_is_traceable_and_its_examples_come_from_its_games() {
    let mut games = opening_games("scan", "Scandinavian Defense", Color::White, 40, 10, 0);
    games.extend(analysed_set(
        40,
        &Profile {
            error: [0.02, 0.05, 0.2],
            ..Profile::default()
        },
        3,
        "g",
        0,
    ));
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        55,
        0,
    ));
    let report = compute_default(games);
    assert!(!report.claims.is_empty());
    for c in &report.claims {
        assert!(!c.game_ids.is_empty(), "{} lists no games", c.id);
        assert!(
            c.example_ids.iter().all(|e| c.game_ids.contains(e)),
            "{}",
            c.id
        );
        assert!(c.example_ids.len() <= 5);
        if c.status == Status::Established {
            assert!(
                c.n >= MIN_ESTABLISHED_N,
                "{} established below the gate",
                c.id
            );
            assert_eq!(c.needs_more, 0, "{}", c.id);
        } else {
            assert!(c.status != Status::Established);
        }
        assert!(
            c.ci_low <= c.effect + 1e-9 && c.effect <= c.ci_high + 1e-9,
            "{}: {} not in [{}, {}]",
            c.id,
            c.effect,
            c.ci_low,
            c.ci_high
        );
    }
}

#[test]
fn hour_splits_use_the_offset_at_game_time() {
    let filter: InsightsFilter = serde_json::from_value(serde_json::json!({
        "tz_offset_min": -60, "tz_transitions": [[10 * DAY, -120], [20 * DAY, -60]]
    }))
    .unwrap();
    let games = [5, 15, 25]
        .into_iter()
        .map(|day| {
            let mut g = game(
                &format!("g{day}"),
                day,
                Color::White,
                Outcome::Win,
                "Italian Game",
            );
            g.started_at = Some(day * DAY + 270 * 60_000);
            g
        })
        .collect();
    let report = crate::compute(games, &filter, crate::Meta::default());
    assert!(
        report
            .trends
            .splits
            .iter()
            .any(|row| row.dimension == "hour" && row.key == "morning" && row.games == 1)
    );
}

#[test]
fn the_filter_is_echoed_and_the_timezone_moves_the_hour_buckets() {
    // 30 evening games lost, 30 morning games won, all UTC-evening; Copenhagen (UTC+1) shifts nothing here
    // but a +10 h zone moves "evening" into the next morning.
    let evening = 20 * 3600 * 1000; // 20:00 UTC
    let mk = |i: i64, o: Outcome, h: i64| {
        let mut g = game(&format!("g{i}"), i, Color::White, o, "Italian Game");
        g.started_at = Some(T0 + i * DAY + h);
        g
    };
    let mut games = Vec::new();
    for i in 0..30 {
        games.push(mk(
            i,
            if i % 6 == 0 {
                Outcome::Win
            } else {
                Outcome::Loss
            },
            evening,
        ));
        games.push(mk(
            100 + i,
            if i % 6 == 0 {
                Outcome::Loss
            } else {
                Outcome::Win
            },
            9 * 3600 * 1000,
        ));
    }
    let utc = compute_default(games.clone());
    assert!(
        claim(&utc, "splits:hour:evening").is_some(),
        "{:?}",
        utc.claims.iter().map(|c| &c.id).collect::<Vec<_>>()
    );
    let filter = InsightsFilter {
        tz_offset_min: Some(-600),
        ..InsightsFilter::default()
    };
    let shifted = crate::compute(games, &filter, crate::Meta::default());
    assert_eq!(shifted.filter.tz_offset_min, Some(-600));
    // 20:00 UTC is 06:00 the next day at UTC+10: morning, and 09:00 UTC is 19:00 evening.
    assert!(claim(&shifted, "splits:hour:morning").is_some());
}

#[test]
fn every_linked_game_has_a_label() {
    let mut games = opening_games("scan", "Scandinavian Defense", Color::White, 40, 10, 0);
    games.extend(opening_games(
        "rest",
        "Italian Game",
        Color::White,
        100,
        55,
        0,
    ));
    let report = compute_default(games);
    assert!(!report.claims.is_empty());
    for c in &report.claims {
        for id in c.example_ids.iter().chain(c.game_ids.iter().take(200)) {
            let b = report
                .games
                .get(id)
                .unwrap_or_else(|| panic!("no label for {id}"));
            assert_eq!(&b.id, id);
            assert!(b.opponent.starts_with("opp-"));
        }
    }
    for row in &report.trends.openings {
        assert!(
            row.example_ids
                .iter()
                .all(|id| report.games.contains_key(id))
        );
    }
}

#[test]
fn a_time_forfeit_is_read_from_the_reason_not_from_a_player_name() {
    use crate::load::is_time_forfeit;
    assert!(is_time_forfeit(Some("Time forfeit")));
    assert!(is_time_forfeit(Some("Morphy won on time")));
    assert!(is_time_forfeit(Some("Morphy won by timeout")));
    // A username containing "time" decides nothing.
    assert!(!is_time_forfeit(Some("Sometimes won by resignation")));
    assert!(!is_time_forfeit(Some("Timekeeper won by checkmate")));
    assert!(!is_time_forfeit(Some("Morphy won - game abandoned")));
    assert!(!is_time_forfeit(Some("Normal")));
    assert!(!is_time_forfeit(None));
}

#[test]
fn pressure_without_think_times_counts_as_clock_evidence() {
    let mut g = analysed(
        game("pressure", 1, Color::White, Outcome::Win, "Line"),
        &mut Rng(42),
        &Profile::default(),
    );
    for p in &mut g.analysis.as_mut().unwrap().plies {
        p.think_ms = None;
        p.pressure = Some(openply_core::Pressure::Scramble);
    }
    let time = compute_default(vec![g]).trends.time;
    assert_eq!((time.scramble_games, time.games_with_clock), (1, 1));
}

#[test]
fn pgn_briefs_match_platform_splits() {
    for platform in [openply_core::Platform::Otb, openply_core::Platform::Unknown] {
        let mut games = opening_games("pgn:", "Line", Color::White, 25, 10, 0);
        for g in &mut games {
            g.platform = platform;
        }
        let report = compute_default(games);
        let row = report
            .trends
            .splits
            .iter()
            .find(|r| r.dimension == "platform")
            .unwrap();
        let mut brief = serde_json::to_value(report.games.values().next().unwrap()).unwrap();
        assert_eq!(brief["platform"], row.key);
        brief.as_object_mut().unwrap().remove("platform");
        serde_json::from_value::<GameBrief>(brief).unwrap();
    }
}

#[test]
fn correspondence_losses_stay_out_of_flag_denominators_and_clock_axis() {
    let mut rng = Rng(51);
    let mut blitz_games = Vec::new();
    for i in 0..10 {
        let mut g = analysed(
            game(
                &format!("b{i}"),
                i,
                Color::White,
                Outcome::Loss,
                "Italian Game",
            ),
            &mut rng,
            &Profile::default(),
        );
        g.lost_on_time = i < 5;
        blitz_games.push(g);
    }

    let without_corr = compute_default(blitz_games.clone());

    let mut with_corr_games = blitz_games;
    for i in 0..20 {
        let mut g = game(
            &format!("c{i}"),
            20 + i,
            Color::White,
            Outcome::Loss,
            "Italian Game",
        );
        match i % 3 {
            0 => g.speed = Some(openply_core::Speed::Daily),
            1 => g.speed = Some(openply_core::Speed::Correspondence),
            // Over-the-board and unknown platforms give no speed, only the control.
            _ => {
                g.speed = None;
                g.correspondence = true;
            }
        }
        g.lost_on_time = false;
        with_corr_games.push(g);
    }
    let with_corr = compute_default(with_corr_games);

    assert_eq!(with_corr.trends.time.losses, 10);
    assert_eq!(with_corr.trends.time.losses_on_time, 5);

    let flag = claim(&with_corr, "time:flag:losses").expect("flag claim must not be diluted");
    assert_eq!(flag.n, 10);
    assert!((flag.value.unwrap() - 0.5).abs() < 1e-9);

    let clock_without = without_corr
        .skill_profile
        .unwrap()
        .axes
        .into_iter()
        .find(|a| a.id == SkillAxisId::Clock)
        .unwrap();
    let clock_with = with_corr
        .skill_profile
        .unwrap()
        .axes
        .into_iter()
        .find(|a| a.id == SkillAxisId::Clock)
        .unwrap();
    assert_eq!(clock_with.score, clock_without.score);
    assert!(
        clock_with.detail.contains("5 of 10 losses on time"),
        "{}",
        clock_with.detail
    );
}

#[test]
fn flagged_from_equal_names_the_analysed_denominator_when_some_flags_are_unanalysed() {
    let mut rng = Rng(52);
    let mut games = Vec::new();
    for i in 0..20 {
        let mut g = game(
            &format!("f{i}"),
            i,
            Color::White,
            Outcome::Loss,
            "Italian Game",
        );
        g.lost_on_time = i < 10;
        if i < 4 {
            g = analysed(g, &mut rng, &Profile::default());
            if let Some(last) = g.analysis.as_mut().and_then(|a| a.plies.last_mut()) {
                last.ep_after = if i < 3 { 0.6 } else { 0.2 };
            }
        }
        games.push(g);
    }
    let report = compute_default(games);
    assert_eq!(report.trends.time.losses_on_time, 10);
    assert_eq!(report.trends.time.flagged_analysed, 4);
    assert_eq!(report.trends.time.flagged_from_equal, 3);
    let flag = claim(&report, "time:flag:losses").expect("flag claim");
    assert!(
        flag.body
            .contains("In 3 of the 4 analysed the evaluation was still at least equal"),
        "{}",
        flag.body
    );
}

#[test]
fn book_time_share_matches_between_claim_and_time_profile() {
    let make_game = |id: &str, day: i64, book_ms: u64, rest_ms: u64| {
        let mut g = game(id, day, Color::White, Outcome::Win, "Italian Game");
        let mut plies = Vec::new();
        for k in 0..10u16 {
            let book = k < 3;
            plies.push(PlyFacts {
                ply: k * 2 + 1,
                san: "e4".into(),
                phase: openply_core::Phase::Opening,
                class: if book {
                    openply_core::MoveClass::Book
                } else {
                    openply_core::MoveClass::Good
                },
                ep_before: 0.5,
                ep_after: 0.5,
                ep_loss: 0.0,
                cp_after: Some(0),
                fen_after: None,
                think_ms: Some(if book { book_ms } else { rest_ms }),
                pressure: Some(openply_core::Pressure::Comfortable),
                cause: None,
                motifs: Vec::new(),
            });
        }
        g.analysis = Some(AnalysisFacts {
            accuracy: Some(85.0),
            phase_accuracy: [Some(85.0), None, None],
            partial: false,
            depth: 18,
            positions: Vec::new(),
            plies,
            brilliants: Vec::new(),
            motif_events: Vec::new(),
        });
        g
    };

    // 5 short games with 30% book time (3 * 1000 ms book / 10_000 ms total) + 1 long game with 0%
    // book time (0 / 700_000 ms). Per-game mean is 25%; pooled ms would be ~2%.
    let mut games: Vec<GameFacts> = (0..5)
        .map(|i| make_game(&format!("b{i}"), i, 1000, 1000))
        .collect();
    games.push(make_game("long", 10, 0, 100_000));
    // Too few timed moves for a share: it has a clock, but is not part of the average.
    let mut short = make_game("short", 11, 1000, 1000);
    if let Some(a) = short.analysis.as_mut() {
        a.plies.truncate(5);
    }
    games.push(short);

    let report = compute_default(games);
    let c = claim(&report, "time:book:share").expect("book time claim");
    let profile_share = report.trends.time.book_time_share.expect("book time share");
    assert_eq!(report.trends.time.games_with_clock, 7);
    assert_eq!(report.trends.time.book_time_games, 6);
    assert!((profile_share - 0.25).abs() < 1e-9, "{profile_share}");
    assert!((c.value.unwrap() - profile_share).abs() < 1e-9);
}

#[test]
fn blunders_concentrated_in_few_games_are_not_established() {
    let blunder_ply = |ply: u16, cause: openply_core::BlunderCause| PlyFacts {
        ply,
        san: "Qh5".into(),
        phase: openply_core::Phase::Middlegame,
        class: openply_core::MoveClass::Blunder,
        ep_before: 0.55,
        ep_after: 0.15,
        ep_loss: 0.40,
        cp_after: Some(-300),
        fen_after: None,
        think_ms: None,
        pressure: None,
        cause: Some(cause),
        motifs: Vec::new(),
    };
    let with_causes = |id: &str, day: i64, causes: &[openply_core::BlunderCause]| {
        let mut g = game(id, day, Color::White, Outcome::Loss, "Italian Game");
        g.analysis = Some(AnalysisFacts {
            accuracy: Some(60.0),
            phase_accuracy: [Some(60.0), Some(60.0), None],
            partial: false,
            depth: 12,
            positions: Vec::new(),
            plies: causes
                .iter()
                .enumerate()
                .map(|(k, c)| blunder_ply(k as u16 * 2 + 1, *c))
                .collect(),
            brilliants: Vec::new(),
            motif_events: Vec::new(),
        });
        g
    };

    // 20 blunders packed into 2 games (6 hung pieces in 2 games): must NOT become Established.
    let two_games = vec![
        with_causes(
            "g0",
            0,
            &[
                openply_core::BlunderCause::HungPiece,
                openply_core::BlunderCause::HungPiece,
                openply_core::BlunderCause::HungPiece,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
            ],
        ),
        with_causes(
            "g1",
            1,
            &[
                openply_core::BlunderCause::HungPiece,
                openply_core::BlunderCause::HungPiece,
                openply_core::BlunderCause::HungPiece,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
                openply_core::BlunderCause::Other,
            ],
        ),
    ];
    let rep_two = compute_default(two_games);
    assert!(claim(&rep_two, "errors:cause:hung_piece").is_none());

    // 20 blunders across 10 games (10 hung pieces in 10 games): Emerging, not Established.
    let ten_games: Vec<GameFacts> = (0..10)
        .map(|i| {
            with_causes(
                &format!("t{i}"),
                i,
                &[
                    openply_core::BlunderCause::HungPiece,
                    openply_core::BlunderCause::Other,
                ],
            )
        })
        .collect();
    let rep_ten = compute_default(ten_games);
    let emerging = claim(&rep_ten, "errors:cause:hung_piece").expect("emerging claim");
    assert_eq!(emerging.status, Status::Emerging);
    assert_eq!(emerging.needs_more, 10);

    // 25 blunders across 25 games (8 hung pieces across 8 games, 32%): Established!
    let twenty_five: Vec<GameFacts> = (0..25)
        .map(|i| {
            let cause = if i < 8 {
                openply_core::BlunderCause::HungPiece
            } else {
                openply_core::BlunderCause::Other
            };
            with_causes(&format!("v{i}"), i, &[cause])
        })
        .collect();
    let rep_valid = compute_default(twenty_five);
    let est = claim(&rep_valid, "errors:cause:hung_piece").expect("valid claim stays established");
    assert_eq!(est.status, Status::Established);
    assert_eq!(est.needs_more, 0);
}

#[test]
fn trend_series_downsampling_keeps_first_and_last_game() {
    let mut games = Vec::with_capacity(1300);
    for i in 0..1300 {
        let mut g = game(
            &format!("r{i}"),
            i,
            Color::White,
            Outcome::Win,
            "Italian Game",
        );
        g.user_rating = Some(1500 + (i % 100) as u16);
        games.push(g);
    }
    let report = compute_default(games);
    let series = report
        .trends
        .rating
        .iter()
        .find(|s| s.speed == "blitz")
        .expect("blitz rating series");
    assert_eq!(series.points.len(), 1200);
    assert_eq!(series.points.first().unwrap().game_id, "r0");
    assert_eq!(series.points.last().unwrap().game_id, "r1299");
    assert!(series.points.windows(2).all(|w| w[0].t < w[1].t));
}

#[test]
fn split_rows_carry_capped_example_ids_and_game_briefs_without_claims() {
    let mut games = Vec::new();
    for i in 0..12 {
        let mut g = game(
            &format!("s{i}"),
            i,
            if i % 2 == 0 {
                Color::White
            } else {
                Color::Black
            },
            if i % 3 == 0 {
                Outcome::Loss
            } else {
                Outcome::Win
            },
            "",
        );
        g.opening_name = None;
        games.push(g);
    }
    let report = compute_default(games);
    assert!(report.claims.is_empty());
    assert!(report.trends.openings.is_empty());
    assert!(!report.trends.splits.is_empty());

    let white = report
        .trends
        .splits
        .iter()
        .find(|r| r.dimension == "color" && r.key == "w")
        .expect("white split");
    assert_eq!(white.example_ids.len(), 5);
    // Losses first (s6, s0), newest first, then newest wins.
    assert_eq!(white.example_ids[0], "s6");
    assert_eq!(white.example_ids[1], "s0");
    for row in &report.trends.splits {
        assert!(!row.example_ids.is_empty() && row.example_ids.len() <= 5);
        for id in &row.example_ids {
            assert!(report.games.contains_key(id), "missing brief for {id}");
        }
    }
}

/// The same speed on two platforms, 300 points apart, each rising by about 40.
fn two_platform_games() -> Vec<GameFacts> {
    (0..40)
        .map(|i| {
            let mut g = game(
                &format!("g{i}"),
                i,
                Color::White,
                Outcome::Win,
                "Italian Game",
            );
            // First chess.com, then Lichess.
            let (platform, base) = if i < 20 {
                (Platform::ChessCom, 1500)
            } else {
                (Platform::Lichess, 1800)
            };
            g.platform = platform;
            g.user_rating = Some(base + (i % 20) as u16 * 4);
            analysed(g, &mut Rng(i as u64 + 1), &Profile::default())
        })
        .collect()
}

#[test]
fn ratings_of_two_platforms_are_never_one_line() {
    let report = compute_default(two_platform_games());
    let lines: Vec<_> = report
        .trends
        .rating
        .iter()
        .map(|s| (s.speed.as_str(), s.platform, s.points.len()))
        .collect();
    assert_eq!(
        lines,
        [
            ("blitz", Some(Platform::ChessCom), 20),
            ("blitz", Some(Platform::Lichess), 20)
        ]
    );
    assert!(claim(&report, "trends:rating:blitz").is_none());
    for (id, title) in [
        (
            "trends:rating:blitz:chesscom",
            "Your blitz rating on chess.com is up 40",
        ),
        (
            "trends:rating:blitz:lichess",
            "Your blitz rating on Lichess is up 40",
        ),
    ] {
        let c = claim(&report, id).expect(id);
        assert_eq!(c.title, title);
        assert!(c.effect < 50.0);
    }
    // The peer group goes by the platform played last.
    assert!(report.cohort.unwrap().player_rating.unwrap() >= 1800);

    // One platform keeps its plain line and claim.
    let mut games = two_platform_games();
    games.truncate(20);
    let report = compute_default(games);
    assert_eq!(report.trends.rating[0].platform, None);
    assert!(claim(&report, "trends:rating:blitz").is_some());
}

#[test]
fn a_game_with_only_a_date_has_no_time_of_day() {
    let mut games = opening_games("g", "Italian Game", Color::White, 10, 5, 0);
    for (i, g) in games.iter_mut().enumerate() {
        g.started_at = Some((T0 / DAY + i as i64) * DAY);
    }
    games[0].started_at = games[0].started_at.map(|t| t + 3_600_000);
    let report = compute_default(games);
    let hours: Vec<_> = report
        .trends
        .splits
        .iter()
        .filter(|row| row.dimension == "hour")
        .map(|row| (row.key.as_str(), row.games))
        .collect();
    assert_eq!(hours, [("night", 1)]);
}

#[test]
fn the_twenty_games_before_are_twenty_games() {
    let report = |n: i64| {
        let mut rng = Rng(3);
        compute_default(
            (0..n)
                .map(|i| {
                    let g = game(
                        &format!("g{i}"),
                        i,
                        Color::White,
                        Outcome::Win,
                        "Italian Game",
                    );
                    analysed(g, &mut rng, &Profile::default())
                })
                .collect(),
        )
    };
    let short = report(39);
    assert!(short.summary.recent_accuracy.is_some());
    assert_eq!(short.summary.previous_accuracy, None);
    assert!(report(40).summary.previous_accuracy.is_some());
    // Fewer than five games are no profile, and no verdict against the peers either.
    let statuses = |n| {
        let cohort = report(n).cohort.expect("cohort");
        cohort
            .metrics
            .iter()
            .filter(|m| m.status != CohortDeltaStatus::InsufficientData)
            .count()
    };
    assert_eq!(statuses(4), 0);
    assert!(statuses(5) > 0);
}
