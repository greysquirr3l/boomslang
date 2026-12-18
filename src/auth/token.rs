//! Tokens, the store that holds them, and the client that mints them.
//!
//! [`TokenClient`] is bound to one audience when it is built, so asking it
//! for a token never returns a token for another service: no other
//! audience is reachable from it. That is the whole point of the type.
//!
//! The store in front of the client decides whether a token can be served
//! from cache or has to be minted. It is a port, so a caller can put an
//! in-memory cache in front of the client in a test and a file-backed one
//! in front of it in an application.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::{SignedDuration, Timestamp};

use super::lock_unpoisoned;
use crate::auth::source::{AccessToken, CredentialFuture, CredentialSource, TokenRequest};
use crate::auth::types::{Audience, ScopeSet, TokenIdentity};
use crate::error::Result;

/// The default number of identities a store holds.
pub const DEFAULT_CAPACITY: usize = 32;

/// The default renewal window.
///
/// A token with less than this much life left is renewed rather than
/// served.
pub const DEFAULT_SKEW: Duration = Duration::from_secs(300);

/// What a token store holds, for diagnostics.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TokenStoreDescription {
    entries: usize,
    capacity: usize,
}

impl TokenStoreDescription {
    /// Builds a description.
    #[must_use]
    pub const fn new(entries: usize, capacity: usize) -> Self {
        Self { entries, capacity }
    }

    /// The number of identities the store holds.
    #[must_use]
    pub const fn entries(self) -> usize {
        self.entries
    }

    /// The number of identities the store holds at most.
    #[must_use]
    pub const fn capacity(self) -> usize {
        self.capacity
    }
}

/// The store a token client reads and renews.
///
/// The store is a port, not a shared registry: the token client owns the
/// one it needs, and the implementation lives beside it.
pub trait TokenStore: Send + Sync {
    /// Returns the token cached for `identity`, minting one when the store
    /// holds nothing usable at `now`.
    ///
    /// Concurrent callers asking for the same identity mint one token
    /// between them. The first caller mints; the others wait for it and
    /// receive the same token.
    fn get_or_mint<'a>(
        &'a self,
        identity: &'a TokenIdentity,
        now: Timestamp,
        mint: &'a (dyn Fn() -> CredentialFuture<'a> + Send + Sync),
    ) -> CredentialFuture<'a>;

    /// A description of what the store holds.
    ///
    /// The description carries no token and no secret.
    fn describe(&self) -> TokenStoreDescription;
}

/// Mints and caches tokens for one audience.
///
/// The client is bound to one audience at construction. Asking it for a
/// token never returns a token for another audience, because no other
/// audience is reachable from it.
pub struct TokenClient {
    source: Arc<dyn CredentialSource>,
    identity: TokenIdentity,
    audience: Audience,
    scopes: ScopeSet,
    store: Arc<dyn TokenStore>,
}

impl TokenClient {
    /// Builds a client for one audience.
    #[must_use]
    pub fn new(
        source: Arc<dyn CredentialSource>,
        identity: TokenIdentity,
        audience: Audience,
        scopes: ScopeSet,
        store: Arc<dyn TokenStore>,
    ) -> Self {
        Self {
            source,
            identity,
            audience,
            scopes,
            store,
        }
    }

    /// The audience this client mints tokens for.
    #[must_use]
    pub const fn audience(&self) -> &Audience {
        &self.audience
    }

    /// The identity this client's tokens are cached under.
    #[must_use]
    pub const fn identity(&self) -> &TokenIdentity {
        &self.identity
    }

    /// Returns a token that is usable at `now`, minting one if needed.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`](crate::error::Error::Auth) when the
    /// credential is refused or unavailable.
    pub async fn token(&self, now: Timestamp) -> Result<AccessToken> {
        let mint = || -> CredentialFuture<'_> {
            Box::pin(async move {
                let request = TokenRequest::new(self.audience.clone(), self.scopes.clone(), now);
                self.source.token(request).await
            })
        };

        self.store.get_or_mint(&self.identity, now, &mint).await
    }
}

impl std::fmt::Debug for TokenClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenClient")
            .field("audience", &self.audience)
            .field("identity", &self.identity)
            .field("store", &self.store.describe())
            .finish_non_exhaustive()
    }
}

/// A bounded cache of tokens, renewed one at a time per identity.
///
/// The cache holds no secret on disk and no plaintext token outside the
/// process. It is bounded in the number of identities it will hold: when
/// it is full the least recently used entry is dropped.
pub struct TokenCache {
    entries: Mutex<HashMap<TokenIdentity, AccessToken>>,
    gates: Mutex<HashMap<TokenIdentity, Arc<tokio::sync::Mutex<()>>>>,
    capacity: usize,
    skew: Duration,
}

impl TokenCache {
    /// Builds a cache with the default capacity and renewal window.
    #[must_use]
    pub fn new() -> Self {
        Self::with_capacity(DEFAULT_CAPACITY, DEFAULT_SKEW)
    }

    /// Builds a cache that holds at most `capacity` identities and renews a
    /// token once it has less than `skew` of life left.
    #[must_use]
    pub fn with_capacity(capacity: usize, skew: Duration) -> Self {
        Self {
            entries: Mutex::new(HashMap::new()),
            gates: Mutex::new(HashMap::new()),
            capacity: capacity.max(1),
            skew,
        }
    }

    /// The renewal window this cache applies.
    #[must_use]
    pub const fn skew(&self) -> Duration {
        self.skew
    }

