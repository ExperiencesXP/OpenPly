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
