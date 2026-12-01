//! A hand-written HTTP/1.1 responder for the importer tests: it serves recorded chess.com and
//! Lichess payloads from 127.0.0.1 so the tests never touch the network and need no test-only
//! dependency. It also records what the client asked for, which is how the request shape, the
//! serial-request rule and the retry behaviour are pinned.
//!
//! Each test binary compiles this module on its own and uses a different subset of it.
#![allow(dead_code)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub enum Body {
    Whole(String),
    /// Written as separate chunks with a flush between them, so a client's incremental reader sees
    /// lines (and even single JSON objects) split across reads.
    Chunked {
        chunks: Vec<String>,
        complete: bool,
    },
}

pub struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: Body,
}

impl Response {
    pub fn json(body: impl Into<String>) -> Response {
        Response {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: Body::Whole(body.into()),
        }
    }

    pub fn ndjson(body: impl Into<String>) -> Response {
        Response {
            status: 200,
            headers: vec![(
                "Content-Type".into(),
                "application/x-ndjson; charset=utf-8".into(),
            )],
            body: Body::Whole(body.into()),
        }
    }

    pub fn streamed(chunks: Vec<String>) -> Response {
        Response {
            status: 200,
            headers: vec![(
                "Content-Type".into(),
                "application/x-ndjson; charset=utf-8".into(),
            )],
            body: Body::Chunked {
                chunks,
                complete: true,
            },
        }
    }

    pub fn interrupted(chunks: Vec<String>) -> Response {
        Response {
            status: 200,
            headers: vec![("Content-Type".into(), "application/x-ndjson".into())],
            body: Body::Chunked {
                chunks,
                complete: false,
            },
        }
    }

    pub fn status(status: u16) -> Response {
        Response {
            status,
            headers: Vec::new(),
            body: Body::Whole(String::new()),
        }
    }

    pub fn header(mut self, name: &str, value: &str) -> Response {
        self.headers.push((name.to_string(), value.to_string()));
        self
    }
}

pub struct Server {
    pub base: String,
    requests: Arc<Mutex<Vec<Recorded>>>,
    peak: Arc<AtomicUsize>,
    _handle: JoinHandle<()>,
}

#[derive(Clone, Debug)]
pub struct Recorded {
    pub method: String,
    pub body: String,
    /// Request line path with its query string.
    pub target: String,
    /// Header lines as sent, `Name: value`.
    pub headers: Vec<String>,
}

impl Server {
    pub async fn start<F>(handler: F) -> Server
    where
        F: Fn(&Recorded) -> Response + Send + Sync + 'static,
    {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let address = listener.local_addr().expect("local addr");
        let requests: Arc<Mutex<Vec<Recorded>>> = Arc::default();
        let peak = Arc::new(AtomicUsize::new(0));
        let in_flight = Arc::new(AtomicUsize::new(0));
        let handler = Arc::new(handler);

        let recorded = Arc::clone(&requests);
        let peak_for_task = Arc::clone(&peak);
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let handler = Arc::clone(&handler);
                let recorded = Arc::clone(&recorded);
                let peak = Arc::clone(&peak_for_task);
                let in_flight = Arc::clone(&in_flight);
                tokio::spawn(async move {
                    let mut buffer = Vec::new();
                    let mut chunk = [0u8; 1024];
                    while !buffer.windows(4).any(|window| window == b"\r\n\r\n") {
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                        }
                    }
                    let body_start = buffer
                        .windows(4)
                        .position(|bytes| bytes == b"\r\n\r\n")
                        .expect("end of request headers")
                        + 4;
                    let head = String::from_utf8_lossy(&buffer[..body_start]);
                    let mut lines = head.lines();
                    let mut request_line = lines.next().unwrap_or_default().split_whitespace();
                    let method = request_line.next().unwrap_or_default().to_string();
                    let target = request_line.next().unwrap_or_default().to_string();
                    let headers: Vec<String> = lines
                        .filter(|line| !line.is_empty())
                        .map(str::to_string)
                        .collect();
                    let content_length = headers
                        .iter()
                        .filter_map(|header| header.split_once(':'))
                        .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                        .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                        .unwrap_or_default();
                    let body_end = body_start + content_length;
                    while buffer.len() < body_end {
                        match socket.read(&mut chunk).await {
                            Ok(0) | Err(_) => return,
                            Ok(read) => buffer.extend_from_slice(&chunk[..read]),
                        }
                    }
                    let body = String::from_utf8_lossy(&buffer[body_start..body_end]).into_owned();
                    let request = Recorded {
                        method,
                        target,
                        headers,
                        body,
                    };
                    recorded.lock().expect("lock").push(request.clone());

                    let concurrent = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(concurrent, Ordering::SeqCst);
                    let response = handler(&request);

                    let mut out = Vec::new();
                    let mut reason = "OK";
                    if response.status != 200 {
                        reason = match response.status {
                            404 => "Not Found",
                            429 => "Too Many Requests",
                            500 => "Internal Server Error",
                            _ => "Error",
                        };
                    }
                    out.extend_from_slice(
                        format!("HTTP/1.1 {} {}\r\n", response.status, reason).as_bytes(),
                    );
                    for (name, value) in &response.headers {
                        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
                    }
                    match response.body {
                        Body::Whole(body) => {
                            out.extend_from_slice(
                                format!("Content-Length: {}\r\n", body.len()).as_bytes(),
                            );
                            out.extend_from_slice(b"Connection: close\r\n\r\n");
                            out.extend_from_slice(body.as_bytes());
                            let _ = socket.write_all(&out).await;
                            let _ = socket.flush().await;
                        }
                        Body::Chunked { chunks, complete } => {
                            out.extend_from_slice(b"Transfer-Encoding: chunked\r\n");
                            out.extend_from_slice(b"Connection: close\r\n\r\n");
                            let _ = socket.write_all(&out).await;
                            let _ = socket.flush().await;
                            for chunk in chunks {
                                let frame = format!("{:x}\r\n{chunk}\r\n", chunk.len());
                                let _ = socket.write_all(frame.as_bytes()).await;
                                let _ = socket.flush().await;
                                tokio::time::sleep(Duration::from_millis(1)).await;
                            }
                            if complete {
                                let _ = socket.write_all(b"0\r\n\r\n").await;
                                let _ = socket.flush().await;
                            }
                        }
                    }
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                    let _ = socket.shutdown().await;
                });
            }
        });

        Server {
            base: format!("http://{address}"),
            requests,
            peak,
            _handle: handle,
        }
    }

    /// Targets of every request the client made, in order.
    pub fn targets(&self) -> Vec<String> {
        self.requests
            .lock()
            .expect("lock")
            .iter()
            .map(|request| request.target.clone())
            .collect()
    }

    pub fn requests(&self) -> Vec<Recorded> {
        self.requests.lock().expect("lock").clone()
    }

    /// Largest number of requests the server was answering at the same time.
    pub fn peak_concurrency(&self) -> usize {
        self.peak.load(Ordering::SeqCst)
    }
}
