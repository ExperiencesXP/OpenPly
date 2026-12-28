//! `openply://` deep links, as the app parses them.
//!
//! `PLAN.md` section 3.1 defines the four visible routes (`game`, `player`, `insights`, `import`)
//! and section 3.2's `app.open` hands any of them to the OS opener. The app additionally accepts
//! `review/<gameId>` (the same destination as `game/<gameId>`) and `open?pgn=…`, which is how a
//! PGN pasted into a link reaches the import dialog pre-filled.
//!
//! Every parameter is untrusted. Parsing only produces a route the UI navigates to; nothing here
//! writes to the archive or starts work.

use serde::Serialize;

/// Longest accepted link. Generous enough for a short PGN in `open?pgn=…`, far below the Windows
/// command-line limit.
pub const MAX_LINK_LEN: usize = 16 * 1024;
/// Longest accepted game id (the archive's ids are far shorter).
const MAX_GAME_ID: usize = 256;

/// A parsed, validated link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct DeepLink {
    /// The link exactly as received, for logging and for the UI's history.
    pub url: String,
    #[serde(flatten)]
    pub route: Route,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Route {
    /// Open one game in the review. `openply://game/<id>` and `openply://review/<id>`.
    Review {
        game_id: String,
    },
    /// Import dialog pre-filled with a PGN.
    Open {
        pgn: String,
    },
    /// Import dialog pre-filled with an account.
    Import {
        source: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        user: Option<String>,
    },
    Player {
        platform: String,
        username: String,
    },
    Insights,
    Train {
        #[serde(skip_serializing_if = "Option::is_none")]
        section: Option<String>,
    },
}

impl Route {
    /// The kind of route, for the log. What it points at is private.
    pub fn name(&self) -> &'static str {
        match self {
            Route::Review { .. } => "review",
            Route::Open { .. } => "open",
            Route::Import { .. } => "import",
            Route::Player { .. } => "player",
            Route::Insights => "insights",
            Route::Train { .. } => "train",
        }
    }
}

/// Links that arrive before the webview listens for them.
///
/// The link that launched the app (and any that arrive while the UI is still starting) would be
/// lost if emitted as an event nobody listens to yet. They wait here until the UI subscribes and
/// calls `take_pending_deep_links`; from then on links are emitted as `deep-link` events.
#[derive(Debug, Default)]
pub struct DeepLinkInbox {
    state: std::sync::Mutex<InboxState>,
}

#[derive(Debug, Default)]
struct InboxState {
    ready: bool,
    pending: Vec<DeepLink>,
}

/// Most links kept while the UI starts (a flood of launches cannot grow the queue without bound).
const MAX_PENDING_LINKS: usize = 16;

impl DeepLinkInbox {
    /// Accept a validated link: `Some` when it should be emitted now, `None` when it was queued.
    pub fn accept(&self, link: DeepLink) -> Option<DeepLink> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        if state.ready {
            return Some(link);
        }
        // The OS can report the launching link twice (as the current link and as an event).
        if !state.pending.iter().any(|queued| queued.url == link.url)
            && state.pending.len() < MAX_PENDING_LINKS
        {
            state.pending.push(link);
        }
        None
    }

    /// Hand the queued links to the UI, which now listens: later links are emitted directly.
    pub fn take(&self) -> Vec<DeepLink> {
        let mut state = self.state.lock().unwrap_or_else(|error| error.into_inner());
        state.ready = true;
        std::mem::take(&mut state.pending)
    }
}

