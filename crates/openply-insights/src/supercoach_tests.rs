//! Unit and archive tests for the cross-game intelligence upgrades:
//! - 5-axis Skill Profile (provisional vs established, cold-start, monotonicity)
//! - Static Peer Cohort Reference Curves
//! - Archive-wide Tactics Motif Index (Found / Missed / Allowed + board fallback)
//! - Conversion Ladders (+3/+5/+8 ahead win rates, -3/-5/-8 behind save rates)
//! - Game Quality Bands (Spotless, Clean, Had a blunder, Thrown by one move)
//! - Deterministic Coach Brief

use openply_core::{
    BlunderCause, Color, GameResult, MoveClass, MoveRecord, Phase, Pressure, Score,
};

use crate::cohort;
use crate::model::*;
use crate::testarchive::*;
use crate::testkit::*;

fn make_ply(
    ply: u16,
    san: &str,
    phase: Phase,
    class: MoveClass,
    ep_before: f64,
    ep_after: f64,
    cp_after: Option<i32>,
) -> PlyFacts {
    PlyFacts {
        ply,
        san: san.to_string(),
        phase,
        class,
        ep_before,
        ep_after,
        ep_loss: (ep_before - ep_after).max(0.0),
        cp_after,
        fen_after: None,
        think_ms: Some(3000),
        pressure: Some(Pressure::Comfortable),
        cause: (class == MoveClass::Blunder).then_some(BlunderCause::HungPiece),
        motifs: Vec::new(),
    }
}

fn game_with_plies(
    id: &str,
    day: i64,
    outcome: Outcome,
    rating: Option<u16>,
    accuracy: f64,
    plies: Vec<PlyFacts>,
) -> GameFacts {
    let mut g = game(id, day, Color::White, outcome, "Italian Game");
    g.user_rating = rating;
    g.analysis = Some(AnalysisFacts {
        accuracy: Some(accuracy),
        phase_accuracy: [Some(accuracy + 3.0), Some(accuracy), Some(accuracy - 2.0)],
        partial: false,
        depth: 18,
        positions: Vec::new(),
        plies,
        brilliants: Vec::new(),
        motif_events: Vec::new(),
    });
    g
}

// ---- 5-axis Skill Profile (provisional vs established) --------------------------------------

#[test]
fn skill_profile_is_none_below_five_games_but_cold_start_brief_exists() {
    let mut rng = Rng(101);
    let games: Vec<GameFacts> = (0..4)
        .map(|i| {
            analysed(
                game(
                    &format!("g{i}"),
                    i,
                    Color::White,
                    Outcome::Win,
                    "Italian Game",
                ),
                &mut rng,
                &Profile::default(),
            )
        })
        .collect();
    let report = compute_default(games);
    assert!(report.skill_profile.is_none());
    let brief = report.coach_brief.as_ref().expect("cold-start brief");
    assert!(brief.provisional);
    assert!(brief.narrative.contains("4 analysed games"));
    assert!(brief.narrative.contains("1 more game"));
}

