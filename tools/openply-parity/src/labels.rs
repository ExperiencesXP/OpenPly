use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Labels {
    #[serde(default = "default_source")]
    pub source: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub game_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub counts: Option<SideCounts>,
    #[serde(default)]
    pub moves: Vec<LabelledMove>,
}

fn default_source() -> String {
    "chesscom".to_string()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SideCounts {
    #[serde(default)]
    pub white: BTreeMap<String, u32>,
    #[serde(default)]
    pub black: BTreeMap<String, u32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelledMove {
    #[serde(rename = "move")]
    pub number: u16,
    #[serde(default)]
    pub white: Option<String>,
    #[serde(default)]
    pub black: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ParsedLabels {
    pub labels: Labels,
    pub warnings: Vec<String>,
}

pub fn parse_labels(text: &str) -> ParsedLabels {
    let mut parsed = ParsedLabels::default();
    parsed.labels.source = default_source();

    for (index, line) in text.lines().enumerate() {
        let line = line.trim();
        if is_pgn_header(line) {
            break;
        }
        if let Some(counts) = summary_counts(line) {
            let side = parsed.labels.counts.get_or_insert_with(SideCounts::default);
            if side.white.is_empty() {
                side.white = counts;
            } else if side.black.is_empty() {
                side.black = counts;
            } else {
                parsed.warnings.push(format!(
                    "line {}: ignored a third per-side summary block",
                    index + 1
                ));
            }
            continue;
        }
        let Some((number, body)) = numbered_row(line) else {
            continue;
        };
        let (white, black) = split_sides(body);
        let (white_label, white_note) =
            parse_side(white, number, "white", index + 1, &mut parsed.warnings);
        let (black_label, black_note) = black
            .map(|side| parse_side(side, number, "black", index + 1, &mut parsed.warnings))
            .unwrap_or((None, None));
        let note = match (white_note, black_note) {
            (Some(white), Some(black)) => Some(format!("White: {white}; Black: {black}")),
            (Some(note), None) | (None, Some(note)) => Some(note),
            (None, None) => None,
        };
        parsed.labels.moves.push(LabelledMove {
            number,
            white: white_label,
            black: black_label,
            note,
        });
    }
    parsed
}

fn summary_counts(line: &str) -> Option<BTreeMap<String, u32>> {
    let (_, body) = line.split_once(':')?;
    let mut counts = BTreeMap::new();
    for item in body.split(',') {
        let item = item.trim().trim_end_matches('.');
        let split = item.find(char::is_whitespace)?;
        let count = item[..split].trim().parse().ok()?;
        let label = canonical_label(item[split..].trim())?;
        counts.insert(label.to_string(), count);
    }
    (!counts.is_empty()).then_some(counts)
}

fn is_pgn_header(line: &str) -> bool {
    let Some(rest) = line.strip_prefix('[') else {
        return false;
    };
    let Some((name, _)) = rest.split_once(char::is_whitespace) else {
        return false;
    };
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn numbered_row(line: &str) -> Option<(u16, &str)> {
    let digits = line.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return None;
    }
    let number = line.get(..digits)?.parse().ok()?;
    if number == 0 {
        return None;
    }
    let rest = line.get(digits..)?.strip_prefix('.')?.trim_start();
    (!rest.is_empty()).then_some((number, rest))
}

fn split_sides(body: &str) -> (&str, Option<&str>) {
    let mut depth = 0_u32;
    for (index, character) in body.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                return (body[..index].trim(), Some(body[index + 1..].trim()));
            }
            _ => {}
        }
    }
    (body.trim(), None)
}

