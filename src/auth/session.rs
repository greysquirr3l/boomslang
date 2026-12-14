//! The session that survives between runs.
//!
//! One signed-in person has one refresh token and, potentially, one
//! access token per identity. Both live here: the refresh token is what
//! the device-code source exchanges for a fresh token, and the access
//! tokens are the ones the store serves without going to the network.
//!
//! The file is written with owner-only permissions, because it holds a
//! refresh token. It is not a cache in the usual sense: dropping it costs
//! a browser round-trip, not a sign-in.
//!
//! Tokens are filed under the fingerprint of the identity that minted
//! them, so the delegated token for Graph and the app-only token for
//! Graph — same audience, different scopes — live side by side without
//! one shadowing the other.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};
use serde::{Deserialize, Serialize};

use super::lock_unpoisoned;
use crate::auth::source::{AccessToken, CredentialFuture};
use crate::auth::token::{TokenStore, TokenStoreDescription, DEFAULT_SKEW};
use crate::auth::types::{Redacted, TokenIdentity};
use crate::config::restrict_permissions;
use crate::error::{Error, Result};

/// The version of the on-disk format this build writes.
const SESSION_VERSION: u32 = 1;

/// What is written to disk.
#[derive(Debug, Serialize, Deserialize)]
struct SessionFile {
    version: u32,
    #[serde(default)]
    refresh_token: Option<Redacted<String>>,
    #[serde(default)]
    id_token: Option<Redacted<String>>,
    #[serde(default)]
    tokens: HashMap<String, StoredToken>,
}

/// One access token, and the identity it was minted for.
#[derive(Debug, Serialize, Deserialize)]
struct StoredToken {
    identity: TokenIdentity,
    access_token: Redacted<String>,
    expires_at: Timestamp,
    #[serde(default)]
    granted_scope: Option<String>,
}

/// The store a token client reads and renews, backed by a file.
pub struct SessionStore {
    path: PathBuf,
    state: Mutex<SessionFile>,
    gates: Mutex<HashMap<TokenIdentity, Arc<tokio::sync::Mutex<()>>>>,
    skew: Duration,
}

impl SessionStore {
    /// Opens the store at `path`, reading whatever is already there.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the file cannot be read, and
    /// [`Error::Json`] when it cannot be parsed.
    pub fn open(path: PathBuf) -> Result<Arc<Self>> {
        let state = match std::fs::read_to_string(&path) {
            Ok(raw) if raw.trim().is_empty() => SessionFile::empty(),
            Ok(raw) => serde_json::from_str(&raw)?,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => SessionFile::empty(),
            Err(err) => return Err(Error::Io(err)),
        };
        Ok(Arc::new(Self {
            path,
            state: Mutex::new(state),
            gates: Mutex::new(HashMap::new()),
            skew: DEFAULT_SKEW,
        }))
    }

    /// The file this store is written to.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The refresh token, if the person is still signed in.
    ///
    /// This is the inherent accessor; the trait method of the same name
    /// in [`RefreshTokenStore`](crate::auth::delegated::RefreshTokenStore)
    /// forwards to it.
    #[must_use]
    pub fn stored_refresh_token(&self) -> Option<Redacted<String>> {
        let state = lock_unpoisoned(&self.state);
        state.refresh_token.clone()
    }

    /// The id token from the last sign-in.
    #[must_use]
    pub fn id_token(&self) -> Option<Redacted<String>> {
        let state = lock_unpoisoned(&self.state);
        state.id_token.clone()
    }

    /// Replaces the refresh token and writes the file.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the file cannot be written.
    pub fn write_refresh_token(&self, token: Option<Redacted<String>>) -> Result<()> {
        {
            let mut state = lock_unpoisoned(&self.state);
            state.refresh_token = token;
        }
        self.persist()
    }

    /// Replaces the id token and writes the file.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the file cannot be written.
    pub fn set_id_token(&self, token: Option<Redacted<String>>) -> Result<()> {
        {
            let mut state = lock_unpoisoned(&self.state);
            state.id_token = token;
        }
        self.persist()
    }

