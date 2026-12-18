use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::auth::{BearerSource, lock_unpoisoned};
use crate::error::{Error, Result};

/// How long to wait after being told to slow down, when the service did
/// not say how long.
const BACKOFF_START: Duration = Duration::from_secs(5);

/// The longest a backoff of our own grows to.
const BACKOFF_MAX: Duration = Duration::from_secs(300);

/// A thin Microsoft Graph REST client.
///
/// The bearer token is not held here. The client asks a
/// [`BearerSource`] for one on every request, so the token it sends is
/// always the one this audience minted, and is renewed before it expires
/// without the caller having to think about it.
#[derive(Clone)]
pub struct GraphClient {
    http: reqwest::Client,
    base: String,
    bearer: Arc<dyn BearerSource>,
    /// When Graph last asked us to slow down, and for how long.
    ///
    /// Shared by every clone: the limit belongs to the application,
    /// not to the client that happened to reach it.
    throttle: Arc<Mutex<Throttle>>,
}

/// What we know about the rate limit.
#[derive(Debug, Default)]
struct Throttle {
    /// Until when we may not talk to Graph.
    until: Option<Instant>,
    /// How many times in a row we have been told to slow down. A
    /// request that goes through clears it.
    strikes: u32,
}

#[derive(Debug, Deserialize)]
struct GraphErrorEnvelope {
    error: GraphErrorBody,
}

#[derive(Debug, Deserialize)]
struct GraphErrorBody {
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

impl GraphClient {
    /// Builds a client that asks `bearer` for a token on every request.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Http`] when the HTTP client cannot be built.
    pub fn new(base: impl Into<String>, bearer: Arc<dyn BearerSource>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("boomslang/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            base: base.into().trim_end_matches('/').to_string(),
            bearer,
            throttle: Arc::new(Mutex::new(Throttle::default())),
        })
    }

