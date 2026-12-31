//! Sending a request, and saying in plain words why no answer came.
//!
//! reqwest's own message is only "error sending request for url (…)": it hides the cause and names
//! the player in the URL. [`Unreachable`] shows a sentence with something to try, and keeps the
//! causes, with the host only, for the log.

use std::error::Error;
use std::fmt;
use std::io::ErrorKind;
use std::time::Duration;

use reqwest::{RequestBuilder, Response};

use crate::{ImportError, Result};

/// Pauses before the second and the third attempt after a short connection failure.
const RETRY_PAUSES: [Duration; 2] = [Duration::from_secs(1), Duration::from_secs(3)];

/// Why a service gave no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reason {
    /// The name was not found, or there is no route to the network.
    Offline,
    /// The connection was refused, blocked, reset or closed early.
    Dropped,
    Timeout,
    /// The certificate was not accepted or the TLS handshake failed.
    Tls,
    Other,
}

/// No (complete) answer came from a service. `Display` is for the user, and the UI translates it by
/// its exact text (`apps/openply/ui/src/i18n/errors.ts`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreachable {
    pub service: &'static str,
    pub reason: Reason,
    /// The host and the chain of causes, without the URL.
    pub detail: String,
}

impl fmt::Display for Unreachable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let advice = match self.reason {
            Reason::Offline => {
                ". Check your internet connection. If other websites work, a VPN, firewall or DNS filter may be blocking it."
            }
            Reason::Dropped => {
                ": the connection was refused or cut off. Try again in a few minutes. If it keeps happening, check your VPN, firewall or antivirus."
            }
            Reason::Timeout => {
                ": it did not answer in time. Check your internet connection and try again in a few minutes."
            }
            Reason::Tls => {
                ": no secure connection was possible. Check the date and time of your computer. A VPN, an antivirus or a work network can also cause this."
            }
            Reason::Other => ". Try again in a few minutes.",
        };
        write!(f, "{} could not be reached{advice}", self.service)
    }
}

/// The host of `url`, for messages: the path names the player.
pub(crate) fn host_of(url: &str) -> String {
    reqwest::Url::parse(url)
        .ok()
        .and_then(|url| url.host_str().map(str::to_string))
        .unwrap_or_else(|| "the server".to_string())
}

/// Send `request`. A short connection failure is tried again after each of [`RETRY_PAUSES`]; any
/// HTTP answer, also a 429, goes to the caller. Dropping the future stops the pauses too.
pub(crate) async fn send(service: &'static str, request: RequestBuilder) -> Result<Response> {
    send_with(service, request, &RETRY_PAUSES).await
}

async fn send_with(
    service: &'static str,
    request: RequestBuilder,
    pauses: &[Duration],
) -> Result<Response> {
    for pause in pauses {
        let Some(attempt) = request.try_clone() else {
            break;
        };
        let error = match attempt.send().await {
            Ok(response) => return Ok(response),
            Err(error) => error,
        };
        // A timeout has already waited long, and a bad certificate stays bad.
        if !matches!(reason_of(&error), Reason::Offline | Reason::Dropped) {
            return Err(failure(service, error));
        }
        tracing::info!(
            provider = service,
            error = detail_of(error),
            "no connection; trying again"
        );
        tokio::time::sleep(*pause).await;
    }
    request
        .send()
        .await
        .map_err(|error| failure(service, error))
}

/// The error for a request or a download that failed, after logging its causes.
pub(crate) fn failure(service: &'static str, error: reqwest::Error) -> ImportError {
    if error.is_redirect() {
        return ImportError::Network(detail_of(error));
    }
    let reason = reason_of(&error);
    let detail = detail_of(error);
    tracing::warn!(
        provider = service,
        error = detail.as_str(),
        "could not be reached ({reason:?})"
    );
    ImportError::Unreachable(Unreachable {
        service,
        reason,
        detail,
    })
}

