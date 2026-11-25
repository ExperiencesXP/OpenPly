//! Small helpers that build violations and format the evidence sentences.

use shakmaty::{Role, Square};

use crate::board::role_name;
use crate::replay::Step;
use crate::{PrincipleId, PrincipleViolation, Severity};

pub(crate) fn violation(
    step: &Step<'_>,
    principle: PrincipleId,
    severity: Severity,
    title: impl Into<String>,
    explanation: String,
    advice: String,
) -> PrincipleViolation {
    PrincipleViolation {
        principle,
        ply: step.ply,
        color: if step.side == shakmaty::Color::White {
            openply_core::Color::White
        } else {
            openply_core::Color::Black
        },
        san: step.san.clone(),
        severity,
        title: title.into(),
        explanation,
        advice,
        ep_loss: step.ep_loss(),
    }
}

/// `a, b and c`.
pub(crate) fn join_and(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [one] => one.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

pub(crate) fn squares(list: &[Square]) -> String {
    join_and(&list.iter().map(ToString::to_string).collect::<Vec<_>>())
}

/// `knight on g1`, `bishop on c1`.
pub(crate) fn pieces_on(list: &[(Square, Role)]) -> String {
    join_and(
        &list
            .iter()
            .map(|(sq, role)| format!("{} on {sq}", role_name(*role)))
            .collect::<Vec<_>>(),
    )
}

/// `1 point`, `3 points`.
pub(crate) fn points(n: i32) -> String {
    if n.abs() == 1 {
        format!("{n} point")
    } else {
        format!("{n} points")
    }
}

/// Appends the engine's preferred move when it is stored.
pub(crate) fn with_best(step: &Step<'_>, advice: String) -> String {
    match step.best_san() {
        Some(best) => format!("{advice} The engine preferred {best}."),
        None => advice,
    }
}
