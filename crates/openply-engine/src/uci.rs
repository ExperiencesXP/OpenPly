//! Pure UCI parsing. No I/O.

use openply_core::Score;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InfoLine {
    pub depth: Option<u16>,
    pub seldepth: Option<u16>,
    pub multipv: u16,
    pub score: Option<Score>,
    /// `lowerbound` / `upperbound` lines are reported but must not be stored as final scores.
    pub bound: Option<Bound>,
    pub nodes: Option<u64>,
    pub nps: Option<u64>,
    pub time_ms: Option<u64>,
    pub pv: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bound {
    Lower,
    Upper,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EngineMessage {
    Id {
        name: String,
        value: String,
    },
    Option {
        name: String,
        kind: String,
        default: Option<String>,
        min: Option<i64>,
        max: Option<i64>,
    },
    UciOk,
    ReadyOk,
    Info(InfoLine),
    BestMove {
        uci: String,
        ponder: Option<String>,
    },
    /// `info string ...` and anything unrecognized.
    Other(String),
}

impl InfoLine {
    /// A line that carries a final (non-bound) score in a principal variation, i.e. one that is
    /// safe to keep as the best data for its multi-PV index.
    pub fn is_final_score(&self) -> bool {
        self.score.is_some() && self.bound.is_none() && !self.pv.is_empty()
    }
}

pub fn parse_line(line: &str) -> EngineMessage {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut tokens = line.split_ascii_whitespace();
    let Some(head) = tokens.next() else {
        return EngineMessage::Other(String::new());
    };
    match head {
        "uciok" => EngineMessage::UciOk,
        "readyok" => EngineMessage::ReadyOk,
        "info" => parse_info(line, tokens),
        "id" => {
            let rest: Vec<&str> = tokens.collect();
            parse_id(line, &rest)
        }
        "option" => {
            let rest: Vec<&str> = tokens.collect();
            parse_option(line, &rest)
        }
        "bestmove" => {
            let rest: Vec<&str> = tokens.collect();
            parse_bestmove(line, &rest)
        }
        _ => EngineMessage::Other(line.to_string()),
    }
}

fn parse_id(line: &str, rest: &[&str]) -> EngineMessage {
    match rest.first() {
        Some(&name) if rest.len() > 1 => EngineMessage::Id {
            name: name.to_string(),
            value: rest[1..].join(" "),
        },
        _ => EngineMessage::Other(line.to_string()),
    }
}

/// Full parsed UCI `option` declaration, including `var` choices for `combo` options.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedUciOption {
    pub name: String,
    pub kind: String,
    pub default: Option<String>,
    pub min: Option<i64>,
    pub max: Option<i64>,
    pub vars: Vec<String>,
}

/// Parse an `option name ...` line including any `var` choices on `combo` options.
pub fn parse_option_line(line: &str) -> Option<ParsedUciOption> {
    let line = line.trim_end_matches(['\r', '\n']);
    let mut tokens = line.split_ascii_whitespace();
    if tokens.next()? != "option" {
        return None;
    }
    let rest: Vec<&str> = tokens.collect();
    parse_option_parts(&rest)
}

fn parse_option_parts(rest: &[&str]) -> Option<ParsedUciOption> {
    let name_pos = rest.iter().position(|t| *t == "name")?;
    let after_name = &rest[name_pos + 1..];
    let type_pos = after_name.iter().position(|t| *t == "type");
    let (name_tokens, kind_tokens) = match type_pos {
        Some(p) => (&after_name[..p], &after_name[p + 1..]),
        // `name` without `type` still yields the name; the kind stays empty.
        None => (after_name, &[][..]),
    };
    if name_tokens.is_empty() {
        return None;
    }
    let kind = kind_tokens.first().copied().unwrap_or("").to_string();

    let mut default = None;
    let mut min = None;
    let mut max = None;
    let mut vars = Vec::new();
    let mut i = 0;
    while i < kind_tokens.len() {
        match kind_tokens[i] {
            "default" => {
                // A string default runs to the next known key or to the end (it may be empty and
                // may contain spaces, e.g. a path). For combo options, `var` starts the choice
                // list and is not part of the default value.
                let start = i + 1;
                let mut end = start;
                while end < kind_tokens.len()
                    && !matches!(kind_tokens[end], "min" | "max")
                    && !(kind == "combo" && kind_tokens[end] == "var")
                {
                    end += 1;
                }
                default = Some(kind_tokens[start..end].join(" "));
                i = end;
            }
            "min" => {
                min = kind_tokens.get(i + 1).and_then(|t| t.parse::<i64>().ok());
                i += 2;
            }
            "max" => {
                max = kind_tokens.get(i + 1).and_then(|t| t.parse::<i64>().ok());
                i += 2;
            }
            "var" if kind == "combo" => {
                let start = i + 1;
                let mut end = start;
                while end < kind_tokens.len()
                    && !matches!(kind_tokens[end], "var" | "min" | "max" | "default")
                {
                    end += 1;
                }
                if end > start {
                    vars.push(kind_tokens[start..end].join(" "));
                }
                i = end;
            }
            _ => i += 1,
        }
    }

    Some(ParsedUciOption {
        name: name_tokens.join(" "),
        kind,
        default,
        min,
        max,
        vars,
    })
}

fn parse_option(line: &str, rest: &[&str]) -> EngineMessage {
    match parse_option_parts(rest) {
        Some(opt) => EngineMessage::Option {
            name: opt.name,
            kind: opt.kind,
            default: opt.default,
            min: opt.min,
            max: opt.max,
        },
        None => EngineMessage::Other(line.to_string()),
    }
}

fn parse_info<'a>(line: &str, tokens: impl Iterator<Item = &'a str>) -> EngineMessage {
    let mut tokens = tokens.peekable();
    if tokens.peek() == Some(&"string") {
        return EngineMessage::Other(line.to_string());
    }

    let mut info = InfoLine {
        depth: None,
        seldepth: None,
        multipv: 1,
        score: None,
        bound: None,
        nodes: None,
        nps: None,
        time_ms: None,
        pv: Vec::new(),
    };
    let mut recognized = false;
    let mut has_currmove = false;

    while let Some(token) = tokens.next() {
        match token {
            // `currmove` lines are progress chatter, not evaluations: they must never overwrite a
            // real line, so a currmove line without a PV is reported as unknown.
            "currmove" => {
                has_currmove = true;
            }
            "depth" => {
                info.depth = tokens.next().and_then(|t| t.parse::<u16>().ok());
                recognized |= info.depth.is_some();
            }
            "seldepth" => {
                info.seldepth = tokens.next().and_then(|t| t.parse::<u16>().ok());
                recognized |= info.seldepth.is_some();
            }
            "multipv" => {
                if let Some(v) = tokens.next().and_then(|t| t.parse::<u16>().ok()) {
                    info.multipv = v.max(1);
                    recognized = true;
                }
            }
            "nodes" => {
                info.nodes = tokens.next().and_then(|t| t.parse::<u64>().ok());
                recognized |= info.nodes.is_some();
            }
            "nps" => {
                info.nps = tokens.next().and_then(|t| t.parse::<u64>().ok());
                recognized |= info.nps.is_some();
            }
            "time" => {
                info.time_ms = tokens.next().and_then(|t| t.parse::<u64>().ok());
                recognized |= info.time_ms.is_some();
            }
            "score" => {
                match tokens.peek().copied() {
                    Some("cp") => {
                        tokens.next();
                        if let Some(v) = tokens.peek().and_then(|t| t.parse::<i32>().ok()) {
                            tokens.next();
                            info.score = Some(Score::Cp(v));
                            recognized = true;
                        }
                    }
                    Some("mate") => {
                        tokens.next();
                        if let Some(v) = tokens.peek().and_then(|t| t.parse::<i32>().ok()) {
                            tokens.next();
                            info.score = Some(Score::Mate(v));
                            recognized = true;
                        }
                    }
                    _ => {}
                }
                match tokens.peek().copied() {
                    Some("lowerbound") => {
                        tokens.next();
                        info.bound = Some(Bound::Lower);
                        recognized |= info.score.is_some();
                    }
                    Some("upperbound") => {
                        tokens.next();
                        info.bound = Some(Bound::Upper);
                        recognized |= info.score.is_some();
                    }
                    _ => {}
                }
            }
            "pv" => {
                info.pv = tokens.map(str::to_string).collect();
                recognized |= !info.pv.is_empty();
                break;
            }
            _ => {}
        }
    }

    if recognized && !(has_currmove && info.pv.is_empty()) {
        EngineMessage::Info(info)
    } else {
        EngineMessage::Other(line.to_string())
    }
}

