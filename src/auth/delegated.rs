//! The credential that belongs to a signed-in person.
//!
//! A person signs in interactively, once, and the credential that comes
//! back renews itself afterwards. Two flows bring that first token:
//!
//! * The **device-code flow**, where the directory gives the client a
//!   code and the person types it into a page. Nothing is typed into a
//!   terminal and no redirect URI has to be registered — but a tenant can
//!   refuse this flow outright, and a Microsoft-managed Conditional
//!   Access policy does exactly that in some tenants.
//! * The **browser flow**, where the person opens a URL and the
//!   directory redirects the browser back to the client. See
//!   [`authorization_code`] for why this one exists.
//!
//! The source holds the refresh token somewhere durable, so a session
//! survives the process that created it. It presents no secret: the
//! delegated sign-in is a public-client flow, so the registration's
//! client secret is deliberately not sent — that is what lets the
//! loopback redirect URI be matched against the *mobile and desktop
//! applications* list rather than the web list.
//!
//! Everything goes through the one HTTP client, so the token request is
//! bounded in time and in body size like every other request.

use std::sync::Arc;
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;

use crate::auth::authorization_code::BrowserSignIn;
use crate::auth::source::{
    AccessToken, AccountType, CredentialFuture, CredentialKind, CredentialSource, TokenRequest,
};
use crate::auth::types::{ClientId, Redacted, ScopeSet};
use crate::error::{Error, Result};

/// The grant the device-code flow polls with.
const DEVICE_CODE_GRANT: &str = "urn:ietf:params:oauth:grant-type:device_code";

/// The grant that exchanges a refresh token for a new access token.
const REFRESH_GRANT: &str = "refresh_token";

/// The grant that exchanges an authorization code for tokens.
const AUTHORIZATION_CODE_GRANT: &str = "authorization_code";

/// How long a device code is polled for when the directory names no expiry.
const DEFAULT_CODE_LIFETIME: Duration = Duration::from_mins(15);

/// The shortest interval between two polls.
const MINIMUM_INTERVAL: Duration = Duration::from_secs(1);

/// How much longer to wait between polls when the directory asks for it.
const SLOW_DOWN_STEP: Duration = Duration::from_secs(5);

/// The lifetime a token is given when the response does not name one.
const DEFAULT_TOKEN_LIFETIME: Duration = Duration::from_secs(3600);

/// The scopes that name no resource and are sent unqualified.
///
/// The scopes that belong to the identity platform itself rather than to
/// a service are the one thing that is never qualified.
const OPENID_SCOPES: [&str; 3] = ["offline_access", "openid", "profile"];

/// What the person has to type, and where.
///
/// The values are the ones the directory returned. The device code is the
/// value the client polls with and never has to be shown; the user code is
/// the short one the person types.
#[derive(Clone, Debug)]
pub struct DeviceCodeInfo {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    interval: Duration,
    lifetime: Duration,
}

impl DeviceCodeInfo {
    /// The code the client polls the token endpoint with.
    #[must_use]
    pub fn device_code(&self) -> &str {
        &self.device_code
    }

    /// The short code the person types.
    #[must_use]
    pub fn user_code(&self) -> &str {
        &self.user_code
    }

    /// The page the person opens.
    #[must_use]
    pub fn verification_uri(&self) -> &str {
        &self.verification_uri
    }

    /// The page with the code already in it, when the directory offers one.
    #[must_use]
    pub fn verification_uri_complete(&self) -> Option<&str> {
        self.verification_uri_complete.as_deref()
    }

    /// How long to wait between two polls.
    #[must_use]
    pub const fn interval(&self) -> Duration {
        self.interval
    }

    /// How long the code stays valid.
    #[must_use]
    pub const fn lifetime(&self) -> Duration {
        self.lifetime
    }

    /// What to show the person: where to go, and what to type there.
    #[must_use]
    pub fn instructions(&self) -> String {
        let code = &self.user_code;
        self.verification_uri_complete.as_deref().map_or_else(
            || format!("open {} and enter the code {code}", self.verification_uri),
            |uri| format!("open {uri} and enter the code {code}"),
        )
    }
}

/// The directory's answer to a device-code request.
#[derive(Debug, Deserialize)]
struct DeviceCodeResponse {
    device_code: String,
    user_code: String,
    verification_uri: String,
    #[serde(default)]
    verification_uri_complete: Option<String>,
    #[serde(default)]
    expires_in: u64,
    #[serde(default)]
    interval: u64,
}