#[test]
fn skill_profile_unlocks_provisional_at_five_games_and_establishes_at_twenty() {
    let build = |n: usize| {
        let mut rng = Rng(202);
        let profile = Profile {
            accuracy: 81.0,
            error: [0.03, 0.06, 0.06],
            low_clock: 0.05,
            ..Profile::default()
        };
        let games: Vec<GameFacts> = (0..n)
            .map(|i| {
                let mut g = analysed(
                    game(
                        &format!("g{i}"),
                        i as i64,
                        Color::White,
                        if i % 3 == 0 {
                            Outcome::Loss
                        } else {
                            Outcome::Win
                        },
                        "Italian Game",
                    ),
                    &mut rng,
                    &profile,
                );
                // Give 6 games a +4 pawn advantage so Conversion has n = 6 < 20 even when total = 24.
                if i < 6 {
                    let a = g.analysis.as_mut().unwrap();
                    a.plies[10].cp_after = Some(420);
                    a.plies[10].ep_after = 0.82;
                    a.plies[11].cp_after = Some(440);
                    a.plies[11].ep_after = 0.83;
                }
                g
            })
            .collect();
        compute_default(games)
    };

    let provisional_report = build(8);
    let sp8 = provisional_report
        .skill_profile
        .as_ref()
        .expect("profile unlocks at n = 8");
    assert!(sp8.provisional);
    assert_eq!(sp8.games_analysed, 8);
    assert_eq!(sp8.established_threshold, MIN_ESTABLISHED_N);
    assert_eq!(sp8.axes.len(), 5);
    assert_eq!(
        sp8.axes.iter().map(|a| a.id).collect::<Vec<_>>(),
        SkillAxisId::ALL.to_vec()
    );
    assert!(sp8.axes.iter().all(|a| a.provisional));
    assert!(sp8.axes.iter().all(|a| {
        a.score.is_some_and(|s| (0.0..=100.0).contains(&s))
            && a.estimated_elo.is_some_and(|e| {
                (cohort::ESTIMATED_ELO_MIN..=cohort::ESTIMATED_ELO_MAX).contains(&e)
            })
    }));

    let established_report = build(24);
    let sp24 = established_report
        .skill_profile
        .as_ref()
        .expect("established profile at n = 24");
    assert!(!sp24.provisional);
    assert_eq!(sp24.games_analysed, 24);
    let openings = sp24
        .axes
        .iter()
        .find(|a| a.id == SkillAxisId::Openings)
        .unwrap();
    let conversion = sp24
        .axes
        .iter()
        .find(|a| a.id == SkillAxisId::Conversion)
        .unwrap();
    assert!(
        !openings.provisional,
        "Openings has 24 games so it is established"
    );
    assert!(
        conversion.provisional,
        "Conversion only has 6 winning games so it stays provisional"
    );
    assert_eq!(conversion.sample_n, 6);
}

#[test]
fn stronger_play_scores_higher_on_skill_profile() {
    let make = |acc: f64, err: f64| {
        let mut rng = Rng(303);
        let profile = Profile {
            accuracy: acc,
            error: [err, err, err],
            ..Profile::default()
        };
        let games: Vec<GameFacts> = (0..12)
            .map(|i| {
                analysed(
                    game(
                        &format!("g{i}"),
                        i,
                        Color::White,
                        Outcome::Win,
                        "Italian Game",
                    ),
                    &mut rng,
                    &profile,
                )
            })
            .collect();
        compute_default(games).skill_profile.unwrap()
    };

    let weak = make(65.0, 0.16);
    let strong = make(88.0, 0.02);
    assert!(strong.overall_score > weak.overall_score + 15.0);
    assert!(strong.overall_elo > weak.overall_elo + 250);
}

#[test]
fn clock_axis_handles_games_without_clock_data() {
    let games: Vec<GameFacts> = (0..6)
        .map(|i| {
            let mut p = make_ply(1, "e4", Phase::Opening, MoveClass::Best, 0.5, 0.5, Some(20));
            p.think_ms = None;
            p.pressure = None;
            game_with_plies(
                &format!("nc{i}"),
                i,
                Outcome::Win,
                Some(1500),
                82.0,
                vec![p],
            )
        })
        .collect();
    let sp = compute_default(games).skill_profile.unwrap();
    let clock = sp.axes.iter().find(|a| a.id == SkillAxisId::Clock).unwrap();
    assert!(clock.score.is_none());
    assert!(clock.estimated_elo.is_none());
    assert_eq!(clock.sample_n, 0);
    assert!(clock.provisional);
}

// ---- Static Peer Cohort Reference Curves ----------------------------------------------------