fn parse_side(
    side: &str,
    number: u16,
    color: &str,
    line: usize,
    warnings: &mut Vec<String>,
) -> (Option<String>, Option<String>) {
    let label_end = side.find('(').unwrap_or(side.len());
    let raw_label = side[..label_end].trim();
    let note = parenthesised_note(side, number, color, line, warnings);
    if raw_label.is_empty() && note.is_some() {
        return (None, note);
    }
    let label = canonical_label(raw_label);
    if label.is_none() {
        warnings.push(format!(
            "line {line}, move {number} {color}: unknown label {raw_label:?}"
        ));
    }
    (label.map(str::to_string), note)
}

fn parenthesised_note(
    side: &str,
    number: u16,
    color: &str,
    line: usize,
    warnings: &mut Vec<String>,
) -> Option<String> {
    let mut depth = 0_u32;
    let mut start = 0;
    let mut notes = Vec::new();
    for (index, character) in side.char_indices() {
        match character {
            '(' => {
                if depth == 0 {
                    start = index + 1;
                }
                depth += 1;
            }
            ')' if depth > 0 => {
                depth -= 1;
                if depth == 0 {
                    let note = side[start..index].trim();
                    if !note.is_empty() {
                        notes.push(note);
                    }
                }
            }
            _ => {}
        }
    }
    if depth != 0 {
        warnings.push(format!(
            "line {line}, move {number} {color}: unclosed parenthesised note"
        ));
    }
    (!notes.is_empty()).then(|| notes.join("; "))
}