/// Parse a link (full `openply://…` URL, or the bare `game/<id>` form the bridge uses).
///
/// Rejects control characters, whitespace, other schemes, unknown routes and malformed
/// percent-escapes before anything reaches the webview or the archive.
pub fn parse(raw: &str) -> Result<DeepLink, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("deep link is empty".to_string());
    }
    if trimmed.len() > MAX_LINK_LEN {
        return Err(format!("deep link is longer than {MAX_LINK_LEN} bytes"));
    }
    if trimmed
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '<' || c == '>')
    {
        return Err("deep link contains characters that a link may not carry".to_string());
    }
    let rest = match trimmed.split_once("://") {
        Some((scheme, rest)) => {
            if !scheme.eq_ignore_ascii_case("openply") {
                return Err(format!("deep links start with openply://, not {scheme}://"));
            }
            rest
        }
        None => trimmed,
    };
    let (path, query) = match rest.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (rest, None),
    };
    // Windows hands an OS-registered link without a path over as `openply://insights/`, so one
    // trailing slash is not a path segment.
    let path = path.strip_suffix('/').unwrap_or(path);
    let segments: Vec<&str> = path.split('/').collect();
    let head = segments.first().copied().unwrap_or_default();
    let tail = &segments[1..];
    for segment in &segments {
        if !segment.chars().all(safe_char) {
            return Err(format!(
                "route segment \"{segment}\" contains characters a deep link may not carry"
            ));
        }
    }
    if let Some(query) = query {
        let mut seen = Vec::new();
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            if !key.chars().all(safe_char)
                || !value.chars().all(safe_value_char)
                || (value.contains('\'') && (head != "open" || key != "pgn"))
            {
                return Err(format!(
                    "openply://{head} \"{key}\" contains characters a deep link may not carry"
                ));
            }
            if seen.contains(&key) {
                return Err(format!("openply://{head} must not repeat \"{key}\""));
            }
            seen.push(key);
        }
    }

    let route = match head {
        "game" | "review" => {
            let Some(id) = tail.first().copied().filter(|id| !id.is_empty()) else {
                return Err("openply://game needs exactly one game id".to_string());
            };
            if tail.len() != 1 {
                return Err("openply://game needs exactly one game id".to_string());
            }
            if id.len() > MAX_GAME_ID {
                return Err("game id is too long".to_string());
            }
            Route::Review {
                game_id: identifier(id)?,
            }
        }
        "open" => {
            let query = query.ok_or_else(|| "openply://open needs ?pgn=…".to_string())?;
            let pgn = query_value(query, "pgn")
                .ok_or_else(|| "openply://open needs ?pgn=…".to_string())?;
            if pgn.is_empty() {
                return Err("openply://open pgn must not be empty".to_string());
            }
            Route::Open {
                pgn: percent_decode(&pgn)?,
            }
        }
        "import" => {
            let query = query.ok_or_else(|| "openply://import needs a query".to_string())?;
            let source = query_value(query, "source").ok_or_else(|| {
                "openply://import needs source=chesscom or source=lichess".to_string()
            })?;
            if source != "chesscom" && source != "lichess" {
                return Err("openply://import needs source=chesscom or source=lichess".to_string());
            }
            let user = query_value(query, "user")
                .filter(|user| !user.is_empty())
                .as_deref()
                .map(identifier)
                .transpose()?;
            Route::Import { source, user }
        }
        "player" => {
            let (platform, username) = match tail {
                [platform, username, ..] if !platform.is_empty() && !username.is_empty() => {
                    (*platform, *username)
                }
                _ => return Err("openply://player needs a platform and a username".to_string()),
            };
            if tail.len() != 2 {
                return Err("openply://player needs a platform and a username".to_string());
            }
            if platform != "chesscom" && platform != "lichess" {
                return Err("openply://player platform must be chesscom or lichess".to_string());
            }
            Route::Player {
                platform: platform.to_string(),
                username: identifier(username)?,
            }
        }
        "insights" => {
            if !tail.is_empty() {
                return Err("openply://insights takes no path".to_string());
            }
            Route::Insights
        }
        "train" | "puzzles" => {
            let mut section = if head == "puzzles" {
                Some("puzzles".to_string())
            } else {
                tail.first()
                    .map(|section| identifier(section))
                    .transpose()?
            };
            if section.as_deref() == Some("") {
                section = None;
            }
            if tail.len() > usize::from(head == "train") {
                return Err("openply://train takes at most one section".to_string());
            }
            Route::Train { section }
        }
        "" => return Err("deep link has no route".to_string()),
        other => {
            return Err(format!(
                "\"{other}\" is not an OpenPly route; expected game, review, open, player, \
                 insights or import"
            ));
        }
    };

    Ok(DeepLink {
        url: trimmed.to_string(),
        route,
    })
}

/// Characters a route segment may contain: enough for ids, platform names and user names, and
/// nothing a shell or an opener could act on.
fn safe_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '%' | '@' | '+')
}

/// Query values additionally allow the characters `encodeURIComponent` leaves literal in a payload
/// (a PGN in `open?pgn=`). They still never reach a shell: the value is only handed to the PGN
/// parser.
fn safe_value_char(c: char) -> bool {
    safe_char(c)
        || matches!(
            c,
            '!' | '\'' | '(' | ')' | '*' | ',' | '/' | '=' | ';' | '~' | '[' | ']'
        )
}