    /// Whether a refresh token is on file.
    #[must_use]
    pub fn is_signed_in(&self) -> bool {
        self.stored_refresh_token().is_some()
    }

    /// Forgets everything and removes the file.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the file cannot be removed.
    pub fn clear(&self) -> Result<()> {
        {
            let mut state = lock_unpoisoned(&self.state);
            *state = SessionFile::empty();
        }
        if self.path.exists() {
            std::fs::remove_file(&self.path)?;
        }
        Ok(())
    }

    /// Remembers a token for this identity and writes the file.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Io`] when the file cannot be written.
    pub fn put(&self, identity: &TokenIdentity, token: &AccessToken) -> Result<()> {
        self.remember(identity, token)
    }

    /// Writes the current state to disk.
    fn persist(&self) -> Result<()> {
        let raw = {
            let state = lock_unpoisoned(&self.state);
            let raw = serde_json::to_string_pretty(&*state);
            drop(state);
            raw?
        };
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&self.path, raw)?;
        restrict_permissions(&self.path)?;
        Ok(())
    }

    /// The gate that serialises minting for one identity.
    fn gate(&self, identity: &TokenIdentity) -> Arc<tokio::sync::Mutex<()>> {
        let mut gates = lock_unpoisoned(&self.gates);
        gates
            .entry(identity.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// A stored token for this identity, if one is usable at `now`.
    fn cached(&self, identity: &TokenIdentity, now: Timestamp) -> Option<AccessToken> {
        // The value is copied out under the lock and the lock is
        // released before the expiry is judged, so a slow comparison
        // never holds up another caller.
        let cached = {
            let state = lock_unpoisoned(&self.state);
            state
                .tokens
                .get(&identity.fingerprint())
                .map(|stored| {
                    (
                        stored.identity == *identity,
                        stored.access_token.expose().clone(),
                        stored.expires_at,
                    )
                })
        };
        let (matches, value, expires_at) = cached?;
        if !matches {
            return None;
        }
        if now + SignedDuration::try_from(self.skew).unwrap_or_default() >= expires_at {
            return None;
        }
        Some(AccessToken::new(
            Redacted::new(value),
            identity.audience().clone(),
            expires_at,
        ))
    }

    /// Files a token under its identity and writes the file.
    fn remember(&self, identity: &TokenIdentity, token: &AccessToken) -> Result<()> {
        {
            let mut state = lock_unpoisoned(&self.state);
            state.tokens.insert(
                identity.fingerprint(),
                StoredToken {
                    identity: identity.clone(),
                    access_token: Redacted::new(token.expose().to_string()),
                    expires_at: token.expires_at(),
                    granted_scope: None,
                },
            );
        }
        self.persist()
    }
}

impl SessionFile {
    fn empty() -> Self {
        Self {
            version: SESSION_VERSION,
            refresh_token: None,
            id_token: None,
            tokens: HashMap::new(),
        }
    }
}

impl crate::auth::delegated::RefreshTokenStore for SessionStore {
    fn refresh_token(&self) -> Option<Redacted<String>> {
        self.stored_refresh_token()
    }

    fn set_refresh_token(&self, token: Option<Redacted<String>>) -> Result<()> {
        self.write_refresh_token(token)
    }
}

impl TokenStore for SessionStore {
    fn get_or_mint<'a>(
        &'a self,
        identity: &'a TokenIdentity,
        now: Timestamp,
        mint: &'a (dyn Fn() -> CredentialFuture<'a> + Send + Sync),
    ) -> CredentialFuture<'a> {
        Box::pin(async move {
            if let Some(token) = self.cached(identity, now) {
                return Ok(token);
            }

            let gate = self.gate(identity);
            let _held = gate.lock().await;

            // Another caller may have minted while this one waited.
            if let Some(token) = self.cached(identity, now) {
                return Ok(token);
            }

            let token = mint().await?;
            self.remember(identity, &token)?;
            Ok(token)
        })
    }

    fn describe(&self) -> TokenStoreDescription {
        let state = lock_unpoisoned(&self.state);
        TokenStoreDescription::new(state.tokens.len(), usize::MAX)
    }
}

