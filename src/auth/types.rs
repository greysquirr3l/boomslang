//! Typed identifiers and the redaction wrapper the token layer is built on.
//!
//! A token is only good for the audience it was minted for. That fact is
//! easy to know and easy to forget, so this module makes it structural:
//! an [`Audience`] is a distinct type, a [`TokenIdentity`] names the
//! authority, tenant, client, audience and scopes a token belongs to, and
//! two tokens are only interchangeable when every one of those matches.
//!
//! The other half of the problem is disclosure. A bearer token in a
//! `Debug` output is a bearer token in a log file, so the value never
//! lives in a plain `String`: it lives in a [`Redacted`], which renders
//! itself as `[REDACTED]` and hands the value over only when a caller
//! asks for it by name.

use core::fmt;
use core::str::FromStr;

use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};

/// The longest audience this module accepts.
const MAX_AUDIENCE_LEN: usize = 512;

/// The longest client identifier this module accepts.
const MAX_CLIENT_ID_LEN: usize = 128;

/// The longest tenant identifier this module accepts.
const MAX_TENANT_LEN: usize = 128;

/// The longest scope this module accepts.
const MAX_SCOPE_LEN: usize = 256;

/// A value that must not be rendered by accident.
///
/// `Display` and `Debug` both print `[REDACTED]`. Reading the value is an
/// explicit act, named by [`Redacted::expose`], so a call site that
/// discloses a secret says so where a reader can see it.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Redacted<T> {
    value: T,
}

impl<T> Redacted<T> {
    /// Wraps a value.
    #[must_use]
    pub const fn new(value: T) -> Self {
        Self { value }
    }

    /// Returns the wrapped value.
    ///
    /// The name is the point: this is the act of disclosure.
    #[must_use]
    pub const fn expose(&self) -> &T {
        &self.value
    }
}

impl<T> fmt::Debug for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl<T> fmt::Display for Redacted<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

/// The service a token is good for.
///
/// An audience is a URL, a URN, or anything else the identity platform
/// accepts as a resource. It is validated on the way in so a typo cannot
/// become a token minted for nothing.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Audience(String);

impl Audience {
    /// Parses and validates an audience.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Config`] when the value is empty, longer than the
    /// accepted limit, or holds whitespace or a control character.
    pub fn parse(value: &str) -> Result<Self> {
        if value.is_empty() {
            return Err(Error::Config("the audience is empty".into()));
        }
        if value.len() > MAX_AUDIENCE_LEN {
            return Err(Error::Config(format!(
                "the audience is {} bytes, over the {MAX_AUDIENCE_LEN} byte limit",
                value.len()
            )));
        }
        if value.chars().any(char::is_whitespace) {
            return Err(Error::Config(
                "the audience contains whitespace".into(),
            ));
        }
        if value.chars().any(char::is_control) {
            return Err(Error::Config(
                "the audience contains a control character".into(),
            ));
        }
        Ok(Self(value.to_owned()))
    }

    /// Returns the audience as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Audience {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for Audience {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

/// The application a token is minted for.
///
/// This is the client id of the app registration. It is opaque: the value
/// is whatever the directory issued.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct ClientId(String);

impl ClientId {
    /// Parses and validates a client identifier.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Config`] when the value is empty, longer than the
    /// accepted limit, or holds whitespace or a control character.
    pub fn parse(value: &str) -> Result<Self> {
        if value.is_empty() {
            return Err(Error::Config("the client id is empty".into()));
        }
        if value.len() > MAX_CLIENT_ID_LEN {
            return Err(Error::Config(format!(
                "the client id is {} bytes, over the {MAX_CLIENT_ID_LEN} byte limit",
                value.len()
            )));
        }
        if value.chars().any(char::is_whitespace) {
            return Err(Error::Config("the client id contains whitespace".into()));
        }
        if value.chars().any(char::is_control) {
            return Err(Error::Config(
                "the client id contains a control character".into(),
            ));
        }
        Ok(Self(value.to_owned()))
    }

    /// Returns the identifier as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ClientId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for ClientId {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

/// The directory a token is minted in.
///
/// `common`, `organizations` and `consumers` are tenant names rather than
/// ids, so this is a name and not a GUID.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct TenantId(String);

impl TenantId {
    /// Parses and validates a tenant.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Config`] when the value is empty, longer than the
    /// accepted limit, or holds whitespace or a control character.
    pub fn parse(value: &str) -> Result<Self> {
        if value.is_empty() {
            return Err(Error::Config("the tenant is empty".into()));
        }
        if value.len() > MAX_TENANT_LEN {
            return Err(Error::Config(format!(
                "the tenant is {} bytes, over the {MAX_TENANT_LEN} byte limit",
                value.len()
            )));
        }
        if value.chars().any(char::is_whitespace) {
            return Err(Error::Config("the tenant contains whitespace".into()));
        }
        if value.chars().any(char::is_control) {
            return Err(Error::Config(
                "the tenant contains a control character".into(),
            ));
        }
        Ok(Self(value.to_owned()))
    }

    /// Returns the tenant as a string slice.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for TenantId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl FromStr for TenantId {
    type Err = Error;