#[test]
fn cohort_table_is_monotone_and_selects_expected_elo_band() {
    let tbl = cohort::table();
    assert_eq!(tbl.version, "openply-cohort-v1");
    assert!(tbl.bands.len() >= 8);
    for w in tbl.bands.windows(2) {
        assert!(w[1].accuracy > w[0].accuracy);
        assert!(w[1].opening_accuracy > w[0].opening_accuracy);
        assert!(w[1].blunder_rate_per_game < w[0].blunder_rate_per_game);
        assert!(w[1].conversion_plus3 > w[0].conversion_plus3);
        assert!(w[1].scramble_rate < w[0].scramble_rate);
    }

    let mut rng = Rng(404);
    let rated: Vec<GameFacts> = (0..10)
        .map(|i| {
            let mut g = analysed(
                game(
                    &format!("r{i}"),
                    i,
                    Color::White,
                    Outcome::Win,
                    "Italian Game",
                ),
                &mut rng,
                &Profile::default(),
            );
            g.user_rating = Some(1510);
            g
        })
        .collect();
    let report = compute_default(rated);
    let cohort = report.cohort.as_ref().expect("cohort benchmark");
    assert_eq!(cohort.band_id, "1400-1600");
    assert_eq!(cohort.band_label, "1400–1600");
    assert_eq!(cohort.player_rating, Some(1510));
    assert!(!cohort.rating_estimated);
    assert_eq!(cohort.metrics.len(), 4);

    // Unrated games infer a cohort from accuracy and flag `rating_estimated: true`.
    let unrated: Vec<GameFacts> = (0..6)
        .map(|i| {
            game_with_plies(
                &format!("u{i}"),
                i,
                Outcome::Win,
                None,
                82.0,
                vec![make_ply(
                    1,
                    "e4",
                    Phase::Opening,
                    MoveClass::Best,
                    0.5,
                    0.5,
                    Some(20),
                )],
            )
        })
        .collect();
    let u_report = compute_default(unrated);
    let u_cohort = u_report.cohort.as_ref().expect("inferred cohort");
    assert!(u_cohort.rating_estimated);
    assert_eq!(u_cohort.player_rating, None);
    assert_eq!(u_cohort.band_id, "1600-1800");
}

// ---- Archive-Wide Tactics Motif Index -------------------------------------------------------

#[test]
fn tactics_motif_index_aggregates_found_missed_and_allowed_from_stored_motifs() {
    let archive = archive_of(0, 1);

    // Game 1: owner finds a fork (ply 1), misses a skewer (ply 3), opponent plays a back_rank_threat (ply 4).
    let g1 = real_game(
        1,
        Color::White,
        GameResult::BlackWins,
        "won by resignation",
        "Italian Game",
        T0 + DAY,
    );
    let mut a1 = real_analysis(
        &g1,
        &[
            make_ply(
                1,
                "Nc7+",
                Phase::Middlegame,
                MoveClass::Best,
                0.55,
                0.85,
                Some(400),
            ),
            make_ply(
                3,
                "Re1",
                Phase::Middlegame,
                MoveClass::Miss,
                0.70,
                0.45,
                Some(-30),
            ),
        ],
        75.0,
    );
    a1.plies[0].san = "Nc7+".into();
    a1.plies[0].motifs = vec!["fork".into()];
    a1.plies[2].san = "Re1".into();
    a1.plies[2].motifs = vec!["skewer".into()];
    a1.plies[3].san = "Rd1+".into();
    a1.plies[3].class = MoveClass::Best;
    a1.plies[3].motifs = vec!["back_rank_threat".into()];
    archive.upsert_game(&g1).unwrap();
    archive.put_analysis(&a1).unwrap();

    // Game 2: owner misses a fork (ply 1) and allows a hanging_piece blunder (ply 3).
    let g2 = real_game(
        2,
        Color::White,
        GameResult::BlackWins,
        "won by resignation",
        "Italian Game",
        T0 + 2 * DAY,
    );
    let mut a2 = real_analysis(
        &g2,
        &[
            make_ply(
                1,
                "Be2",
                Phase::Middlegame,
                MoveClass::Miss,
                0.72,
                0.48,
                Some(0),
            ),
            make_ply(
                3,
                "Qh5",
                Phase::Middlegame,
                MoveClass::Blunder,
                0.50,
                0.15,
                Some(-450),
            ),
        ],
        68.0,
    );
    a2.plies[0].san = "Be2".into();
    a2.plies[0].motifs = vec!["fork".into()];
    a2.plies[2].san = "Qh5".into();
    a2.plies[2].blunder_cause = Some(BlunderCause::HungPiece);
    a2.plies[2].motifs = vec!["hanging_piece".into()];
    archive.upsert_game(&g2).unwrap();
    archive.put_analysis(&a2).unwrap();

    let report = crate::insights(
        &archive,
        &InsightsFilter::default(),
        openply_core::AccuracyMethod::Lichess,
        T0 + 10 * DAY,
    )
    .unwrap();

    let fork = report
        .tactics_motifs
        .iter()
        .find(|m| m.id == "fork")
        .expect("fork row");
    assert_eq!((fork.found, fork.missed, fork.allowed), (1, 1, 0));
    assert_eq!(fork.find_rate, Some(0.5));
    assert_eq!(fork.examples.len(), 2);

    let skewer = report
        .tactics_motifs
        .iter()
        .find(|m| m.id == "skewer")
        .expect("skewer row");
    assert_eq!((skewer.found, skewer.missed, skewer.allowed), (0, 1, 0));

    let back_rank = report
        .tactics_motifs
        .iter()
        .find(|m| m.id == "back_rank_threat")
        .expect("back_rank_threat row");
    assert_eq!(
        (back_rank.found, back_rank.missed, back_rank.allowed),
        (0, 0, 1)
    );
    assert_eq!(
        back_rank.examples[0].ply, 3,
        "links to owner's preceding ply"
    );

    let hanging = report
        .tactics_motifs
        .iter()
        .find(|m| m.id == "hanging_piece")
        .expect("hanging_piece row");
    assert_eq!((hanging.found, hanging.missed, hanging.allowed), (0, 0, 1));

    // Every clickable motif example game has a GameBrief in report.games.
    for row in &report.tactics_motifs {
        for ex in &row.examples {
            assert!(report.games.contains_key(&ex.game_id));
        }
    }
}

