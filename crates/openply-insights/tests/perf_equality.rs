use std::collections::{BTreeMap, HashMap, HashSet};

use openply_core::{BlunderCause, Color, MoveClass, Phase, Platform, Pressure, Speed};
use openply_insights::detect::Ctx;
use openply_insights::stats::Sample;
use openply_insights::{
    ConversionLadder, ConversionLadderRung, GameFacts, InsightsFilter, LadderExample, Meta,
    Outcome, PlyFacts, PositionChoice, PositionExample, RecurringPosition, compute,
};

fn ref_ladders(games: &[GameFacts]) -> ConversionLadder {
    fn ply_cp(p: &PlyFacts) -> i32 {
        p.cp_after
            .unwrap_or_else(|| openply_insights::detect::ladders::ep_to_cp(p.ep_after))
    }
    fn build_rung(games: &[GameFacts], pawns: i8) -> ConversionLadderRung {
        let ahead = pawns > 0;
        let threshold_cp = i32::from(pawns) * 100;
        struct Hit<'a> {
            game: &'a GameFacts,
            outcome: Outcome,
            key_ply: &'a PlyFacts,
            priority: f64,
        }
        let mut hits: Vec<Hit<'_>> = Vec::new();
        let (mut wins, mut draws, mut losses) = (0u32, 0u32, 0u32);
        for g in games {
            let (Some(a), Some(outcome)) = (&g.analysis, g.outcome) else {
                continue;
            };
            let Some(idx) = a.plies.iter().position(|p| {
                let cp = ply_cp(p);
                if ahead {
                    cp >= threshold_cp
                } else {
                    cp <= threshold_cp
                }
            }) else {
                continue;
            };
            match outcome {
                Outcome::Win => wins += 1,
                Outcome::Draw => draws += 1,
                Outcome::Loss => losses += 1,
            }
            let key_ply = if ahead && outcome != Outcome::Win {
                a.plies[idx..]
                    .iter()
                    .max_by(|x, y| x.ep_loss.total_cmp(&y.ep_loss))
                    .unwrap_or(&a.plies[idx])
            } else {
                &a.plies[idx]
            };
            let priority = if ahead {
                match outcome {
                    Outcome::Loss => 3.0 + key_ply.ep_loss,
                    Outcome::Draw => 2.0 + key_ply.ep_loss,
                    Outcome::Win => 1.0,
                }
            } else {
                match outcome {
                    Outcome::Win => 3.0,
                    Outcome::Draw => 2.0,
                    Outcome::Loss => 1.0,
                }
            };
            hits.push(Hit {
                game: g,
                outcome,
                key_ply,
                priority,
            });
        }
        hits.sort_by(|a, b| {
            b.priority
                .total_cmp(&a.priority)
                .then(
                    b.game
                        .started_at
                        .unwrap_or(i64::MIN)
                        .cmp(&a.game.started_at.unwrap_or(i64::MIN)),
                )
                .then(a.game.id.cmp(&b.game.id))
        });
        let total = wins + draws + losses;
        let denom = f64::from(total.max(1));
        let win_rate = if total > 0 {
            f64::from(wins) / denom
        } else {
            0.0
        };
        let save_rate = if total > 0 {
            f64::from(wins + draws) / denom
        } else {
            0.0
        };
        let score_rate = if total > 0 {
            (f64::from(wins) + 0.5 * f64::from(draws)) / denom
        } else {
            0.0
        };
        let examples = hits
            .into_iter()
            .take(6)
            .map(|h| {
                let eval_pawns = (f64::from(ply_cp(h.key_ply)) / 10.0).round() / 10.0;
                LadderExample {
                    game_id: h.game.id.clone(),
                    ply: h.key_ply.ply,
                    san: h.key_ply.san.clone(),
                    outcome: h.outcome,
                    eval_pawns,
                    fen_after: h.key_ply.fen_after.clone(),
                    color: h.game.color,
                    started_at: h.game.started_at,
                }
            })
            .collect();
        let label = if pawns > 0 {
            format!("+{pawns} pawns ahead")
        } else {
            format!("{pawns} pawns behind")
        };
        ConversionLadderRung {
            pawns,
            label,
            games: total,
            wins,
            draws,
            losses,
            win_rate,
            save_rate,
            score_rate,
            examples,
        }
    }
    ConversionLadder {
        ahead: [3, 5, 8]
            .into_iter()
            .map(|p| build_rung(games, p))
            .collect(),
        behind: [-3, -5, -8]
            .into_iter()
            .map(|p| build_rung(games, p))
            .collect(),
    }
}

struct RawSample {
    fen: String,
    ply: u16,
    uci: String,
    san: String,
    ep_loss: f64,
}

