//! Annotated PGN export with reimport verification, for the app's export and `openply-mcp`.

use std::collections::HashSet;

use openply_coach::{CoachNote, Span};
use openply_core::{Color, Game, GameAnalysis, MoveClass, PlyAnalysis, START_FEN, Score};
use serde::{Deserialize, Serialize};

use crate::pgn::parse_pgn;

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

/// The game as PGN with the chosen annotations, checked by reading it back.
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
            comment_parts.push(format!("[%eval {}]", white_eval_text(p)));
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

/// The evaluation after a move from White's side, as `[%eval]` writes it: `+0.35`, `#-3`.
pub fn white_eval_text(ply: &PlyAnalysis) -> String {
    format_pgn_eval(if ply.color == Color::White {
        ply.score_after
    } else {
        ply.score_after.negate()
    })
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

/// The coach's comment as plain text: the reason, then what was missed or better.
pub fn coach_note_text(note: &CoachNote) -> String {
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

/// Coach spans as plain text.
pub fn spans_text(spans: &[Span]) -> String {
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

fn fullmove_number(fen: &str) -> u32 {
    fen.split_whitespace()
        .nth(5)
        .and_then(|value| value.parse().ok())
        .unwrap_or(1)
        .max(1)
}