    fn url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else if path.starts_with('/') {
            format!("{}{}", self.base, path)
        } else {
            format!("{}/{}", self.base, path)
        }
    }

    /// The `Authorization` header value for this request.
    async fn authorization(&self) -> Result<String> {
        let token = (self.bearer.bearer()).await?;
        Ok(token.authorization_header())
    }

    /// Whether Graph has asked us to slow down, and until when.
    pub fn throttled_until(&self) -> Option<Instant> {
        let throttle = lock_unpoisoned(&self.throttle);
        throttle.until.filter(|at| *at > Instant::now())
    }

    /// Record that Graph has asked us to slow down, and say for how
    /// long.
    ///
    /// The wait is the one Graph asked for, and at least a backoff of
    /// our own: the service does not always say how long, and being
    /// told twice in a row means it is worth waiting longer than it
    /// said.
    async fn note_throttle(&self, resp: reqwest::Response) -> Error {
        let asked = retry_after(&resp);
        let body = resp.text().await.unwrap_or_default();
        let message = match serde_json::from_str::<GraphErrorEnvelope>(&body) {
            Ok(env) => env.error.message,
            Err(_) => body.chars().take(400).collect(),
        };
        let after = {
            let mut throttle = lock_unpoisoned(&self.throttle);
            throttle.strikes = throttle.strikes.saturating_add(1);
            let after = wait_for(asked, throttle.strikes);
            throttle.until = Some(Instant::now() + after);
            after
        };
        Error::Throttled { after, message }
    }

    /// Note that a request went through, so that the next rate limit is
    /// the first one again.
    ///
    /// A request that was already on its way when the limit was hit does
    /// not cancel the wait. Only a request made after the window passed
    /// means the service is happy again.
    fn note_success(&self) {
        let now = Instant::now();
        let mut throttle = lock_unpoisoned(&self.throttle);
        if throttle.until.is_some_and(|at| at > now) {
            return;
        }
        throttle.strikes = 0;
        throttle.until = None;
    }

    /// Refuse to send while the service has asked us to wait.
    ///
    /// The wait is ours to keep, not the caller's: a request that goes
    /// out during the window spends quota that is already spent, and
    /// makes the next answer another refusal.
    fn hold(&self) -> Result<()> {
        let now = Instant::now();
        let throttle = lock_unpoisoned(&self.throttle);
        match throttle.until {
            Some(at) if at > now => Err(Error::Throttled {
                after: at - now,
                message: "the service asked us to slow down".to_string(),
            }),
            _ => Ok(()),
        }
    }

    /// Turn a non-2xx response into the service's own error code.
    async fn check(&self, resp: reqwest::Response) -> Result<reqwest::Response> {
        let status = resp.status();
        if status.is_success() {
            self.note_success();
            return Ok(resp);
        }
        // A rate limit is not a failure but an instruction, and it
        // carries its own length of time.
        if status == StatusCode::TOO_MANY_REQUESTS {
            let err = self.note_throttle(resp).await;
            tracing::warn!(error = %err, "the service asked us to slow down");
            return Err(err);
        }
        let body = resp.text().await.unwrap_or_default();
        let (code, message) = match serde_json::from_str::<GraphErrorEnvelope>(&body) {
            Ok(env) => (env.error.code, env.error.message),
            Err(_) => (
                status
                    .canonical_reason()
                    .unwrap_or("HTTP error")
                    .to_string(),
                body.chars().take(400).collect(),
            ),
        };
        Err(Error::Api {
            code: if code.is_empty() {
                "unknown".into()
            } else {
                code
            },
            message,
            status: status.as_u16(),
        })
    }

    #[tracing::instrument(name = "graph.get", skip_all, fields(path = %path))]
    pub async fn get<T: DeserializeOwned + Send>(&self, path: &str) -> Result<T> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .get(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .header("Accept", "application/json")
            .send()
            .await?;
        let resp = self.check(resp).await?;
        let value = resp.json::<T>().await?;
        Ok(value)
    }

    /// The bytes at `url`, for a picture rather than a document.
    ///
    /// The url may be absolute, which is how the hosted content of a
    /// message is reached.
    #[tracing::instrument(name = "graph.bytes", skip_all, fields(path = %url_path(url)))]
    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .get(self.url(url))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .send()
            .await?;
        let resp = self.check(resp).await?;
        Ok(resp.bytes().await?.into())
    }

    #[tracing::instrument(name = "graph.post", skip_all, fields(path = %path))]
    /// PUT a body to an endpoint that answers with a document of its
    /// own, such as the file that was uploaded.
    pub async fn put_bytes<T: DeserializeOwned + Send>(
        &self,
        path: &str,
        body: &[u8],
    ) -> Result<T> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .put(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
            .body(body.to_vec())
            .send()
            .await?;
        let resp = self.check(resp).await?;
        let value = resp.json::<T>().await?;
        Ok(value)
    }

    /// GET with the header that asks the service for its answer in UTC.
    ///
    /// The calendar keeps its times in the zone they were written in.
    /// A client wants the moment, not the wall clock in someone
    /// else's office.
    pub async fn get_in_utc<T: DeserializeOwned + Send>(&self, path: &str) -> Result<T> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .get(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .header("Accept", "application/json")
            .header("Prefer", "outlook.timezone=\"UTC\"")
            .send()
            .await?;
        let resp = self.check(resp).await?;
        let value = resp.json::<T>().await?;
        Ok(value)
    }

    /// The bytes at a url that carries its own ticket.
    ///
    /// No token is sent with it: the url names another host, and the
    /// person's token is not for that host.
    pub async fn get_public_bytes(&self, url: &str) -> Result<Vec<u8>> {
        self.hold()?;
        let resp = self.http.get(self.url(url)).send().await?;
        let resp = self.check(resp).await?;
        Ok(resp.bytes().await?.into())
    }

    pub async fn post<B: Serialize + ?Sized + Send + Sync, T: DeserializeOwned + Send>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .post(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .header("Accept", "application/json")
            .json(body)
            .send()
            .await?;
        let resp = self.check(resp).await?;
        let value = resp.json::<T>().await?;
        Ok(value)
    }

    /// POST a body to an endpoint that answers with no content, such as
    /// `204 No Content`.
    #[tracing::instrument(name = "graph.post", skip_all, fields(path = %path))]
    pub async fn post_no_content<B: Serialize + ?Sized + Send + Sync>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<()> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .post(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .json(body)
            .send()
            .await?;
        let _ = self.check(resp).await?;
        Ok(())
    }

    /// POST to an endpoint that takes no body and answers with no
    /// content, such as `204 No Content`.
    #[tracing::instrument(name = "graph.post", skip_all, fields(path = %path))]
    pub async fn post_nothing(&self, path: &str) -> Result<()> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .post(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .send()
            .await?;
        let _ = self.check(resp).await?;
        Ok(())
    }

    #[tracing::instrument(name = "graph.post", skip_all, fields(path = %path))]
    pub async fn post_empty<T: DeserializeOwned + Send>(&self, path: &str) -> Result<T> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .post(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .header("Accept", "application/json")
            .send()
            .await?;
        let resp = self.check(resp).await?;
        let value = resp.json::<T>().await?;
        Ok(value)
    }

    #[tracing::instrument(name = "graph.delete", skip_all, fields(path = %path))]
    pub async fn delete(&self, path: &str) -> Result<()> {
        self.hold()?;
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .delete(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .send()
            .await?;
        let _ = self.check(resp).await?;
        Ok(())
    }
}