/// Decoded identifiers must not carry control characters or whitespace either.
fn identifier(raw: &str) -> Result<String, String> {
    let decoded = percent_decode(raw)?;
    if decoded
        .chars()
        .any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\')
    {
        return Err("a deep-link identifier contains characters it may not carry".to_string());
    }
    Ok(decoded)
}

/// First value of `key` in a `k=v&k=v` query. Values stay percent-encoded here.
fn query_value(query: &str, key: &str) -> Option<String> {
    query.split('&').find_map(|pair| {
        let (name, value) = pair.split_once('=')?;
        (name == key).then(|| value.to_string())
    })
}

/// Decode `%XX` escapes as UTF-8. Invalid escapes are refused rather than passed through.
pub fn percent_decode(raw: &str) -> Result<String, String> {
    let bytes = raw.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        match bytes[index] {
            b'%' => {
                let hex = bytes
                    .get(index + 1..index + 3)
                    .ok_or_else(|| "truncated percent escape in deep link".to_string())?;
                let text = std::str::from_utf8(hex)
                    .map_err(|_| "invalid percent escape in deep link".to_string())?;
                let byte = u8::from_str_radix(text, 16)
                    .map_err(|_| format!("invalid percent escape %{text} in deep link"))?;
                out.push(byte);
                index += 3;
            }
            byte => {
                out.push(byte);
                index += 1;
            }
        }
    }
    String::from_utf8(out).map_err(|_| "deep link is not valid UTF-8".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_user_is_a_decoded_identifier() {
        assert_eq!(
            parse("import?source=lichess&user=ab%5Fcd").unwrap().route,
            Route::Import {
                source: "lichess".into(),
                user: Some("ab_cd".into())
            }
        );
        for user in ["%", "%00", "%20", "%5C", "%FF"] {
            assert!(parse(&format!("import?source=lichess&user={user}")).is_err());
        }
    }

    #[test]
    fn links_wait_for_the_ui_then_flow_as_events() {
        let inbox = DeepLinkInbox::default();
        let first = parse("openply://insights").unwrap();
        assert_eq!(inbox.accept(first.clone()), None);
        // The same launching link reported twice is kept once.
        assert_eq!(inbox.accept(first.clone()), None);
        assert_eq!(inbox.take(), vec![first]);
        let later = parse("openply://game/lichess:abcd").unwrap();
        assert_eq!(inbox.accept(later.clone()), Some(later));
        assert!(inbox.take().is_empty());
    }

    #[test]
    fn parses_the_documented_routes() {
        assert_eq!(
            parse("openply://game/chesscom:123").unwrap().route,
            Route::Review {
                game_id: "chesscom:123".into()
            }
        );
        assert_eq!(
            parse("openply://review/lichess:abcd").unwrap().route,
            Route::Review {
                game_id: "lichess:abcd".into()
            }
        );
        assert_eq!(parse("openply://insights").unwrap().route, Route::Insights);
        assert_eq!(
            parse("openply://player/lichess/DrNykterstein")
                .unwrap()
                .route,
            Route::Player {
                platform: "lichess".into(),
                username: "DrNykterstein".into()
            }
        );
        assert_eq!(
            parse("openply://import?source=chesscom&user=alex")
                .unwrap()
                .route,
            Route::Import {
                source: "chesscom".into(),
                user: Some("alex".into())
            }
        );
        assert_eq!(
            parse("openply://import?source=lichess").unwrap().route,
            Route::Import {
                source: "lichess".into(),
                user: None
            }
        );
    }

    #[test]
    fn parses_train_and_the_legacy_puzzles_route() {
        assert_eq!(
            parse("openply://train").unwrap().route,
            Route::Train { section: None }
        );
        assert_eq!(
            parse("openply://train/puzzles").unwrap().route,
            Route::Train {
                section: Some("puzzles".into())
            }
        );
        assert_eq!(
            parse("openply://train/practice").unwrap().route,
            Route::Train {
                section: Some("practice".into())
            }
        );
        assert_eq!(
            parse("openply://puzzles").unwrap().route,
            Route::Train {
                section: Some("puzzles".into())
            }
        );
        assert!(parse("openply://train/puzzles/extra").is_err());
    }

    #[test]
    fn parses_the_bare_form_the_bridge_uses() {
        assert_eq!(
            parse("game/chesscom:1").unwrap().route,
            Route::Review {
                game_id: "chesscom:1".into()
            }
        );
        assert_eq!(parse("insights").unwrap().route, Route::Insights);
    }

    #[test]
    fn accepts_an_apostrophe_left_literal_by_encode_uri_component() {
        assert!(parse("openply://import?source=lichess&user=a'b").is_err());
        let link = "openply://open?pgn=1.%20e4%20%7BKing's%20pawn%7D%20*";
        assert_eq!(
            parse(link).unwrap().route,
            Route::Open {
                pgn: "1. e4 {King's pawn} *".into()
            }
        );
    }

    #[test]
    fn decodes_a_percent_encoded_pgn() {
        let link = "openply://open?pgn=%5BEvent%20%22Test%22%5D%0A1.%20e4%20e5%20*";
        match parse(link).unwrap().route {
            Route::Open { pgn } => {
                assert!(pgn.starts_with("[Event \"Test\"]"));
                assert!(pgn.contains('\n'));
                assert!(pgn.ends_with("1. e4 e5 *"));
            }
            other => panic!("expected an open route, got {other:?}"),
        }
    }

    #[test]
    fn a_trailing_slash_from_the_os_handler_is_not_a_path() {
        // Windows launches the registered handler with `openply://insights/`.
        assert_eq!(parse("openply://insights/").unwrap().route, Route::Insights);
        assert_eq!(
            parse("openply://review/chesscom:7/").unwrap().route,
            Route::Review {
                game_id: "chesscom:7".into()
            }
        );
        assert!(parse("openply://insights/extra").is_err());
    }

    #[test]
    fn the_scheme_is_case_insensitive_but_the_route_is_not() {
        assert_eq!(parse("OPENPLY://insights").unwrap().route, Route::Insights);
        assert!(parse("openply://Insights").is_err());
    }

    #[test]
    fn rejects_other_schemes_and_unknown_routes() {
        assert!(parse("https://example.com").is_err());
        assert!(parse("openply://settings").is_err());
        assert!(parse("openply://").is_err());
        assert!(parse("").is_err());
        assert!(parse("openply://game").is_err());
        assert!(parse("openply://game/1/2").is_err());
        assert!(parse("openply://insights/extra").is_err());
        assert!(parse("openply://player/fide/alex").is_err());
        assert!(parse("openply://player/chesscom").is_err());
        assert!(parse("openply://import?source=fide").is_err());
        assert!(parse("openply://import").is_err());
        assert!(parse("openply://open").is_err());
        assert!(parse("openply://open?pgn=").is_err());
        assert!(parse("openply://import?source=chesscom&source=lichess").is_err());
        assert!(parse("openply://import?source=chesscom&user=a&user=b").is_err());
        assert!(parse("openply://open?pgn=1.%20e4%20*&pgn=1.%20d4%20*").is_err());
    }

    #[test]
    fn rejects_shell_metacharacters_and_control_bytes() {
        for link in [
            "openply://game/1;rm -rf /",
            "openply://game/1&calc",
            "openply://game/\"1\"",
            "openply://game/1\nwhoami",
            "openply://game/1 2",
        ] {
            assert!(parse(link).is_err(), "accepted {link}");
        }
    }

    #[test]
    fn rejects_bad_percent_escapes() {
        assert!(parse("openply://review/%zz").is_err());
        assert!(parse("openply://review/%4").is_err());
        assert_eq!(percent_decode("a%20b").unwrap(), "a b");
        assert_eq!(percent_decode("chesscom:1").unwrap(), "chesscom:1");
    }

    #[test]
    fn caps_the_link_length() {
        let long = format!("openply://open?pgn={}", "x".repeat(MAX_LINK_LEN));
        assert!(parse(&long).is_err());
        let ok = format!("openply://open?pgn={}", "x".repeat(MAX_LINK_LEN / 2));
        assert!(parse(&ok).is_ok());
    }

    #[test]
    fn the_event_payload_is_tagged_by_kind() {
        let json = serde_json::to_value(parse("openply://review/chesscom:7").unwrap()).unwrap();
        assert_eq!(json["kind"], "review");
        assert_eq!(json["game_id"], "chesscom:7");
        assert_eq!(json["url"], "openply://review/chesscom:7");

        let import =
            serde_json::to_value(parse("openply://import?source=lichess").unwrap()).unwrap();
        assert_eq!(import["kind"], "import");
        assert_eq!(import["source"], "lichess");
        assert!(import.get("user").is_none(), "absent user is omitted");
    }
}
