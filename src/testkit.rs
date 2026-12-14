//! Test-only ways to fail loudly.
//!
//! The crate denies `clippy::unwrap_used`, `clippy::expect_used` and
//! `clippy::panic`, so a test cannot unwrap, expect or panic to report
//! a failure. It says `or_die` instead: the value comes back, or the
//! test ends with the message the test wrote.
//!
//! `unreachable!` rather than `panic!`, because the branch is
//! unreachable in a passing run — the value came from a call the test
//! just made, with arguments it controls — and because the message
//! that comes out is the one the test wrote, not a bare `called
//! Option::unwrap() on a None value`.
//!
//! The rest of it is the small machinery the tests share: a bearer
//! that always answers, a runtime to run a future on, and a server on
//! the loopback that records what it was asked.

use std::sync::{Arc, Mutex};

use crate::auth::{AccessToken, Audience, BearerSource, CredentialFuture, Redacted};

/// The value inside, or the end of the test.
pub trait OrDie {
    /// The value inside.
    type Value;

    /// The value inside, or the end of the test with this message.
    fn or_die(self, message: &str) -> Self::Value;
}

impl<T> OrDie for Option<T> {
    type Value = T;

    fn or_die(self, message: &str) -> T {
        let Some(value) = self else {
            unreachable!("{message}");
        };
        value
    }
}

impl<T, E: std::fmt::Debug> OrDie for std::result::Result<T, E> {
    type Value = T;

    fn or_die(self, message: &str) -> T {
        match self {
            Ok(value) => value,
            Err(err) => unreachable!("{message}: {err:?}"),
        }
    }
}

/// A bearer that always answers, for the test server to be asked by.
pub struct Always;

impl BearerSource for Always {
    fn bearer(&self) -> CredentialFuture<'_> {
        Box::pin(async move {
            Ok(AccessToken::new(
                Redacted::new("token".to_string()),
                Audience::parse("https://graph.microsoft.com")?,
                jiff::Timestamp::now(),
            ))
        })
    }
}

/// Runs a future to its end, on a runtime of its own.
pub fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .or_die("a runtime")
        .block_on(future)
}

/// A server on the loopback that records what it was asked, and answers
/// with the given body.
///
/// The answer is the same for every request. A test that needs a
/// different one each time writes its own server.
pub fn recording(body: &str) -> (String, Arc<Mutex<Vec<String>>>) {
    let answer = body.to_string();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let sink = asked.clone();
    let listener = std::net::TcpListener::bind("127.0.0.1:0").or_die("a port to bind");
    let port = listener.local_addr().or_die("an address").port();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { break };
            let mut request = Vec::new();
            let mut chunk = [0_u8; 1024];
            // The request is whole when the body has arrived.
            while !whole(&request) {
                let read = std::io::Read::read(&mut stream, &mut chunk).unwrap_or(0);
                let Some(piece) = chunk.get(..read) else {
                    break;
                };
                if read == 0 {
                    break;
                }
                request.extend_from_slice(piece);
            }
            let request = String::from_utf8_lossy(&request).to_string();
            lock_unpoisoned(&sink).push(request);
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{answer}",
                answer.len()
            );
            let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
            let _ = std::io::Write::flush(&mut stream);
        }
    });
    (format!("http://127.0.0.1:{port}"), asked)
}

/// Whether the request read so far is the whole one: the headers, and
/// the body they promised.
pub fn whole(request: &[u8]) -> bool {
    let Some(at) = request.windows(4).position(|w| w == b"\r\n\r\n") else {
        return false;
    };
    let Some(headers) = request.get(..at).map(String::from_utf8_lossy) else {
        return false;
    };
    let length = headers
        .lines()
        .find_map(|line| {
            let (name, value) = line.split_once(':')?;
            if name.trim().eq_ignore_ascii_case("content-length") {
                value.trim().parse::<usize>().ok()
            } else {
                None
            }
        })
        .unwrap_or(0);
    request.len() >= at + 4 + length
}

/// The request the server was asked, the first one.
pub fn first_request(asked: &Arc<Mutex<Vec<String>>>) -> String {
    let asked = lock_unpoisoned(asked);
    asked.first().cloned().or_die("a request")
}

/// Locks a mutex, taking the poison rather than panicking.
fn lock_unpoisoned<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}
