//! Takes private data out of log text.
//!
//! Users attach logs and diagnostics to public bug reports, so nothing here may name a person, a
//! game or a key. Two rules work together. [`crate::logging`] prints the text of a log field only
//! when the field is on its list, and [`redact`] cleans the text that is printed: the patterns
//! below, everything in quotes (error messages and `Debug` output quote what they were given), and
//! the values the app registered with [`protect`].

use std::borrow::Cow;
use std::sync::{LazyLock, PoisonError, RwLock};

use regex::{Captures, Regex};

/// Stands in for every removed value.
pub const REDACTED: &str = "[redacted]";

/// Registered values this long are replaced anywhere; shorter ones only as whole words.
const ANYWHERE_LEN: usize = 5;

/// Hosts that say which service failed and nothing about the user.
const KNOWN_HOSTS: [&str; 9] = [
    "chess.com",
    "lichess.org",
    "lichess.ovh",
    "chessdb.cn",
    "github.com",
    "githubusercontent.com",
    "huggingface.co",
    "localhost",
    "127.0.0.1",
];

struct Rules {
    pgn: Regex,
    fen: Regex,
    url: Regex,
    deep_link: Regex,
    home: Option<Regex>,
    user_folder: Regex,
    user_folder_end: Regex,
    game_id: Regex,
    credential: Regex,
    email: Regex,
    long_token: Regex,
    not_found: Regex,
    one_game: Regex,
    quoted: Regex,
}

fn rule(pattern: &str) -> Regex {
    Regex::new(pattern).expect("a valid redaction pattern")
}

