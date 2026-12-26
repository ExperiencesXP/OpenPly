//! Replay the frozen inputs for tools/openply-parity/tools/benchmark.py.
use openply_analysis::grade::{self, MateChange, MoveFacts};
use openply_analysis::{GradeOptions, RULES_VERSION, grade_game};
use openply_core::{Game, GameEvals, GradingContext};
use serde::Deserialize;
use serde_json::json;

#[derive(Deserialize)]
struct GameCase {
    name: String,
    game: Game,
    evals: GameEvals,
}

#[derive(Deserialize)]
struct Inputs {
    cases: Vec<GameCase>,
    rules_version: String,
    rows: Vec<Row>,
}

// Same feature defaults as the Great-only-move golden test.
#[derive(Deserialize)]
struct Row {
    name: String,
    legal_moves: u32,
    in_check: bool,
    recapture: bool,
    capture_gain: i32,
    ep_before: f64,
    ep_after: f64,
    ep_second_best: f64,
    engine_choice: bool,
    rating: u16,
}

impl Row {
    fn facts(&self) -> MoveFacts {
        MoveFacts {
            legal_moves: self.legal_moves,
            in_check: self.in_check,
            // Row names end in the played move.
            other_king_reply: false,
            only_king_move: false,
            only_safe_escape: false,
            delivers_mate: false,
            king_move: self
                .name
                .rsplit('-')
                .next()
                .is_some_and(|san| san.starts_with('K')),
            in_book: false,
            is_engine_best: self.engine_choice,
            engine_choice: self.engine_choice,
            mate_change: MateChange::None,
            tie_refused: false,
            ep_before: self.ep_before,
            ep_after: self.ep_after,
            search_loss: None,
            material_lost: None,
            cp_lost: None,
            ep_second_best: Some(self.ep_second_best),
            sacrificed_material: 0,
            refuted_sacrifice: false,
            recapture: self.recapture,
            capture_gain: self.capture_gain,
            decoy: false,
            opponent_prev_loss: 0.0,
            missed_forced_win: false,
            rating: Some(self.rating),
        }
    }
}

fn main() {
    let inputs: Inputs =
        serde_json::from_reader(std::io::stdin().lock()).expect("benchmark inputs");
    assert_eq!(inputs.rules_version, RULES_VERSION);
    let mut predictions = Vec::new();
    for GameCase { name, game, evals } in inputs.cases {
        let context = GradingContext {
            white_rating: game.white.rating,
            black_rating: game.black.rating,
            rules_version: RULES_VERSION.to_owned(),
        };
        let analysis = grade_game(
            &game,
            &evals,
            &context,
            &GradeOptions::default(),
            1_766_000_000_000,
        )
        .unwrap_or_else(|err| panic!("{name}: {err}"));
        for p in analysis.plies {
            let before = &evals.positions[usize::from(p.ply) - 1];
            predictions.push(json!({
                "case":name,"ply":p.ply,"san":p.san,"fen":before.fen,
                "depth":before.depth,"predicted":p.class.id()
            }));
        }
    }
    for row in inputs.rows {
        predictions.push(
            json!({"case":row.name,"ply":null,"fen":null,"san":null,"depth":null,
            "predicted":grade::classify(&row.facts()).class.id()}),
        );
    }
    println!(
        "{}",
        json!({"rules_version":RULES_VERSION,"predictions":predictions})
    );
}