/// The token endpoint's answer, in either shape.
#[derive(Debug, Deserialize)]
struct TokenResponse {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
    #[serde(default)]
    correlation_id: Option<String>,
}

impl TokenResponse {
    /// The empty response used when the body is not JSON at all.
    const fn empty() -> Self {
        Self {
            access_token: None,
            refresh_token: None,
            expires_in: None,
            error: None,
            error_description: None,
            correlation_id: None,
        }
    }
}

/// Where the refresh token of a signed-in person is kept between runs.
///
/// The port exists so the source does not care whether the token lives in
/// a file, a keychain or a database.
pub trait RefreshTokenStore: Send + Sync {
    /// The refresh token, when the person is still signed in.
    fn refresh_token(&self) -> Option<Redacted<String>>;

    /// Replaces the refresh token and makes the change durable.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the token cannot be written.
    fn set_refresh_token(&self, token: Option<Redacted<String>>) -> Result<()>;
}

/// A credential that belongs to a signed-in person.
///
/// The source holds the refresh token somewhere durable, so a session
/// survives the process that created it. It presents no secret: a public
/// client registration has none, and the person is the one who consents.
pub struct DelegatedSource {
    http: reqwest::Client,
    authority: String,
    client: ClientId,
    scopes: ScopeSet,
    audience: crate::auth::types::Audience,
    refresh_tokens: Arc<dyn RefreshTokenStore>,
}

