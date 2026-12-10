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
            Self::Http(_)
            | Self::Json(_)
            | Self::Io(_)
            | Self::Config(_)
            | Self::NotFound(_) => false,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;
