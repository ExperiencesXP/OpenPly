//! The conversations: every question under every personality, on real games.

use crate::testkit::{self, plain};
use crate::{
    CoachDetail, CoachPersona, CoachReply, CoachVoice, coach_notes_with_evals, game_talk_with_voice,
};

fn show(replies: &[CoachReply], depth: usize, out: &mut String) {
    for reply in replies {
        let about = reply
            .about
            .as_ref()
            .map(|a| format!(" [{} @{}]", a.san, a.ply))
            .unwrap_or_default();
        out.push_str(&format!(
            "{}{:?}{about}: {}\n",
            "    ".repeat(depth),
            reply.question,
            plain(&reply.answer)
        ));
        show(&reply.next, depth + 1, out);
    }
}

/// Prints whole conversations, so the copy can be read in the test output.
#[test]
fn conversations_read_like_conversations() {
    for number in 1..=3 {
        let (game, analysis, evals) = testkit::preview_game(number);
        for persona in CoachPersona::ALL {
            let voice = CoachVoice {
                persona,
                detail: CoachDetail::Normal,
                ..CoachVoice::default()
            };
            let mut out = format!("== game {number} {}\n", persona.name());
            show(&game_talk_with_voice(&game, &analysis, voice), 1, &mut out);
            for note in coach_notes_with_evals(&game, &analysis, Some(&evals), voice) {
                out.push_str(&format!(
                    "{} {} [{}] {} | {} | {}\n",
                    note.ply,
                    analysis.plies[usize::from(note.ply) - 1].san,
                    note.class.id(),
                    plain(&note.why),
                    plain(&note.better),
                    plain(&note.aside)
                ));
                show(&note.replies, 1, &mut out);
            }
            println!("{out}");
        }
    }
}