/// Calls `visit` with `error` and everything below it. An `io::Error` made from another error does
/// not name that one as its source, so it is opened by hand.
fn for_each_cause(error: &(dyn Error + 'static), visit: &mut dyn FnMut(&(dyn Error + 'static))) {
    let mut next = Some(error);
    while let Some(error) = next {
        visit(error);
        next = match error
            .downcast_ref::<std::io::Error>()
            .and_then(std::io::Error::get_ref)
        {
            Some(inner) => Some(inner),
            None => error.source(),
        };
    }
}

fn reason_of(error: &reqwest::Error) -> Reason {
    if error.is_timeout() {
        return Reason::Timeout;
    }
    let mut reason = Reason::Other;
    for_each_cause(error, &mut |cause| {
        let found = match cause.downcast_ref::<std::io::Error>() {
            Some(io) => match io.kind() {
                ErrorKind::NetworkUnreachable
                | ErrorKind::HostUnreachable
                | ErrorKind::NetworkDown => Some(Reason::Offline),
                ErrorKind::ConnectionRefused
                | ErrorKind::ConnectionReset
                | ErrorKind::ConnectionAborted
                | ErrorKind::BrokenPipe
                | ErrorKind::NotConnected
                | ErrorKind::PermissionDenied
                | ErrorKind::UnexpectedEof => Some(Reason::Dropped),
                ErrorKind::TimedOut => Some(Reason::Timeout),
                // How rustls reports a failed handshake.
                ErrorKind::InvalidData if error.is_connect() => Some(Reason::Tls),
                _ => None,
            },
            // hyper keeps the types of these two to itself.
            None => match cause.to_string().as_str() {
                "dns error" => Some(Reason::Offline),
                "connection closed before message completed" => Some(Reason::Dropped),
                _ => None,
            },
        };
        if reason == Reason::Other
            && let Some(found) = found
        {
            reason = found;
        }
    });
    reason
}

