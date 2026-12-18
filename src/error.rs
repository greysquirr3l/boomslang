use std::time::Duration;

use thiserror::Error;

/// Every failure the client can produce, in one place.
#[derive(Debug, Error)]
pub enum Error {
    #[error("network error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("malformed json: {0}")]
    Json(#[from] serde_json::Error),

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("configuration error: {0}")]
    Config(String),

    #[error("authentication error: {0}")]
    Auth(String),

    /// A Graph / Teams API error, with the service's own error code.
    #[error("api error [{code}] (HTTP {status}): {message}")]
    Api {
        code: String,
        message: String,
        status: u16,
    },

    /// The service asked us to slow down.
    ///
    /// This is not a failure but an instruction. The `after` is how
    /// long to wait before talking to the service again, and asking
    /// before then would only spend the quota that is left.
    #[error("rate limited: {message}")]
    Throttled {
        /// How long to wait.
        after: Duration,
        /// What the service said.
        message: String,
    },

    #[error("not found: {0}")]
    NotFound(String),
}

impl Error {
    /// True when the caller should sign in again rather than retry.
    pub const fn needs_reauth(&self) -> bool {
        match self {
            Self::Api {
                code: _,
                message: _,
                status,
            } => *status == 401 || *status == 403,
            Self::Auth(_) => true,
            Self::Throttled {
                after: _,
                message: _,
            }
            | Self::Http(_)
            | Self::Json(_)
            | Self::Io(_)
            | Self::Config(_)
            | Self::NotFound(_) => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rate_limit_is_not_a_licence_to_sign_in_again() {
        let err = Error::Throttled {
            after: Duration::from_secs(30),
            message: "too many requests".into(),
        };
        assert!(!err.needs_reauth());
    }

    #[test]
    fn a_refusal_still_is() {
        let err = Error::Api {
            code: "Forbidden".into(),
            message: "Missing scope permissions on the request.".into(),
            status: 403,
        };
        assert!(err.needs_reauth());
    }
}
