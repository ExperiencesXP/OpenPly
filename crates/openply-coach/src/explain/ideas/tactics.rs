//! Lead ideas for the tactical patterns beyond forks, pins, discoveries and overloads.
//!
//! [`crate::motifs::patterns`] has already proved its patterns against every legal reply. Skewers
//! and trapped pieces are found from the shape alone, so they have to pass the same test here, and
//! to be new, before the coach leads with them.
use super::*;
use crate::motifs::patterns;

pub(super) fn recognize(c: &PositionChange<'_>, motifs: &[Motif]) -> Vec<Candidate> {
    motifs.iter().filter_map(|m| candidate(c, m)).collect()
}

/// Whether `concept` is a tactic, which the Tactician leads with before any plain check.
pub(super) fn is_tactic(concept: &str) -> bool {
    patterns::is_pattern(concept)
        || matches!(concept, "fork" | "discovery" | "skewer" | "trapped_piece")
}

fn candidate(c: &PositionChange<'_>, m: &Motif) -> Option<Candidate> {
    let at: Vec<Square> = (0..m.squares.len()).filter_map(|i| sq(m, i)).collect();
    let has = |i: usize| at.get(i).copied();
    let mate = |squares: usize| at.len() == squares;
    // The rank, and which squares the arrows join.
    let (rank, marks): (u8, &[(usize, usize)]) = match m.id {
        "double_check" => (91, &[(0, 2), (1, 2)]),
        "discovered_check" if at.len() > 3 => (91, &[(0, 1), (2, 3)]),
        "discovered_check" => (90, &[(0, 1)]),
        "zugzwang" => (89, &[]),
        // Without the offer's own sentence this is the only place the point is made.
        "decoy" => (if mate(4) { 95 } else { 93 }, &[(1, 0), (3, 2)]),
        "deflection" if mate(4) => (95, &[(1, 0), (3, 2)]),
        "deflection" => (89, &[(1, 0), (1, 2)]),
        "removed_defender" => (88, &[(0, 1), (0, 2)]),
        "interference" => (88, &[(1, 2)]),
        "intermezzo" => (87, &[(0, 1)]),
        "skewer" if is_proven(c, m) => (86, &[(0, 2)]),
        "trapped_piece" if is_proven(c, m) => (85, &[(0, 1)]),
        "desperado" => (83, &[]),
        "battery" => (77, &[(1, 0), (0, 2)]),
        "x_ray" => (74, &[(0, 2)]),
        _ => return None,
    };
    let concept = match m.id {
        "double_check" | "discovered_check" => "discovery",
        id => id,
    };
    // A captured defender leaves nothing to point at but the piece it guarded.
    let marks = if m.id == "removed_defender" && has(0) == has(1) {
        &[]
    } else {
        marks
    };
    let mut idea = Candidate::new(
        concept,
        rank,
        crate::ply::describe_motif(c.after, m, c.turn)?,
    );
    for &(from, to) in marks {
        idea = idea.mark(has(from)?, has(to)?);
    }
    Some(idea)
}

/// Whether a skewer or trapped piece, which the detector finds from the shape alone, really wins
/// something and is new.
pub(super) fn is_proven(c: &PositionChange<'_>, m: &Motif) -> bool {
    let at: Vec<Square> = (0..m.squares.len()).filter_map(|i| sq(m, i)).collect();
    match m.id {
        "skewer" => is_real_skewer(c, &at),
        "trapped_piece" => at.get(1).is_some_and(|&piece| is_really_trapped(c, piece)),
        _ => false,
    }
}

/// The detector already dropped standing skewers. This also drops one whose front piece was on the
/// line before the slider's own side did anything, and one with nothing but a pawn at the back or
/// a rear piece that does not fall when the front one steps aside.
fn is_real_skewer(c: &PositionChange<'_>, at: &[Square]) -> bool {
    let &[slider, front, rear] = at else {
        return false;
    };
    let (old, new) = (c.before.board(), c.after.board());
    (slider == c.to || old.attacks_from(slider) != new.attacks_from(slider))
        && new.role_at(rear) != Some(Role::Pawn)
        && patterns::falls_after_some_reply(c.after, front, rear)
        && patterns::wins_one_of(c.after, &[front, rear])
}

fn is_really_trapped(c: &PositionChange<'_>, piece: Square) -> bool {
    use openply_analysis::see;
    let was = see::with_turn(c.before, c.after.turn())
        .is_none_or(|before| see::is_trapped(&before, piece));
    !was && see::is_trapped(c.after, piece) && patterns::wins_one_of(c.after, &[piece])
}
