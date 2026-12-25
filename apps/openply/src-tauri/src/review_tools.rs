//! Review-specific backend services: opponent threats, Syzygy tablebase views with 50-move rule
//! accounting, Review-owned position search across archived games, and annotated PGN export with
//! reimport verification.

use std::collections::HashSet;

use openply_analysis::book::normalize_fen;
use openply_analysis::winprob::expected_points;
use openply_coach::{
    Arrow, ArrowColor, CoachLanguage, CoachNote, PanelFact, Span, VisualAction, VisualButton,
    panel_sentence, panel_text,
};
use openply_core::archive::Archive;
use openply_core::{
    Color, Game, GameAnalysis, GameEvals, GameId, GameResult, MoveClass, PositionEval, START_FEN,
    Score,
};
use openply_import::pgn::parse_pgn;
use openply_practice::tablebase::{TablebaseMove, TablebaseResponse};
use serde::{Deserialize, Serialize};
use shakmaty::fen::Fen;
use shakmaty::uci::UciMove;
use shakmaty::{CastlingMode, CastlingSide, Chess, Position};

use crate::bundle::san_line;
use crate::commands::Backend;
use crate::error::AppError;
use crate::practice::PracticeBackend;

// ============================================================================
// Feature 2: Opponent's threat, punishment & engine-supported defence
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreatLine {
    pub fen_start: String,
    pub ucis: Vec<String>,
    pub sans: Vec<String>,
    pub score: Score,
    pub arrows: Vec<Arrow>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ThreatReport {
    pub fen_before: String,
    pub fen_after: String,
    pub threat: Option<ThreatLine>,
    pub threat_note: String,
    pub punishment: Option<ThreatLine>,
    pub punishment_note: String,
    pub defence: Option<ThreatLine>,
    pub defence_supported: bool,
    pub defence_note: String,
}

/// Produce a legal null-move FEN (same pieces, opposite turn, no en-passant) when the side to
/// move in `fen` is not currently in check.
pub fn null_move_fen(fen: &str) -> Option<String> {
    let position = parse_chess(fen).ok()?;
    if position.is_check() {
        return None;
    }
    let mut parts: Vec<String> = fen
        .split_whitespace()
        .map(std::string::ToString::to_string)
        .collect();
    if parts.len() < 4 {
        return None;
    }
    parts[1] = if parts[1] == "b" {
        "w".to_string()
    } else {
        "b".to_string()
    };
    parts[3] = "-".to_string();
    let candidate = parts.join(" ");
    parse_chess(&candidate).ok()?;
    Some(candidate)
}

fn arrow_from_uci(uci: &str, color: ArrowColor) -> Option<Arrow> {
    // `get` instead of indexing: a malformed (non-ASCII) move from an engine or a cached eval
    // yields no arrow rather than a panic on a char boundary.
    if !uci.is_ascii() {
        return None;
    }
    Some(Arrow {
        from: uci.get(0..2)?.to_string(),
        to: uci.get(2..4)?.to_string(),
        color,
    })
}

fn build_threat_line(
    fen_start: &str,
    line: &openply_core::Line,
    color: ArrowColor,
    limit: usize,
) -> ThreatLine {
    let ucis: Vec<String> = if line.pv.is_empty() {
        vec![line.uci.clone()]
    } else {
        line.pv.iter().take(limit).cloned().collect()
    };
    let sans = san_line(fen_start, &ucis);
    let arrows = arrow_from_uci(ucis.first().map(String::as_str).unwrap_or(""), color)
        .into_iter()
        .collect();
    ThreatLine {
        fen_start: fen_start.to_string(),
        ucis,
        sans,
        score: line.score,
        arrows,
    }
}

fn score_cp_equiv(score: Score) -> i32 {
    match score {
        Score::Cp(cp) => cp,
        Score::Mate(m) if m > 0 => 100_000 - m.saturating_mul(100),
        Score::Mate(m) => -100_000 - m.saturating_mul(100),
    }
}

pub(crate) fn cached_game_evals(backend: &Backend, game_id: Option<&str>) -> Option<GameEvals> {
    let id = game_id?.trim();
    if id.is_empty() {
        return None;
    }
    let archive = backend.archive();
    let guard = archive.lock().unwrap_or_else(|e| e.into_inner());
    guard
        .get_evals(&GameId(id.to_string()), None)
        .ok()
        .flatten()
}

pub(crate) fn find_cached_eval(
    evals: Option<&GameEvals>,
    ply_hint: Option<usize>,
    fen: &str,
) -> Option<PositionEval> {
    let evals = evals?;
    let target = epd4(fen);
    if let Some(idx) = ply_hint
        && let Some(pos) = evals.positions.get(idx)
        && epd4(&pos.fen) == target
        && !pos.lines.is_empty()
    {
        return Some(pos.clone());
    }
    evals
        .positions
        .iter()
        .find(|pos| epd4(&pos.fen) == target && !pos.lines.is_empty())
        .cloned()
}

#[allow(clippy::too_many_arguments)]
pub async fn compute_threat_report(
    backend: &Backend,
    game_id: Option<&str>,
    ply: Option<usize>,
    fen_before: &str,
    fen_after: &str,
    played_uci: Option<&str>,
    depth: Option<u16>,
    language: CoachLanguage,
) -> Result<ThreatReport, AppError> {
    let before_pos = parse_chess(fen_before)?;
    let after_pos = parse_chess(fen_after)?;
    let depth = depth.unwrap_or(12).clamp(4, 16);
    let evals = cached_game_evals(backend, game_id);

    let before_eval = match find_cached_eval(
        evals.as_ref(),
        ply.and_then(|p| p.checked_sub(1)),
        fen_before,
    ) {
        Some(found) => Some(found),
        None => backend.analyse_position(fen_before, depth).await.ok(),
    };
    let after_eval = match find_cached_eval(evals.as_ref(), ply, fen_after) {
        Some(found) => Some(found),
        None if after_pos.is_game_over() => None,
        None => backend.analyse_position(fen_after, depth).await.ok(),
    };

    if before_eval.is_none() && after_eval.is_none() && !after_pos.is_game_over() {
        return Err(AppError::Engine(
            "no cached evaluation or live engine is available to analyse the threat".to_string(),
        ));
    }

    let plain = |template| panel_text(language, template, Vec::new());
    let naming =
        |template, first| panel_text(language, template, vec![("first", PanelFact::Text(first))]);

    // 1. Opponent's standing threat before the played move (null-move search).
    let (threat, threat_note) = if before_pos.is_check() {
        (
            None,
            plain("Your king is already in check before this move."),
        )
    } else if let Some(null_fen) = null_move_fen(fen_before) {
        match backend.analyse_position(&null_fen, depth).await {
            Ok(null_eval) => match null_eval.best() {
                Some(best) => {
                    let line = build_threat_line(&null_fen, best, ArrowColor::Red, 5);
                    let first = line
                        .sans
                        .first()
                        .cloned()
                        .unwrap_or_else(|| best.uci.clone());
                    (
                        Some(line),
                        naming(
                            "If you pass the turn, the opponent threatens {first}.",
                            first,
                        ),
                    )
                }
                None => (None, plain("No immediate opponent threat was found.")),
            },
            Err(_) => (
                None,
                plain("Live engine unavailable for null-move threat search."),
            ),
        }
    } else {
        (
            None,
            plain("Could not construct a null-move threat check here."),
        )
    };

    // 2. Punishment after the played move.
    let best_after_line = after_eval.as_ref().and_then(|eval| eval.best()).cloned();
    let (punishment, punishment_note) = if after_pos.is_checkmate() {
        (None, plain("The played move delivers checkmate."))
    } else if after_pos.is_game_over() {
        (None, plain("The game ends immediately after this move."))
    } else if let Some(ref line) = best_after_line {
        let built = build_threat_line(fen_after, line, ArrowColor::Blue, 6);
        let first = built
            .sans
            .first()
            .cloned()
            .unwrap_or_else(|| line.uci.clone());
        let note = match line.score {
            Score::Mate(m) if m > 0 => panel_text(
                language,
                "Opponent forces mate in {m} starting with {first}.",
                vec![
                    ("m", PanelFact::Text(m.to_string())),
                    ("first", PanelFact::Text(first)),
                ],
            ),
            _ => naming("Strongest reply after the played move is {first}.", first),
        };
        (Some(built), note)
    } else {
        (
            None,
            plain("No engine punishment is available after this move."),
        )
    };

    // 3. Defence (only when the engine supports one that meaningfully improves on the punishment).
    let best_before_line = before_eval.as_ref().and_then(|eval| eval.best()).cloned();
    let (defence, defence_supported, defence_note) = match best_before_line {
        None => (
            None,
            false,
            plain("No engine defence line is available for this position."),
        ),
        Some(best_before) => {
            let played_clean = played_uci.map(str::trim).filter(|s| !s.is_empty());
            if played_clean.is_some_and(|u| u.eq_ignore_ascii_case(&best_before.uci)) {
                (
                    None,
                    false,
                    plain("You already played the engine's strongest move here."),
                )
            } else if played_clean.is_some() {
                if let Some(ref after_best) = best_after_line {
                    let after_mover = after_best.score.negate();
                    let avoids_mate = matches!(after_mover, Score::Mate(m) if m <= 0)
                        && !matches!(best_before.score, Score::Mate(m) if m <= 0);
                    let cp_gain = score_cp_equiv(best_before.score) - score_cp_equiv(after_mover);
                    let ep_gain = expected_points(best_before.score) - expected_points(after_mover);
                    if avoids_mate || cp_gain >= 50 || ep_gain >= 0.04 {
                        let line =
                            build_threat_line(fen_before, &best_before, ArrowColor::Green, 6);
                        let first = line
                            .sans
                            .first()
                            .cloned()
                            .unwrap_or_else(|| best_before.uci.clone());
                        (
                            Some(line),
                            true,
                            naming(
                                "{first} defends against the threat and holds the position.",
                                first,
                            ),
                        )
                    } else {
                        (
                            None,
                            false,
                            plain(
                                "The engine finds no significantly better defence than the played move.",
                            ),
                        )
                    }
                } else {
                    (
                        None,
                        false,
                        plain("No reply exists after the played move to defend against."),
                    )
                }
            } else if matches!(best_before.score, Score::Mate(m) if m <= 0) {
                (
                    None,
                    false,
                    plain("The engine sees no saving defence against a forced mate."),
                )
            } else {
                let line = build_threat_line(fen_before, &best_before, ArrowColor::Green, 6);
                let first = line
                    .sans
                    .first()
                    .cloned()
                    .unwrap_or_else(|| best_before.uci.clone());
                (
                    Some(line),
                    true,
                    naming("{first} is the engine's recommended defence.", first),
                )
            }
        }
    };

    Ok(ThreatReport {
        fen_before: fen_before.to_string(),
        fen_after: fen_after.to_string(),
        threat,
        threat_note,
        punishment,
        punishment_note,
        defence,
        defence_supported,
        defence_note,
    })
}

// ============================================================================
// "Why not <move>?": a deterministic, engine-checked explanation of any legal candidate
// ============================================================================

/// One move in a candidate explanation, scored from the mover's point of view.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateMoveFacts {
    pub uci: String,
    pub san: String,
    /// Engine score after the move, from the mover's side; `None` when nothing scored it.
    pub score: Option<Score>,
    /// Expected points (0..1) for the mover after the move.
    pub ep: Option<f64>,
}

