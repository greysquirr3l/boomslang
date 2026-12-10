//! The credential port: what can mint a token, and for which audience.
//!
//! A [`CredentialSource`] is the one thing in this module that talks to an
//! identity provider. It knows how to get a token for an audience and the
//! scopes in a [`TokenRequest`]; it does not know about caching, renewal
//! or which audience a caller wanted. Those belong to
//! [`TokenClient`](crate::auth::token::TokenClient), which is bound to one
//! audience and cannot be asked for another.

use core::fmt;
use core::future::Future;
use core::pin::Pin;

use chrono::{DateTime, Utc};

use crate::auth::types::{Audience, Redacted, ScopeSet, TenantId};
use crate::error::Result;

/// A future that produces an access token.
pub type CredentialFuture<'a> =
    Pin<Box<dyn Future<Output = Result<AccessToken>> + Send + 'a>>;

/// The kind of credential a source presents.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CredentialKind {
    /// A shared secret.
    Secret,
    /// A certificate.
    Certificate,
    /// A managed identity the host owns.
    ManagedIdentity,
    /// A signed-in person.
    Delegated,
}

/// The account type a credential belongs to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AccountType {
    /// The application is registered in one tenant.
    SingleTenant {
        /// The tenant that owns the registration.
        tenant: TenantId,
    },
    /// The application is registered for many tenants.
    MultiTenant {
        /// The directory that hosts the registration.
        directory: String,
    },
    /// The application holds no secret and authenticates with a managed
    /// identity the host owns.
    ManagedIdentity,
    /// The credential belongs to a signed-in person.
    Delegated,
}

/// What a source is asked for.
#[derive(Clone, Debug)]
pub struct TokenRequest {
    audience: Audience,
    scopes: ScopeSet,
    now: DateTime<Utc>,
}

impl TokenRequest {
    /// Builds a request for one audience.
    #[must_use]
    pub const fn new(audience: Audience, scopes: ScopeSet, now: DateTime<Utc>) -> Self {
        Self {
            audience,
            scopes,
            now,
        }
    }

    /// The audience the token must be issued for.
    #[must_use]
    pub const fn audience(&self) -> &Audience {
        &self.audience
    }

    /// The scopes the token must carry.
    #[must_use]
    pub const fn scopes(&self) -> &ScopeSet {
        &self.scopes
    }

    /// The instant the token is wanted at.
    #[must_use]
    pub const fn now(&self) -> DateTime<Utc> {
        self.now
    }
}

/// An access token minted for one audience.
///
/// The value is held in a [`Redacted`], so neither `Display` nor `Debug`
/// can render it. Reading the value is an explicit act, named by the
/// method that performs it.
#[derive(Clone)]
pub struct AccessToken {
    value: Redacted<String>,
    audience: Audience,
    expires_at: DateTime<Utc>,
}

impl AccessToken {
    /// Builds a token.
    #[must_use]
    pub const fn new(
        value: Redacted<String>,
        audience: Audience,
        expires_at: DateTime<Utc>,
    ) -> Self {
        Self {
            value,
            audience,
            expires_at,
        }
    }

    /// The bearer value.
    ///
    /// The name is the point: a call site that reads the value says out
    /// loud that it is disclosing a value that was deliberately hidden.
    #[must_use]
    pub fn expose(&self) -> &str {
        self.value.expose()
    }

    /// The audience the token was issued for.
    #[must_use]
    pub const fn audience(&self) -> &Audience {
        &self.audience
    }

    /// The instant the token stops being valid.
    #[must_use]
    pub const fn expires_at(&self) -> DateTime<Utc> {
        self.expires_at
    }

    /// The `Authorization` header value for this token.
    #[must_use]
    pub fn authorization_header(&self) -> String {
        format!("Bearer {}", self.value.expose())
    }
}

impl fmt::Debug for AccessToken {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AccessToken")
            .field("audience", &self.audience)
            .field("expires_at", &self.expires_at)
            .field("value", &self.value)
            .finish()
    }
}

/// A source that can mint an access token for one audience.
///
/// Implement this to supply a credential the client cannot read: a secret
/// held in a vault, a certificate, a token broker, a signed-in person. The
/// implementation owns the transport and the protocol; the client owns the
/// caching, the audience separation and the redaction.
pub trait CredentialSource: Send + Sync {
    /// The kind of credential this source presents.
    fn kind(&self) -> CredentialKind;

    /// The account type this credential belongs to.
    fn account(&self) -> &AccountType;

    /// The authority the credential is presented to, when it has one.
    ///
    /// A managed identity has no authority: it is given the resource
    /// directly rather than talking to a directory.
    fn authority(&self) -> Option<&str>;

    /// The client identifier the credential presents, when it has one.
    fn client_id(&self) -> Option<&str>;

    /// A description of the credential that carries no secret.
    ///
    /// The text reaches diagnostics, so it must not contain a secret, a
    /// token or a password.
    fn describe(&self) -> String;

    /// Mints an access token for the audience and scopes in `request`.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`](crate::error::Error::Auth) when the
    /// credential is refused or unavailable.
    fn token(&self, request: TokenRequest) -> CredentialFuture<'_>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_access_token_never_renders_its_value() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let token = AccessToken::new(
            Redacted::new("secret-token".to_string()),
            Audience::parse("https://graph.microsoft.com")?,
            DateTime::<Utc>::UNIX_EPOCH,
        );
        let rendered = format!("{token:?}");
        assert!(!rendered.contains("secret-token"));
        assert!(rendered.contains("[REDACTED]"));
        assert_eq!(token.expose(), "secret-token");
        assert_eq!(token.authorization_header(), "Bearer secret-token");
        Ok(())
    }
}