static RULES: LazyLock<Rules> = LazyLock::new(|| Rules {
    // From the first tag or numbered move on: whatever follows belongs to the game too.
    pgn: rule(
        r#"(?s)(?:\[\s*[A-Za-z][A-Za-z0-9_]*\s+\\*"|\b\d{1,3}\.(?:\.\.)?\s*(?:O-O(?:-O)?|[KQRBN]?[a-h]?[1-8]?x?[a-h][1-8](?:=[QRBN])?)\b).*"#,
    ),
    // Four ranks are enough, so a shortened position goes too.
    fen: rule(
        r"(?:[pnbrqkPNBRQK1-8]{1,8}/){3,}[pnbrqkPNBRQK1-8]{0,8}(?:\s+[wb]\s+(?:-|[KQkqA-Ha-h]{1,4})(?:\s+(?:-|[a-h][36]))?(?:\s+\d+){0,2})?",
    ),
    url: rule(r#"(?i)\b(https?|wss?)://([^\s"'<>]+)"#),
    deep_link: rule(
        r#"(?i)\bopenply://(game|review|open|import|player|insights|train|puzzles)?[^\s"'<>]*"#,
    ),
    home: directories::UserDirs::new()
        .and_then(|dirs| home_rule(&dirs.home_dir().to_string_lossy())),
    // `/Users/<name>/…`, `/home/<name>/…` and `C:\Users\<name>\…`, also with escaped backslashes.
    user_folder: rule(r#"(?i)([\\/](?:Users|home)[\\/]+)[^\\/:*?"<>|\r\n]+([\\/])"#),
    user_folder_end: rule(r#"(?i)([\\/](?:Users|home)[\\/]+)[^\\/:*?"<>|\s\[\]]+"#),
    game_id: rule(r"(?i)\b(chesscom|lichess|pgn|practice|otb|local|unknown):[A-Za-z0-9][\w.-]*"),
    credential: rule(
        r"(?i)\b(bearer|basic)\s+[^\s,;]+|\b((?:api[_-]?|access[_-]?|auth[_-]?)?(?:key|token)|authorization|password|passwd|secret)(\s*[=:]\s*)(?:(?:bearer|basic|token)\s+)?[^\s,;]+|\b(?:sk|pk|lip|lio|ghp|gho|ghu|ghs|ghr|github_pat|glpat|hf|gsk|xai|AIza)[_-]?[A-Za-z0-9][\w-]{11,}",
    ),
    email: rule(r"[\w.+-]+@[\w-]+\.[\w.-]+"),
    long_token: rule(r"[A-Za-z0-9_+=-]{24,}"),
    // Errors that name what they are about without quoting it.
    not_found: rule(r"(?i)\b(binary )?(not found: )[^\[\r\n].*"),
    one_game: rule(r"(?i)\b(illegal move |game )[^\s\[]+( at ply | has not been analysed)"),
    // An unclosed quote runs to the end.
    quoted: rule(r#"(?s)"[^"]*(?:"|$)"#),
});

/// Values only the app knows are private: saved keys and tokens, and account names.
static PROTECTED: RwLock<(Vec<String>, Option<Regex>)> = RwLock::new((Vec::new(), None));

/// The home folder, written with either separator or with escaped backslashes.
fn home_rule(home: &str) -> Option<Regex> {
    let parts: Vec<String> = home
        .split(['/', '\\'])
        .filter(|part| !part.is_empty())
        .map(regex::escape)
        .collect();
    // A home folder of `/` or `C:\` would match every path.
    if parts.is_empty() || (parts.len() == 1 && home.contains(':')) {
        return None;
    }
    let lead = if home.starts_with(['/', '\\']) {
        r"[\\/]+"
    } else {
        ""
    };
    Regex::new(&format!(r"(?i){lead}{}\b", parts.join(r"[\\/]+"))).ok()
}

/// Never print these values again, for the life of the process. Blank ones are ignored.
pub fn protect<I>(values: I)
where
    I: IntoIterator,
    I::Item: AsRef<str>,
{
    let mut guard = PROTECTED.write().unwrap_or_else(PoisonError::into_inner);
    let known = guard.0.len();
    for value in values {
        let value = value.as_ref().trim();
        if !value.is_empty() && !guard.0.iter().any(|known| known == value) {
            guard.0.push(value.to_string());
        }
    }
    if guard.0.len() == known {
        return;
    }
    // Longest first, so a name that contains another one goes as a whole.
    guard.0.sort_by_key(|value| std::cmp::Reverse(value.len()));
    let parts: Vec<String> = guard
        .0
        .iter()
        .map(|value| {
            let text = regex::escape(value);
            if value.chars().count() >= ANYWHERE_LEN {
                return text;
            }
            let edge = |c: Option<char>| match c {
                Some(c) if c.is_alphanumeric() || c == '_' => r"\b",
                _ => "",
            };
            format!(
                "{}{text}{}",
                edge(value.chars().next()),
                edge(value.chars().last())
            )
        })
        .collect();
    guard.1 = Regex::new(&format!("(?i){}", parts.join("|"))).ok();
}

/// `text` without anything that identifies the user, their games or their keys.
pub fn redact(text: &str) -> String {
    let rules = &*RULES;
    let mut text = text.to_string();
    let mut apply = |rule: &Regex, by: &dyn Fn(&Captures) -> String| {
        if let Cow::Owned(changed) = rule.replace_all(&text, by) {
            text = changed;
        }
    };
    let gone = |_: &Captures| REDACTED.to_string();
    let group = |found: &Captures, index: usize| {
        found
            .get(index)
            .map_or(String::new(), |part| part.as_str().to_string())
    };
    if let (_, Some(protected)) = &*PROTECTED.read().unwrap_or_else(PoisonError::into_inner) {
        apply(protected, &gone);
    }
    apply(&rules.pgn, &gone);
    apply(&rules.fen, &gone);
    apply(&rules.url, &|found| {
        format!("{}://{}", group(found, 1), host_of(&found[2]))
    });
    apply(&rules.deep_link, &|found| {
        format!("openply://{}/{REDACTED}", group(found, 1))
    });
    if let Some(home) = &rules.home {
        apply(home, &|_| "~".to_string());
    }
    apply(&rules.user_folder, &|found| {
        format!("{}{REDACTED}{}", group(found, 1), group(found, 2))
    });
    apply(&rules.user_folder_end, &|found| {
        format!("{}{REDACTED}", group(found, 1))
    });
    apply(&rules.not_found, &|found| {
        // A missing engine is a path, which the rules above have cleaned.
        if found.get(1).is_some() {
            return found[0].to_string();
        }
        format!("{}{REDACTED}", group(found, 2))
    });
    apply(&rules.one_game, &|found| {
        format!("{}{REDACTED}{}", group(found, 1), group(found, 2))
    });
    apply(&rules.game_id, &|found| {
        format!("{}:{REDACTED}", group(found, 1))
    });
    apply(&rules.credential, &|found| {
        format!("{}{}{REDACTED}", group(found, 2), group(found, 3))
    });
    apply(&rules.email, &gone);
    apply(&rules.long_token, &|found| {
        let token = &found[0];
        let mixed = token.contains(|c: char| c.is_ascii_digit())
            && token.contains(|c: char| c.is_ascii_alphabetic());
        // OpenPly's own file names and Stockfish builds are long, and useful.
        if mixed && !token.starts_with("openply-") && !token.starts_with("stockfish-") {
            REDACTED.to_string()
        } else {
            token.to_string()
        }
    });
    apply(&rules.quoted, &|_| format!("\"{REDACTED}\""));
    text
}

/// The host of a URL when it is a service OpenPly talks to.
fn host_of(rest: &str) -> String {
    let authority = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host = authority.rsplit('@').next().unwrap_or_default();
    let name = host
        .split(':')
        .next()
        .unwrap_or_default()
        .trim_end_matches(['.', ',', ')'])
        .to_ascii_lowercase();
    let known = KNOWN_HOSTS
        .iter()
        .any(|known| name == *known || name.ends_with(&format!(".{known}")));
    if !known {
        return REDACTED.to_string();
    }
    if authority.len() == rest.len() {
        name
    } else {
        format!("{name}/{REDACTED}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEN: &str = "r1bqkbnr/pppp1ppp/2n5/4p3/4P3/5N2/PPPP1PPP/RNBQKB1R w KQkq - 2 3";

    #[track_caller]
    fn hides(text: &str, secrets: &[&str]) -> String {
        let clean = redact(text);
        for secret in secrets {
            assert!(
                !clean.to_lowercase().contains(&secret.to_lowercase()),
                "{secret:?} survived in {clean:?}"
            );
        }
        assert_eq!(redact(&clean), clean, "a second pass changes nothing");
        clean
    }

    #[test]
    fn keys_and_tokens_go() {
        for text in [
            "Authorization: Bearer abc.def",
            "api_key=hunter2",
            "token: hunter2",
            "password = hunter2,",
        ] {
            hides(text, &["hunter2", "abc.def"]);
        }
        for secret in [
            "sk-proj-abcdefghijklmnop",
            "lip_abcdefghijklmnop",
            "ghp_abcdefghijklmnopqrst",
            "github_pat_11ABCDEFG0abcdefgh",
            "AIzaSyA1234567890abcdefghijk",
            "0f3a9c1b2d4e5f60718293a4b5c6d7e8",
        ] {
            hides(&format!("server refused {secret} (401)"), &[secret]);
        }
    }

    #[test]
    fn games_and_positions_go() {
        hides(&format!("invalid position: {FEN}"), &["r1bqkbnr", "KQkq"]);
        hides(&format!("no eval for {}", &FEN[..43]), &["r1bqkbnr"]);
        hides(
            "PGN parse error in game 3: [White \"Magnus\"]\n[Black \"Hikaru\"]\n\n1. e4 e5",
            &["Magnus", "Hikaru", "e4"],
        );
        hides(
            "could not read 12... Nxe4 {Anna said hello} 13. Qe2 0-1",
            &["Nxe4", "Anna", "Qe2"],
        );
        hides("illegal move Nf3 at ply 10 in game 0", &["Nf3"]);
        for id in ["chesscom:123456789", "lichess:AbCdEfGh", "pgn:1x2y3z"] {
            hides(&format!("game {id} has not been analysed yet"), &[id]);
            hides(&format!("no such game ({id})"), &[id]);
        }
        hides("game imported-7 has not been analysed yet", &["imported-7"]);
        hides("not found: imported-7", &["imported-7"]);
    }

    #[test]
    fn names_in_links_and_messages_go() {
        let clean = hides(
            "HTTP 404 from https://api.chess.com/pub/player/magnus/games/archives",
            &["magnus"],
        );
        assert_eq!(clean, "HTTP 404 from https://api.chess.com/[redacted]");
        hides("https://bob:pw@coach.bobs-house.example/v1", &["bob", "pw"]);
        hides("openply://player/lichess/magnus", &["magnus"]);
        hides("user not found: magnus", &["magnus"]);
        hides("game not found: Magnus vs Anna Smith", &["magnus", "smith"]);
        hides("write to magnus@example.com", &["magnus"]);
        hides(
            r#"called `Result::unwrap()` on an `Err` value: Invalid("no games by Magnus")"#,
            &["magnus"],
        );
        hides("unclosed \"what should I play after", &["should I play"]);
    }

    #[test]
    fn the_home_folder_goes_however_it_is_written() {
        let home = directories::UserDirs::new().unwrap();
        let home = home.home_dir().to_string_lossy().to_string();
        for written in [
            home.clone(),
            home.to_uppercase(),
            home.replace('\\', "/"),
            home.replace('\\', "\\\\"),
        ] {
            let clean = hides(&format!("could not open {written}/games.pgn"), &[&written]);
            assert!(clean.contains("~/games.pgn"), "{clean}");
        }
        for (path, name) in [
            (r"C:\Users\Jane Doe\AppData\x.sqlite", "Jane Doe"),
            (r"\\?\D:\\Users\\janedoe\\x", "janedoe"),
            ("/home/janedoe/.local/share", "janedoe"),
            ("/Users/janedoe", "janedoe"),
        ] {
            hides(path, &[name]);
        }
        assert!(home_rule("/").is_none() && home_rule(r"C:\").is_none());
    }

    #[test]
    fn registered_values_go_in_any_case() {
        protect(["Zorblax99", " qz ", ""]);
        hides("sync of ZORBLAX99 failed", &["zorblax99"]);
        assert_eq!(redact("qz: 3 of jqzx"), "[redacted]: 3 of jqzx");
    }

    #[test]
    fn what_a_maintainer_needs_stays() {
        for text in [
            "could not empty the archive's write-ahead log",
            "database error: UNIQUE constraint failed: games.id",
            "engine timed out after 5000 ms",
            "archive schema version 19 is newer than this build supports (18)",
            "Access is denied. (os error 5)",
            "OPENPLY_NO_KEYCHAIN is set: API keys and tokens stay in the archive",
            "Stockfish 18 avx2 version 0.2.0 on 10.0.26300",
            r"D:\Chess\managed_engines\stockfish-windows-x86-64-avx2.exe",
            "openply-before-upgrade-v16-20261220-153005.sqlite",
            "thread 'tokio-runtime-worker' panicked at src/queue.rs:12:5: index out of bounds",
            "loading game data",
            "engine binary not found: engines/stockfish",
        ] {
            assert_eq!(redact(text), text);
        }
    }
}
