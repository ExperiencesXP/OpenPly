//! A hand-written HTTP/1.1 responder for the cloud-eval tests: it answers recorded Lichess payloads
//! from 127.0.0.1 and records what the client asked for, so the request shape, the one-at-a-time
//! rule and the 429 handling are pinned without touching the network.
#![allow(dead_code)]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub struct Response {
    status: u16,
    headers: Vec<(String, String)>,
    body: String,
}

impl Response {
    pub fn json(body: impl Into<String>) -> Response {
        Response {
            status: 200,
            headers: vec![("Content-Type".into(), "application/json".into())],
            body: body.into(),
        }
    }

    pub fn status(status: u16) -> Response {
        Response {
            status,
            headers: Vec::new(),
            body: String::new(),
        }
    }

    pub fn with_body(mut self, body: impl Into<String>) -> Response {
        self.body = body.into();
        self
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
    /// Request line path with its query string.
    pub target: String,
    /// Header lines as sent, `Name: value`.
    pub headers: Vec<String>,
}

impl Recorded {
    /// The value of a header, case-insensitively.
    pub fn header(&self, name: &str) -> Option<String> {
        let needle = format!("{}:", name.to_ascii_lowercase());
        self.headers.iter().find_map(|line| {
            let lower = line.to_ascii_lowercase();
            lower
                .starts_with(&needle)
                .then(|| line[needle.len()..].trim().to_string())
        })
    }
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
                    let head = String::from_utf8_lossy(&buffer).to_string();
                    let mut lines = head.lines();
                    let target = lines
                        .next()
                        .and_then(|line| line.split_whitespace().nth(1))
                        .unwrap_or_default()
                        .to_string();
                    let headers: Vec<String> = lines
                        .filter(|line| !line.trim().is_empty())
                        .map(str::to_string)
                        .collect();
                    let request = Recorded { target, headers };
                    recorded.lock().expect("lock").push(request.clone());

                    let concurrent = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    peak.fetch_max(concurrent, Ordering::SeqCst);
                    let response = handler(&request);

                    let reason = match response.status {
                        200 => "OK",
                        404 => "Not Found",
                        429 => "Too Many Requests",
                        500 => "Internal Server Error",
                        _ => "Error",
                    };
                    let mut out = Vec::new();
                    out.extend_from_slice(
                        format!("HTTP/1.1 {} {}\r\n", response.status, reason).as_bytes(),
                    );
                    for (name, value) in &response.headers {
                        out.extend_from_slice(format!("{name}: {value}\r\n").as_bytes());
                    }
                    out.extend_from_slice(
                        format!("Content-Length: {}\r\n", response.body.len()).as_bytes(),
                    );
                    out.extend_from_slice(b"Connection: close\r\n\r\n");
                    out.extend_from_slice(response.body.as_bytes());
                    let _ = socket.write_all(&out).await;
                    let _ = socket.flush().await;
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
