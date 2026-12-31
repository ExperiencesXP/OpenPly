//! Getting games in: PGN text (one or many games), chess.com public API (monthly archives) and
//! Lichess export API (NDJSON with PGN). Everything normalizes to `openply_core::Game` with ids
//! from `openply_core::ids`, think times from `openply_core::timecontrol::think_times` and the
//! platform's stated speed category kept verbatim.
//!
//! FROZEN CONTRACT: public signatures are the integration surface.

pub mod annotate;
pub mod chesscom;
pub mod lichess;
pub mod net;
pub mod pgn;
pub mod server_evals;

use std::time::Duration;

use thiserror::Error;

#[derive(Debug, Error)]
pub enum ImportError {
    #[error("PGN parse error in game {index}: {message}")]
    Pgn { index: usize, message: String },
    #[error("illegal move {san} at ply {ply} in game {index}")]
    IllegalMove {
        index: usize,
        ply: usize,
        san: String,
    },
    #[error("network error: {0}")]
    Network(String),
    /// The service gave no answer. Reads as a sentence for the user.
    #[error("{0}")]
    Unreachable(net::Unreachable),
    /// Only the host: the full URL names the player.
    #[error("HTTP {status} from {host}")]
    Http { status: u16, host: String },
    #[error("rate limited by {0}; retry later")]
    RateLimited(String),
    #[error("user not found: {0}")]
    UserNotFound(String),
    #[error(
        "Lichess rejected the saved token; it may be invalid or revoked. Replace or remove it in Settings."
    )]
    InvalidToken,
    #[error("unexpected response: {0}")]
    Format(String),
}

pub type Result<T> = std::result::Result<T, ImportError>;

/// User agent for every API request (both platforms ask for an identifying UA).
pub const USER_AGENT: &str = concat!(
    "OpenPly/",
    env!("CARGO_PKG_VERSION"),
    " (+https://github.com/ExperiencesXP/OpenPly)"
);

/// Longest wait for a connection to an API host.
pub(crate) const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Longest silence while reading a response. A read timeout rather than a total one, so a long
/// Lichess export that keeps streaming is never cut short while a stalled connection fails.
pub(crate) const READ_TIMEOUT: Duration = Duration::from_secs(60);

/// The HTTP client every importer uses: identifying user agent and timeouts. A client that cannot
/// be built is kept as its error and reported by the first request, instead of silently falling
/// back to a client without the user agent the APIs require.
pub(crate) fn api_client() -> std::result::Result<reqwest::Client, String> {
    api_client_with(READ_TIMEOUT)
}

pub(crate) fn api_client_builder(read_timeout: Duration) -> reqwest::ClientBuilder {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(CONNECT_TIMEOUT)
        .read_timeout(read_timeout)
}

pub(crate) fn api_client_with(
    read_timeout: Duration,
) -> std::result::Result<reqwest::Client, String> {
    api_client_builder(read_timeout)
        .build()
        .map_err(|error| error.to_string())
}

pub(crate) fn client_or_error(
    client: &std::result::Result<reqwest::Client, String>,
) -> Result<&reqwest::Client> {
    client
        .as_ref()
        .map_err(|error| ImportError::Network(format!("could not set up the HTTP client: {error}")))
}

/// `username` as a single URL path segment. Everything outside `[A-Za-z0-9._~-]` is
/// percent-encoded, so `/`, `?`, `#` and `&` cannot reshape the request. A name made only of dots
/// is refused: URL parsers resolve `.`/`..` segments (even encoded ones) against the path. Neither
/// platform allows such names, so nobody by that name can be found.
pub(crate) fn username_segment(username: &str) -> Result<String> {
    if username.chars().all(|c| c == '.') {
        return Err(ImportError::UserNotFound(username.to_string()));
    }
    let mut segment = String::with_capacity(username.len());
    for byte in username.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            segment.push(char::from(byte));
        } else {
            segment.push_str(&format!("%{byte:02X}"));
        }
    }
    Ok(segment)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_become_one_encoded_path_segment() {
        assert_eq!(
            username_segment("Magnus_Carlsen-1").unwrap(),
            "Magnus_Carlsen-1"
        );
        assert_eq!(
            username_segment("a/../../api/account?x=1#f").unwrap(),
            "a%2F..%2F..%2Fapi%2Faccount%3Fx%3D1%23f"
        );
        assert_eq!(username_segment("Ünï").unwrap(), "%C3%9Cn%C3%AF");
        assert!(matches!(
            username_segment(".."),
            Err(ImportError::UserNotFound(_))
        ));
        assert!(username_segment(".").is_err());
    }

    #[test]
    fn the_api_client_builds() {
        assert!(api_client().is_ok());
    }
}