fn parse_bestmove(line: &str, rest: &[&str]) -> EngineMessage {
    let Some(&uci) = rest.first() else {
        return EngineMessage::Other(line.to_string());
    };
    let ponder = match rest.iter().position(|t| *t == "ponder") {
        Some(p) => rest.get(p + 1).map(|s| s.to_string()),
        None => None,
    };
    EngineMessage::BestMove {
        uci: uci.to_string(),
        ponder,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(line: &str) -> InfoLine {
        match parse_line(line) {
            EngineMessage::Info(i) => i,
            other => panic!("expected info, got {other:?}"),
        }
    }

    #[test]
    fn parses_id_lines() {
        assert_eq!(
            parse_line("id name Stockfish 18"),
            EngineMessage::Id {
                name: "name".into(),
                value: "Stockfish 18".into()
            }
        );
        assert_eq!(
            parse_line("id author the Stockfish developers (see AUTHORS file)"),
            EngineMessage::Id {
                name: "author".into(),
                value: "the Stockfish developers (see AUTHORS file)".into()
            }
        );
        // A bare `id name` (no value) is not an id line.
        assert!(matches!(parse_line("id name"), EngineMessage::Other(_)));
    }

    #[test]
    fn parses_spin_option_with_bounds() {
        assert_eq!(
            parse_line("option name Threads type spin default 1 min 1 max 1024"),
            EngineMessage::Option {
                name: "Threads".into(),
                kind: "spin".into(),
                default: Some("1".into()),
                min: Some(1),
                max: Some(1024),
            }
        );
        assert_eq!(
            parse_line("option name Hash type spin default 16 min 1 max 33554432"),
            EngineMessage::Option {
                name: "Hash".into(),
                kind: "spin".into(),
                default: Some("16".into()),
                min: Some(1),
                max: Some(33554432),
            }
        );
    }

    #[test]
    fn parses_option_names_with_spaces() {
        assert_eq!(
            parse_line("option name Clear Hash type button"),
            EngineMessage::Option {
                name: "Clear Hash".into(),
                kind: "button".into(),
                default: None,
                min: None,
                max: None,
            }
        );
        assert_eq!(
            parse_line("option name Move Overhead type spin default 10 min 0 max 5000"),
            EngineMessage::Option {
                name: "Move Overhead".into(),
                kind: "spin".into(),
                default: Some("10".into()),
                min: Some(0),
                max: Some(5000),
            }
        );
    }

    #[test]
    fn parses_string_and_check_options() {
        assert_eq!(
            parse_line("option name EvalFile type string default nn-1111cefa1111.nnue"),
            EngineMessage::Option {
                name: "EvalFile".into(),
                kind: "string".into(),
                default: Some("nn-1111cefa1111.nnue".into()),
                min: None,
                max: None,
            }
        );
        assert_eq!(
            parse_line("option name SyzygyPath type string default <empty>"),
            EngineMessage::Option {
                name: "SyzygyPath".into(),
                kind: "string".into(),
                default: Some("<empty>".into()),
                min: None,
                max: None,
            }
        );
        assert_eq!(
            parse_line("option name Ponder type check default false"),
            EngineMessage::Option {
                name: "Ponder".into(),
                kind: "check".into(),
                default: Some("false".into()),
                min: None,
                max: None,
            }
        );
        // An empty string default is preserved as an empty string, not dropped.
        assert_eq!(
            parse_line("option name Debug Log File type string default"),
            EngineMessage::Option {
                name: "Debug Log File".into(),
                kind: "string".into(),
                default: Some(String::new()),
                min: None,
                max: None,
            }
        );
    }

    #[test]
    fn parses_uciok_and_readyok() {
        assert_eq!(parse_line("uciok"), EngineMessage::UciOk);
        assert_eq!(parse_line("readyok"), EngineMessage::ReadyOk);
        assert_eq!(parse_line("uciok\r"), EngineMessage::UciOk);
    }

    #[test]
    fn parses_full_info_line() {
        let i = info(
            "info depth 12 seldepth 18 multipv 1 score cp 34 nodes 123456 nps 500000 \
             hashfull 12 tbhits 0 time 250 pv e2e4 e7e5 g1f3",
        );
        assert_eq!(i.depth, Some(12));
        assert_eq!(i.seldepth, Some(18));
        assert_eq!(i.multipv, 1);
        assert_eq!(i.score, Some(Score::Cp(34)));
        assert_eq!(i.bound, None);
        assert_eq!(i.nodes, Some(123456));
        assert_eq!(i.nps, Some(500000));
        assert_eq!(i.time_ms, Some(250));
        assert_eq!(i.pv, vec!["e2e4", "e7e5", "g1f3"]);
        assert!(i.is_final_score());
    }

    #[test]
    fn default_multipv_is_one() {
        let i = info("info depth 3 score cp -12 pv g1f3");
        assert_eq!(i.multipv, 1);
        assert_eq!(i.score, Some(Score::Cp(-12)));
    }

    #[test]
    fn parses_mate_scores() {
        let i = info(
            "info depth 5 seldepth 8 multipv 1 score mate 1 nodes 1234 nps 617000 time 2 pv d1h5 g8f6",
        );
        assert_eq!(i.score, Some(Score::Mate(1)));

        let i = info("info depth 8 score mate -3 pv h7h8q");
        assert_eq!(i.score, Some(Score::Mate(-3)));

        let i = info("info depth 1 score mate 0 pv d8h4");
        assert_eq!(i.score, Some(Score::Mate(0)));
    }

    #[test]
    fn records_bounds_and_marks_them_not_final() {
        let i = info(
            "info depth 20 seldepth 30 multipv 1 score cp 25 lowerbound nodes 1 time 1 pv e2e4",
        );
        assert_eq!(i.bound, Some(Bound::Lower));
        assert_eq!(i.score, Some(Score::Cp(25)));
        // A bound score must never be treated as a final score.
        assert!(!i.is_final_score());

        let i = info("info depth 20 score cp -25 upperbound nodes 1 time 1 pv e2e4");
        assert_eq!(i.bound, Some(Bound::Upper));
        assert_eq!(i.score, Some(Score::Cp(-25)));
        assert!(!i.is_final_score());
    }

    #[test]
    fn parses_multipv_index() {
        let i = info("info depth 18 multipv 3 score cp 8 nodes 10 time 5 pv b1c3 b8c6");
        assert_eq!(i.multipv, 3);
        assert_eq!(i.pv, vec!["b1c3", "b8c6"]);
    }

    #[test]
    fn tolerates_unknown_tokens_in_info() {
        let i = info("info depth 10 wdl 300 500 200 score cp 5 pv e2e4 something new");
        assert_eq!(i.depth, Some(10));
        assert_eq!(i.score, Some(Score::Cp(5)));
        assert_eq!(i.pv, vec!["e2e4", "something", "new"]);
    }

    #[test]
    fn pv_takes_everything_to_end_of_line() {
        let i = info("info depth 4 score cp 1 pv e2e4 e7e5 g1f3 b8c6 f1b5");
        assert_eq!(i.pv.len(), 5);
        assert_eq!(i.pv.last().unwrap(), "f1b5");
    }

    #[test]
    fn info_string_is_other() {
        assert_eq!(
            parse_line("info string NNUE evaluation using nn-1111cefa1111.nnue"),
            EngineMessage::Other("info string NNUE evaluation using nn-1111cefa1111.nnue".into())
        );
    }

    #[test]
    fn currmove_line_is_other() {
        assert_eq!(
            parse_line("info currmove e2e4 currmovenumber 1"),
            EngineMessage::Other("info currmove e2e4 currmovenumber 1".into())
        );
        assert_eq!(
            parse_line("info depth 6 currmove d2d4 currmovenumber 12"),
            EngineMessage::Other("info depth 6 currmove d2d4 currmovenumber 12".into())
        );
    }

    #[test]
    fn parses_bestmove_with_and_without_ponder() {
        assert_eq!(
            parse_line("bestmove e2e4 ponder e7e5"),
            EngineMessage::BestMove {
                uci: "e2e4".into(),
                ponder: Some("e7e5".into())
            }
        );
        assert_eq!(
            parse_line("bestmove g1f3"),
            EngineMessage::BestMove {
                uci: "g1f3".into(),
                ponder: None
            }
        );
        assert_eq!(
            parse_line("bestmove 0000"),
            EngineMessage::BestMove {
                uci: "0000".into(),
                ponder: None
            }
        );
    }

    #[test]
    fn parses_bestmove_none() {
        assert_eq!(
            parse_line("bestmove (none)"),
            EngineMessage::BestMove {
                uci: "(none)".into(),
                ponder: None
            }
        );
    }

    #[test]
    fn unrecognized_lines_are_other() {
        assert_eq!(parse_line(""), EngineMessage::Other(String::new()));
        assert_eq!(
            parse_line("registration error"),
            EngineMessage::Other("registration error".into())
        );
        assert!(matches!(parse_line("bestmove"), EngineMessage::Other(_)));
    }

    #[test]
    fn trims_windows_line_endings() {
        let i = info("info depth 7 score cp 10 pv e2e4\r");
        assert_eq!(i.pv, vec!["e2e4"]);
        assert_eq!(
            parse_line("bestmove e2e4 ponder e7e5\r\n"),
            EngineMessage::BestMove {
                uci: "e2e4".into(),
                ponder: Some("e7e5".into())
            }
        );
    }

    #[test]
    fn malformed_numbers_do_not_panic() {
        let i = info("info depth x score cp y nodes z pv e2e4");
        assert_eq!(i.depth, None);
        assert_eq!(i.score, None);
        assert_eq!(i.nodes, None);
        assert_eq!(i.pv, vec!["e2e4"]);
    }

    #[test]
    fn combo_option_default_stops_before_var_choices() {
        let line = "option name Style type combo default Normal var Solid var Normal var Risky";
        assert_eq!(
            parse_line(line),
            EngineMessage::Option {
                name: "Style".into(),
                kind: "combo".into(),
                default: Some("Normal".into()),
                min: None,
                max: None,
            }
        );
        let parsed = parse_option_line(line).expect("combo option");
        assert_eq!(parsed.name, "Style");
        assert_eq!(parsed.default.as_deref(), Some("Normal"));
        assert_eq!(parsed.vars, vec!["Solid", "Normal", "Risky"]);
    }

    #[test]
    fn unknown_score_kind_does_not_swallow_following_keyword() {
        let i = info("info depth 10 score winrate nodes 500 pv e2e4 e7e5");
        assert_eq!(i.depth, Some(10));
        assert_eq!(i.score, None);
        assert_eq!(i.nodes, Some(500));
        assert_eq!(i.pv, vec!["e2e4", "e7e5"]);

        let i = info("info depth 10 score unknown pv d2d4");
        assert_eq!(i.pv, vec!["d2d4"]);
    }
}
