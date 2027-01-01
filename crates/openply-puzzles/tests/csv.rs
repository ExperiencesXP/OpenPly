use openply_puzzles::csv::{parse_csv, parse_lichess_csv};

const HEADER: &str = "PuzzleId,FEN,Moves,Rating,RatingDeviation,Popularity,NbPlays,Themes,GameUrl,OpeningTags,DailyDate";
const ITALIAN: &str = "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3";

#[test]
fn csv_handles_quoting_crlf_embedded_newlines_and_a_bom() {
    let rows = parse_csv("\u{feff}a,\"b,c\",\"d\"\"e\"\r\nnext,\"line1\nline2\",z\r\n").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].fields, ["a", "b,c", "d\"e"]);
    assert_eq!(rows[1].line, 2);
    assert_eq!(rows[1].fields, ["next", "line1\nline2", "z"]);
}

#[test]
fn lichess_rows_accept_the_current_header_and_reject_bad_moves_by_line() {
    let good = format!(
        "abc12345,{ITALIAN},b1c3 g8f6,1500,80,90,1000,opening development,https://lichess.org/abcd1234,Italian_Game,1607774862751"
    );
    let bad = format!("bad11111,{ITALIAN},b1c3 g8g8,1500,80,90,1000,,,,");
    let parsed = parse_lichess_csv(&format!("{HEADER}\n{good}\n{bad}\n")).unwrap();
    assert_eq!(parsed.puzzles.len(), 1);
    assert_eq!(parsed.puzzles[0].daily_date, Some(1_607_774_862_751));
    assert_eq!(parsed.errors.len(), 1);
    assert_eq!(parsed.errors[0].line, 3);
    assert!(parsed.errors[0].message.contains("illegal"));
}

#[test]
fn an_unterminated_quote_is_a_structural_error() {
    let error = parse_csv("a,\"unterminated\nb,c\n").unwrap_err();
    assert!(error.to_string().contains("unterminated"));
}

#[test]
fn byte_scanner_matches_reference_rfc4180_on_unicode_quotes_newlines_and_errors() {
    use openply_puzzles::csv::CsvRow;

    fn reference_parse_csv(text: &str) -> Result<Vec<CsvRow>, String> {
        let source = text.strip_prefix('\u{feff}').unwrap_or(text);
        let chars: Vec<char> = source.chars().collect();
        let mut rows = Vec::new();
        let mut fields = Vec::new();
        let mut field = String::new();
        let mut line = 1;
        let mut row_start = 1;
        let mut row_has_content = false;
        let mut in_quotes = false;
        let mut index = 0;
        let push_row = |rows: &mut Vec<CsvRow>,
                        fields: &mut Vec<String>,
                        field: &mut String,
                        row_has_content: &mut bool,
                        row_start: &mut usize,
                        line: usize| {
            let has_content = *row_has_content || !field.is_empty() || !fields.is_empty();
            fields.push(std::mem::take(field));
            if has_content {
                rows.push(CsvRow {
                    line: *row_start,
                    fields: std::mem::take(fields),
                });
            } else {
                fields.clear();
            }
            *row_has_content = false;
            *row_start = line;
        };
        while index < chars.len() {
            let c = chars[index];
            if in_quotes {
                if c == '"' {
                    if chars.get(index + 1) == Some(&'"') {
                        field.push('"');
                        index += 2;
                        continue;
                    }
                    in_quotes = false;
                    index += 1;
                    continue;
                }
                if c == '\n' {
                    line += 1;
                }
                field.push(c);
                index += 1;
                continue;
            }
            match c {
                '"' => {
                    if !field.is_empty() {
                        return Err(format!(
                            "CSV: unexpected quote inside a field at line {line}"
                        ));
                    }
                    in_quotes = true;
                    row_has_content = true;
                    index += 1;
                }
                ',' => {
                    row_has_content = true;
                    fields.push(std::mem::take(&mut field));
                    index += 1;
                }
                '\r' | '\n' => {
                    if c == '\r' && chars.get(index + 1) == Some(&'\n') {
                        index += 2;
                    } else {
                        index += 1;
                    }
                    line += 1;
                    push_row(
                        &mut rows,
                        &mut fields,
                        &mut field,
                        &mut row_has_content,
                        &mut row_start,
                        line,
                    );
                }
                _ => {
                    row_has_content = true;
                    field.push(c);
                    index += 1;
                }
            }
        }
        if in_quotes {
            return Err(format!(
                "CSV: unterminated quoted field starting at line {row_start}"
            ));
        }
        if row_has_content || !field.is_empty() || !fields.is_empty() {
            push_row(
                &mut rows,
                &mut fields,
                &mut field,
                &mut row_has_content,
                &mut row_start,
                line,
            );
        }
        Ok(rows)
    }

    let samples = [
        "",
        "\u{feff}\n\r\n",
        "\u{feff}a,b,c\r\n\"Ünïcode \"\"quote\"\"\nline2\",日本語,🐺\r\n\n,trailing,\rplain",
        "a,\"unterminated\nline2",
        "a,bad\"quote,c\n",
        "\"\",,\n",
        "\"a\"tail,b",
    ];
    for sample in samples {
        let actual = parse_csv(sample).map_err(|e| e.to_string());
        let expected = reference_parse_csv(sample);
        assert_eq!(actual, expected, "sample={sample:?}");
    }
    let err = parse_lichess_csv("OnlyOneCol\n\"unterminated").unwrap_err();
    assert!(err.to_string().contains("unterminated"), "{err}");
}