fn ref_positions(
    games: &[GameFacts],
    samples_by_game: &[Vec<RawSample>],
) -> Vec<RecurringPosition> {
    let mut by_fen: HashMap<&str, Vec<(&GameFacts, &RawSample)>> = HashMap::new();
    for (g, samples) in games.iter().zip(samples_by_game) {
        for sample in samples {
            by_fen
                .entry(sample.fen.as_str())
                .or_default()
                .push((g, sample));
        }
    }
    let mut out = Vec::new();
    for (fen, entries) in by_fen {
        if !entries.iter().skip(1).any(|e| e.1.uci != entries[0].1.uci) {
            continue;
        }
        let mut by_uci: BTreeMap<&str, (&str, u32, f64, Vec<PositionExample>)> = BTreeMap::new();
        for (g, sample) in entries {
            let slot = by_uci.entry(sample.uci.as_str()).or_insert((
                sample.san.as_str(),
                0,
                0.0,
                Vec::new(),
            ));
            slot.0 = sample.san.as_str();
            slot.1 += 1;
            slot.2 += sample.ep_loss;
            if slot.3.len() < 3 {
                slot.3.push(PositionExample {
                    game_id: g.id.clone(),
                    ply: sample.ply,
                    opponent: g.opponent.clone(),
                });
            }
        }
        let mut choices: Vec<PositionChoice> = by_uci
            .into_iter()
            .map(|(uci, (san, count, loss, examples))| PositionChoice {
                uci: uci.to_owned(),
                san: san.to_owned(),
                games: count,
                mean_ep_loss: loss / f64::from(count),
                examples,
            })
            .collect();
        choices.sort_by(|a, b| {
            a.mean_ep_loss
                .total_cmp(&b.mean_ep_loss)
                .then(a.uci.cmp(&b.uci))
        });
        let spread = choices.last().unwrap().mean_ep_loss - choices[0].mean_ep_loss;
        let position = RecurringPosition {
            fen: format!("{fen} 0 1"),
            games: choices.iter().map(|c| c.games).sum(),
            choices,
        };
        out.push((spread, position));
    }
    out.sort_by(|(sa, a), (sb, b)| {
        sb.total_cmp(sa)
            .then(b.games.cmp(&a.games))
            .then(a.fen.cmp(&b.fen))
    });
    out.into_iter().take(10).map(|(_, p)| p).collect()
}

fn edge_case_games() -> (Vec<GameFacts>, Vec<Vec<RawSample>>) {
    let mut games = Vec::new();
    let mut all_samples = Vec::new();
    let openings = [
        Some("Grünfeld Defense: Exchange".to_string()),
        Some("Sicilian Defense: Najdorf".to_string()),
        Some("Caro-Kann Defense: Classical".to_string()),
        None,
    ];
    for i in 0..80usize {
        let color = if i % 2 == 0 {
            Color::White
        } else {
            Color::Black
        };
        let outcome = match i % 7 {
            0..=2 => Some(Outcome::Win),
            3 => Some(Outcome::Draw),
            4 | 5 => Some(Outcome::Loss),
            _ => None,
        };
        let started_at = if i % 10 == 0 {
            None
        } else {
            // Intentional timestamp ties across groups of 4 games.
            Some(1_700_000_000_000 + ((i / 4) as i64) * 3_600_000)
        };
        let plies = vec![
            PlyFacts {
                ply: 1,
                san: "e4".into(),
                phase: Phase::Opening,
                class: MoveClass::Good,
                ep_before: 0.5,
                ep_after: 0.90,
                ep_loss: 0.0,
                cp_after: Some(match i % 4 {
                    0 => 850,
                    1 => 520,
                    2 => 310,
                    _ => 120,
                }),
                fen_after: Some("fen1".into()),
                think_ms: Some(1000),
                pressure: Some(Pressure::Comfortable),
                cause: None,
                motifs: vec![],
            },
            PlyFacts {
                ply: 3,
                san: "Qh5".into(),
                phase: Phase::Middlegame,
                class: MoveClass::Blunder,
                ep_before: 0.90,
                ep_after: 0.10,
                ep_loss: if i % 4 == 0 {
                    0.40
                } else {
                    0.40 + (i % 3) as f64 * 0.05
                },
                cp_after: Some(match i % 3 {
                    0 => -850,
                    1 => -510,
                    _ => -320,
                }),
                fen_after: Some("fen3".into()),
                think_ms: Some(2000),
                pressure: Some(Pressure::Scramble),
                cause: Some(BlunderCause::HungPiece),
                motifs: vec![],
            },
            PlyFacts {
                ply: 5,
                san: "Qf3".into(),
                phase: Phase::Middlegame,
                class: MoveClass::Mistake,
                ep_before: 0.40,
                ep_after: 0.05,
                // Intentional tie on ep_loss with ply 3 to exercise max_by tie semantics.
                ep_loss: if i % 4 == 0 { 0.40 } else { 0.15 },
                cp_after: Some(-400),
                fen_after: Some("fen5".into()),
                think_ms: Some(1500),
                pressure: Some(Pressure::Low),
                cause: None,
                motifs: vec![],
            },
        ];
        let samples = vec![
            RawSample {
                fen: "rnbqkbnr/pppppppp/8/8/4P3/8/PPPP1PPP/RNBQKBNR b KQkq -".to_string(),
                ply: 1,
                uci: if i % 3 == 0 { "c7c5" } else { "e7e5" }.to_string(),
                san: if i % 3 == 0 { "c5" } else { "e5" }.to_string(),
                ep_loss: (i % 5) as f64 * 0.05,
            },
            RawSample {
                fen: format!("unique/pos/{i} w - -"),
                ply: 11,
                uci: "g1f3".to_string(),
                san: "Nf3".to_string(),
                ep_loss: 0.02,
            },
            RawSample {
                fen: "same/move/always w - -".to_string(),
                ply: 3,
                uci: "g1f3".to_string(),
                san: "Nf3".to_string(),
                ep_loss: 0.01,
            },
        ];
        let positions: Vec<_> = samples
            .iter()
            .map(|s| {
                serde_json::json!({
                    "fen": s.fen,
                    "ply": s.ply,
                    "uci": s.uci,
                    "san": s.san,
                    "ep_loss": s.ep_loss,
                })
            })
            .collect();
        let analysis = serde_json::from_value(serde_json::json!({
            "accuracy": 78.0 + (i % 10) as f64,
            "phase_accuracy": [84.0, 75.0, 70.0],
            "partial": false,
            "depth": 18,
            "positions": positions,
            "plies": plies,
            "brilliants": [],
            "motif_events": [],
        }))
        .unwrap();
        all_samples.push(samples);
        games.push(GameFacts {
            id: format!("g{:03}", i),
            started_at,
            speed: Some(if i % 2 == 0 {
                Speed::Blitz
            } else {
                Speed::Rapid
            }),
            correspondence: false,
            platform: if i % 3 == 0 {
                Platform::Lichess
            } else {
                Platform::ChessCom
            },
            color,
            outcome,
            lost_on_time: false,
            user_rating: Some(1500 + (i % 100) as u16),
            opponent_rating: Some(1500),
            opponent: format!("Opp{i}"),
            eco: Some("D85".into()),
            opening_name: openings[i % openings.len()].clone(),
            budget_ms: 4_000,
            analysis: Some(analysis),
            principles: vec![],
        });
    }
    (games, all_samples)
}