    fn from_str(s: &str) -> Result<Self> {
        Self::parse(s)
    }
}

/// The scopes a token is asked for.
///
/// The set is sorted and de-duplicated on the way in, so two requests that
/// ask for the same scopes in a different order are the same request and
/// share a cached token.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ScopeSet(Vec<String>);

impl ScopeSet {
    /// Builds a scope set from anything iterable.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Config`] when a scope is empty, longer than the
    /// accepted limit, or holds whitespace or a control character.
    pub fn parse<I, S>(scopes: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: AsRef<str>,
    {
        let mut collected: Vec<String> = Vec::new();
        for scope in scopes {
            let value = scope.as_ref();
            if value.is_empty() {
                return Err(Error::Config("a scope is empty".into()));
            }
            if value.len() > MAX_SCOPE_LEN {
                return Err(Error::Config(format!(
                    "a scope is {} bytes, over the {MAX_SCOPE_LEN} byte limit",
                    value.len()
                )));
            }
            if value.chars().any(char::is_whitespace) {
                return Err(Error::Config("a scope contains whitespace".into()));
            }
            if value.chars().any(char::is_control) {
                return Err(Error::Config(
                    "a scope contains a control character".into(),
                ));
            }
            collected.push(value.to_owned());
        }
        collected.sort();
        collected.dedup();
        Ok(Self(collected))
    }

    /// The scopes, in sorted order.
    pub fn iter(&self) -> impl Iterator<Item = &str> {
        self.0.iter().map(String::as_str)
    }

    /// The scopes joined the way an OAuth request wants them.
    #[must_use]
    pub fn joined(&self) -> String {
        self.0.join(" ")
    }

    /// How many scopes there are.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are no scopes at all.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// The identity a token is stored under.
///
/// Two requests may share a token only when every part of the identity
/// matches. The audience and the scopes are the parts that keep a token
/// from being spent on the wrong service; the authority, tenant and client
/// are the parts that keep one application's token from being spent on
/// another's behalf.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TokenIdentity {
    authority: String,
    tenant: TenantId,
    client: ClientId,
    audience: Audience,
    scopes: ScopeSet,
}

impl TokenIdentity {
    /// Builds the identity of a token.
    #[must_use]
    pub fn new(
        authority: impl Into<String>,
        tenant: TenantId,
        client: ClientId,
        audience: Audience,
        scopes: ScopeSet,
    ) -> Self {
        Self {
            authority: authority.into(),
            tenant,
            client,
            audience,
            scopes,
        }
    }

    /// The audience the identity is bound to.
    #[must_use]
    pub const fn audience(&self) -> &Audience {
        &self.audience
    }

    /// The authority the identity is bound to.
    #[must_use]
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The tenant the identity is bound to.
    #[must_use]
    pub const fn tenant(&self) -> &TenantId {
        &self.tenant
    }

    /// The client the identity is bound to.
    #[must_use]
    pub const fn client(&self) -> &ClientId {
        &self.client
    }

    /// The scopes the identity is bound to.
    #[must_use]
    pub const fn scopes(&self) -> &ScopeSet {
        &self.scopes
    }

    /// A stable key that names this identity exactly.
    ///
    /// Two identities differ in their fingerprint when they differ in any
    /// part, so a store keyed by the fingerprint cannot hand one
    /// identity's token to another. The delegated token for Graph and the
    /// app-only token for Graph share an audience and still land in
    /// different places, because their scopes differ.
    #[must_use]
    pub fn fingerprint(&self) -> String {
        format!(
            "{}|{}|{}|{}|{}",
            self.authority,
            self.tenant,
            self.client,
            self.audience,
            self.scopes.joined()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::result::Result as StdResult;

    /// A test's own result type.
    ///
    /// The crate's `Result` alias shadows the standard one, so the
    /// standard spelling is used explicitly.
    type TestResult = StdResult<(), Box<dyn std::error::Error>>;

    #[test]
    fn a_redacted_value_never_renders_itself() {
        let value = Redacted::new("secret-token".to_string());
        assert_eq!(format!("{value:?}"), "[REDACTED]");
        assert_eq!(format!("{value}"), "[REDACTED]");
        assert_eq!(value.expose(), "secret-token");
    }

    #[test]
    fn an_audience_rejects_whitespace_and_control_characters() {
        assert!(Audience::parse("https://graph.microsoft.com").is_ok());
        assert!(Audience::parse("").is_err());
        assert!(Audience::parse("https://graph microsoft").is_err());
        assert!(Audience::parse("https://graph\nmicrosoft").is_err());
        assert!(Audience::parse(&"a".repeat(600)).is_err());
    }

    #[test]
    fn a_client_id_rejects_whitespace() {
        assert!(ClientId::parse("1fec8e78-bce4-4aaf-ab1b-5451cc387264").is_ok());
        assert!(ClientId::parse("1fec 8e78").is_err());
        assert!(ClientId::parse("").is_err());
    }

    #[test]
    fn a_scope_set_is_sorted_and_deduplicated() -> TestResult {
        let set = ScopeSet::parse(["User.Read", "Chat.Read", "User.Read"])?;
        assert_eq!(set.len(), 2);
        assert_eq!(set.joined(), "Chat.Read User.Read");
        Ok(())
    }

    #[test]
    fn a_scope_set_rejects_an_empty_scope() {
        assert!(ScopeSet::parse(["User.Read", ""]).is_err());
    }

    #[test]
    fn two_identities_differ_when_the_audience_differs() -> TestResult {
        let tenant = TenantId::parse("common")?;
        let client = ClientId::parse("client")?;
        let scopes = ScopeSet::parse(["User.Read"])?;
        let graph = TokenIdentity::new(
            "https://login.microsoftonline.com/common",
            tenant.clone(),
            client.clone(),
            Audience::parse("https://graph.microsoft.com")?,
            scopes.clone(),
        );
        let chatsvc = TokenIdentity::new(
            "https://login.microsoftonline.com/common",
            tenant,
            client,
            Audience::parse("https://chatsvcagg.teams.microsoft.com")?,
            scopes,
        );
        assert_ne!(graph, chatsvc);
        Ok(())
    }
}