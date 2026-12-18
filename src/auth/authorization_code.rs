//! The browser sign-in: OAuth 2.0 authorization code with PKCE.
//!
//! The device-code flow is the friendlier of the two interactive flows, but
//! a tenant can refuse it. Microsoft's own Conditional Access template
//! "Block device code flow" is applied to tenants that have not taken the
//! newer device-code controls, and it refuses the sign-in for every user
//! in the directory, administrators included. The authorization-code flow
//! is not what that policy blocks, so this is the path that works in more
//! tenants, and it is the one every native client uses.
//!
//! The flow is four steps:
//!
//! 1. The client starts a listener on the loopback interface and builds
//!    an authorization URL carrying a PKCE challenge.
//! 2. The person opens the URL in a browser and signs in.
//! 3. The directory redirects the browser to the listener, which receives
//!    the authorization code.
//! 4. The client exchanges the code for tokens, proving it is the party
//!    that started the flow by sending back the verifier the challenge was
//!    built from.
//!
//! The verifier never leaves the process until the exchange, and it is
//! wrapped so that it cannot be printed by accident.

use std::time::Duration;

use base64::Engine as _;
use rand::RngCore;
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use url::Url;

use crate::error::{Error, Result};

/// The number of bytes of entropy in a verifier.
const VERIFIER_BYTES: usize = 32;

/// The number of bytes of entropy in the state value.
const STATE_BYTES: usize = 16;

/// How long the listener waits for the browser.
///
/// A first sign-in in a tenant with a second factor takes longer than a
/// refresh, so the window is generous: nothing is lost by waiting, and
/// the code itself expires long before this does.
const CALLBACK_TIMEOUT: Duration = Duration::from_mins(10);

/// The largest request the listener reads.
const MAX_REQUEST_BYTES: usize = 8192;

/// The page the browser is shown once the code has arrived.
const DONE_PAGE: &str = "<!doctype html><html><head><title>boomslang</title></head><body><p>Signed in. You can close this tab.</p></body></html>";

/// The PKCE verifier and the challenge built from it.
///
/// The verifier is a secret: it is what proves to the directory that the
/// party exchanging the code is the party that asked for it. It lives in
/// a redacted wrapper, so that no log line can carry it out of the
/// process.
#[derive(Debug)]
pub struct Pkce {
    verifier: crate::auth::types::Redacted<String>,
    challenge: String,
}

impl Pkce {
    /// Builds a verifier and the challenge that stands for it.
    ///
    /// The challenge is the base64url-encoded SHA-256 of the verifier,
    /// without padding, which is what the `S256` method asks for.
    #[must_use]
    pub fn generate() -> Self {
        let mut bytes = [0_u8; VERIFIER_BYTES];
        rand::rng().fill_bytes(&mut bytes);

        let verifier = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(bytes);
        let challenge = base64::engine::general_purpose::URL_SAFE_NO_PAD
            .encode(Sha256::digest(verifier.as_bytes()));

        Self {
            verifier: crate::auth::types::Redacted::new(verifier),
            challenge,
        }
    }

    /// The challenge the authorization URL carries.
    #[must_use]
    pub fn challenge(&self) -> &str {
        &self.challenge
    }

    /// The verifier the token request proves knowledge of.
    ///
    /// The name is the point: this is the act of disclosure.
    #[must_use]
    pub const fn verifier(&self) -> &str {
        self.verifier.expose().as_str()
    }
}

/// A sign-in waiting for the browser to come back.
///
/// The sign-in owns the listener, so the redirect URI it advertises is
/// the one the listener is actually listening on.
pub struct BrowserSignIn {
    url: String,
    state: String,
    pkce: Pkce,
    redirect_uri: String,
    listener: TcpListener,
}

impl BrowserSignIn {
    /// Starts the listener and builds the sign-in.
    ///
    /// The listener binds the loopback interface on a port the operating
    /// system picks, so two clients can sign in at once. A native app's
    /// redirect URI ignores the port, so the directory matches it against
    /// the `http://127.0.0.1` the registration holds.
    ///
    /// The scope is the already-qualified list of scopes the token is to
    /// carry, because the authorization endpoint resolves a short scope
    /// name only when the resource is unambiguous.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the listener cannot be bound, and
    /// [`Error::Config`] when the authorization URL cannot be built.
    pub async fn start(authority: &str, client_id: &str, scope: &str) -> Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let address = listener.local_addr()?;
        let redirect_uri = format!("http://127.0.0.1:{}", address.port());

