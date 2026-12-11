use std::sync::Arc;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::auth::BearerSource;
use crate::error::{Error, Result};

/// A thin Microsoft Graph REST client.
///
/// The bearer token is not held here. The client asks a
/// [`BearerSource`] for one on every request, so the token it sends is
/// always the one this audience minted, and is renewed before it expires
/// without the caller having to think about it.
#[derive(Clone)]
pub struct GraphClient {
    http: reqwest::Client,
    base: String,
    bearer: Arc<dyn BearerSource>,
}

#[derive(Debug, Deserialize)]
struct GraphErrorEnvelope {
    error: GraphErrorBody,
}

#[derive(Debug, Deserialize)]
struct GraphErrorBody {
    #[serde(default)]
    code: String,
    #[serde(default)]
    message: String,
}

impl GraphClient {
    /// Builds a client that asks `bearer` for a token on every request.
    ///
    /// # Errors
    ///
    /// Returns [`Error::Http`] when the HTTP client cannot be built.
    pub fn new(base: impl Into<String>, bearer: Arc<dyn BearerSource>) -> Result<Self> {
        let http = reqwest::Client::builder()
            .user_agent(concat!("boomslang/", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            http,
            base: base.into().trim_end_matches('/').to_string(),
            bearer,
        })
    }

    fn url(&self, path: &str) -> String {
        if path.starts_with("http://") || path.starts_with("https://") {
            path.to_string()
        } else if path.starts_with('/') {
            format!("{}{}", self.base, path)
        } else {
            format!("{}/{}", self.base, path)
        }
    }

    /// The `Authorization` header value for this request.
    async fn authorization(&self) -> Result<String> {
        let token = (self.bearer.bearer()).await?;
        Ok(token.authorization_header())
    }

    /// Turn a non-2xx response into the service's own error code.
    async fn check(resp: reqwest::Response) -> Result<reqwest::Response> {
        let status = resp.status();
        if status.is_success() {
            return Ok(resp);
        }
        let body = resp.text().await.unwrap_or_default();
        let (code, message) = match serde_json::from_str::<GraphErrorEnvelope>(&body) {
            Ok(env) => (env.error.code, env.error.message),
            Err(_) => (
                status.canonical_reason().unwrap_or("HTTP error").to_string(),
                body.chars().take(400).collect(),
            ),
        };
        Err(Error::Api {
            code: if code.is_empty() { "unknown".into() } else { code },
            message,
            status: status.as_u16(),
        })
    }

    pub async fn get<T: DeserializeOwned + Send>(&self, path: &str) -> Result<T> {
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .get(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .header("Accept", "application/json")
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let value = resp.json::<T>().await?;
        Ok(value)
    }

    /// The bytes at `url`, for a picture rather than a document.
    ///
    /// The url may be absolute, which is how the hosted content of a
    /// message is reached.
    pub async fn get_bytes(&self, url: &str) -> Result<Vec<u8>> {
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .get(self.url(url))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        Ok(resp.bytes().await?.into())
    }

    pub async fn post<B: Serialize + ?Sized + Send + Sync, T: DeserializeOwned + Send>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<T> {
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .post(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .header("Accept", "application/json")
            .json(body)
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let value = resp.json::<T>().await?;
        Ok(value)
    }

    /// POST a body to an endpoint that answers with no content, such as
    /// `204 No Content`.
    pub async fn post_no_content<B: Serialize + ?Sized + Send + Sync>(
        &self,
        path: &str,
        body: &B,
    ) -> Result<()> {
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .post(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .json(body)
            .send()
            .await?;
        let _ = Self::check(resp).await?;
        Ok(())
    }

    pub async fn post_empty<T: DeserializeOwned + Send>(&self, path: &str) -> Result<T> {
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .post(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .header("Accept", "application/json")
            .send()
            .await?;
        let resp = Self::check(resp).await?;
        let value = resp.json::<T>().await?;
        Ok(value)
    }

    pub async fn delete(&self, path: &str) -> Result<()> {
        let authorization = self.authorization().await?;
        let resp = self
            .http
            .delete(self.url(path))
            .header(reqwest::header::AUTHORIZATION, authorization)
            .send()
            .await?;
        let _ = Self::check(resp).await?;
        Ok(())
    }
}

impl std::fmt::Debug for GraphClient {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GraphClient")
            .field("base", &self.base)
            .finish_non_exhaustive()
    }
}

/// A page of results plus the link to the next one.
#[derive(Debug, Deserialize)]
pub struct Page<T> {
    #[serde(rename = "value")]
    pub value: Vec<T>,
    #[serde(rename = "@odata.nextLink", default)]
    pub next_link: Option<String>,
}