impl DelegatedSource {
    /// Builds a source that signs a person in against `authority`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Http`] when the HTTP client cannot be built.
    pub fn new(
        authority: impl Into<String>,
        client: ClientId,
        scopes: ScopeSet,
        audience: crate::auth::types::Audience,
        refresh_tokens: Arc<dyn RefreshTokenStore>,
    ) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("boomslang/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            authority: authority.into().trim_end_matches('/').to_string(),
            client,
            scopes,
            audience,
            refresh_tokens,
        })
    }

    /// The authority the person signs in against.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The client the person signs in with.
    #[must_use]
    pub const fn client(&self) -> &ClientId {
        &self.client
    }

    /// The audience the sign-in is for.
    #[must_use]
    pub const fn audience(&self) -> &crate::auth::types::Audience {
        &self.audience
    }

    /// Step one of the device-code flow: ask the directory for a user code.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Http`] when the request does not reach the
    /// directory, and [`Error::Auth`] when the directory refuses it or
    /// answers with something that is not a device code.
    pub async fn request_device_code(&self) -> Result<DeviceCodeInfo> {
        let url = format!("{}/oauth2/v2.0/devicecode", self.authority);
        let scope = qualified_scope(&self.scopes, self.audience.as_str());
        let resp = self
            .http
            .post(url)
            .form(&[
                ("client_id", self.client.as_str()),
                ("scope", scope.as_str()),
            ])
            .send()
            .await?;

        let status = resp.status();
        let body = resp.text().await?;
        if !status.is_success() {
            return Err(Error::Auth(format!(
                "the device code request failed (HTTP {status}): {body}"
            )));
        }

        let parsed: DeviceCodeResponse = serde_json::from_str(&body)?;
        Ok(DeviceCodeInfo {
            device_code: parsed.device_code,
            user_code: parsed.user_code,
            verification_uri: parsed.verification_uri,
            verification_uri_complete: parsed.verification_uri_complete,
            interval: Duration::from_secs(parsed.interval).max(MINIMUM_INTERVAL),
            lifetime: if parsed.expires_in == 0 {
                DEFAULT_CODE_LIFETIME
            } else {
                Duration::from_secs(parsed.expires_in)
            },
        })
    }

    /// Step two of the device-code flow: poll until the person is done.
    ///
    /// The polling interval the directory asked for is honoured, and the
    /// wait grows when the directory asks for it with `slow_down`. The
    /// refresh token that comes back is written to the refresh token store
    /// before this returns.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the code expires, when the sign-in
    /// is declined, or when the directory refuses.
    pub async fn poll_device_code(&self, info: &DeviceCodeInfo) -> Result<AccessToken> {
        let url = format!("{}/oauth2/v2.0/token", self.authority);
        let deadline = std::time::Instant::now() + info.lifetime;
        let mut interval = info.interval;

        loop {
            if std::time::Instant::now() >= deadline {
                return Err(Error::Auth(
                    "device code expired before sign-in completed".into(),
                ));
            }
            tokio::time::sleep(interval).await;

            let resp = self
                .http
                .post(&url)
                .form(&[
                    ("client_id", self.client.as_str()),
                    ("grant_type", DEVICE_CODE_GRANT),
                    ("device_code", info.device_code.as_str()),
                ])
                .send()
                .await?;

            let status = resp.status();
            let body = resp.text().await?;
            let parsed: TokenResponse =
                serde_json::from_str(&body).unwrap_or_else(|_| TokenResponse::empty());

            if status.is_success() {
                return self.finish_sign_in(parsed);
            }

            match parsed.error.as_deref() {
                Some("authorization_pending") => {}
                Some("slow_down") => {
                    interval += SLOW_DOWN_STEP;
                }
                Some("expired_token" | "code_expired") => {
                    return Err(Error::Auth(
                        "the sign-in code expired; run login again".into(),
                    ));
                }
                Some("access_denied") => {
                    return Err(Error::Auth("sign-in was declined".into()));
                }
                _ => {
                    return Err(Error::Auth(describe_failure(
                        &parsed,
                        &body,
                        status,
                        "token request failed",
                    )));
                }
            }
        }
    }

    /// Starts the browser flow and builds the sign-in.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the loopback listener cannot be
    /// bound, and [`Error::Config`] when the authorization URL cannot be
    /// built.
    pub async fn begin_browser_sign_in(&self) -> Result<BrowserSignIn> {
        let scope = qualified_scope(&self.scopes, self.audience.as_str());
        BrowserSignIn::start(&self.authority, self.client.as_str(), &scope).await
    }

    /// Exchanges an authorization code for tokens.
    ///
    /// The verifier is sent with the exchange, which is what proves the
    /// client is the party that started the flow. The refresh token that
    /// comes back is written to the refresh token store.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`] when the directory refuses the code.
    pub async fn exchange_code(
        &self,
        sign_in: &BrowserSignIn,
        code: &str,
    ) -> Result<AccessToken> {
        let url = format!("{}/oauth2/v2.0/token", self.authority);
        let scope = qualified_scope(&self.scopes, self.audience.as_str());
        let resp = self
            .http
            .post(&url)
            .form(&[
                ("client_id", self.client.as_str()),
                ("grant_type", AUTHORIZATION_CODE_GRANT),
                ("code", code),
                ("redirect_uri", sign_in.redirect_uri()),
                ("code_verifier", sign_in.verifier()),
                ("scope", scope.as_str()),
            ])
            .send()
            .await?;

        let status = resp.status();
        let body = resp.text().await?;
        let parsed: TokenResponse =
            serde_json::from_str(&body).unwrap_or_else(|_| TokenResponse::empty());

        if !status.is_success() {
            return Err(Error::Auth(describe_failure(
                &parsed,
                &body,
                status,
                "the authorization code was refused",
            )));
        }

        self.finish_sign_in(parsed)
    }

    /// Turns a token response into a token and files the refresh token.
    fn finish_sign_in(&self, parsed: TokenResponse) -> Result<AccessToken> {
        let access_token = parsed
            .access_token
            .ok_or_else(|| Error::Auth("token response carried no access token".into()))?;

        if let Some(refresh) = parsed.refresh_token {
            self.refresh_tokens
                .set_refresh_token(Some(Redacted::new(refresh)))?;
        }

        let lifetime = parsed.expires_in.map_or(DEFAULT_TOKEN_LIFETIME, Duration::from_secs);
        let expires_at = Timestamp::now() + SignedDuration::from_secs(lifetime.as_secs().cast_signed());

        Ok(AccessToken::new(
            Redacted::new(access_token),
            self.audience.clone(),
            expires_at,
        ))
    }

    /// Renews the token with the refresh token the directory gave out.
    async fn refresh(&self, request: &TokenRequest) -> Result<AccessToken> {
        let Some(refresh) = self.refresh_tokens.refresh_token() else {
            return Err(Error::Auth("not signed in — run login".into()));
        };

        let url = format!("{}/oauth2/v2.0/token", self.authority);
        let scope = qualified_scope(request.scopes(), request.audience().as_str());
        let resp = self
            .http
            .post(&url)
            .form(&[
                ("client_id", self.client.as_str()),
                ("grant_type", REFRESH_GRANT),
                ("refresh_token", refresh.expose().as_str()),
                ("scope", scope.as_str()),
            ])
            .send()
            .await?;

        let status = resp.status();
        let body = resp.text().await?;
        let parsed: TokenResponse =
            serde_json::from_str(&body).unwrap_or_else(|_| TokenResponse::empty());

        if !status.is_success() {
            if parsed.error.as_deref() == Some("invalid_grant") {
                self.refresh_tokens.set_refresh_token(None)?;
                return Err(Error::Auth(
                    "the session expired — run login again".into(),
                ));
            }
            return Err(Error::Auth(describe_failure(
                &parsed,
                &body,
                status,
                "refresh failed",
            )));
        }

        self.finish_sign_in(parsed)
    }
}