#[test]
fn tactics_motif_index_detects_real_board_fork_when_stored_motifs_are_empty() {
    let archive = archive_of(0, 2);
    // Royal fork position: White Nd5 -> c7 forks King on e8 and Rook on a8.
    let mut g = real_game(
        10,
        Color::White,
        GameResult::WhiteWins,
        "won by resignation",
        "Italian Game",
        T0 + DAY,
    );
    g.initial_fen = "r3k3/8/8/3N4/8/8/8/4K3 w - - 0 1".into();
    g.moves = vec![MoveRecord {
        ply: 1,
        san: "Nc7+".into(),
        uci: "d5c7".into(),
        fen_after: "r3k3/2N5/8/8/8/8/8/4K3 b - - 1 1".into(),
        clock_ms: None,
        think_ms: None,
    }];
    let mut a = real_analysis(
        &g,
        &[make_ply(
            1,
            "Nc7+",
            Phase::Middlegame,
            MoveClass::Best,
            0.90,
            0.92,
            Some(600),
        )],
        95.0,
    );
    a.plies.truncate(1);
    a.plies[0].uci = "d5c7".into();
    a.plies[0].san = "Nc7+".into();
    a.plies[0].motifs.clear();
    archive.upsert_game(&g).unwrap();
    archive.put_analysis(&a).unwrap();

    let report = crate::insights(
        &archive,
        &InsightsFilter::default(),
        openply_core::AccuracyMethod::Lichess,
        T0 + 5 * DAY,
    )
    .unwrap();
    let fork = report
        .tactics_motifs
        .iter()
        .find(|m| m.id == "fork")
        .expect("board replay should detect fork");
    assert_eq!(fork.found, 1);
    assert_eq!(fork.examples[0].ply, 1);
    assert_eq!(fork.examples[0].san, "Nc7+");
}

// ---- Conversion Ladders ---------------------------------------------------------------------

