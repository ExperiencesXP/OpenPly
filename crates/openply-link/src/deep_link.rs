//! `openply://` deep links: validation and launching the app's URL handler.
//!
//! The extension may ask the host to open a route (`app.open`) so the user does not get the
//! browser's "open with OpenPly?" prompt. A route is untrusted input: it is validated against the
//! four documented shapes in `PLAN.md` §3.1, and only ever handed to the OS opener as a single
//! argument — never through a shell.

use std::process::{Child, Command, Stdio};

/// Route hosts the app understands.
pub const ROUTES: [&str; 4] = ["game", "player", "insights", "import"];
const MAX_ROUTE: usize = 512;

/// Validates and canonicalises a route.
///
/// Accepts either a full `openply://…` URL or the bare form (`game/chesscom:123`, `insights`).
pub fn normalise(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("route is empty".to_string());
    }
    if trimmed.len() > MAX_ROUTE {
        return Err(format!("route is longer than {MAX_ROUTE} bytes"));
    }
    if trimmed.chars().any(|c| {
        c.is_control() || c.is_whitespace() || c == '"' || c == '\'' || c == '<' || c == '>'
    }) {
        return Err("route contains characters that a deep link may not carry".to_string());
    }
    let (scheme, rest) = match trimmed.split_once("://") {
        Some((scheme, rest)) => (Some(scheme), rest),
        None => (None, trimmed),
    };
    if let Some(scheme) = scheme
        && !scheme.eq_ignore_ascii_case("openply")
    {
        return Err(format!("deep links start with openply://, not {scheme}://"));
    }
    let (path, query) = match rest.split_once('?') {
        Some((path, query)) => (path, Some(query)),
        None => (rest, None),
    };
    let segments: Vec<&str> = path.split('/').collect();
    let host = segments.first().copied().unwrap_or("");
    if !ROUTES.contains(&host) {
        return Err(format!(
            "\"{host}\" is not an OpenPly route; expected one of {}",
            ROUTES.join(", ")
        ));
    }
    for (index, segment) in segments.iter().enumerate() {
        let allowed = if index == 1 && host == "game" {
            safe_game_id_char
        } else {
            safe_name_char
        };
        if !segment.chars().all(allowed) {
            return Err(format!(
                "route segment \"{segment}\" contains characters a deep link may not carry"
            ));
        }
    }
    if host != "import" && query.is_some() {
        return Err(format!("openply://{host} does not take a query"));
    }
    let tail = &segments[1..];
    match host {
        "game" => {
            if tail.len() != 1 || tail[0].is_empty() {
                return Err("openply://game needs exactly one game id".to_string());
            }
            if tail[0].len() > 256 {
                return Err("game id is too long".to_string());
            }
        }
        "player" => {
            if tail.len() != 2 || tail.iter().any(|segment| segment.is_empty()) {
                return Err("openply://player needs a platform and a username".to_string());
            }
            if !matches!(tail[0], "chesscom" | "lichess") {
                return Err("openply://player platform must be chesscom or lichess".to_string());
            }
        }
        "insights" => {
            if !tail.is_empty() {
                return Err("openply://insights takes no path".to_string());
            }
        }
        "import" => {
            let query = query.ok_or_else(|| "openply://import needs a query".to_string())?;
            let mut source = None;
            let mut user = None;
            for pair in query.split('&') {
                let (key, value) = pair.split_once('=').ok_or_else(|| {
                    format!("openply://import query parameter \"{pair}\" needs a value")
                })?;
                if !key.chars().all(safe_name_char) || !value.chars().all(safe_name_char) {
                    return Err(format!(
                        "openply://import {key} contains characters a deep link may not carry"
                    ));
                }
                match key {
                    "source" => {
                        if source.replace(value).is_some() {
                            return Err("openply://import must not repeat \"source\"".to_string());
                        }
                    }
                    "user" => {
                        if value.is_empty() {
                            return Err("openply://import user must not be empty".to_string());
                        }
                        if user.replace(value).is_some() {
                            return Err("openply://import must not repeat \"user\"".to_string());
                        }
                    }
                    other => return Err(format!("openply://import does not take \"{other}\"")),
                }
            }
            match source {
                Some("chesscom") | Some("lichess") => {}
                _ => {
                    return Err(
                        "openply://import needs source=chesscom or source=lichess".to_string()
                    );
                }
            }
        }
        _ => unreachable!("route host validated above"),
    }
    let mut canonical = format!("openply://{path}");
    if let Some(query) = query {
        canonical.push('?');
        canonical.push_str(query);
    }
    Ok(canonical)
}

/// Characters a `game/<id>` segment may contain (matches `spec/link/schemas/requests/app-open.schema.json`
/// and every id produced by real imports: `chesscom:<digits>`, `lichess:<id>`, `pgn:<hash>`).
fn safe_game_id_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '%')
}

/// Characters a username or query key/value may contain (matches `app-open.schema.json`).
fn safe_name_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '%')
}

/// The program and arguments used to open a deep link on this platform.
pub fn opener_command(url: &str) -> (&'static str, Vec<String>) {
    if cfg!(target_os = "windows") {
        // `url.dll,FileProtocolHandler` is the documented way to reach the registered handler
        // without cmd.exe; the URL stays one argument, so it cannot break out.
        (
            "rundll32.exe",
            vec!["url.dll,FileProtocolHandler".to_string(), url.to_string()],
        )
    } else if cfg!(target_os = "macos") {
        ("open", vec![url.to_string()])
    } else {
        ("xdg-open", vec![url.to_string()])
    }
}