/// The source's credential as the token client sees it.
impl CredentialSource for DelegatedSource {
    fn kind(&self) -> CredentialKind {
        CredentialKind::Delegated
    }

    fn account(&self) -> &AccountType {
        &AccountType::Delegated
    }

    fn authority(&self) -> Option<&str> {
        Some(&self.authority)
    }

    fn client_id(&self) -> Option<&str> {
        Some(self.client.as_str())
    }

    fn describe(&self) -> String {
        format!("delegated sign-in for client {}", self.client)
    }

    fn token(&self, request: TokenRequest) -> CredentialFuture<'_> {
        Box::pin(async move { self.refresh(&request).await })
    }
}

/// The scopes as the version 2 endpoint wants them.
///
/// The endpoint resolves a short scope name only when the resource is
/// unambiguous, and for a registration of somebody's own it is not: a
/// scope that names Graph has to say so. The scopes that name no resource
/// are left as they are.
fn qualified_scope(scopes: &ScopeSet, resource: &str) -> String {
    scopes
        .iter()
        .map(|scope| {
            if scope.contains("://") || OPENID_SCOPES.contains(&scope) {
                scope.to_owned()
            } else {
                format!("{resource}/{scope}")
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Builds the message for a failed token request.
fn describe_failure(
    parsed: &TokenResponse,
    body: &str,
    status: reqwest::StatusCode,
    prefix: &str,
) -> String {
    let detail = parsed
        .error_description
        .clone()
        .unwrap_or_else(|| body.chars().take(300).collect());
    let correlation = parsed
        .correlation_id
        .as_ref()
        .map_or_else(String::new, |id| format!(" (correlation id {id})"));
    format!("{prefix} (HTTP {status}): {detail}{correlation}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::types::Audience;
    use std::result::Result as StdResult;

    type TestResult = StdResult<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_graph_scope_is_qualified() -> TestResult {
        let scopes = ScopeSet::parse(["User.Read", "Chat.Read"])?;

        assert_eq!(
            qualified_scope(&scopes, "https://graph.microsoft.com"),
            "https://graph.microsoft.com/Chat.Read https://graph.microsoft.com/User.Read"
        );
        Ok(())
    }

    #[test]
    fn the_openid_scopes_are_left_alone() -> TestResult {
        let scopes = ScopeSet::parse(["offline_access", "openid", "profile"])?;

        assert_eq!(
            qualified_scope(&scopes, "https://graph.microsoft.com"),
            "offline_access openid profile"
        );
        Ok(())
    }

    #[test]
    fn a_scope_that_already_names_a_resource_is_left_alone() -> TestResult {
        let scopes = ScopeSet::parse(["https://graph.microsoft.com/.default"])?;

        assert_eq!(
            qualified_scope(&scopes, "https://graph.microsoft.com"),
            "https://graph.microsoft.com/.default"
        );
        Ok(())
    }

    #[test]
    fn an_empty_response_carries_nothing() {
        let response = TokenResponse::empty();

        assert!(response.access_token.is_none());
        assert!(response.error.is_none());
    }

    #[test]
    fn the_source_describes_itself_without_a_secret() -> TestResult {
        let store = crate::auth::session::SessionStore::open(
            std::env::temp_dir().join("boomslang-describe-test.json"),
        )?;
        let source = DelegatedSource::new(
            "https://login.microsoftonline.com/tenant",
            ClientId::parse("client")?,
            ScopeSet::parse(["User.Read"])?,
            Audience::parse("https://graph.microsoft.com")?,
            store,
        )?;

        let described = source.describe();
        assert!(described.contains("delegated sign-in"));
        assert_eq!(source.kind(), CredentialKind::Delegated);
        Ok(())
    }
}