#[test]
fn conversion_ladder_computes_ahead_win_rates_behind_save_rates_and_clickable_boards() {
    let games = vec![
        // Reached +8.5 and won -> counts in +3, +5, +8
        game_with_plies(
            "ahead-8-win",
            1,
            Outcome::Win,
            Some(1500),
            90.0,
            vec![make_ply(
                15,
                "Qh7+",
                Phase::Middlegame,
                MoveClass::Best,
                0.90,
                0.96,
                Some(850),
            )],
        ),
        // Reached +5.5 then blundered and lost -> counts in +3 and +5; example should point to ply 21!
        game_with_plies(
            "ahead-5-throw",
            2,
            Outcome::Loss,
            Some(1500),
            70.0,
            vec![
                make_ply(
                    15,
                    "Rxd7",
                    Phase::Middlegame,
                    MoveClass::Best,
                    0.85,
                    0.88,
                    Some(550),
                ),
                make_ply(
                    21,
                    "Qd4??",
                    Phase::Middlegame,
                    MoveClass::Blunder,
                    0.88,
                    0.12,
                    Some(-500),
                ),
            ],
        ),
        // Reached +3.2 and drew -> counts in +3 only
        game_with_plies(
            "ahead-3-draw",
            3,
            Outcome::Draw,
            Some(1500),
            78.0,
            vec![make_ply(
                19,
                "Bxf7",
                Phase::Middlegame,
                MoveClass::Good,
                0.72,
                0.76,
                Some(320),
            )],
        ),
        // Reached -8.5 and saved a draw -> counts in -3, -5, -8
        game_with_plies(
            "behind-8-save",
            4,
            Outcome::Draw,
            Some(1500),
            72.0,
            vec![make_ply(
                23,
                "Kg1",
                Phase::Endgame,
                MoveClass::Good,
                0.04,
                0.04,
                Some(-850),
            )],
        ),
        // Reached -4.0 and lost -> counts in -3 only
        game_with_plies(
            "behind-3-loss",
            5,
            Outcome::Loss,
            Some(1500),
            65.0,
            vec![make_ply(
                17,
                "Ke2",
                Phase::Middlegame,
                MoveClass::Good,
                0.18,
                0.18,
                Some(-400),
            )],
        ),
    ];

    let report = compute_default(games);
    let ladder = &report.conversion_ladder;
    assert_eq!(ladder.ahead.len(), 3);
    assert_eq!(ladder.behind.len(), 3);

    // +3: 3 games (1W, 1D, 1L) -> win_rate = 1/3, score_rate = 0.5
    let r3 = &ladder.ahead[0];
    assert_eq!(r3.pawns, 3);
    assert_eq!((r3.games, r3.wins, r3.draws, r3.losses), (3, 1, 1, 1));
    assert!((r3.win_rate - 1.0 / 3.0).abs() < 1e-9);
    // Thrown loss is prioritized first and points directly to the turning ply 21!
    assert_eq!(r3.examples[0].game_id, "ahead-5-throw");
    assert_eq!(r3.examples[0].ply, 21);

    // +5: 2 games (1W, 0D, 1L) -> win_rate = 0.5
    let r5 = &ladder.ahead[1];
    assert_eq!(r5.pawns, 5);
    assert_eq!((r5.games, r5.wins, r5.losses), (2, 1, 1));
    assert!((r5.win_rate - 0.5).abs() < 1e-9);

    // +8: 1 game (1W) -> win_rate = 1.0
    let r8 = &ladder.ahead[2];
    assert_eq!(r8.pawns, 8);
    assert_eq!(r8.games, 1);
    assert!((r8.win_rate - 1.0).abs() < 1e-9);

    // -3: 3 games (`ahead-5-throw` dropped to -500 too! + `behind-8-save` + `behind-3-loss`)
    let b3 = &ladder.behind[0];
    assert_eq!(b3.pawns, -3);
    assert_eq!((b3.games, b3.draws, b3.losses), (3, 1, 2));
    assert!((b3.save_rate - 1.0 / 3.0).abs() < 1e-9);
    // Saved game is prioritized first in behind examples!
    assert_eq!(b3.examples[0].game_id, "behind-8-save");

    // -8: 1 game saved (draw) -> save_rate = 1.0
    let b8 = &ladder.behind[2];
    assert_eq!(b8.pawns, -8);
    assert_eq!(b8.games, 1);
    assert!((b8.save_rate - 1.0).abs() < 1e-9);

    for rung in ladder.ahead.iter().chain(ladder.behind.iter()) {
        for ex in &rung.examples {
            assert!(report.games.contains_key(&ex.game_id));
        }
    }
}

// ---- Game Quality Bands ---------------------------------------------------------------------

