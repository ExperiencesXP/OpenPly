//! The talk about the whole game: where it turned, what went well, what to work on.

use openply_core::{Color, Game, GameAnalysis};

use crate::actor::Perspective;
use crate::persona::CoachVoice;
use crate::{CoachAbout, CoachQuestion, CoachReply, Span, explain, summary};

pub(crate) fn build(game: &Game, analysis: &GameAnalysis, voice: CoachVoice) -> Vec<CoachReply> {
    let perspective = Perspective::for_game(game, voice.addressing);
    turning_point(game, analysis, &perspective)
        .into_iter()
        .collect()
}

fn turning_point(
    game: &Game,
    analysis: &GameAnalysis,
    perspective: &Perspective,
) -> Option<CoachReply> {
    let turning = summary::turning_ply(analysis)?;
    let ply = analysis.plies.iter().find(|p| p.ply == turning)?;
    let side = game.user_color.unwrap_or(Color::White);
    let own = |ep: f64| if side == ply.color { ep } else { 1.0 - ep };
    let clause = |ep| explain::standing_text(perspective.of_core(side), own(ep));
    Some(CoachReply {
        question: CoachQuestion::TurningPoint,
        about: Some(CoachAbout {
            san: ply.san.clone(),
            uci: ply.uci.clone(),
            ply: ply.ply,
        }),
        answer: vec![
            Span::Text {
                text: "The game turned with ".to_string(),
            },
            Span::Move {
                san: ply.san.clone(),
                uci: ply.uci.clone(),
            },
            Span::Text {
                text: format!(
                    " on move {}. Before it, {}; after it, {}.",
                    summary::move_number(game, ply.ply),
                    clause(ply.ep_before),
                    clause(ply.ep_after)
                ),
            },
        ],
        next: Vec::new(),
    })
}