/// The path of a url, without its query.
///
/// A preauthenticated url carries its ticket in the query, and the log
/// is a file on disk. The path alone says enough.
fn url_path(url: &str) -> &str {
    url.split('?').next().unwrap_or(url)
}

/// How long to wait after being told to slow down.
///
/// The service's own answer comes first; the backoff of our own is
/// the floor, and grows with every rate limit in a row.
fn wait_for(asked: Option<Duration>, strikes: u32) -> Duration {
    let backoff = BACKOFF_START
        .saturating_mul(2u32.saturating_pow(strikes.saturating_sub(1)))
        .min(BACKOFF_MAX);
    asked.unwrap_or(backoff).max(backoff)
}

/// How long the service asked us to wait, if it said.
///
/// The header is either a number of seconds or the moment the request
/// may be made.
fn retry_after(resp: &reqwest::Response) -> Option<Duration> {
    let value = resp
        .headers()
        .get(reqwest::header::RETRY_AFTER)?
        .to_str()
        .ok()?;
    parse_retry_after(value)
}

/// How long the header says to wait, if it says anything at all.
///
/// The header is either a number of seconds or the moment the request
/// may be made.
fn parse_retry_after(value: &str) -> Option<Duration> {
    let value = value.trim();
    if let Ok(seconds) = value.parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let at = jiff::fmt::rfc2822::DateTimeParser::new()
        .parse_timestamp(value)
        .ok()?;
    // A moment already past means we may go now.
    Some(Duration::try_from(at - jiff::Timestamp::now()).unwrap_or(Duration::ZERO))
}

impl std::fmt::Debug for GraphClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraphClient")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// A page of results plus the link to the next one.
#[derive(Debug, Deserialize)]
pub struct Page<T> {
    #[serde(rename = "value")]
    pub value: Vec<T>,
    #[serde(rename = "@odata.nextLink", default)]
    pub next_link: Option<String>,
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    use crate::testkit::{OrDie, read_request};

    /// The moment as an HTTP date, which is what the header carries.
    fn http_date(at: &jiff::Timestamp) -> String {
        jiff::fmt::rfc2822::DateTimePrinter::new()
            .timestamp_to_rfc9110_string(at)
            .or_die("a timestamp as a date")
    }

    #[test]
    fn a_retry_after_in_seconds_is_taken_as_it_is() {
        assert_eq!(parse_retry_after("42"), Some(Duration::from_secs(42)));
        assert_eq!(parse_retry_after("  7  "), Some(Duration::from_secs(7)));
    }

    #[test]
    fn a_retry_after_may_be_a_moment() {
        let at = jiff::Timestamp::now() + jiff::SignedDuration::from_secs(30);
        let waited = parse_retry_after(&http_date(&at)).or_die("a date is a wait");
        assert!(waited <= Duration::from_secs(30), "{waited:?}");
        assert!(waited >= Duration::from_secs(25), "{waited:?}");
    }

    #[test]
    fn a_retry_after_in_the_past_means_go_now() {
        let at = jiff::Timestamp::now() - jiff::SignedDuration::from_secs(30);
        assert_eq!(parse_retry_after(&http_date(&at)), Some(Duration::ZERO));
    }

    #[test]
    fn nonsense_in_a_retry_after_is_no_wait_at_all() {
        assert_eq!(parse_retry_after("soon"), None);
        assert_eq!(parse_retry_after(""), None);
    }

    #[test]
    fn the_backoff_grows_with_every_strike() {
        assert_eq!(wait_for(None, 1), Duration::from_secs(5));
        assert_eq!(wait_for(None, 2), Duration::from_secs(10));
        assert_eq!(wait_for(None, 3), Duration::from_secs(20));
    }

    #[test]
    fn the_backoff_stops_growing_at_its_ceiling() {
        assert_eq!(wait_for(None, 10), BACKOFF_MAX);
        assert_eq!(wait_for(None, 40), BACKOFF_MAX);
    }

    #[test]
    fn the_service_asking_longer_than_our_backoff_is_obeyed() {
        assert_eq!(
            wait_for(Some(Duration::from_secs(90)), 1),
            Duration::from_secs(90)
        );
    }

    #[test]
    fn our_backoff_is_the_floor_when_the_service_asks_for_less() {
        assert_eq!(
            wait_for(Some(Duration::from_secs(1)), 4),
            Duration::from_secs(40)
        );
    }