/// Starts the opener so that it, and the app it starts, outlive this host.
///
/// Firefox on Windows runs a native host in a job and ends every process in it when the extension
/// disconnects. Leaving the job keeps OpenPly open after the extension's popup closes.
#[cfg(windows)]
fn spawn_detached(command: &mut Command) -> std::io::Result<Child> {
    use std::os::windows::process::CommandExt;
    const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;
    command
        .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
        .spawn()
        // A job may forbid leaving it; opening the app is still worth a try.
        .or_else(|_| command.creation_flags(0).spawn())
}

/// Starts the opener in its own process group, so signals to this host do not reach the app.
#[cfg(unix)]
fn spawn_detached(command: &mut Command) -> std::io::Result<Child> {
    use std::os::unix::process::CommandExt;
    command.process_group(0).spawn()
}

/// Hands a validated route to the OS opener. The child is detached: the link host must not wait
/// on the desktop app.
pub fn open(route: &str) -> Result<String, String> {
    let canonical = normalise(route)?;
    let (program, args) = opener_command(&canonical);
    let mut command = Command::new(program);
    // stdout belongs to the protocol: nothing the opener or the app prints may reach the browser.
    command
        .args(&args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    spawn_detached(&mut command)
        .map_err(|error| format!("could not start the deep-link opener: {error}"))?;
    Ok(canonical)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_import_takes_a_query() {
        for route in ["insights", "game/123", "player/lichess/abc"] {
            assert!(normalise(&format!("{route}?x=|bad")).is_err());
            assert!(normalise(&format!("{route}?user=abc")).is_err());
        }
    }

    #[test]
    fn accepts_the_documented_routes() {
        assert_eq!(
            normalise("openply://game/chesscom:123").unwrap(),
            "openply://game/chesscom:123"
        );
        assert_eq!(
            normalise("game/chesscom:123").unwrap(),
            "openply://game/chesscom:123"
        );
        assert_eq!(
            normalise("openply://insights").unwrap(),
            "openply://insights"
        );
        assert_eq!(
            normalise("openply://player/lichess/DrNykterstein").unwrap(),
            "openply://player/lichess/DrNykterstein"
        );
        assert_eq!(
            normalise("openply://import?source=chesscom&user=alex").unwrap(),
            "openply://import?source=chesscom&user=alex"
        );
    }

    #[test]
    fn is_case_insensitive_about_the_scheme_only() {
        assert_eq!(
            normalise("OPENPLY://insights").unwrap(),
            "openply://insights"
        );
        assert!(normalise("openply://Insights").is_err());
    }

    #[test]
    fn rejects_other_schemes_and_hosts() {
        assert!(normalise("https://example.com").is_err());
        assert!(normalise("openply://settings").is_err());
        assert!(normalise("").is_err());
    }

    #[test]
    fn rejects_shell_metacharacters() {
        for route in [
            "openply://game/1;rm -rf /",
            "openply://game/1&calc",
            "openply://game/\"1\"",
            "openply://game/1\nwhoami",
        ] {
            assert!(normalise(route).is_err(), "accepted {route}");
        }
    }

    #[test]
    fn validates_route_shapes() {
        assert!(normalise("openply://game").is_err());
        assert!(normalise("openply://game/1/2").is_err());
        assert!(normalise("openply://player/chesscom").is_err());
        assert!(normalise("openply://player/chesscom/alex/extra").is_err());
        assert!(normalise("openply://player/fide/alex").is_err());
        assert!(normalise("openply://insights/extra").is_err());
        assert!(normalise("openply://import?source=fide").is_err());
        assert!(normalise("openply://import").is_err());
        assert!(normalise("openply://import?source=lichess&user=").is_err());
        assert!(normalise("openply://import?source=lichess&evil=1").is_err());
        assert!(normalise("openply://import?source=chesscom&source=lichess").is_err());
        assert!(normalise("openply://import?source=chesscom&user=a&user=b").is_err());
    }

    #[test]
    fn allowed_characters_match_app_open_schema_and_real_import_ids() {
        // Real imported game ids keep working.
        assert!(normalise("openply://game/chesscom:1234567890").is_ok());
        assert!(normalise("openply://game/chesscom:daily-13172").is_ok());
        assert!(normalise("openply://game/chesscom:live-13172").is_ok());
        assert!(normalise("openply://game/lichess:AbCd1234").is_ok());
        assert!(normalise("openply://game/pgn:0123456789abcdef01234567").is_ok());
        // Characters outside app-open.schema.json are rejected.
        assert!(normalise("openply://game/chesscom:1+2").is_err());
        assert!(normalise("openply://game/chesscom:1@2").is_err());
        assert!(normalise("openply://player/lichess/a:b").is_err());
        assert!(normalise("openply://player/lichess/a@b").is_err());
        assert!(normalise("openply://import?source=lichess&user=a+b").is_err());
        assert!(normalise("openply://import?source=lichess&user=a:b").is_err());
    }

    #[test]
    fn caps_the_route_length() {
        let long = format!("openply://game/{}", "x".repeat(MAX_ROUTE));
        assert!(normalise(&long).is_err());
    }

    #[test]
    fn the_opener_receives_the_url_as_one_argument() {
        let (program, args) = opener_command("openply://game/chesscom:1");
        // The URL is always the last argument, whole, and nothing else carries it.
        assert_eq!(
            args.last().map(String::as_str),
            Some("openply://game/chesscom:1")
        );
        assert_eq!(args.iter().filter(|a| a.contains("openply://")).count(), 1);
        if cfg!(target_os = "windows") {
            assert_eq!(program, "rundll32.exe");
            assert_eq!(
                args,
                ["url.dll,FileProtocolHandler", "openply://game/chesscom:1"]
            );
        } else if cfg!(target_os = "macos") {
            assert_eq!(program, "open");
            assert_eq!(args.len(), 1);
        } else {
            assert_eq!(program, "xdg-open");
            assert_eq!(args.len(), 1);
        }
    }
}