impl std::fmt::Debug for SessionStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let state = lock_unpoisoned(&self.state);
        f.debug_struct("SessionStore")
            .field("path", &self.path)
            .field("refresh_token", &state.refresh_token.is_some())
            .field("tokens", &state.tokens.len())
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::types::{Audience, ClientId, ScopeSet, TenantId};
    use std::result::Result as StdResult;

    type TestResult = StdResult<(), Box<dyn std::error::Error>>;

    fn temp_path(name: &str) -> PathBuf {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        std::env::temp_dir().join(format!(
            "boomslang-session-{name}-{}-{nanos}",
            std::process::id()
        ))
    }

    fn identity(audience: &str, scope: &str) -> crate::error::Result<TokenIdentity> {
        Ok(TokenIdentity::new(
            "https://login.microsoftonline.com/common",
            TenantId::parse("common")?,
            ClientId::parse("client")?,
            Audience::parse(audience)?,
            ScopeSet::parse([scope])?,
        ))
    }

    #[test]
    fn a_missing_session_file_is_not_an_error() -> TestResult {
        let path = temp_path("absent");
        let store = SessionStore::open(path)?;
        assert!(!store.is_signed_in());
        Ok(())
    }

    #[test]
    fn a_refresh_token_survives_a_reopen() -> TestResult {
        let path = temp_path("refresh");
        {
            let store = SessionStore::open(path.clone())?;
            store.write_refresh_token(Some(Redacted::new("refresh".to_string())))?;
            assert!(store.is_signed_in());
        }
        let store = SessionStore::open(path.clone())?;
        let token = store.stored_refresh_token();
        assert_eq!(
            token.map(|value| value.expose().clone()),
            Some("refresh".to_string())
        );
        std::fs::remove_file(&path).ok();
        Ok(())
    }

    #[test]
    fn the_session_file_is_owner_only() -> TestResult {
        use std::os::unix::fs::PermissionsExt;

        let path = temp_path("perms");
        let store = SessionStore::open(path.clone())?;
        store.write_refresh_token(Some(Redacted::new("refresh".to_string())))?;
        let mode = std::fs::metadata(&path)?.permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        std::fs::remove_file(&path).ok();
        Ok(())
    }

    #[test]
    fn clearing_removes_the_file() -> TestResult {
        let path = temp_path("clear");
        let store = SessionStore::open(path.clone())?;
        store.write_refresh_token(Some(Redacted::new("refresh".to_string())))?;
        assert!(path.exists());
        store.clear()?;
        assert!(!path.exists());
        Ok(())
    }

    #[test]
    fn a_stored_token_comes_back_for_the_same_identity() -> TestResult {
        let path = temp_path("token");
        let store = SessionStore::open(path.clone())?;
        let id = identity("https://graph.microsoft.com", "User.Read")?;
        let token = AccessToken::new(
            Redacted::new("value".to_string()),
            id.audience().clone(),
            Timestamp::now() + SignedDuration::from_secs(3600),
        );
        store.put(&id, &token)?;

        let reloaded = SessionStore::open(path.clone())?;
        let found = reloaded.cached(&id, Timestamp::now());
        assert_eq!(found.map(|t| t.expose().to_string()), Some("value".to_string()));
        std::fs::remove_file(&path).ok();
        Ok(())
    }

    #[test]
    fn a_token_is_not_served_for_a_different_identity() -> TestResult {
        let path = temp_path("identity");
        let store = SessionStore::open(path.clone())?;
        let delegated = identity("https://graph.microsoft.com", "User.Read")?;
        let app = identity("https://graph.microsoft.com", "https://graph.microsoft.com/.default")?;
        let token = AccessToken::new(
            Redacted::new("delegated".to_string()),
            delegated.audience().clone(),
            Timestamp::now() + SignedDuration::from_secs(3600),
        );
        store.put(&delegated, &token)?;

        assert!(store.cached(&app, Timestamp::now()).is_none());
        std::fs::remove_file(&path).ok();
        Ok(())
    }
}