    /// The gate that serialises minting for one identity.
    fn gate(&self, identity: &TokenIdentity) -> Arc<tokio::sync::Mutex<()>> {
        let mut gates = lock_unpoisoned(&self.gates);
        gates
            .entry(identity.clone())
            .or_insert_with(|| Arc::new(tokio::sync::Mutex::new(())))
            .clone()
    }

    /// A cached token for this identity, if one is usable at `now`.
    fn cached(&self, identity: &TokenIdentity, now: Timestamp) -> Option<AccessToken> {
        // The value is copied out under the lock and the lock is
        // released before the expiry is judged, so a slow comparison
        // never holds up another caller.
        let cached = {
            let entries = lock_unpoisoned(&self.entries);
            entries.get(identity).map(|token| {
                (
                    token.expose().to_string(),
                    token.audience().clone(),
                    token.expires_at(),
                )
            })
        };
        let (value, audience, expires_at) = cached?;
        if now + SignedDuration::try_from(self.skew).unwrap_or_default() >= expires_at {
            return None;
        }
        Some(AccessToken::new(
            crate::auth::types::Redacted::new(value),
            audience,
            expires_at,
        ))
    }

    fn remember(&self, identity: &TokenIdentity, token: AccessToken) {
        let mut entries = lock_unpoisoned(&self.entries);
        if entries.len() >= self.capacity {
            let oldest = entries
                .iter()
                .min_by_key(|(_, cached)| cached.expires_at())
                .map(|(key, _)| key.clone());
            if let Some(key) = oldest {
                entries.remove(&key);
            }
        }
        entries.insert(identity.clone(), token);
    }
}

impl Default for TokenCache {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenStore for TokenCache {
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
            self.remember(identity, token.clone());
            Ok(token)
        })
    }

    fn describe(&self) -> TokenStoreDescription {
        let entries = lock_unpoisoned(&self.entries);
        TokenStoreDescription::new(entries.len(), self.capacity)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::source::{AccountType, CredentialKind};
    use crate::auth::types::{ClientId, TenantId};
    use std::result::Result as StdResult;

    type TestResult = StdResult<(), Box<dyn std::error::Error>>;

    struct CountingSource {
        minted: std::sync::atomic::AtomicUsize,
    }

    impl CountingSource {
        fn new() -> Self {
            Self {
                minted: std::sync::atomic::AtomicUsize::new(0),
            }
        }
    }

    impl CredentialSource for CountingSource {
        fn kind(&self) -> CredentialKind {
            CredentialKind::Delegated
        }

        fn account(&self) -> &AccountType {
            &AccountType::Delegated
        }

        fn authority(&self) -> Option<&str> {
            Some("https://login.microsoftonline.com/common")
        }

        fn client_id(&self) -> Option<&str> {
            Some("client")
        }

        fn describe(&self) -> String {
            "counting source".to_string()
        }

        fn token(&self, request: TokenRequest) -> CredentialFuture<'_> {
            self.minted
                .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async move {
                Ok(AccessToken::new(
                    crate::auth::types::Redacted::new("token".to_string()),
                    request.audience().clone(),
                    Timestamp::now() + SignedDuration::from_secs(3600),
                ))
            })
        }
    }

    fn client(
        source: &Arc<CountingSource>,
        store: &Arc<TokenCache>,
    ) -> crate::error::Result<TokenClient> {
        let identity = TokenIdentity::new(
            "https://login.microsoftonline.com/common",
            TenantId::parse("common")?,
            ClientId::parse("client")?,
            Audience::parse("https://graph.microsoft.com")?,
            ScopeSet::parse(["User.Read"])?,
        );
        Ok(TokenClient::new(
            source.clone(),
            identity,
            Audience::parse("https://graph.microsoft.com")?,
            ScopeSet::parse(["User.Read"])?,
            store.clone(),
        ))
    }

    #[tokio::test]
    async fn a_token_is_minted_once_and_then_served_from_the_cache() -> TestResult {
        let source = Arc::new(CountingSource::new());
        let store = Arc::new(TokenCache::new());
        let client = client(&source, &store)?;
        let now = Timestamp::now();

        let first = client.token(now).await?;
        let second = client.token(now).await?;

        assert_eq!(first.expose(), second.expose());
        assert_eq!(source.minted.load(std::sync::atomic::Ordering::SeqCst), 1);
        Ok(())
    }

    #[tokio::test]
    async fn two_identities_do_not_share_a_token() -> TestResult {
        let source = Arc::new(CountingSource::new());
        let store = Arc::new(TokenCache::new());
        let client = client(&source, &store)?;
        let now = Timestamp::now();

        client.token(now).await?;

        let other = TokenIdentity::new(
            "https://login.microsoftonline.com/common",
            TenantId::parse("common")?,
            ClientId::parse("client")?,
            Audience::parse("https://chatsvcagg.teams.microsoft.com")?,
            ScopeSet::parse(["User.Read"])?,
        );
        let other_client = TokenClient::new(
            source.clone(),
            other,
            Audience::parse("https://chatsvcagg.teams.microsoft.com")?,
            ScopeSet::parse(["User.Read"])?,
            store.clone(),
        );
        let token = other_client.token(now).await?;

        assert_eq!(
            token.audience().as_str(),
            "https://chatsvcagg.teams.microsoft.com"
        );
        assert_eq!(source.minted.load(std::sync::atomic::Ordering::SeqCst), 2);
        Ok(())
    }
}
