use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::auth::types::Redacted;
use crate::error::{Error, Result};

/// Scopes requested on first sign-in. Least-privileged set for the
/// Graph surface boomslang uses: read chats, send chat messages, read
/// presence, read the signed-in user.
///
/// `Chat.ReadWrite` is deliberately absent: `Chat.Read` covers reading
/// messages and `ChatMessage.Send` covers sending, so consent stays narrow.
/// Add it yourself if you widen the client.
pub const DEFAULT_SCOPES: &[&str] = &[
    "offline_access",
    "openid",
    "profile",
    "User.Read",
    "Chat.Read",
    "ChatMessage.Send",
    "Presence.Read.All",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthConfig {
    /// Application (client) id of *your* Azure AD app registration.
    pub client_id: String,
    /// Tenant id, or one of `common`/`organizations`/`consumers`.
    #[serde(default = "default_tenant")]
    pub tenant: String,
    #[serde(default = "default_scopes")]
    pub scopes: Vec<String>,
    /// The client secret of the registration.
    ///
    /// Only the app-only call APIs need one; the device-code flow works
    /// without it, because a public client holds no secret. The value is
    /// wrapped so it never reaches a log line, but the config file itself
    /// is plain text — keep it out of version control.
    #[serde(default)]
    pub client_secret: Option<Redacted<String>>,
}

fn default_tenant() -> String {
    "common".to_string()
}

fn default_scopes() -> Vec<String> {
    DEFAULT_SCOPES.iter().map(ToString::to_string).collect()
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self {
            client_id: String::new(),
            tenant: default_tenant(),
            scopes: default_scopes(),
            client_secret: None,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GraphConfig {
    #[serde(default = "default_graph_base")]
    pub base: String,
}

fn default_graph_base() -> String {
    "https://graph.microsoft.com/v1.0".to_string()
}

impl Default for GraphConfig {
    fn default() -> Self {
        Self {
            base: default_graph_base(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiConfig {
    /// Seconds between message polls.
    #[serde(default = "default_poll")]
    pub poll_seconds: u64,
    /// How many messages to request per chat.
    #[serde(default = "default_page")]
    pub page_size: usize,
}

const fn default_poll() -> u64 {
    5
}

const fn default_page() -> usize {
    50
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            poll_seconds: default_poll(),
            page_size: default_page(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct Config {
    #[serde(default)]
    pub auth: AuthConfig,
    #[serde(default)]
    pub graph: GraphConfig,
    #[serde(default)]
    pub ui: UiConfig,
    /// Where this config was loaded from. Not part of the file.
    #[serde(skip)]
    pub path: Option<PathBuf>,
}

impl Config {
    pub fn config_dir() -> Result<PathBuf> {
        dirs::config_dir()
            .map(|d| d.join("boomslang"))
            .ok_or_else(|| Error::Config("no config directory on this platform".into()))
    }

    /// The default config path, used when none is given.
    pub fn default_path() -> Result<PathBuf> {
        Ok(Self::config_dir()?.join("config.toml"))
    }

    /// Where this config lives.
    pub fn config_path(&self) -> Result<PathBuf> {
        self.path.as_ref().map_or_else(Self::default_path, |path| {
            Ok(path.clone())
        })
    }

    /// The session file, beside the config file.
    ///
    /// It holds the refresh token and the access tokens, and it is
    /// written with owner-only permissions.
    pub fn session_path(&self) -> Result<PathBuf> {
        let config = self.config_path()?;
        let dir = config.parent().unwrap_or_else(|| Path::new("."));
        Ok(dir.join("session.json"))
    }

    pub fn load() -> Result<Self> {
        let path = Self::default_path()?;
        if !path.exists() {
            return Ok(Self {
                path: Some(path),
                ..Self::default()
            });
        }
        Self::load_from(&path)
    }

    /// Load a config from an explicit path.
    pub fn load_from(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self {
                path: Some(path.to_path_buf()),
                ..Self::default()
            });
        }
        let raw = std::fs::read_to_string(path)?;
        let mut config: Self =
            toml::from_str(&raw).map_err(|e| Error::Config(format!("{}: {e}", path.display())))?;
        config.path = Some(path.to_path_buf());
        Ok(config)
    }

    pub fn save(&self) -> Result<()> {
        let path = self.config_path()?;
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let raw = toml::to_string_pretty(self)
            .map_err(|e| Error::Config(format!("cannot serialise config: {e}")))?;
        std::fs::write(&path, raw)?;
        restrict_permissions(&path)?;
        Ok(())
    }

    /// The Azure AD authority this client talks to.
    pub fn authority(&self) -> String {
        format!(
            "https://login.microsoftonline.com/{}",
            self.auth.tenant.trim_matches('/')
        )
    }
}

/// Credentials live in a file only the owner can read.
pub fn restrict_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = std::fs::Permissions::from_mode(0o600);
        std::fs::set_permissions(path, perms)?;
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_authority_follows_the_tenant() {
        let config = Config::default();
        assert_eq!(config.authority(), "https://login.microsoftonline.com/common");
    }

    #[test]
    fn a_config_survives_a_toml_round_trip(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let config = Config::default();
        let raw = toml::to_string_pretty(&config)?;
        let parsed: Config = toml::from_str(&raw)?;
        assert_eq!(parsed.auth.tenant, config.auth.tenant);
        assert_eq!(parsed.auth.scopes, config.auth.scopes);
        assert_eq!(parsed.graph.base, config.graph.base);
        Ok(())
    }

    #[test]
    fn an_explicit_path_is_honoured(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = std::env::temp_dir().join(format!(
            "boomslang-config-test-{}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("custom.toml");

        let config = Config::load_from(&path)?;
        assert_eq!(config.config_path()?, path);
        assert_eq!(config.session_path()?, dir.join("session.json"));

        config.save()?;
        let reloaded = Config::load_from(&path)?;
        assert_eq!(reloaded.auth.tenant, config.auth.tenant);
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }

    #[test]
    fn a_client_secret_survives_a_toml_round_trip(
    ) -> std::result::Result<(), Box<dyn std::error::Error>> {
        let mut config = Config::default();
        config.auth.client_secret = Some(Redacted::new("s3cret".to_string()));
        let raw = toml::to_string_pretty(&config)?;
        let parsed: Config = toml::from_str(&raw)?;
        assert_eq!(
            parsed
                .auth
                .client_secret
                .map(|value| value.expose().clone()),
            Some("s3cret".to_string())
        );
        Ok(())
    }

    #[test]
    fn a_config_never_prints_its_client_secret() {
        let mut config = Config::default();
        config.auth.client_secret = Some(Redacted::new("s3cret".to_string()));
        let rendered = format!("{config:?}");
        assert!(!rendered.contains("s3cret"));
        assert!(rendered.contains("[REDACTED]"));
    }

    #[test]
    fn the_default_scopes_stay_narrow() {
        assert!(DEFAULT_SCOPES.contains(&"Chat.Read"));
        assert!(DEFAULT_SCOPES.contains(&"ChatMessage.Send"));
        assert!(DEFAULT_SCOPES.contains(&"Presence.Read.All"));
        // Chat.ReadWrite would widen consent beyond what the client uses.
        assert!(!DEFAULT_SCOPES.contains(&"Chat.ReadWrite"));
    }
}