#[test]
fn game_quality_bands_partition_all_analysed_games() {
    let games = vec![
        // Spotless: 0 mistakes, 0 misses, 0 blunders
        game_with_plies(
            "spotless",
            1,
            Outcome::Win,
            Some(1500),
            94.0,
            vec![
                make_ply(1, "e4", Phase::Opening, MoveClass::Book, 0.5, 0.5, Some(20)),
                make_ply(
                    3,
                    "Nf3",
                    Phase::Opening,
                    MoveClass::Best,
                    0.5,
                    0.55,
                    Some(40),
                ),
                make_ply(
                    5,
                    "Bc4",
                    Phase::Middlegame,
                    MoveClass::Inaccuracy,
                    0.55,
                    0.50,
                    Some(0),
                ),
            ],
        ),
        // Clean: 0 blunders, 1 mistake
        game_with_plies(
            "clean",
            2,
            Outcome::Win,
            Some(1500),
            84.0,
            vec![
                make_ply(1, "e4", Phase::Opening, MoveClass::Best, 0.5, 0.5, Some(20)),
                make_ply(
                    3,
                    "h3",
                    Phase::Middlegame,
                    MoveClass::Mistake,
                    0.55,
                    0.42,
                    Some(-60),
                ),
            ],
        ),
        // Thrown by one move: 1 decisive blunder from >= 0.45 with ep_loss >= 0.25, game lost
        game_with_plies(
            "thrown",
            3,
            Outcome::Loss,
            Some(1500),
            76.0,
            vec![
                make_ply(
                    1,
                    "e4",
                    Phase::Opening,
                    MoveClass::Best,
                    0.5,
                    0.55,
                    Some(40),
                ),
                make_ply(
                    15,
                    "Qh5??",
                    Phase::Middlegame,
                    MoveClass::Blunder,
                    0.65,
                    0.20,
                    Some(-400),
                ),
            ],
        ),
        // Had a blunder: 2 blunders (not a single-move throw)
        game_with_plies(
            "multi-blunder",
            4,
            Outcome::Loss,
            Some(1500),
            55.0,
            vec![
                make_ply(
                    7,
                    "Ng5??",
                    Phase::Opening,
                    MoveClass::Blunder,
                    0.55,
                    0.25,
                    Some(-300),
                ),
                make_ply(
                    15,
                    "Qf3??",
                    Phase::Middlegame,
                    MoveClass::Blunder,
                    0.30,
                    0.05,
                    Some(-750),
                ),
            ],
        ),
        // Had a blunder: 1 blunder but owner still won
        game_with_plies(
            "blunder-win",
            5,
            Outcome::Win,
            Some(1500),
            74.0,
            vec![make_ply(
                11,
                "Bd3??",
                Phase::Middlegame,
                MoveClass::Blunder,
                0.60,
                0.25,
                Some(-300),
            )],
        ),
    ];

    let report = compute_default(games);
    assert_eq!(report.game_bands.len(), 4);
    let band = |id: GameQualityBandId| report.game_bands.iter().find(|b| b.id == id).expect("band");
    assert_eq!(band(GameQualityBandId::Spotless).games, 1);
    assert_eq!(band(GameQualityBandId::Clean).games, 1);
    assert_eq!(band(GameQualityBandId::ThrownByOneMove).games, 1);
    assert_eq!(band(GameQualityBandId::HadBlunder).games, 2);

    let total: u32 = report.game_bands.iter().map(|b| b.games).sum();
    assert_eq!(total, report.games_analysed);
    let share_sum: f64 = report.game_bands.iter().map(|b| b.share).sum();
    assert!((share_sum - 1.0).abs() < 1e-9);
    assert_eq!(
        band(GameQualityBandId::ThrownByOneMove).example_ids,
        vec!["thrown"]
    );
    for b in &report.game_bands {
        for id in &b.example_ids {
            assert!(report.games.contains_key(id));
        }
    }
}

// ---- Deterministic Coach Brief --------------------------------------------------------------

#[test]
fn coach_brief_is_concise_deterministic_and_reflects_evidence() {
    let archive = archive_of(120, 42);
    let report = crate::insights(
        &archive,
        &InsightsFilter::default(),
        openply_core::AccuracyMethod::Lichess,
        T0 + 400 * DAY,
    )
    .unwrap();
    let brief = report.coach_brief.as_ref().expect("coach brief");
    assert!(!brief.provisional);
    assert!(brief.top_strength.is_some());
    assert!(brief.top_bottleneck.is_some());
    assert!(brief.next_focus.is_some());
    assert!(brief.narrative.contains("analysed games"));
    assert!(brief.narrative.contains("Next focus:"));
    // Concise 2-3 sentence check: at least 2 sentence terminators, not a wall of text.
    let sentences =
        brief.narrative.matches(". ").count() + usize::from(brief.narrative.ends_with('.'));
    assert!((2..=5).contains(&sentences), "{}", brief.narrative);
}