#[test]
fn optimised_ladders_splits_and_positions_match_reference_bit_for_bit() {
    // Empty input
    let empty_report = compute(vec![], &InsightsFilter::default(), Meta::default());
    assert!(empty_report.recurring_positions.is_empty());
    assert_eq!(
        serde_json::to_string(&openply_insights::detect::ladders::compute(&[])).unwrap(),
        serde_json::to_string(&ref_ladders(&[])).unwrap()
    );

    let (mut games, samples) = edge_case_games();

    // Ladders: byte-for-byte JSON equality with reference across all 6 rungs and ties.
    let actual_ladder = openply_insights::detect::ladders::compute(&games);
    let expected_ladder = ref_ladders(&games);
    assert_eq!(
        serde_json::to_string(&actual_ladder).unwrap(),
        serde_json::to_string(&expected_ladder).unwrap()
    );

    // Recurring positions: byte-for-byte JSON equality with reference.
    // Sort both games and samples together the same way `compute` does.
    let mut zipped: Vec<_> = games.iter().cloned().zip(samples).collect();
    zipped.sort_by(|(a, _), (b, _)| {
        b.started_at
            .unwrap_or(i64::MIN)
            .cmp(&a.started_at.unwrap_or(i64::MIN))
            .then(a.id.cmp(&b.id))
    });
    let (sorted_games, sorted_samples): (Vec<_>, Vec<_>) = zipped.into_iter().unzip();
    let expected_positions = ref_positions(&sorted_games, &sorted_samples);

    let filter = InsightsFilter::default();
    let report = compute(games.clone(), &filter, Meta::default());
    assert_eq!(
        serde_json::to_string(&report.recurring_positions).unwrap(),
        serde_json::to_string(&expected_positions).unwrap()
    );

    // Splits: bit-for-bit baseline equality with reference `Sample::of(&rest)`.
    games.sort_by(|a, b| {
        b.started_at
            .unwrap_or(i64::MIN)
            .cmp(&a.started_at.unwrap_or(i64::MIN))
            .then(a.id.cmp(&b.id))
    });
    let ctx = Ctx {
        games: &games,
        filter: &filter,
        reference_ms: games.iter().filter_map(|g| g.started_at).max(),
    };
    let split_cands = openply_insights::detect::splits::detect(&ctx);
    assert!(!split_cands.is_empty());
    for cand in &split_cands {
        let in_seg: HashSet<&str> = cand.claim.game_ids.iter().map(String::as_str).collect();
        let rest: Vec<f64> = games
            .iter()
            .filter(|g| g.outcome.is_some() && !in_seg.contains(g.id.as_str()))
            .map(|g| g.outcome.unwrap().score())
            .collect();
        let ref_sample = Sample::of(&rest).unwrap();
        assert_eq!(
            cand.claim.baseline.unwrap().to_bits(),
            ref_sample.mean.to_bits()
        );
    }
}