pub(crate) fn canonical_label(raw: &str) -> Option<&'static str> {
    let normalized = raw
        .trim()
        .trim_end_matches(['.', ',', ';'])
        .to_ascii_lowercase()
        .replace(['_', '-'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    match normalized.as_str() {
        "brilliant" | "!!" => Some("brilliant"),
        "great" | "!" => Some("great"),
        "best" | "star" => Some("best"),
        "excellent" => Some("excellent"),
        "good" => Some("good"),
        "book" | "theory" => Some("book"),
        "inaccuracy" | "?!" => Some("inaccuracy"),
        "mistake" | "?" => Some("mistake"),
        "miss" | "missed win" | "missed" => Some("miss"),
        "blunder" | "??" => Some("blunder"),
        "forced" | "only move" => Some("forced"),
        _ => None,
    }
}

pub fn cross_check(labels: &Labels, pgn_plies: usize) -> Vec<String> {
    let mut warnings = Vec::new();
    let pgn_rows = pgn_plies.div_ceil(2);
    if labels.moves.len() != pgn_rows {
        warnings.push(format!(
            "{} label rows but {pgn_rows} PGN move rows ({pgn_plies} plies)",
            labels.moves.len()
        ));
    }
    for (index, row) in labels.moves.iter().enumerate() {
        let expected = index + 1;
        if usize::from(row.number) != expected {
            warnings.push(format!(
                "label row {} is numbered {}, expected {expected}",
                index + 1,
                row.number
            ));
        }
        for (side, label) in [("white", &row.white), ("black", &row.black)] {
            let ply =
                usize::from(row.number.saturating_sub(1)) * 2 + if side == "white" { 1 } else { 2 };
            if label.is_some() && ply > pgn_plies {
                warnings.push(format!(
                    "move {} {side} label refers to ply {ply}, beyond the {pgn_plies}-ply PGN",
                    row.number
                ));
            }
        }
    }

    if let Some(counts) = &labels.counts {
        for (side, summary) in [("white", &counts.white), ("black", &counts.black)] {
            let mut actual = BTreeMap::<String, u32>::new();
            for row in &labels.moves {
                let label = if side == "white" {
                    &row.white
                } else {
                    &row.black
                };
                if let Some(label) = label {
                    *actual.entry(label.clone()).or_default() += 1;
                }
            }
            let classes = summary
                .keys()
                .chain(actual.keys())
                .cloned()
                .collect::<std::collections::BTreeSet<_>>();
            for class in classes {
                let expected = summary.get(&class).copied().unwrap_or(0);
                let observed = actual.get(&class).copied().unwrap_or(0);
                if expected != observed {
                    warnings.push(format!(
                        "summary count mismatch for {side} {class}: summary {expected}, rows {observed}"
                    ));
                }
            }
        }
    }
    warnings
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_synonyms_case_insensitively_and_keeps_notes() {
        let parsed = parse_labels(
            "1. !!, STAR\n2. Great (a ! note), ?!\n3. ?, ??\n4. Theory, missed win\n5. only move, Inaccuracy\n",
        );
        let labels = parsed
            .labels
            .moves
            .iter()
            .flat_map(|row| [row.white.as_deref(), row.black.as_deref()])
            .collect::<Vec<_>>();
        assert_eq!(
            labels,
            vec![
                Some("brilliant"),
                Some("best"),
                Some("great"),
                Some("inaccuracy"),
                Some("mistake"),
                Some("blunder"),
                Some("book"),
                Some("miss"),
                Some("forced"),
                Some("inaccuracy"),
            ]
        );
        assert_eq!(parsed.labels.moves[1].note.as_deref(), Some("a ! note"));
    }

    #[test]
    fn missing_black_label_on_last_row_is_not_an_error() {
        let parsed = parse_labels("1. book, book\n2. best (mate)\n");
        assert!(parsed.warnings.is_empty());
        assert_eq!(parsed.labels.moves.len(), 2);
        assert_eq!(parsed.labels.moves[1].white.as_deref(), Some("best"));
        assert_eq!(parsed.labels.moves[1].black, None);
        assert_eq!(parsed.labels.moves[1].note.as_deref(), Some("mate"));
    }

    #[test]
    fn comma_inside_a_note_does_not_split_the_sides() {
        let parsed = parse_labels("8. miss (sacrifice, simply best), forced\n");
        assert_eq!(parsed.labels.moves[0].white.as_deref(), Some("miss"));
        assert_eq!(parsed.labels.moves[0].black.as_deref(), Some("forced"));
        assert_eq!(
            parsed.labels.moves[0].note.as_deref(),
            Some("sacrifice, simply best")
        );
    }

    #[test]
    fn reads_the_white_then_black_summary_blocks() {
        let parsed = parse_labels(
            "Alice: 1 brilliant, 2 best, 0 blunder.\nBob: 0 brilliant, 1 best, 1 blunder.\n1. !!, best\n2. best, ??\n",
        );
        let counts = parsed.labels.counts.expect("summary counts");
        assert_eq!(counts.white.get("brilliant"), Some(&1));
        assert_eq!(counts.white.get("best"), Some(&2));
        assert_eq!(counts.white.get("blunder"), Some(&0));
        assert_eq!(counts.black.get("best"), Some(&1));
        assert_eq!(counts.black.get("blunder"), Some(&1));
    }

    #[test]
    fn mismatched_summary_counts_produce_every_warning() {
        let parsed = parse_labels(
            "White: 2 best, 1 blunder.\nBlack: 1 book, 1 best.\n1. best, book\n2. best, ??\n",
        );
        let warnings = cross_check(&parsed.labels, 4);
        for (side, class, summary, rows) in [
            ("white", "blunder", 1, 0),
            ("black", "best", 1, 0),
            ("black", "blunder", 0, 1),
        ] {
            assert!(
                warnings.iter().any(|warning| {
                    warning.contains(&format!("{side} {class}"))
                        && warning.contains(&format!("summary {summary}"))
                        && warning.contains(&format!("rows {rows}"))
                }),
                "missing {side} {class} warning: {warnings:?}"
            );
        }
        assert!(
            !warnings
                .iter()
                .any(|warning| warning.contains("PGN move rows"))
        );
    }

    #[test]
    fn row_count_disagrees_with_a_longer_pgn() {
        let labels = parse_labels("1. book, book\n").labels;
        let warnings = cross_check(&labels, 4);
        assert!(
            warnings.iter().any(|warning| {
                warning.contains("1 label rows") && warning.contains("2 PGN move rows")
            }),
            "{warnings:?}"
        );
    }
}