/// Everything the Review's "Ask why not…" card shows. Built only from the local engine (or the
/// game's stored evaluations), the position itself and `openply_coach::motifs`: no text in it is
/// generated by a language model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CandidateExplanation {
    /// The position the candidate is played from.
    pub fen: String,
    pub fen_after: String,
    pub candidate: CandidateMoveFacts,
    pub best: Option<CandidateMoveFacts>,
    pub played: Option<CandidateMoveFacts>,
    pub is_best: bool,
    pub is_played: bool,
    /// Expected points the candidate gives up against the engine's best move (>= 0).
    pub ep_loss_vs_best: Option<f64>,
    /// Candidate EP minus the played move's EP: negative means the candidate is worse.
    pub ep_delta_vs_played: Option<f64>,
    /// The loss-band class the candidate would have received (no special rules).
    pub class: MoveClass,
    /// Motifs the candidate itself creates (stable `openply_coach::motifs` ids).
    pub motifs_created: Vec<String>,
    /// What the opponent threatens right after the candidate.
    pub opponent_threats: Vec<String>,
    /// Motifs the opponent's best reply creates.
    pub refutation_motifs: Vec<String>,
    /// The candidate followed by the engine's best play, from `fen`; `None` when the game ends.
    pub refutation: Option<ThreatLine>,
    pub note: CoachNote,
    pub depth: u16,
    /// `"engine"` when the local engine searched the candidate, `"cache"` when it came from the
    /// game's stored multi-PV lines.
    pub source: String,
}

const REFUTATION_PLIES: usize = 8;

fn uci_to_move(position: &Chess, uci: &str) -> Option<shakmaty::Move> {
    UciMove::from_ascii(uci.trim().as_bytes())
        .ok()?
        .to_move(position)
        .ok()
}

fn san_for(position: &Chess, mv: shakmaty::Move) -> String {
    shakmaty::san::SanPlus::from_move(position.clone(), mv).to_string()
}

fn uci_string(mv: shakmaty::Move) -> String {
    UciMove::from_standard(mv).to_string()
}

fn fen_of(position: &Chess) -> String {
    Fen::from_position(position, shakmaty::EnPassantMode::Legal).to_string()
}

/// Engine score as the review prints it: `+1.4`, `-0.6`, `M3`, `-M2`.
fn score_label(score: Score) -> String {
    match score {
        Score::Cp(cp) => {
            let pawns = f64::from(cp) / 100.0;
            if cp > 0 {
                format!("+{pawns:.1}")
            } else {
                format!("{pawns:.1}")
            }
        }
        Score::Mate(m) if m >= 0 => format!("M{m}"),
        Score::Mate(m) => format!("-M{}", m.saturating_neg()),
    }
}

fn percent(ep: f64) -> String {
    format!("{:.0}%", (ep * 100.0).clamp(0.0, 100.0))
}

/// How a motif id reads after "the reply …" / "the opponent threatens …".
pub fn motif_phrase(id: &str) -> &'static str {
    match id {
        "mate_threat" => "threatens mate",
        "back_rank_threat" => "hits the weak back rank",
        "promotion_threat" => "pushes a pawn towards promotion",
        "fork" => "forks two pieces",
        "pin_absolute" => "pins a piece to the king",
        "pin_relative" => "pins a piece",
        "skewer" => "skewers a piece",
        "discovered_attack" => "opens a discovered attack",
        "hanging_piece" => "attacks a loose piece",
        "trapped_piece" => "traps a piece",
        "overloaded_defender" => "overloads a defender",
        "double_check" => "gives a double check",
        "discovered_check" => "gives a discovered check",
        "removed_defender" => "removes a defender",
        "deflection" => "draws a defender away",
        "decoy" => "lures a piece to a bad square",
        "interference" => "cuts off a defender",
        "intermezzo" => "puts an in-between check first",
        "desperado" => "sells a lost piece for something",
        "x_ray" => "protects a piece through an enemy piece",
        "battery" => "lines up two pieces against a target",
        "zugzwang" => "leaves no safe move",
        _ => "creates a tactical problem",
    }
}

fn motif_ids(motifs: &[openply_coach::motifs::Motif]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for motif in motifs {
        if !out.iter().any(|id| id == motif.id) {
            out.push(motif.id.to_string());
        }
    }
    out
}

fn text(value: impl Into<String>) -> Span {
    Span::Text { text: value.into() }
}

fn line_with_first(eval: Option<&PositionEval>, uci: &str) -> Option<openply_core::Line> {
    eval?
        .lines
        .iter()
        .find(|line| line.uci.eq_ignore_ascii_case(uci))
        .cloned()
}

/// Score (mover's side) and the opponent's best reply line after `mv` from `position`.
fn score_after_move(
    position: &Chess,
    mv: shakmaty::Move,
    after_eval: Option<&PositionEval>,
    before_eval: Option<&PositionEval>,
) -> (Option<Score>, Vec<String>, bool) {
    let uci = uci_string(mv);
    let mut after = position.clone();
    after.play_unchecked(mv);
    if after.is_checkmate() {
        return (Some(Score::Mate(1)), Vec::new(), false);
    }
    if after.is_game_over() {
        return (Some(Score::Cp(0)), Vec::new(), false);
    }
    if let Some(best) = after_eval.and_then(PositionEval::best) {
        let reply = if best.pv.is_empty() {
            vec![best.uci.clone()]
        } else {
            best.pv.clone()
        };
        return (Some(best.score.negate()), reply, true);
    }
    if let Some(line) = line_with_first(before_eval, &uci) {
        return (
            Some(line.score),
            line.pv.iter().skip(1).cloned().collect(),
            false,
        );
    }
    (None, Vec::new(), false)
}

