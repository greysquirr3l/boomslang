//! Authentication: what a token is for, what mints it, and where it
//! is kept.
//!
//! The layer has five pieces, and each one owns exactly one problem:
//!
//! * [`types`] — what a token is *for*: an audience, a tenant, a client
//!   and a set of scopes, plus the [`Redacted`] wrapper that keeps the
//!   value out of every log line.
//! * [`source`] — what *mints* a token: the [`CredentialSource`] port.
//! * [`token`] — the [`TokenStore`] port, the in-memory [`TokenCache`]
//!   and the audience-bound [`TokenClient`] that ties them together.
//! * [`session`] — the [`SessionStore`], the file on disk that survives
//!   between runs.
//! * [`delegated`] and [`authorization_code`] — the two ways a person
//!   signs in, and the [`RefreshTokenStore`] port that says where the
//!   result is kept.
//!
//! On top of those sit the two sources boomslang actually uses: the
//! delegated source in [`delegated`] for a signed-in person, and the
//! client-credentials grant in [`app_token`] for the application itself.
//!
//! The shape is borrowed from `muss-core`, but nothing here depends on
//! it: this is a standalone re-implementation of the same design.

pub mod app_token;
pub mod authorization_code;
pub mod delegated;
pub mod session;
pub mod source;
pub mod token;
pub mod types;

pub use app_token::AppTokenSource;
pub use authorization_code::{BrowserSignIn, Pkce};
pub use delegated::{DelegatedSource, DeviceCodeInfo, RefreshTokenStore};
pub use session::SessionStore;
pub use source::{
    AccessToken, AccountType, CredentialFuture, CredentialKind, CredentialSource, TokenRequest,
};
pub use token::{TokenCache, TokenClient, TokenStore, TokenStoreDescription};
pub use types::{Audience, ClientId, Redacted, ScopeSet, TenantId, TokenIdentity};

use jiff::Timestamp;

/// Locks a mutex, taking the poison rather than panicking.
///
/// A poisoned lock means another thread panicked while it held the lock.
/// The data behind these locks is a cache of tokens and a set of
/// identities: losing an invariant there is not worth taking the whole
/// process down for.
pub(crate) fn lock_unpoisoned<T>(mutex: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Something that hands out a bearer token.
///
/// The Graph client holds one of these rather than a token string, so the
/// token it puts on the wire is always one this layer minted for the
/// right audience, and is renewed before it expires.
pub trait BearerSource: Send + Sync {
    /// Returns a token that is usable now.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Auth`](crate::error::Error::Auth) when no token
    /// can be produced.
    fn bearer(&self) -> CredentialFuture<'_>;
}

impl BearerSource for TokenClient {
    fn bearer(&self) -> CredentialFuture<'_> {
        Box::pin(async move { self.token(Timestamp::now()).await })
    }
}