    /// A bearer that always answers, for the test server to be asked
    /// by.
    struct Always;

    impl crate::auth::BearerSource for Always {
        fn bearer(&self) -> crate::auth::CredentialFuture<'_> {
            Box::pin(async move {
                Ok(crate::auth::AccessToken::new(
                    crate::auth::Redacted::new("token".to_string()),
                    crate::auth::Audience::parse("https://graph.microsoft.com")?,
                    jiff::Timestamp::now(),
                ))
            })
        }
    }

    /// Runs a future to its end, on a runtime of its own.
    fn block_on<F: std::future::Future>(future: F) -> F::Output {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .or_die("a runtime")
            .block_on(future)
    }

    /// A server on the loopback that answers every request with the
    /// given headers and body, and counts what it was asked.
    fn answering(hits: Arc<AtomicUsize>, headers: &str, body: &str) -> String {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").or_die("a port to bind");
        let port = listener.local_addr().or_die("an address").port();
        let headers = headers.to_string();
        let body = body.to_string();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { break };
                // Every connection is served on a thread of its own,
                // and the requests on it are answered one after
                // another until the client closes it. The client keeps
                // the connection and asks again on it, so answering
                // one request and closing races with the next one,
                // which the client has already sent.
                let hits = hits.clone();
                let headers = headers.clone();
                let body = body.clone();
                std::thread::spawn(move || {
                    while read_request(&mut stream).is_some() {
                        hits.fetch_add(1, Ordering::Relaxed);
                        let response = format!(
                            "{headers}\r\nContent-Length: {}\r\nContent-Type: application/json\r\n\r\n{body}",
                            body.len()
                        );
                        let _ = std::io::Write::write_all(&mut stream, response.as_bytes());
                        let _ = std::io::Write::flush(&mut stream);
                    }
                });
            }
        });
        format!("http://127.0.0.1:{port}")
    }

    #[test]
    fn a_rate_limit_is_kept_and_nothing_is_asked_again() {
        let hits = Arc::new(AtomicUsize::new(0));
        let base = answering(
            hits.clone(),
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7",
            r#"{"error":{"code":"activityLimitReached","message":"Client application has been throttled"}}"#,
        );
        let client = GraphClient::new(base, Arc::new(Always)).or_die("a client");

        // The first request is refused, and the refusal carries the
        // wait the service asked for.
        let err = block_on(client.get::<serde_json::Value>("/chats"))
            .err()
            .or_die("a rate limit is not a value");
        let Error::Throttled { after, message } = err else {
            unreachable!("expected a rate limit");
        };
        assert_eq!(after, Duration::from_secs(7), "{message}");
        assert!(client.throttled_until().is_some());

        // Nothing is asked of the service during the wait.
        let err = block_on(client.get::<serde_json::Value>("/chats"))
            .err()
            .or_die("the client waits");
        assert!(
            matches!(
                err,
                Error::Throttled {
                    after: _,
                    message: _
                }
            ),
            "{err:?}"
        );
        assert_eq!(
            hits.load(Ordering::Relaxed),
            1,
            "the second request never left"
        );
    }

    #[test]
    fn a_request_already_on_its_way_does_not_cancel_the_wait() {
        let hits = Arc::new(AtomicUsize::new(0));
        let base = answering(
            hits,
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7",
            r#"{"error":{"code":"activityLimitReached","message":"throttled"}}"#,
        );
        let client = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let _ = block_on(client.get::<serde_json::Value>("/chats"));
        assert!(client.throttled_until().is_some());

        // A response that was already on its way when the limit was
        // hit does not shorten the wait.
        client.note_success();
        assert!(client.throttled_until().is_some());
    }

    #[test]
    fn a_request_that_goes_through_after_the_wait_starts_the_count_again() {
        let hits = Arc::new(AtomicUsize::new(0));
        let base = answering(
            hits,
            "HTTP/1.1 429 Too Many Requests\r\nRetry-After: 7",
            r#"{"error":{"code":"activityLimitReached","message":"throttled"}}"#,
        );
        let client = GraphClient::new(base, Arc::new(Always)).or_die("a client");
        let _ = block_on(client.get::<serde_json::Value>("/chats"));
        assert!(client.throttled_until().is_some());

        // Once the wait is over, a request that goes through means
        // the service is happy again.
        {
            let mut throttle = lock_unpoisoned(&client.throttle);
            throttle.until = Some(
                Instant::now()
                    .checked_sub(Duration::from_secs(1))
                    .or_die("an instant a second ago"),
            );
        }
        client.note_success();
        assert!(client.throttled_until().is_none());
    }
}