/// Build the explanation from evaluations already in hand. Pure: the same inputs always give the
/// same card. `before` is the multi-PV evaluation of `fen`; `after_candidate` / `after_played`
/// evaluate the positions after those moves (side to move = the opponent).
pub fn build_candidate_explanation(
    fen: &str,
    played_uci: Option<&str>,
    candidate_uci: &str,
    before: Option<&PositionEval>,
    after_candidate: Option<&PositionEval>,
    after_played: Option<&PositionEval>,
    depth: u16,
) -> Result<CandidateExplanation, AppError> {
    build_rated_candidate_explanation(
        fen,
        played_uci,
        candidate_uci,
        before,
        after_candidate,
        after_played,
        depth,
        None,
        CoachLanguage::En,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_rated_candidate_explanation(
    fen: &str,
    played_uci: Option<&str>,
    candidate_uci: &str,
    before: Option<&PositionEval>,
    after_candidate: Option<&PositionEval>,
    after_played: Option<&PositionEval>,
    depth: u16,
    rating: Option<u16>,
    language: CoachLanguage,
) -> Result<CandidateExplanation, AppError> {
    let position = parse_chess(fen)?;
    let candidate_mv = uci_to_move(&position, candidate_uci).ok_or_else(|| {
        AppError::Invalid(format!(
            "{} is not a legal move in this position",
            candidate_uci.trim()
        ))
    })?;
    let candidate_uci = uci_string(candidate_mv);
    let candidate_san = san_for(&position, candidate_mv);
    let mut after_position = position.clone();
    after_position.play_unchecked(candidate_mv);
    let fen_after = fen_of(&after_position);

    let (candidate_score, reply, searched) =
        score_after_move(&position, candidate_mv, after_candidate, before);
    let Some(candidate_score) = candidate_score else {
        return Err(AppError::Engine(
            "no local engine evaluation is available for this move; choose an engine in Settings"
                .to_string(),
        ));
    };
    let candidate_ep = expected_points(candidate_score);

    let best_line = before.and_then(PositionEval::best).cloned();
    let best = best_line.as_ref().and_then(|line| {
        let mv = uci_to_move(&position, &line.uci)?;
        Some(CandidateMoveFacts {
            uci: uci_string(mv),
            san: san_for(&position, mv),
            score: Some(line.score),
            ep: Some(expected_points(line.score)),
        })
    });

    let played_mv = played_uci
        .map(str::trim)
        .filter(|uci| !uci.is_empty())
        .and_then(|uci| uci_to_move(&position, uci));
    let played = played_mv.map(|mv| {
        let uci = uci_string(mv);
        let score = if uci == candidate_uci {
            Some(candidate_score)
        } else if best.as_ref().is_some_and(|b| b.uci == uci) {
            best.as_ref().and_then(|b| b.score)
        } else {
            score_after_move(&position, mv, after_played, before).0
        };
        CandidateMoveFacts {
            san: san_for(&position, mv),
            uci,
            ep: score.map(expected_points),
            score,
        }
    });

    let is_played = played.as_ref().is_some_and(|p| p.uci == candidate_uci);
    let best_ep = best.as_ref().and_then(|b| b.ep);
    let ep_loss_vs_best = best_ep.map(|ep| (ep - candidate_ep).max(0.0));
    let is_best = best.as_ref().is_some_and(|b| b.uci == candidate_uci);
    let ep_delta_vs_played = if is_played {
        Some(0.0)
    } else {
        played
            .as_ref()
            .and_then(|p| p.ep)
            .map(|ep| candidate_ep - ep)
    };
    // Display and comparison text keep the Lichess curve. Grade and refutation use Review's curve.
    let tuning = openply_analysis::GradeTuning::default();
    let class_before = tuning.expected_points(
        best_line
            .as_ref()
            .map_or(candidate_score, |line| line.score),
        rating,
    );
    let class_loss = (class_before - tuning.expected_points(candidate_score, rating)).max(0.0);
    // A tie can earn Best. Only the literal top move gets the arrow.
    let tied = before.is_some_and(|root| {
        openply_analysis::ties_for_best(root, &candidate_uci, candidate_score, &tuning)
    }) && best_line.as_ref().is_some_and(|line| {
        openply_analysis::grade::mate_change(line.score, candidate_score)
            == openply_analysis::grade::MateChange::None
    });
    let class = openply_analysis::grade::loss_band_with(class_loss, is_best || tied, &tuning);

    let reply: Vec<String> = reply.into_iter().take(REFUTATION_PLIES).collect();
    let motifs_created = motif_ids(&openply_coach::motifs::detect(
        fen,
        std::slice::from_ref(&candidate_uci),
        1,
    ));
    let opponent_threats = if after_position.is_game_over() {
        Vec::new()
    } else {
        motif_ids(&openply_coach::motifs::detect_threats(&fen_after))
    };
    let refutation_motifs = motif_ids(&openply_coach::motifs::detect(
        &fen_after,
        &reply[..reply.len().min(1)],
        1,
    ));

    let mut line_ucis = vec![candidate_uci.clone()];
    line_ucis.extend(reply.iter().cloned());
    let line_sans = san_line(fen, &line_ucis);
    line_ucis.truncate(line_sans.len());
    let reply_san = line_sans.get(1).cloned();
    let reply_uci = line_ucis.get(1).cloned();

    let mut arrows: Vec<Arrow> = Vec::new();
    arrows.extend(arrow_from_uci(&candidate_uci, ArrowColor::Orange));
    if let Some(uci) = reply_uci.as_deref() {
        arrows.extend(arrow_from_uci(uci, ArrowColor::Red));
    }
    if let Some(b) = best.as_ref().filter(|_| !is_best) {
        arrows.extend(arrow_from_uci(&b.uci, ArrowColor::Green));
    }
    let refutation = (line_ucis.len() > 1).then(|| ThreatLine {
        fen_start: fen.to_string(),
        ucis: line_ucis.clone(),
        sans: line_sans.clone(),
        score: candidate_score,
        arrows: arrows.clone(),
    });

    let loss = ep_loss_vs_best.unwrap_or(0.0);
    let costly = matches!(
        class,
        MoveClass::Inaccuracy | MoveClass::Mistake | MoveClass::Blunder
    );
    let say = |template, facts| panel_sentence(language, template, facts);
    let fact = |facts: &CandidateMoveFacts| PanelFact::Move {
        san: facts.san.clone(),
        uci: facts.uci.clone(),
    };
    let candidate_move = || PanelFact::Move {
        san: candidate_san.clone(),
        uci: candidate_uci.clone(),
    };
    let score = |score| PanelFact::Eval(score_label(score));
    let figure = |ep| PanelFact::Text(percent(ep));

    let why = if after_position.is_checkmate() {
        say(
            "{move} delivers checkmate.",
            vec![("move", candidate_move())],
        )
    } else if after_position.is_game_over() {
        say(
            "{move} ends the game in a draw.",
            vec![("move", candidate_move())],
        )
    } else if let (true, Some(san), Some(uci)) = (costly, reply_san, reply_uci) {
        let mut facts = vec![
            ("move", candidate_move()),
            ("reply", PanelFact::Move { san, uci }),
        ];
        match candidate_score {
            Score::Mate(m) if m < 0 => {
                facts.push(("m", PanelFact::Text(m.saturating_neg().to_string())));
                say(
                    "After {move}, the reply {reply} starts a forced mate in {m}.",
                    facts,
                )
            }
            _ => {
                facts.push(("eval", score(candidate_score)));
                if let Some(id) = refutation_motifs.first() {
                    facts.push(("idea", PanelFact::Words(motif_phrase(id), Vec::new())));
                    say(
                        "After {move}, the reply {reply} {idea} and the evaluation drops to {eval}.",
                        facts,
                    )
                } else {
                    say(
                        "After {move}, the reply {reply} is strong and the evaluation drops to {eval}.",
                        facts,
                    )
                }
            }
        }
    } else if is_best {
        say(
            "{move} is the engine's top choice here.",
            vec![("move", candidate_move())],
        )
    } else {
        say(
            if costly {
                "{move} leaves the evaluation at {eval}, well short of the best move."
            } else {
                "{move} is a reasonable alternative that keeps the evaluation at {eval}."
            },
            vec![("move", candidate_move()), ("eval", score(candidate_score))],
        )
    };

    let better = match best.as_ref().filter(|_| !is_best && loss > 0.0) {
        Some(b) => match b.score {
            Some(kept) => say(
                "{best} was the engine's choice, keeping {eval}.",
                vec![("best", fact(b)), ("eval", score(kept))],
            ),
            None => say(
                "{best} was the engine's choice, keeping .",
                vec![("best", fact(b))],
            ),
        },
        None => Vec::new(),
    };

    let mut deeper: Vec<Vec<Span>> = Vec::new();
    if let (Some(best_ep), Some(b)) = (best_ep, best.as_ref()) {
        deeper.push(say(
            "Expected points: {kept} after {move} against {top} after {best} ({lost} lost).",
            vec![
                ("kept", figure(candidate_ep)),
                ("move", PanelFact::Text(candidate_san.clone())),
                ("top", figure(best_ep)),
                ("best", PanelFact::Text(b.san.clone())),
                ("lost", figure(loss)),
            ],
        ));
    }
    if let Some(p) = played.as_ref() {
        if is_played {
            deeper.push(say("This is the move played in the game.", Vec::new()));
        } else if let Some(delta) = ep_delta_vs_played {
            let gap = || vec![("gap", figure(delta.abs()))];
            let verdict = if delta.abs() < 0.005 {
                PanelFact::Words("about as good as", Vec::new())
            } else if delta > 0.0 {
                PanelFact::Words("{gap} better than", gap())
            } else {
                PanelFact::Words("{gap} worse than", gap())
            };
            deeper.push(say(
                "{move} is {verdict} the game move {played}.",
                vec![
                    ("move", candidate_move()),
                    ("verdict", verdict),
                    ("played", fact(p)),
                ],
            ));
        }
    }
    let ideas = |ids: &[String]| PanelFact::List(ids.iter().map(|id| motif_phrase(id)).collect());
    if !opponent_threats.is_empty() {
        deeper.push(say(
            "Right after {move}, the opponent {ideas}.",
            vec![
                ("move", candidate_move()),
                ("ideas", ideas(&opponent_threats)),
            ],
        ));
    }
    if !motifs_created.is_empty() {
        deeper.push(say(
            "{move} itself {ideas}.",
            vec![
                ("move", candidate_move()),
                ("ideas", ideas(&motifs_created)),
            ],
        ));
    }
    let source = if searched { "engine" } else { "cache" };
    deeper.push(if searched {
        say(
            "Checked by the local engine at depth {depth}.",
            vec![("depth", PanelFact::Text(depth.to_string()))],
        )
    } else {
        say("Taken from the game's stored engine lines.", Vec::new())
    });

    let buttons = refutation
        .as_ref()
        .map(|line| {
            vec![VisualButton {
                action: VisualAction::ShowThreat,
                label: panel_text(
                    language,
                    if costly {
                        "Show refutation"
                    } else {
                        "Show line"
                    },
                    Vec::new(),
                ),
                line: line.ucis.clone(),
                from_before: true,
                arrows: arrows.clone(),
            }]
        })
        .unwrap_or_default();

    let note = CoachNote {
        ply: 0,
        class,
        // Marks a judgement on a move that was not played; the page puts the label behind it.
        headline: vec![
            Span::Move {
                san: candidate_san.clone(),
                uci: candidate_uci.clone(),
            },
            text(" would be "),
        ],
        why,
        better,
        missed: Vec::new(),
        time: Vec::new(),
        deeper,
        arrows,
        buttons,
        aside: Vec::new(),
        replies: Vec::new(),
        retry_available: false,
    };

    Ok(CandidateExplanation {
        fen: fen.to_string(),
        fen_after,
        candidate: CandidateMoveFacts {
            uci: candidate_uci,
            san: candidate_san,
            score: Some(candidate_score),
            ep: Some(candidate_ep),
        },
        best,
        played,
        is_best,
        is_played,
        ep_loss_vs_best,
        ep_delta_vs_played,
        class,
        motifs_created,
        opponent_threats,
        refutation_motifs,
        refutation,
        note,
        depth,
        source: source.to_string(),
    })
}

/// Explain why `candidate_uci` is (or is not) a good move in `fen`, with the local engine. The
/// game's stored evaluations are used first when `game_id`/`ply` name them; the engine fills the
/// rest. Nothing leaves the machine.
#[allow(clippy::too_many_arguments)]
pub async fn explain_candidate_move(
    backend: &Backend,
    fen: &str,
    played_uci: Option<&str>,
    candidate_uci: &str,
    depth: Option<u16>,
    game_id: Option<&str>,
    ply: Option<usize>,
    language: CoachLanguage,
) -> Result<CandidateExplanation, AppError> {
    let position = parse_chess(fen)?;
    let candidate = uci_to_move(&position, candidate_uci).ok_or_else(|| {
        AppError::Invalid(format!(
            "{} is not a legal move in this position",
            candidate_uci.trim()
        ))
    })?;
    let depth = depth.unwrap_or(14).clamp(4, 18);
    let evals = cached_game_evals(backend, game_id);
    let ply_before = ply.and_then(|p| p.checked_sub(1));

    let before = match find_cached_eval(evals.as_ref(), ply_before, fen) {
        Some(found) if found.lines.len() > 1 => Some(found),
        cached => match backend.analyse_position(fen, depth).await {
            Ok(eval) => Some(eval),
            Err(_) => cached,
        },
    };

    let after_eval = |mv: shakmaty::Move| {
        let mut after = position.clone();
        after.play_unchecked(mv);
        (fen_of(&after), after.is_game_over())
    };
    let (candidate_fen, candidate_over) = after_eval(candidate);
    let after_candidate = if candidate_over {
        None
    } else {
        match backend.analyse_position(&candidate_fen, depth).await {
            Ok(eval) => Some(eval),
            Err(_) => find_cached_eval(evals.as_ref(), ply, &candidate_fen),
        }
    };

    let played = played_uci
        .map(str::trim)
        .filter(|uci| !uci.is_empty())
        .and_then(|uci| uci_to_move(&position, uci));
    let after_played = match played {
        Some(mv) if mv != candidate => {
            let (played_fen, over) = after_eval(mv);
            if over {
                None
            } else {
                match find_cached_eval(evals.as_ref(), ply, &played_fen) {
                    Some(found) => Some(found),
                    None => backend.analyse_position(&played_fen, depth).await.ok(),
                }
            }
        }
        _ => None,
    };

    let rating = game_id.and_then(|id| {
        let archive = backend.archive();
        let guard = archive.lock().unwrap_or_else(|e| e.into_inner());
        let game = guard.get_game(&GameId(id.trim().to_owned())).ok()??;
        match position.turn() {
            shakmaty::Color::White => game.white.rating,
            shakmaty::Color::Black => game.black.rating,
        }
    });
    build_rated_candidate_explanation(
        fen,
        played_uci,
        candidate_uci,
        before.as_ref(),
        after_candidate.as_ref(),
        after_played.as_ref(),
        depth,
        rating,
        language,
    )
}

// ============================================================================
// Feature 6: Syzygy tablebase view with 50-move rule accounting
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewTablebaseMove {
    pub uci: String,
    pub san: String,
    /// `"win"`, `"draw"`, or `"loss"` from the side-to-move's perspective, 50-move rule applied.
    pub outcome: String,
    pub raw_category: String,
    pub fifty_move_draw: bool,
    pub zeroing: bool,
    pub dtm: Option<i32>,
    pub dtz: Option<i32>,
    pub checkmate: bool,
    pub stalemate: bool,
    pub insufficient_material: bool,
    pub plies_to_fifty: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReviewTablebaseReport {
    pub fen: String,
    pub eligible: bool,
    pub piece_count: u32,
    pub halfmove_clock: u32,
    pub plies_to_fifty: u32,
    pub reason: Option<String>,
    pub outcome: Option<String>,
    pub raw_category: Option<String>,
    pub fifty_move_draw: bool,
    pub dtm: Option<i32>,
    pub dtz: Option<i32>,
    pub moves: Vec<ReviewTablebaseMove>,
    pub network_enabled: bool,
    pub requires_opt_in: bool,
}

#[derive(Debug, Clone)]
pub struct TablebaseEligibility {
    pub eligible: bool,
    pub piece_count: u32,
    pub halfmove_clock: u32,
    pub plies_to_fifty: u32,
    pub reason: Option<String>,
}

pub fn check_tablebase_eligibility(fen: &str) -> Result<TablebaseEligibility, AppError> {
    let position = parse_chess(fen)?;
    let piece_count = u32::try_from(position.board().occupied().count()).unwrap_or(32);
    let halfmove_clock = position.halfmoves();
    let plies_to_fifty = 100u32.saturating_sub(halfmove_clock);
    let has_castling = [shakmaty::Color::White, shakmaty::Color::Black]
        .iter()
        .any(|&c| {
            position.castles().has(c, CastlingSide::KingSide)
                || position.castles().has(c, CastlingSide::QueenSide)
        });
    let (eligible, reason) = if piece_count > 7 {
        (
            false,
            Some(format!(
                "Syzygy tablebases cover up to 7 pieces ({piece_count} pieces on the board)."
            )),
        )
    } else if has_castling {
        (
            false,
            Some(
                "Syzygy tablebases do not cover positions with remaining castling rights."
                    .to_string(),
            ),
        )
    } else {
        (true, None)
    };
    Ok(TablebaseEligibility {
        eligible,
        piece_count,
        halfmove_clock,
        plies_to_fifty,
        reason,
    })
}

fn is_zeroing_move(position: &Chess, mv: &TablebaseMove) -> bool {
    if mv.zeroing {
        return true;
    }
    let Ok(uci) = UciMove::from_ascii(mv.uci.as_bytes()) else {
        return false;
    };
    let Ok(legal) = uci.to_move(position) else {
        return false;
    };
    legal.is_zeroing()
}

fn classify_move_with_fifty_move(
    position: &Chess,
    halfmove_clock: u32,
    mv: &TablebaseMove,
) -> ReviewTablebaseMove {
    let zeroing = is_zeroing_move(position, mv);
    let next_hmc = if zeroing {
        0
    } else {
        halfmove_clock.saturating_add(1)
    };
    let plies_to_fifty = 100i32 - i32::try_from(next_hmc).unwrap_or(100);

    // Lichess `mv.category` is from the opponent's perspective AFTER `mv` is played.
    let (outcome, fifty_move_draw) = if mv.checkmate {
        ("win", false)
    } else if mv.stalemate || mv.insufficient_material {
        ("draw", false)
    } else if next_hmc >= 100 {
        ("draw", true)
    } else {
        match mv.category.as_str() {
            "loss" => {
                if mv
                    .dtz
                    .is_some_and(|dtz| i32::try_from(next_hmc).unwrap_or(100) + dtz.abs() > 100)
                {
                    ("draw", true)
                } else {
                    ("win", false)
                }
            }
            "blessed-loss" => ("draw", true),
            "draw" => ("draw", false),
            "cursed-win" => ("draw", true),
            "win" => {
                if mv
                    .dtz
                    .is_some_and(|dtz| i32::try_from(next_hmc).unwrap_or(100) + dtz.abs() > 100)
                {
                    ("draw", true)
                } else {
                    ("loss", false)
                }
            }
            _ => ("draw", false),
        }
    };

    ReviewTablebaseMove {
        uci: mv.uci.clone(),
        san: mv.san.clone(),
        outcome: outcome.to_string(),
        raw_category: mv.category.clone(),
        fifty_move_draw,
        zeroing,
        dtm: mv.dtm,
        dtz: mv.dtz,
        checkmate: mv.checkmate,
        stalemate: mv.stalemate,
        insufficient_material: mv.insufficient_material,
        plies_to_fifty,
    }
}

fn move_sort_key(mv: &ReviewTablebaseMove) -> (u8, u8, i64, String) {
    let group = match mv.outcome.as_str() {
        "win" => 0,
        "draw" => 1,
        _ => 2,
    };
    let mag = mv
        .dtm
        .map(|d| i64::from(d).abs())
        .or_else(|| mv.dtz.map(|d| i64::from(d).abs()))
        .unwrap_or(10_000);
    let secondary = match mv.outcome.as_str() {
        "win" => (u8::from(!mv.checkmate), mag),
        "draw" => (u8::from(mv.fifty_move_draw), mag),
        _ => (0, -mag),
    };
    (group, secondary.0, secondary.1, mv.san.clone())
}

pub fn classify_tablebase_report(
    fen: &str,
    raw: &TablebaseResponse,
    network_enabled: bool,
) -> Result<ReviewTablebaseReport, AppError> {
    let eligibility = check_tablebase_eligibility(fen)?;
    let position = parse_chess(fen)?;
    let hmc = eligibility.halfmove_clock;

    let mut moves: Vec<ReviewTablebaseMove> = raw
        .moves
        .iter()
        .map(|mv| classify_move_with_fifty_move(&position, hmc, mv))
        .collect();
    moves.sort_by(|a, b| {
        let ka = move_sort_key(a);
        let kb = move_sort_key(b);
        ka.cmp(&kb)
    });

    let (top_outcome, top_fifty_draw) = if raw.checkmate {
        ("loss".to_string(), false)
    } else if raw.stalemate || raw.insufficient_material {
        ("draw".to_string(), false)
    } else if hmc >= 100 {
        ("draw".to_string(), true)
    } else if moves.iter().any(|m| m.outcome == "win") {
        ("win".to_string(), false)
    } else {
        match raw.category.as_str() {
            "win" => {
                if raw
                    .dtz
                    .is_some_and(|dtz| i32::try_from(hmc).unwrap_or(100) + dtz.abs() > 100)
                {
                    ("draw".to_string(), true)
                } else {
                    ("win".to_string(), false)
                }
            }
            "cursed-win" | "blessed-loss" => ("draw".to_string(), true),
            "draw" => ("draw".to_string(), false),
            "loss" => {
                if raw
                    .dtz
                    .is_some_and(|dtz| i32::try_from(hmc).unwrap_or(100) + dtz.abs() > 100)
                    && moves.iter().all(|m| m.outcome != "loss")
                {
                    ("draw".to_string(), true)
                } else {
                    ("loss".to_string(), false)
                }
            }
            other => (other.to_string(), false),
        }
    };

    Ok(ReviewTablebaseReport {
        fen: fen.to_string(),
        eligible: eligibility.eligible,
        piece_count: eligibility.piece_count,
        halfmove_clock: hmc,
        plies_to_fifty: eligibility.plies_to_fifty,
        reason: eligibility.reason,
        outcome: Some(top_outcome),
        raw_category: Some(raw.category.clone()),
        fifty_move_draw: top_fifty_draw,
        dtm: raw.dtm,
        dtz: raw.dtz,
        moves,
        network_enabled,
        requires_opt_in: false,
    })
}

pub async fn compute_review_tablebase(
    practice: &PracticeBackend,
    fen: &str,
    game_id: Option<&str>,
) -> Result<ReviewTablebaseReport, AppError> {
    let eligibility = check_tablebase_eligibility(fen)?;
    let network_enabled = practice.tablebase_enabled().unwrap_or(false);
    if !eligibility.eligible {
        return Ok(ReviewTablebaseReport {
            fen: fen.to_string(),
            eligible: false,
            piece_count: eligibility.piece_count,
            halfmove_clock: eligibility.halfmove_clock,
            plies_to_fifty: eligibility.plies_to_fifty,
            reason: eligibility.reason,
            outcome: None,
            raw_category: None,
            fifty_move_draw: false,
            dtm: None,
            dtz: None,
            moves: Vec::new(),
            network_enabled,
            requires_opt_in: false,
        });
    }

    match practice.tablebase_for(fen, game_id).await {
        Ok(raw) => classify_tablebase_report(fen, &raw, network_enabled),
        Err(AppError::Import(msg)) if msg.contains("network judging is off") => {
            Ok(ReviewTablebaseReport {
                fen: fen.to_string(),
                eligible: true,
                piece_count: eligibility.piece_count,
                halfmove_clock: eligibility.halfmove_clock,
                plies_to_fifty: eligibility.plies_to_fifty,
                reason: Some(
                    "Enable network tablebase lookup (sends only the current FEN to tablebase.lichess.ovh)."
                        .to_string(),
                ),
                outcome: None,
                raw_category: None,
                fifty_move_draw: false,
                dtm: None,
                dtz: None,
                moves: Vec::new(),
                network_enabled: false,
                requires_opt_in: true,
            })
        }
        Err(err) => Err(err),
    }
}

// ============================================================================
// Feature 7: Review-owned position lookup across archived games
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionMatch {
    pub game_id: String,
    pub ply: u16,
    pub white: String,
    pub black: String,
    pub user_color: Option<Color>,
    pub result: GameResult,
    pub started_at: Option<i64>,
    pub opening: Option<String>,
    pub played_san: Option<String>,
    pub played_uci: Option<String>,
    pub is_current_game: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PositionLookupResult {
    pub fen: String,
    pub normalized_epd: String,
    pub total_matches: usize,
    pub matches: Vec<PositionMatch>,
}

/// Review-owned lookup over archived games. Reads `Archive` directly without depending on
/// `openply_insights`, and matches both owner and non-owner games by transposition-safe 4-field
/// normalized EPD.
pub fn find_position_in_archive(
    archive: &Archive,
    fen: &str,
    current_game_id: Option<&str>,
    limit: Option<usize>,
) -> Result<PositionLookupResult, AppError> {
    let _ = parse_chess(fen)?;
    let target_epd = epd4(&normalize_fen(fen));
    let placement = target_epd.split(' ').next().unwrap_or_default();
    let mut matches = Vec::new();

    for id in archive.games_containing_placement(placement)? {
        let Some(game) = archive.get_game(&id)? else {
            continue;
        };
        let is_current = current_game_id.is_some_and(|cur| cur == game.id.as_str());
        let opening = game
            .opening
            .as_ref()
            .map(|o| o.name.trim().to_string())
            .filter(|name| !name.is_empty());

        if epd4(&normalize_fen(&game.initial_fen)) == target_epd {
            let next = game.moves.first();
            matches.push(PositionMatch {
                game_id: game.id.as_str().to_string(),
                ply: 0,
                white: game.white.name.clone(),
                black: game.black.name.clone(),
                user_color: game.user_color,
                result: game.result,
                started_at: game.started_at,
                opening: opening.clone(),
                played_san: next.map(|m| m.san.clone()),
                played_uci: next.map(|m| m.uci.clone()),
                is_current_game: is_current,
            });
        }

        for (index, mv) in game.moves.iter().enumerate() {
            if epd4(&normalize_fen(&mv.fen_after)) == target_epd {
                let ply = u16::try_from(index + 1).unwrap_or(u16::MAX);
                let next = game.moves.get(index + 1);
                matches.push(PositionMatch {
                    game_id: game.id.as_str().to_string(),
                    ply,
                    white: game.white.name.clone(),
                    black: game.black.name.clone(),
                    user_color: game.user_color,
                    result: game.result,
                    started_at: game.started_at,
                    opening: opening.clone(),
                    played_san: next.map(|m| m.san.clone()),
                    played_uci: next.map(|m| m.uci.clone()),
                    is_current_game: is_current,
                });
            }
        }
    }

    matches.sort_by(|a, b| {
        a.is_current_game
            .cmp(&b.is_current_game)
            .then_with(|| {
                b.started_at
                    .unwrap_or(i64::MIN)
                    .cmp(&a.started_at.unwrap_or(i64::MIN))
            })
            .then_with(|| a.game_id.cmp(&b.game_id))
            .then_with(|| a.ply.cmp(&b.ply))
    });

    let total_matches = matches.len();
    let max_items = limit.unwrap_or(100).clamp(1, 500);
    matches.truncate(max_items);

    Ok(PositionLookupResult {
        fen: fen.to_string(),
        normalized_epd: target_epd,
        total_matches,
        matches,
    })
}

// ============================================================================
// Feature 10: Annotated PGN export with reimport verification
// ============================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportVariationNode {
    pub uci: String,
    pub san: String,
    #[serde(default)]
    pub note: Option<String>,
    #[serde(default)]
    pub children: Vec<ExportVariationNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportVariation {
    /// 0-based mainline move index where this variation branches (0 = alternative to move 1;
    /// `game.moves.len()` = continuation after the final move).
    pub ply: u16,
    #[serde(default)]
    pub name: Option<String>,
    pub moves: Vec<ExportVariationNode>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportNote {
    pub ply: u16,
    pub text: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportPgnOptions {
    pub game_id: String,
    #[serde(default)]
    pub include_grades: bool,
    #[serde(default)]
    pub selected_classes: Vec<String>,
    #[serde(default)]
    pub include_evals: bool,
    #[serde(default)]
    pub include_clocks: bool,
    #[serde(default)]
    pub include_coach_notes: bool,
    #[serde(default)]
    pub variations: Vec<ExportVariation>,
    #[serde(default)]
    pub notes: Vec<ExportNote>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AnnotatedPgnExport {
    pub pgn: String,
    pub verified: bool,
    pub reimported_plies: usize,
    pub warning: Option<String>,
}

const SEVEN_TAG_ROSTER: [&str; 7] = ["Event", "Site", "Date", "Round", "White", "Black", "Result"];

pub fn render_annotated_pgn(
    game: &Game,
    analysis: Option<&GameAnalysis>,
    coach: Option<&[CoachNote]>,
    options: &ExportPgnOptions,
) -> AnnotatedPgnExport {
    let mut out = String::new();
    write_pgn_headers(&mut out, game);
    out.push('\n');

    let selected: HashSet<String> = options
        .selected_classes
        .iter()
        .map(|s| s.trim().to_ascii_lowercase())
        .filter(|s| !s.is_empty())
        .collect();
    let class_selected =
        |cls: MoveClass| -> bool { selected.is_empty() || selected.contains(cls.id()) };

    let mut tokens: Vec<String> = Vec::new();
    for note in options.notes.iter().filter(|n| n.ply == 0) {
        let clean = sanitize_comment(&note.text);
        if !clean.is_empty() {
            tokens.push(format!("{{ {clean} }}"));
        }
    }

    let first = game.side_to_move_at_start();
    let start_move = fullmove_number(&game.initial_fen);
    let first_offset = if first == Color::White { 0 } else { 1 };
    let mut need_black_number = false;

    for (index, mv) in game.moves.iter().enumerate() {
        let color = if index % 2 == 0 { first } else { first.other() };
        let number =
            start_move.saturating_add(u32::try_from((index + first_offset) / 2).unwrap_or(0));
        let mut token = String::new();
        match color {
            Color::White => token.push_str(&format!("{number}. ")),
            Color::Black if index == 0 || need_black_number => {
                token.push_str(&format!("{number}... "))
            }
            Color::Black => {}
        }
        token.push_str(&mv.san);

        let ply_an = analysis.and_then(|a| a.plies.get(index));
        let mut comment_parts: Vec<String> = Vec::new();

        if options.include_grades
            && let Some(p) = ply_an
            && class_selected(p.class)
        {
            if let Some(glyph) = p.class.annotation() {
                token.push_str(glyph);
            } else {
                comment_parts.push(p.class.default_label().to_string());
            }
        }

        if options.include_clocks
            && let Some(clock_ms) = mv.clock_ms
        {
            comment_parts.push(format!("[%clk {}]", format_clock(clock_ms)));
        }

        if options.include_evals
            && let Some(p) = ply_an
        {
            let white_score = if p.color == Color::White {
                p.score_after
            } else {
                p.score_after.negate()
            };
            comment_parts.push(format!("[%eval {}]", format_pgn_eval(white_score)));
        }

        if options.include_coach_notes
            && let Some(note) = coach.and_then(|notes| notes.get(index))
            && (!options.include_grades || ply_an.is_none_or(|p| class_selected(p.class)))
        {
            let text = coach_note_text(note);
            let clean = sanitize_comment(&text);
            if !clean.is_empty() {
                comment_parts.push(clean);
            }
        }

        let ply_num = u16::try_from(index + 1).unwrap_or(u16::MAX);
        for note in options.notes.iter().filter(|n| n.ply == ply_num) {
            let clean = sanitize_comment(&note.text);
            if !clean.is_empty() {
                comment_parts.push(clean);
            }
        }

        let has_comment = !comment_parts.is_empty();
        if has_comment {
            token.push_str(" { ");
            token.push_str(&comment_parts.join(" "));
            token.push_str(" }");
        }
        tokens.push(token);

        let mut has_variation = false;
        for variation in options
            .variations
            .iter()
            .filter(|v| usize::from(v.ply) == index && !v.moves.is_empty())
        {
            let rav = render_rav(&variation.moves, variation.name.as_deref(), color, number);
            if !rav.is_empty() {
                tokens.push(rav);
                has_variation = true;
            }
        }
        need_black_number = color == Color::White && (has_comment || has_variation);
    }

    // Any variation anchored after the final game move cannot be placed as an alternative RAV to a
    // following move; emit it cleanly as a sanitized comment before the result token.
    let total_moves = game.moves.len();
    for variation in options
        .variations
        .iter()
        .filter(|v| usize::from(v.ply) >= total_moves && !v.moves.is_empty())
    {
        let start_color = if total_moves.is_multiple_of(2) {
            first
        } else {
            first.other()
        };
        let next_num =
            start_move.saturating_add(u32::try_from((total_moves + first_offset) / 2).unwrap_or(0));
        let mut flat = Vec::new();
        render_variation_nodes(&variation.moves, start_color, next_num, true, &mut flat);
        if !flat.is_empty() {
            let prefix = variation
                .name
                .as_deref()
                .map(sanitize_comment)
                .filter(|s| !s.is_empty())
                .map(|n| format!("Continuation ({n}): "))
                .unwrap_or_else(|| "Continuation: ".to_string());
            tokens.push(format!(
                "{{ {prefix}{} }}",
                sanitize_comment(&flat.join(" "))
            ));
        }
    }

    let mut body = wrap_tokens(&tokens);
    if !body.is_empty() {
        body.push(' ');
    }
    body.push_str(game.result.as_pgn());
    out.push_str(&body);
    out.push('\n');

    verify_reimport(game, out)
}

fn verify_reimport(game: &Game, pgn: String) -> AnnotatedPgnExport {
    let parsed = parse_pgn(&pgn, Some(game.platform), 0);
    if parsed.len() != 1 {
        return AnnotatedPgnExport {
            pgn,
            verified: false,
            reimported_plies: 0,
            warning: Some(format!(
                "Reimport check parsed {} games instead of 1.",
                parsed.len()
            )),
        };
    }
    match &parsed[0] {
        Err(err) => AnnotatedPgnExport {
            pgn,
            verified: false,
            reimported_plies: 0,
            warning: Some(format!("Reimport verification failed: {err}")),
        },
        Ok(reparsed) => {
            let moves_match = reparsed.moves.len() == game.moves.len()
                && reparsed
                    .moves
                    .iter()
                    .zip(game.moves.iter())
                    .all(|(a, b)| a.uci == b.uci && a.san == b.san);
            let meta_match =
                reparsed.result == game.result && reparsed.initial_fen == game.initial_fen;
            if moves_match && meta_match {
                AnnotatedPgnExport {
                    pgn,
                    verified: true,
                    reimported_plies: reparsed.moves.len(),
                    warning: None,
                }
            } else {
                AnnotatedPgnExport {
                    pgn,
                    verified: false,
                    reimported_plies: reparsed.moves.len(),
                    warning: Some(format!(
                        "Reimported {} of {} plies (metadata or move mismatch).",
                        reparsed.moves.len(),
                        game.moves.len()
                    )),
                }
            }
        }
    }
}

fn render_rav(
    nodes: &[ExportVariationNode],
    name: Option<&str>,
    color: Color,
    move_number: u32,
) -> String {
    let mut parts = Vec::new();
    if let Some(name) = name.map(sanitize_comment).filter(|s| !s.is_empty()) {
        parts.push(format!("{{ {name} }}"));
    }
    render_variation_nodes(nodes, color, move_number, true, &mut parts);
    if parts.is_empty() {
        return String::new();
    }
    format!("({})", parts.join(" "))
}

fn render_variation_nodes(
    nodes: &[ExportVariationNode],
    mut color: Color,
    mut move_number: u32,
    mut force_number: bool,
    out: &mut Vec<String>,
) {
    let mut cursor = nodes.first();
    if cursor.is_none() {
        return;
    }
    // `nodes` passed to `render_rav` are the sibling branches starting at the same position when
    // length > 1, or a single root node with recursive `children`. Support both: if `nodes` is a
    // sequential chain (`children.is_empty()` for consecutive nodes), walk linearly; if `node` has
    // `children`, walk `children[0]` as the main continuation and `children[1..]` as nested RAVs.
    if nodes.len() > 1 && nodes.iter().all(|n| n.children.is_empty()) {
        for node in nodes {
            push_variation_step(node, color, move_number, force_number, out);
            force_number = node.note.as_deref().is_some_and(|s| !s.trim().is_empty());
            if color == Color::Black {
                move_number = move_number.saturating_add(1);
            }
            color = color.other();
        }
        return;
    }

    while let Some(node) = cursor {
        push_variation_step(node, color, move_number, force_number, out);
        let has_note = node.note.as_deref().is_some_and(|s| !s.trim().is_empty());
        let next_color = color.other();
        let next_num = if color == Color::Black {
            move_number.saturating_add(1)
        } else {
            move_number
        };
        for alt in node.children.iter().skip(1) {
            let nested = render_rav(std::slice::from_ref(alt), None, next_color, next_num);
            if !nested.is_empty() {
                out.push(nested);
            }
        }
        force_number = has_note || node.children.len() > 1;
        color = next_color;
        move_number = next_num;
        cursor = node.children.first();
    }
}

fn push_variation_step(
    node: &ExportVariationNode,
    color: Color,
    move_number: u32,
    force_number: bool,
    out: &mut Vec<String>,
) {
    let mut step = String::new();
    match color {
        Color::White => step.push_str(&format!("{move_number}. ")),
        Color::Black if force_number => step.push_str(&format!("{move_number}... ")),
        Color::Black => {}
    }
    step.push_str(&node.san);
    if let Some(note) = node.note.as_deref() {
        let clean = sanitize_comment(note);
        if !clean.is_empty() {
            step.push_str(&format!(" {{ {clean} }}"));
        }
    }
    out.push(step);
}

fn sanitize_comment(raw: &str) -> String {
    raw.replace('{', "(")
        .replace('}', ")")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn format_pgn_eval(white_pov: Score) -> String {
    match white_pov {
        Score::Mate(m) => format!("#{m}"),
        Score::Cp(cp) => format!("{:+.2}", f64::from(cp) / 100.0),
    }
}

fn format_clock(ms: u64) -> String {
    let seconds = ms / 1000;
    let fraction = ms % 1000;
    let hours = seconds / 3600;
    let minutes = (seconds % 3600) / 60;
    let secs = seconds % 60;
    if fraction == 0 {
        format!("{hours}:{minutes:02}:{secs:02}")
    } else {
        format!("{hours}:{minutes:02}:{secs:02}.{fraction:03}")
    }
}

pub(crate) fn coach_note_text(note: &CoachNote) -> String {
    let mut parts = Vec::new();
    for spans in [&note.why, &note.missed, &note.better] {
        let joined = spans_text(spans);
        let trimmed = joined.trim();
        if !trimmed.is_empty() {
            parts.push(trimmed.to_string());
        }
    }
    parts.join(" ")
}

pub(crate) fn spans_text(spans: &[Span]) -> String {
    spans
        .iter()
        .map(|span| match span {
            Span::Text { text } => text.as_str(),
            Span::Move { san, .. } => san.as_str(),
            Span::Square { text, .. } => text.as_str(),
            Span::Eval { text } => text.as_str(),
        })
        .collect::<String>()
}

fn wrap_tokens(tokens: &[String]) -> String {
    let mut body = String::new();
    let mut line_len = 0usize;
    for token in tokens {
        if line_len > 0 {
            if line_len + 1 + token.len() > 80 {
                body.push('\n');
                line_len = 0;
            } else {
                body.push(' ');
                line_len += 1;
            }
        }
        body.push_str(token);
        line_len += token.len();
    }
    body
}

fn write_pgn_headers(out: &mut String, game: &Game) {
    let headers = scan_headers(&game.pgn);
    let mut has_fen = false;
    let mut has_setup = false;
    if headers.is_empty() {
        if let Some(url) = &game.url {
            write_header(out, "Site", url);
        }
        write_header(out, "Date", "????.??.??");
        write_header(out, "Round", "-");
        write_header(out, "White", &game.white.name);
        write_header(out, "Black", &game.black.name);
        write_header(out, "Result", game.result.as_pgn());
        if !game.time_control.raw.is_empty() {
            write_header(out, "TimeControl", &game.time_control.raw);
        }
        if let Some(termination) = &game.termination {
            write_header(out, "Termination", termination);
        }
    } else {
        for name in SEVEN_TAG_ROSTER {
            let value = match name {
                "White" => Some(game.white.name.clone()),
                "Black" => Some(game.black.name.clone()),
                "Result" => Some(game.result.as_pgn().to_string()),
                _ => headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v.clone()),
            };
            if let Some(value) = value {
                write_header(out, name, &value);
            }
        }
        for (name, value) in &headers {
            if SEVEN_TAG_ROSTER
                .iter()
                .any(|r| r.eq_ignore_ascii_case(name))
            {
                continue;
            }
            if name.eq_ignore_ascii_case("FEN") {
                has_fen = true;
            }
            if name.eq_ignore_ascii_case("SetUp") {
                has_setup = true;
            }
            write_header(out, name, value);
        }
    }
    if !game.initial_fen.is_empty() && game.initial_fen != START_FEN {
        if !has_setup {
            write_header(out, "SetUp", "1");
        }
        if !has_fen {
            write_header(out, "FEN", &game.initial_fen);
        }
    }
}

fn scan_headers(block: &str) -> Vec<(String, String)> {
    let mut pairs = Vec::new();
    for line in block.lines() {
        let rest = line.trim_start();
        let Some(rest) = rest.strip_prefix('[') else {
            if !rest.is_empty() {
                break;
            }
            continue;
        };
        let rest = rest.trim_start();
        let end = rest
            .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .unwrap_or(rest.len());
        if end == 0 {
            continue;
        }
        let name = rest[..end].to_string();
        let Some(mut chars) = rest[end..].trim_start().strip_prefix('"').map(str::chars) else {
            continue;
        };
        let mut value = String::new();
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    pairs.push((name, value));
                    break;
                }
                '\\' => match chars.next() {
                    Some(escaped @ ('"' | '\\')) => value.push(escaped),
                    Some(other) => {
                        value.push('\\');
                        value.push(other);
                    }
                    None => value.push('\\'),
                },
                other => value.push(other),
            }
        }
    }
    pairs
}

fn write_header(out: &mut String, name: &str, value: &str) {
    out.push('[');
    out.push_str(name);
    out.push_str(" \"");
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' | '\r' => out.push(' '),
            other => out.push(other),
        }
    }
    out.push_str("\"]\n");
}

// ============================================================================
// Shared FEN helpers
// ============================================================================

fn parse_chess(fen: &str) -> Result<Chess, AppError> {
    let parsed = Fen::from_ascii(fen.trim().as_bytes())
        .map_err(|error| AppError::Invalid(format!("invalid FEN: {error}")))?;
    parsed
        .into_position::<Chess>(CastlingMode::Standard)
        .map_err(|error| AppError::Invalid(format!("invalid chess position: {error}")))
}

fn epd4(fen: &str) -> String {
    fen.split_whitespace().take(4).collect::<Vec<_>>().join(" ")
}

fn fullmove_number(fen: &str) -> u32 {
    fen.split_whitespace()
        .nth(5)
        .and_then(|value| value.parse().ok())
        .unwrap_or(1)
        .max(1)
}

#[cfg(test)]
mod arrow_tests {
    use super::*;

    #[test]
    fn arrows_from_malformed_moves_do_not_panic() {
        assert!(arrow_from_uci("e2e4", ArrowColor::Red).is_some());
        assert!(arrow_from_uci("e2", ArrowColor::Red).is_none());
        assert!(arrow_from_uci("aé1x", ArrowColor::Red).is_none());
        assert!(arrow_from_uci("e2é4", ArrowColor::Red).is_none());
    }
}

#[cfg(test)]
mod candidate_tests {
    use super::*;
    use openply_core::Line;

    fn line(uci: &str, score: Score, pv: &[&str]) -> Line {
        Line {
            uci: uci.to_string(),
            score,
            pv: pv.iter().map(|m| (*m).to_string()).collect(),
            depth: 14,
            nodes: None,
        }
    }

    fn eval(fen: &str, lines: Vec<Line>) -> PositionEval {
        PositionEval {
            fen: fen.to_string(),
            depth: 14,
            lines,
            source: None,
        }
    }

    const G4_FEN: &str = "rnbqkbnr/pppppppp/8/8/6P1/8/PPPPPP1P/RNBQKBNR b KQkq - 0 1";

    fn start_before() -> PositionEval {
        eval(
            START_FEN,
            vec![
                line("e2e4", Score::Cp(30), &["e2e4", "e7e5"]),
                line("d2d4", Score::Cp(25), &["d2d4", "d7d5"]),
            ],
        )
    }

    #[test]
    fn cached_candidates_use_reviews_plain_band_without_the_book_override() {
        #[derive(Deserialize)]
        struct Case {
            rating: u16,
            best_cp: i32,
            candidate_cp: i32,
            expected: MoveClass,
        }
        let cases: Vec<Case> =
            serde_json::from_str(include_str!("../../../../spec/grading/plain-bands.json"))
                .unwrap();
        for case in cases {
            let before = eval(
                START_FEN,
                vec![
                    line("e2e4", Score::Cp(case.best_cp), &["e2e4"]),
                    line("d2d4", Score::Cp(case.candidate_cp), &["d2d4", "d7d5"]),
                ],
            );
            let report = build_rated_candidate_explanation(
                START_FEN,
                Some("f2f3"),
                "d2d4",
                Some(&before),
                None,
                None,
                14,
                Some(case.rating),
                CoachLanguage::En,
            )
            .unwrap();
            assert_eq!(report.class, case.expected);
            if case.candidate_cp == -40 {
                // A 40 cp slip from equality costs < 0.05 on the display curve.
                assert!(report.ep_loss_vs_best.unwrap() < 0.05);
                assert_eq!(report.note.buttons[0].label, "Show refutation");
            }
            assert_eq!(report.note.class, report.class);
        }
    }

    #[test]
    fn a_bad_candidate_gets_a_refutation_line_and_a_loss_band() {
        let before = start_before();
        let after = eval(
            G4_FEN,
            vec![line("d7d5", Score::Cp(300), &["d7d5", "h2h3", "e7e5"])],
        );
        let report = build_candidate_explanation(
            START_FEN,
            Some("d2d4"),
            "g2g4",
            Some(&before),
            Some(&after),
            None,
            14,
        )
        .unwrap();
        assert_eq!(report.candidate.san, "g4");
        assert_eq!(report.candidate.score, Some(Score::Cp(-300)));
        assert_eq!(report.best.as_ref().unwrap().san, "e4");
        assert!(!report.is_best && !report.is_played);
        assert_eq!(report.class, MoveClass::Blunder);
        assert!(report.ep_loss_vs_best.unwrap() > 0.2);
        assert!(report.ep_delta_vs_played.unwrap() < -0.2);
        let refutation = report.refutation.as_ref().expect("refutation");
        assert_eq!(refutation.fen_start, START_FEN);
        assert_eq!(refutation.ucis, ["g2g4", "d7d5", "h2h3", "e7e5"]);
        assert_eq!(refutation.sans, ["g4", "d5", "h3", "e5"]);
        assert_eq!(report.source, "engine");
        let why = spans_text(&report.note.why);
        assert_eq!(
            why,
            "After g4, the reply d5 is strong and the evaluation drops to -3.0."
        );
        assert_eq!(
            spans_text(&report.note.better),
            "e4 was the engine's choice, keeping +0.3."
        );
        assert_eq!(report.note.buttons.len(), 1);
        assert_eq!(report.note.buttons[0].label, "Show refutation");
        assert_eq!(report.note.buttons[0].line, refutation.ucis);
        assert!(report.note.buttons[0].from_before);
        let deeper: Vec<String> = report
            .note
            .deeper
            .iter()
            .map(|row| spans_text(row))
            .collect();
        assert!(
            deeper
                .iter()
                .any(|row| row.contains("worse than the game move d4")),
            "{deeper:?}"
        );
        assert!(
            report
                .note
                .arrows
                .iter()
                .any(|a| a.color == ArrowColor::Red && a.from == "d7")
        );
        assert!(
            report
                .note
                .arrows
                .iter()
                .any(|a| a.color == ArrowColor::Green && a.from == "e2")
        );
    }

    /// The sentences of the panels in this file, read from its source.
    fn panel_templates() -> Vec<&'static str> {
        let source = include_str!("review_tools.rs");
        let source = source.split("\n#[cfg(test)]").next().unwrap();
        let mut found = Vec::new();
        for marker in [
            "say(",
            "plain(",
            "naming(",
            "panel_text(language,",
            "panel_text(\n",
            "PanelFact::Words(",
            "if costly {",
            "} else {",
            "=>",
        ] {
            for after in source.split(marker).skip(1) {
                let after = after.trim_start();
                let after = after
                    .strip_prefix("language,")
                    .unwrap_or(after)
                    .trim_start();
                if let Some(text) = after.strip_prefix('"')
                    && let Some((text, _)) = text.split_once('"')
                    && text.contains(' ')
                {
                    found.push(text);
                }
            }
        }
        found.sort_unstable();
        found.dedup();
        found
    }

    #[test]
    fn every_panel_sentence_is_translated_with_its_facts() {
        let templates = panel_templates();
        assert!(templates.len() > 50, "{templates:#?}");
        for template in templates {
            let say = |language| {
                let names = template.split('{').skip(1);
                let names = names.map(|rest| rest.split('}').next().unwrap());
                let facts = names.map(|name| (name, PanelFact::Text(format!("<{name}>"))));
                panel_text(language, template, facts.collect())
            };
            let english = say(CoachLanguage::En);
            for language in [CoachLanguage::Es, CoachLanguage::De] {
                let ours = say(language);
                assert_ne!(ours, english);
                assert!(!ours.contains(['{', '}']), "{ours}");
                for name in template.split('{').skip(1) {
                    let name = name.split('}').next().unwrap();
                    assert!(ours.contains(&format!("<{name}>")), "{ours}");
                }
            }
        }
    }

    #[test]
    fn a_candidate_is_explained_in_the_language_of_the_page_with_the_same_facts() {
        let before = start_before();
        let after = eval(G4_FEN, vec![line("d7d5", Score::Cp(300), &["d7d5"])]);
        let explain = |language| {
            build_rated_candidate_explanation(
                START_FEN,
                Some("d2d4"),
                "g2g4",
                Some(&before),
                Some(&after),
                None,
                14,
                None,
                language,
            )
            .unwrap()
        };
        let (en, es, de) = (
            explain(CoachLanguage::En),
            explain(CoachLanguage::Es),
            explain(CoachLanguage::De),
        );
        assert_eq!(
            spans_text(&es.note.why),
            "Después de g4, la respuesta d5 es fuerte y la evaluación baja a -3.0."
        );
        assert_eq!(
            spans_text(&de.note.why),
            "Nach g4 ist die Antwort d5 stark, und die Bewertung fällt auf -3.0."
        );
        assert_eq!(de.note.buttons[0].label, "Widerlegung zeigen");
        let links = |note: &CoachNote| {
            let rows = [&note.why, &note.better].into_iter().chain(&note.deeper);
            let linked = rows.map(|row| {
                let spans = row.iter();
                spans
                    .filter(|span| !matches!(span, Span::Text { .. }))
                    .cloned()
                    .collect::<Vec<_>>()
            });
            linked.collect::<Vec<_>>()
        };
        for other in [&es, &de] {
            assert_eq!(links(&other.note), links(&en.note));
            assert_eq!(other.note.arrows, en.note.arrows);
            assert_eq!(other.class, en.class);
        }
    }

    #[test]
    fn a_mating_candidate_needs_no_engine_after_the_move() {
        let fen = "rnbqkbnr/pppp1ppp/8/4p3/6P1/5P2/PPPPP2P/RNBQKBNR b KQkq - 0 2";
        let before = eval(fen, vec![line("d8h4", Score::Mate(1), &["d8h4"])]);
        let report =
            build_candidate_explanation(fen, None, "d8h4", Some(&before), None, None, 14).unwrap();
        assert!(report.is_best);
        assert_eq!(report.class, MoveClass::Best);
        assert_eq!(report.candidate.san, "Qh4#");
        assert_eq!(spans_text(&report.note.why), "Qh4# delivers checkmate.");
        assert!(report.refutation.is_none());
        assert!(report.note.better.is_empty());
    }

    #[test]
    fn stored_multipv_lines_explain_a_candidate_without_a_live_engine() {
        let before = start_before();
        let report = build_candidate_explanation(
            START_FEN,
            Some("e2e4"),
            "d2d4",
            Some(&before),
            None,
            None,
            14,
        )
        .unwrap();
        assert_eq!(report.source, "cache");
        assert_eq!(report.candidate.score, Some(Score::Cp(25)));
        assert_eq!(report.class, MoveClass::Best, "5 cp behind e4");
        assert_eq!(report.refutation.unwrap().ucis, ["d2d4", "d7d5"]);
        assert!(spans_text(&report.note.why).contains("reasonable alternative"));
    }

    #[test]
    fn a_near_tie_is_best_only_when_both_searches_agree() {
        let before = start_before(); // e4 +30, d4 +25
        let grade = |reply: i32| {
            let after = eval(
                "rnbqkbnr/pppppppp/8/8/3P4/8/PPP1PPPP/RNBQKBNR b KQkq - 0 1",
                vec![line("d7d5", Score::Cp(reply), &["d7d5"])],
            );
            build_candidate_explanation(
                START_FEN,
                None,
                "d2d4",
                Some(&before),
                Some(&after),
                None,
                14,
            )
            .unwrap()
        };
        let report = grade(-22);
        assert_eq!(report.class, MoveClass::Best);
        // Only the engine's own first choice is called that.
        assert!(!report.is_best);
        assert_eq!(report.best.unwrap().uci, "e2e4");
        assert_eq!(grade(-18).class, MoveClass::Excellent);
    }

    #[test]
    fn illegal_or_unscored_candidates_are_refused_not_invented() {
        let before = start_before();
        let illegal =
            build_candidate_explanation(START_FEN, None, "e2e5", Some(&before), None, None, 14);
        assert!(matches!(illegal, Err(AppError::Invalid(_))));
        let unscored =
            build_candidate_explanation(START_FEN, None, "a2a3", Some(&before), None, None, 14);
        assert!(matches!(unscored, Err(AppError::Engine(_))));
    }

    #[test]
    fn explanations_are_deterministic() {
        let before = start_before();
        let after = eval(G4_FEN, vec![line("d7d5", Score::Cp(150), &["d7d5"])]);
        let first = build_candidate_explanation(
            START_FEN,
            None,
            "g2g4",
            Some(&before),
            Some(&after),
            None,
            14,
        );
        let second = build_candidate_explanation(
            START_FEN,
            None,
            "g2g4",
            Some(&before),
            Some(&after),
            None,
            14,
        );
        assert_eq!(first.unwrap(), second.unwrap());
    }
}