fn detail_of(error: reqwest::Error) -> String {
    let host = error
        .url()
        .and_then(|url| url.host_str())
        .unwrap_or("unknown host")
        .to_string();
    let error = error.without_url();
    let mut parts = vec![host];
    for_each_cause(&error, &mut |cause| {
        let text = cause.to_string();
        if parts.last() != Some(&text) {
            parts.push(text);
        }
    });
    parts.join(": ")
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::{Shutdown, TcpListener, TcpStream};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    const NO_PAUSE: [Duration; 2] = [Duration::ZERO; 2];

    /// A server that hands every connection, with its number from 1, to `answer`.
    fn server(answer: fn(usize, TcpStream)) -> (String, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let connections = Arc::new(AtomicUsize::new(0));
        let count = Arc::clone(&connections);
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                answer(count.fetch_add(1, Ordering::SeqCst) + 1, socket);
            }
        });
        (address.to_string(), connections)
    }

    fn read_request(socket: &mut TcpStream) {
        let mut request = [0u8; 4096];
        let _ = socket.read(&mut request);
    }

    fn reply(mut socket: TcpStream, answer: &str) {
        read_request(&mut socket);
        let _ = socket.write_all(answer.as_bytes());
        let _ = socket.shutdown(Shutdown::Write);
    }

    fn client() -> reqwest::Client {
        reqwest::Client::builder()
            .no_proxy()
            .timeout(Duration::from_millis(1500))
            .build()
            .unwrap()
    }

    async fn get(url: &str) -> Result<Response> {
        send_with("Chess.com", client().get(url), &NO_PAUSE).await
    }

    #[track_caller]
    fn unreachable(result: Result<Response>, reason: Reason) -> Unreachable {
        let Err(ImportError::Unreachable(error)) = result else {
            panic!("expected no connection, got {result:?}");
        };
        assert_eq!(error.reason, reason, "{error:?}");
        for text in [error.to_string(), error.detail.clone()] {
            assert!(!text.contains("example-player"), "{text}");
            assert!(!text.contains("://"), "{text}");
        }
        assert!(
            error
                .to_string()
                .starts_with("Chess.com could not be reached")
        );
        error
    }

    #[tokio::test]
    async fn a_short_failure_is_tried_again() {
        let (address, connections) = server(|number, socket| {
            if number == 3 {
                reply(socket, "HTTP/1.1 200 OK\r\ncontent-length: 2\r\n\r\n{}");
            }
        });
        let response = get(&format!("http://{address}/example-player"))
            .await
            .unwrap();
        assert_eq!(response.status(), 200);
        assert_eq!(connections.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn a_lasting_failure_ends_after_three_attempts() {
        let (address, connections) = server(|_, socket| drop(socket));
        let error = unreachable(
            get(&format!("http://{address}/example-player")).await,
            Reason::Dropped,
        );
        assert!(error.detail.starts_with("127.0.0.1: "), "{}", error.detail);
        assert_eq!(connections.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn an_http_answer_is_never_retried_here() {
        for status in ["429 Too Many Requests", "503 Service Unavailable"] {
            let (sender, answers) = std::sync::mpsc::channel();
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let address = listener.local_addr().unwrap();
            std::thread::spawn(move || {
                for socket in listener.incoming().flatten() {
                    let _ = sender.send(());
                    reply(
                        socket,
                        &format!("HTTP/1.1 {status}\r\ncontent-length: 0\r\n\r\n"),
                    );
                }
            });
            let response = get(&format!("http://{address}/")).await.unwrap();
            assert!(status.starts_with(response.status().as_str()));
            assert_eq!(answers.try_iter().count(), 1);
        }
    }

    #[tokio::test]
    async fn a_refused_connection_is_named() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        // One attempt: Windows takes two seconds to refuse.
        let request = client()
            .get(format!("http://{address}/example-player"))
            .timeout(Duration::from_secs(20));
        let error = unreachable(send_with("Chess.com", request, &[]).await, Reason::Dropped);
        assert!(
            error.detail.contains("tcp connect error"),
            "{}",
            error.detail
        );
    }

    /// `.invalid` is reserved and never resolves (RFC 6761).
    #[tokio::test]
    async fn a_name_that_is_not_found_reads_as_offline() {
        let request = client()
            .get("http://api.example.invalid/example-player")
            .timeout(Duration::from_secs(20));
        let error = unreachable(send_with("Chess.com", request, &[]).await, Reason::Offline);
        assert!(
            error.detail.starts_with("api.example.invalid: "),
            "{}",
            error.detail
        );
    }

    #[tokio::test]
    async fn silence_is_a_timeout_and_is_not_retried() {
        let (address, connections) = server(|_, socket| {
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(5));
                drop(socket);
            });
        });
        unreachable(
            get(&format!("http://{address}/example-player")).await,
            Reason::Timeout,
        );
        assert_eq!(connections.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_failed_handshake_is_named_and_not_retried() {
        let (address, connections) = server(|_, socket| reply(socket, "this is not TLS\r\n"));
        unreachable(
            get(&format!("https://{address}/example-player")).await,
            Reason::Tls,
        );
        assert_eq!(connections.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_connection_closed_during_the_handshake_reads_as_cut_off() {
        let (address, connections) = server(|_, socket| reply(socket, ""));
        unreachable(
            get(&format!("https://{address}/example-player")).await,
            Reason::Dropped,
        );
        assert_eq!(connections.load(Ordering::SeqCst), 3);
    }

    #[tokio::test]
    async fn dropping_the_request_ends_the_retries() {
        let (address, connections) = server(|_, socket| drop(socket));
        let request = client().get(format!("http://{address}/"));
        let pauses = [Duration::from_millis(400); 2];
        let sent = tokio::time::timeout(
            Duration::from_millis(200),
            send_with("Chess.com", request, &pauses),
        );
        assert!(sent.await.is_err());
        tokio::time::sleep(Duration::from_millis(500)).await;
        assert_eq!(connections.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn only_the_host_of_a_url_is_shown() {
        assert_eq!(
            host_of("https://api.chess.com/pub/player/example-player/games/archives"),
            "api.chess.com"
        );
    }
}
