//! Replay isolated grading-17 experiments. Read a JSON array of frozen cases on stdin.
//! References never enter the classifier. Keep the whole game for opportunity history.
use openply_analysis::{
    GradeOptions, GradeTuning, RULES_VERSION,
    grade::{MoveFacts, classify_with_root},
    grade_game_observed, material, sacrifice, see,
};
use openply_core::{Game, GameEvals, GradingContext, MoveClass};
use serde::Deserialize;
use shakmaty::{CastlingMode, Chess, Position, fen::Fen, uci::UciMove};
use std::collections::BTreeMap;

#[derive(Deserialize)]
struct Case {
    name: String,
    game: Game,
    evals: GameEvals,
    labels: BTreeMap<usize, String>,
}

fn position(case: &Case, i: usize) -> Chess {
    case.evals.positions[i]
        .fen
        .parse::<Fen>()
        .unwrap()
        .into_position(CastlingMode::Standard)
        .unwrap()
}

// Test ignoring a newly created threat with a non-capture. Keep the guard
// against taking credit for leaving the same piece loose twice.
fn ignored(case: &Case, i: usize, f: &MoveFacts) -> Option<u32> {
    if i == 0 || f.engine_choice || f.refuted_sacrifice {
        return None;
    }
    let board = position(case, i);
    let mv = case.game.moves[i]
        .uci
        .parse::<UciMove>()
        .ok()?
        .to_move(&board)
        .ok()?;
    if mv.is_capture() || mv.is_promotion() {
        return None;
    }
    let s = sacrifice::offered_by(&board, mv)?;
    (s.preexisting
        && s.offer.square != mv.to()
        && see::exposure(&position(case, i - 1), board.turn())
            .on(s.offer.square)
            .is_none())
    .then_some(s.material)
}

// Require the reply AND the mover's answer on both branches. A truncated
// line cannot establish that the material was recoverable.
fn immediate(board: &Chess, line: &[String]) -> Option<u32> {
    material::shed(board, line.get(..3)?)
}

fn replay(case: Case) {
    let context = GradingContext {
        white_rating: case.game.white.rating,
        black_rating: case.game.black.rating,
        rules_version: RULES_VERSION.to_owned(),
    };
    let tuning = GradeTuning::default();
    let mut facts = Vec::new();
    let analysis = grade_game_observed(
        &case.game,
        &case.evals,
        &context,
        &GradeOptions::default(),
        &tuning,
        0,
        |f| facts.push(f.clone()),
    )
    .unwrap();
    assert_eq!(case.labels.len(), analysis.plies.len());
    for (i, p) in analysis.plies.iter().enumerate() {
        // Reconstruct the pre-trial cost from the played line alone. The
        // production grader now discounts material shared with the best line.
        let mut original = facts[i].clone();
        if original.ep_before < tuning.shed_max_ep
            && original.material_lost == Some(0)
            && let Some(reply) = case.evals.positions[i + 1].best()
        {
            let mut pv = vec![p.uci.clone()];
            pv.extend_from_slice(&reply.pv);
            original.material_lost = material::shed(&position(&case, i), &pv);
        }
        let offer = ignored(&case, i, &original);
        if offer.is_some() {
            original.sacrificed_material = 0;
        }
        let f = &original;
        let root = &case.evals.positions[i];
        let classify =
            |candidate: MoveFacts| classify_with_root(&candidate, &tuning, root, &p.uci).class;
        let baseline = classify(original.clone());
        let mut threat = baseline;
        let mut shared = baseline;
        let mut damage = baseline;
        if let Some(material) = offer {
            threat = classify(MoveFacts {
                sacrificed_material: material,
                ..f.clone()
            });
        }
        if baseline == MoveClass::Mistake
            && f.ep_before < tuning.shed_max_ep
            && let Some(lost) = f.material_lost
            && lost > 0
            && let Some(best) = root.best()
            && material::shed(&position(&case, i), &best.pv).is_some_and(|cost| cost >= lost)
        {
            shared = classify(MoveFacts {
                material_lost: Some(0),
                ..f.clone()
            });
        }
        if baseline == MoveClass::Miss
            && let Some(best) = root.best()
            && let Some(reply) = case.evals.positions[i + 1].best()
            && let [take, answer, ..] = reply.pv.as_slice()
        {
            let board = position(&case, i);
            let line = [p.uci.clone(), take.clone(), answer.clone()];
            if immediate(&board, &best.pv) == Some(0)
                && immediate(&board, &line).is_some_and(|cost| cost > 0)
            {
                damage = classify(MoveFacts {
                    opponent_prev_loss: 0.0,
                    ..f.clone()
                });
            }
        }
        // The two shipped trials are disjoint. Check the actual combined
        // grader against the two isolated predictions on every ply.
        let combined = if threat != baseline {
            assert_eq!(shared, baseline);
            threat
        } else {
            shared
        };
        assert_eq!(combined, p.class, "{} ply {}", case.name, p.ply);
        println!(
            "{},{},{},{},{},{},{}",
            case.name,
            p.ply,
            case.labels[&usize::from(p.ply)],
            baseline.id(),
            threat.id(),
            shared.id(),
            damage.id()
        );
    }
}

fn main() {
    let cases: Vec<Case> = serde_json::from_reader(std::io::stdin().lock()).unwrap();
    println!("game,ply,expected,baseline,threat,shared,damage");
    for case in cases {
        replay(case);
    }
}
