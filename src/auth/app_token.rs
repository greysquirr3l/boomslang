//! App-only tokens, for the APIs that user tokens cannot reach.
//!
//! Creating a call through cloud communications is application-only: the
//! delegated `POST /communications/calls` is documented as "Not supported"
//! for delegated permission types. So the call APIs need a token minted
//! with the client-credentials grant, for the application's own
//! permissions.
//!
//! A client-credentials grant needs a secret. A registration without one
//! cannot use it, and this source says so rather than failing with a bare
//! 401.

use jiff::{SignedDuration, Timestamp};
use serde::Deserialize;

use crate::auth::source::{
    AccessToken, AccountType, CredentialFuture, CredentialKind, CredentialSource, TokenRequest,
};
use crate::auth::types::{Audience, Redacted, ScopeSet};
use crate::error::{Error, Result};

/// The client credentials grant, by name.
const CLIENT_CREDENTIALS_GRANT: &str = "client_credentials";

#[derive(Debug, Deserialize)]
struct TokenResponse {
    #[serde(default)]
    access_token: Option<String>,
    #[serde(default)]
    expires_in: Option<i64>,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    error_description: Option<String>,
}

/// A credential source for the application itself.
pub struct AppTokenSource {
    http: reqwest::Client,
    authority: String,
    client_id: String,
    client_secret: Option<Redacted<String>>,
    scopes: ScopeSet,
    audience: Audience,
    account: AccountType,
}

impl AppTokenSource {
    /// Builds a source for the application's own permissions.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Http`] when the HTTP client cannot be built.
    pub fn new(
        authority: impl Into<String>,
        client_id: impl Into<String>,
        client_secret: Option<Redacted<String>>,
        scopes: ScopeSet,
        audience: Audience,
    ) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("boomslang/", env!("CARGO_PKG_VERSION")))
            .build()?;
        let authority: String = authority.into().trim_end_matches('/').to_string();
        let account = AccountType::MultiTenant {
            directory: authority.clone(),
        };
        Ok(Self {
            http,
            authority,
            client_id: client_id.into(),
            client_secret,
            scopes,
            audience,
            account,
        })
    }

    /// Whether this source can actually mint a token.
    ///
    /// The client-credentials grant needs a secret; a registration without
    /// one cannot use it.
    #[must_use]
    pub const fn is_usable(&self) -> bool {
        self.client_secret.is_some()
    }
}

impl CredentialSource for AppTokenSource {
    fn kind(&self) -> CredentialKind {
        CredentialKind::Secret
    }

    fn account(&self) -> &AccountType {
        &self.account
    }

    fn authority(&self) -> Option<&str> {
        Some(&self.authority)
    }

    fn client_id(&self) -> Option<&str> {
        Some(&self.client_id)
    }

    fn describe(&self) -> String {
        format!("client credentials for application {}", self.client_id)
    }

    fn token(&self, _request: TokenRequest) -> CredentialFuture<'_> {
        Box::pin(async move {
            let Some(secret) = &self.client_secret else {
                return Err(Error::Auth(
                    "the call APIs need an application permission, and the client-credentials \
                     grant needs a client secret. Add [auth].client_secret to the config file."
                        .into(),
                ));
            };

            let url = format!("{}/oauth2/v2.0/token", self.authority);
            let scope = self.scopes.joined();
            let mut form: Vec<(&str, &str)> = vec![
                ("client_id", self.client_id.as_str()),
                ("grant_type", CLIENT_CREDENTIALS_GRANT),
                ("scope", scope.as_str()),
                ("client_secret", secret.expose().as_str()),
            ];
            form.shrink_to_fit();

            let resp = self.http.post(url).form(&form).send().await?;
            let status = resp.status();
            let body = resp.text().await?;
            let parsed: TokenResponse = serde_json::from_str(&body)
                .map_err(|e| Error::Auth(format!("cannot parse app token response: {e}")))?;

            if !status.is_success() {
                let code = parsed.error.unwrap_or_else(|| "unknown".to_string());
                let detail = parsed
                    .error_description
                    .unwrap_or_else(|| body.chars().take(300).collect());
                return Err(Error::Auth(format!(
                    "app token request failed (HTTP {status}): {code}: {detail}. \
                     The app registration needs a client secret and application permissions."
                )));
            }

            let access_token = parsed
                .access_token
                .ok_or_else(|| Error::Auth("app token response carried no access token".into()))?;
            let expires_at =
                Timestamp::now() + SignedDuration::from_secs(parsed.expires_in.unwrap_or(3600));
            Ok(AccessToken::new(
                Redacted::new(access_token),
                self.audience.clone(),
                expires_at,
            ))
        })
    }
}