        let mut state = [0_u8; STATE_BYTES];
        rand::rng().fill_bytes(&mut state);
        let state = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(state);

        let pkce = Pkce::generate();

        let mut url = Url::parse(&format!(
            "{}/oauth2/v2.0/authorize",
            authority.trim_end_matches('/')
        ))
        .map_err(|error| {
            Error::Config(format!("the authorization URL cannot be built: {error}"))
        })?;

        url.query_pairs_mut()
            .append_pair("client_id", client_id)
            .append_pair("response_type", "code")
            .append_pair("redirect_uri", &redirect_uri)
            .append_pair("scope", scope)
            .append_pair("code_challenge", pkce.challenge())
            .append_pair("code_challenge_method", "S256")
            .append_pair("state", &state);

        Ok(Self {
            url: url.to_string(),
            state,
            pkce,
            redirect_uri,
            listener,
        })
    }

    /// The URL the person opens.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The redirect URI the token request has to repeat.
    #[must_use]
    pub const fn redirect_uri(&self) -> &str {
        self.redirect_uri.as_str()
    }

    /// The verifier the token request proves knowledge of.
    #[must_use]
    pub const fn verifier(&self) -> &str {
        self.pkce.verifier()
    }

    /// Waits for the browser to deliver the authorization code.
    ///
    /// The state value is checked against the one this sign-in generated,
    /// so a code that did not come from this flow is refused.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the browser does not come back, when
    /// the state does not match, or when the directory reports an error
    /// instead of a code.
    pub async fn wait_for_code(&self) -> Result<String> {
        let deadline = tokio::time::Instant::now() + CALLBACK_TIMEOUT;

        loop {
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            if remaining.is_zero() {
                return Err(Error::Auth(
                    "the browser did not come back before the sign-in timed out".into(),
                ));
            }

            let accepted = tokio::time::timeout(remaining, self.listener.accept()).await;
            let (mut stream, _) = accepted.map_err(|_| {
                Error::Auth("the browser did not come back before the sign-in timed out".into())
            })??;

            let mut buffer = vec![0_u8; MAX_REQUEST_BYTES];
            let read = stream.read(&mut buffer).await?;
            let request =
                String::from_utf8_lossy(buffer.get(..read).unwrap_or_default()).to_string();

            // A browser makes other requests to the loopback address —
            // a favicon, say — and the first one to arrive is not
            // necessarily the redirect. Only a request that carries a
            // code or an error is the callback.
            let Some(callback) = callback(&request) else {
                continue;
            };

            let outcome = code_from(&callback, &self.state);

            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\n\
                 Content-Length: {}\r\nConnection: close\r\n\r\n{DONE_PAGE}",
                DONE_PAGE.len()
            );
            let _ = stream.write_all(response.as_bytes()).await;

            return outcome;
        }
    }
}

/// The parts of the redirect the directory makes.
struct Callback {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
    description: Option<String>,
}

/// Pulls the callback out of the browser's request.
///
/// Returns None when the request is not the callback at all.
fn callback(request: &str) -> Option<Callback> {
    let target = request.split_whitespace().nth(1)?;
    let query = target.split_once('?').map_or("", |(_, query)| query);

    let mut callback = Callback {
        code: None,
        state: None,
        error: None,
        description: None,
    };

    for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
        match key.as_ref() {
            "code" => callback.code = Some(value.into_owned()),
            "state" => callback.state = Some(value.into_owned()),
            "error" => callback.error = Some(value.into_owned()),
            "error_description" => callback.description = Some(value.into_owned()),
            _ => {}
        }
    }

    if callback.code.is_none() && callback.error.is_none() {
        return None;
    }
    Some(callback)
}

/// Turns the callback into an authorization code.
fn code_from(callback: &Callback, expected_state: &str) -> Result<String> {
    if let Some(error) = &callback.error {
        let detail = callback
            .description
            .clone()
            .unwrap_or_else(|| "no description".to_owned());
        return Err(Error::Auth(format!(
            "the sign-in was refused with {error}: {detail}"
        )));
    }

    let state = callback
        .state
        .as_deref()
        .ok_or_else(|| Error::Auth("the browser sent no state value".into()))?;
    if state != expected_state {
        return Err(Error::Auth(
            "the browser sent a state value that did not match this sign-in".into(),
        ));
    }

    callback
        .code
        .clone()
        .ok_or_else(|| Error::Auth("the browser sent no authorization code".into()))
}