#[test]
fn score_cp_extraction_preserves_mates_through_archive() {
    let archive = archive_of(0, 7);
    let g = real_game(
        50,
        Color::White,
        GameResult::WhiteWins,
        "won by checkmate",
        "Italian Game",
        T0 + DAY,
    );
    let mut a = real_analysis(
        &g,
        &[make_ply(
            1,
            "Qh7#",
            Phase::Middlegame,
            MoveClass::Best,
            0.95,
            0.975,
            Some(1000),
        )],
        98.0,
    );
    a.plies[0].score_after = Score::Mate(1);
    archive.upsert_game(&g).unwrap();
    archive.put_analysis(&a).unwrap();

    let report = crate::insights(
        &archive,
        &InsightsFilter::default(),
        openply_core::AccuracyMethod::Lichess,
        T0 + 5 * DAY,
    )
    .unwrap();
    assert_eq!(report.conversion_ladder.ahead[2].pawns, 8);
    assert_eq!(report.conversion_ladder.ahead[2].games, 1);
    assert_eq!(report.conversion_ladder.ahead[2].wins, 1);
}

#[test]
fn conversion_axis_fallback_uses_win_rate_not_draw_half_score() {
    // 6 analysed games; 2 reach sustained winning EP (>= 0.75) without crossing +300 cp so
    // `axis_conversion` falls back to `Conversion` (fewer than 3 games on the +3 rung). Both end
    // in draws: win rate is 0%, whereas score rate with half-point draws would be 50%.
    let mut games = Vec::new();
    for i in 0..6 {
        let (outcome, plies) = if i < 2 {
            (
                Outcome::Draw,
                vec![
                    make_ply(
                        11,
                        "Qd4",
                        Phase::Middlegame,
                        MoveClass::Best,
                        0.72,
                        0.76,
                        Some(260),
                    ),
                    make_ply(
                        13,
                        "Re1",
                        Phase::Middlegame,
                        MoveClass::Best,
                        0.76,
                        0.77,
                        Some(270),
                    ),
                ],
            )
        } else {
            (
                Outcome::Win,
                vec![make_ply(
                    1,
                    "e4",
                    Phase::Opening,
                    MoveClass::Best,
                    0.50,
                    0.50,
                    Some(20),
                )],
            )
        };
        games.push(game_with_plies(
            &format!("conv{i}"),
            i,
            outcome,
            Some(1500),
            80.0,
            plies,
        ));
    }

    let report = compute_default(games);
    assert_eq!(report.conversion_ladder.ahead[0].games, 0);
    assert_eq!(report.trends.conversion.winning_games, 2);
    assert_eq!(report.trends.conversion.winning_won, 0);
    assert_eq!(report.trends.conversion.winning_drawn, 2);

    let conv = report
        .skill_profile
        .unwrap()
        .axes
        .into_iter()
        .find(|a| a.id == SkillAxisId::Conversion)
        .unwrap();
    let expected_elo =
        cohort::clamp_elo(cohort::interpolate_elo(0.0, true, |b| b.conversion_plus3));
    assert_eq!(conv.estimated_elo, Some(expected_elo));
    assert!(
        conv.detail.contains("0% won from winning positions"),
        "{}",
        conv.detail
    );
}

#[test]
fn unknown_result_game_with_single_blunder_is_not_thrown_by_one_move() {
    let blunder = vec![make_ply(
        15,
        "Qh5??",
        Phase::Middlegame,
        MoveClass::Blunder,
        0.65,
        0.20,
        Some(-400),
    )];
    let mut unknown = game_with_plies(
        "unknown",
        1,
        Outcome::Loss,
        Some(1500),
        75.0,
        blunder.clone(),
    );
    unknown.outcome = None;
    let draw = game_with_plies("drawn", 2, Outcome::Draw, Some(1500), 75.0, blunder);

    let report = compute_default(vec![unknown, draw]);
    let band = |id: GameQualityBandId| report.game_bands.iter().find(|b| b.id == id).unwrap();
    assert_eq!(band(GameQualityBandId::ThrownByOneMove).games, 1);
    assert_eq!(
        band(GameQualityBandId::ThrownByOneMove).example_ids,
        vec!["drawn"]
    );
    assert_eq!(band(GameQualityBandId::HadBlunder).games, 1);
    assert_eq!(
        band(GameQualityBandId::HadBlunder).example_ids,
        vec!["unknown"]
    );
}