/// Opens a URL in the person's browser.
///
/// Returns false when there is no browser to open it with. The URL is
/// always printed by the caller as well, so a sign-in still works on a
/// machine with no browser at all.
///
/// The browser outlives the call, so the child handle is dropped rather
/// than waited for. The runtime's orphan queue reaps it in the
/// background, which leaves this crate without a thread it would have to
/// own.
#[must_use]
pub fn open_in_browser(url: &str) -> bool {
    let program = if cfg!(target_os = "macos") {
        "open"
    } else if cfg!(target_os = "windows") {
        "cmd"
    } else {
        "xdg-open"
    };

    let mut command = tokio::process::Command::new(program);
    if cfg!(target_os = "windows") {
        command.arg("/C").arg("start").arg("");
    }
    command.arg(url);
    // Whatever the launcher prints would land on top of the terminal UI.
    command
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());

    command.spawn().is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_challenge_is_the_base64url_sha256_of_the_verifier() {
        let pkce = Pkce::generate();

        let digest = Sha256::digest(pkce.verifier().as_bytes());
        let expected = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest);

        assert_eq!(pkce.challenge(), expected);
        assert!(!pkce.challenge().contains('='));
        assert!(!pkce.challenge().contains('+'));
        assert!(!pkce.challenge().contains('/'));
    }

    #[test]
    fn two_verifiers_differ() {
        assert_ne!(Pkce::generate().verifier(), Pkce::generate().verifier());
    }

    #[test]
    fn a_code_is_read_out_of_the_request() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let request = "GET /?code=abc123&state=xyz HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n";

        let callback = callback(request).ok_or("the request was not a callback")?;

        assert_eq!(code_from(&callback, "xyz").ok(), Some("abc123".to_string()));
        Ok(())
    }

    #[test]
    fn a_state_that_does_not_match_is_refused()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let request = "GET /?code=abc123&state=other HTTP/1.1\r\n\r\n";

        let callback = callback(request).ok_or("the request was not a callback")?;

        assert!(code_from(&callback, "xyz").is_err());
        Ok(())
    }

    #[test]
    fn a_request_that_is_not_the_callback_is_not_one() {
        let request = "GET /favicon.ico HTTP/1.1\r\n\r\n";

        assert!(callback(request).is_none());
    }

    #[test]
    fn an_error_from_the_directory_is_reported()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let request = "GET /?error=access_denied&error_description=nope HTTP/1.1\r\n\r\n";

        let callback = callback(request).ok_or("the request was not a callback")?;

        assert!(code_from(&callback, "xyz").is_err());
        Ok(())
    }

    #[test]
    fn a_verifier_is_never_rendered() {
        let pkce = Pkce::generate();

        let rendered = format!("{pkce:?}");
        assert!(!rendered.contains(pkce.verifier()));
    }

    #[tokio::test]
    async fn the_authorization_url_carries_the_challenge_and_the_state()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let sign_in = BrowserSignIn::start(
            "https://login.microsoftonline.com/tenant",
            "client",
            "User.Read",
        )
        .await?;

        let url = Url::parse(sign_in.url())?;
        let pairs: std::collections::HashMap<String, String> = url
            .query_pairs()
            .map(|(key, value)| (key.into_owned(), value.into_owned()))
            .collect();

        assert_eq!(pairs.get("response_type").map(String::as_str), Some("code"));
        assert_eq!(
            pairs.get("code_challenge_method").map(String::as_str),
            Some("S256")
        );
        assert_eq!(pairs.get("client_id").map(String::as_str), Some("client"));
        assert_eq!(pairs.get("scope").map(String::as_str), Some("User.Read"));
        assert_eq!(
            pairs.get("redirect_uri").map(String::as_str),
            Some(sign_in.redirect_uri())
        );
        assert!(pairs.contains_key("code_challenge"));
        assert!(pairs.contains_key("state"));
        Ok(())
    }
}
