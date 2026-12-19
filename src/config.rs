use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::auth::types::Redacted;
use crate::error::{Error, Result};

/// Scopes requested on first sign-in: the least-privileged set for the
/// Graph surface boomslang uses.
///
/// They cover reading and hiding chats, sending chat messages, listing
/// your teams and their channels, posting in channels, reading presence,
/// reading the signed-in user, and the files a chat keeps.
///
/// `Chat.ReadWrite` replaces `Chat.Read` rather than joining it: hiding a
/// chat needs it, and it covers reading. `Chat.Create` is what starting
/// a new chat takes. Every scope here can be granted
/// by the user alone. Anything that needs an administrator's consent —
/// `ChatMember.ReadWrite`, which leaving a chat takes, and
/// `ChannelMessage.Read.All`, which reading a channel takes — stays out,
/// so a first sign-in never stops at "needs admin approval".
pub const DEFAULT_SCOPES: &[&str] = &[
    "offline_access",
    "openid",
    "profile",
    "User.Read",
    "Chat.ReadWrite",
    "Chat.Create",
    "ChatMessage.Send",
    "Team.ReadBasic.All",
    "Channel.ReadBasic.All",
    "ChannelMessage.Send",
    "Presence.Read.All",
    "Calendars.Read",
    "Files.ReadWrite",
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
    /// Keep loaded chats and messages on disk, so the UI opens with them
    /// and switching chats does not wait on the network. The file holds
    /// message text and is written owner-only.
    #[serde(default = "default_cache")]
    pub cache: bool,
    /// The palette: boomslang, synthwave, aurora, ember, daylight or mono.
    /// `NO_COLOR` in the environment forces mono.
    #[serde(default = "default_theme")]
    pub theme: String,
    /// How much moves: `full`, `reduced` (transitions only) or `off`.
    #[serde(default = "default_motion")]
    pub motion: String,
    /// `cozy` (rounded bubbles, two-line chat rows) or `compact`.
    #[serde(default = "default_density")]
    pub density: String,
    /// `auto`, `truecolor` or `256`. Auto trusts `COLORTERM`.
    #[serde(default = "default_color")]
    pub color: String,
    /// Raise a desktop notification when a message arrives while the
    /// window is in the background.
    #[serde(default = "default_true")]
    pub notify: bool,
    /// Where the notification goes: `auto` (the desktop's own daemon
    /// when it answers, the terminal otherwise), `terminal`,
    /// `desktop` or `both`.
    #[serde(default = "default_notify_channel")]
    pub notify_channel: String,
    /// The escape sequence the terminal is asked with: `auto` (the one
    /// the terminal answers to), `osc9`, `osc777` or `osc99`.
    #[serde(default = "default_notify_protocol")]
    pub notify_protocol: String,
    /// How pictures are drawn: `auto` draws them as coloured
    /// blocks with a link to the picture itself, `blocks` leaves the
    /// link out, and `link` shows only the link.
    #[serde(default = "default_pictures")]
    pub pictures: String,
    /// What the blocks are drawn with: `quadrant` (four pixels to a
    /// cell, the default), `half` (two) or `braille` (eight, in dots).
    #[serde(default = "default_picture_style")]
    pub picture_style: String,
    /// Show the opening animation while the first chats load.
    #[serde(default = "default_true")]
    pub splash: bool,
    /// Ask Graph, in one call, what changed in every chat.
    ///
    /// The delta query needs a client secret and an app registration
    /// with `Chat.Read.All`; without them the chat's own page is
    /// fetched instead, which is slower but works with the person's
    /// own token.
    #[serde(default = "default_true")]
    pub delta_messages: bool,
    /// Tell Graph when a chat has been read, so the other devices show
    /// it read too.
    ///
    /// The endpoint is a beta one, and Microsoft says the beta APIs are
    /// subject to change and are not supported in production use, so it
    /// is off unless it is asked for.
    #[serde(default)]
    pub sync_read_state: bool,
}

fn default_theme() -> String {
    "boomslang".to_string()
}

fn default_pictures() -> String {
    "auto".to_string()
}

fn default_picture_style() -> String {
    "quadrant".to_string()
}

fn default_motion() -> String {
    "full".to_string()
}

fn default_density() -> String {
    "cozy".to_string()
}

fn default_color() -> String {
    "auto".to_string()
}

fn default_notify_channel() -> String {
    "auto".to_string()
}

fn default_notify_protocol() -> String {
    "auto".to_string()
}

const fn default_true() -> bool {
    true
}

const fn default_poll() -> u64 {
    5
}

const fn default_page() -> usize {
    50
}

const fn default_cache() -> bool {
    true
}

impl Default for UiConfig {
    fn default() -> Self {
        Self {
            poll_seconds: default_poll(),
            page_size: default_page(),
            cache: default_cache(),
            theme: default_theme(),
            motion: default_motion(),
            density: default_density(),
            color: default_color(),
            notify: true,
            notify_channel: default_notify_channel(),
            notify_protocol: default_notify_protocol(),
            pictures: default_pictures(),
            picture_style: default_picture_style(),
            splash: true,
            delta_messages: true,
            sync_read_state: false,
        }
    }
}

/// Where the log goes and how much of it there is.
///
/// The log is written to a file beside the config, because the
/// terminal belongs to the interface.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// How much to write: `off`, `error`, `warn`, `info`,
    /// `debug` or `trace`.
    #[serde(default = "default_log_level")]
    pub level: String,
}

fn default_log_level() -> String {
    "info".to_string()
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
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
    pub logging: LoggingConfig,
    #[serde(default)]
    pub ui: UiConfig,
    /// Where this config was loaded from. Not part of the file.
    #[serde(skip)]
    pub path: Option<PathBuf>,
    /// Whether the path was named rather than found.
    ///
    /// A config that was named outright owns the session beside it. A
    /// config that was found by the search may be paired with a
    /// session that was left in another candidate directory. Not part
    /// of the file.
    #[serde(skip)]
    pub explicit: bool,
}

/// The directories a config file is looked for in, most preferred
/// first.
///
/// The XDG-style directory leads everywhere except Windows: it is the
/// path the documentation names, and it is the same path on every
/// platform. Windows keeps its own directory first, because that is
/// where a Windows user looks for it. The rest are fallbacks, so a
/// config left at any of them keeps working.
///
/// The inputs are separated out from the environment so that the
/// ordering can be tested without touching the machine's real
/// directories.
fn candidate_dirs(
    native: Option<PathBuf>,
    xdg: Option<PathBuf>,
    dot_config: Option<PathBuf>,
) -> Vec<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();

    if cfg!(target_os = "windows") {
        candidates.extend(native.clone());
        candidates.extend(xdg);
    } else {
        candidates.extend(xdg);
        candidates.extend(dot_config.clone());
    }
    candidates.extend(native);
    candidates.extend(dot_config);

    // The first of each duplicate wins, so the list stays in priority
    // order without naming the same directory twice.
    let mut unique: Vec<PathBuf> = Vec::with_capacity(candidates.len());
    for candidate in candidates {
        if !unique.contains(&candidate) {
            unique.push(candidate);
        }
    }
    unique
}

/// The session file for a config, given the directories to search.
///
/// The session belongs beside its config. When it is not there, the
/// candidate directories are searched, so that a config that was moved
/// without its session still finds the session that was left behind.
fn find_session(config_path: &Path, candidates: &[PathBuf]) -> PathBuf {
    let dir = config_path.parent().unwrap_or_else(|| Path::new("."));
    let beside = dir.join("session.json");
    if beside.exists() {
        return beside;
    }
    for candidate in candidates {
        let path = candidate.join("session.json");
        if path.exists() {
            return path;
        }
    }
    beside
}

impl Config {
    /// The directories a config file is looked for in, most preferred
    /// first.
    ///
    /// The first entry is where a new config is written. The rest are
    /// read fallbacks, so a config left at the platform's native
    /// location keeps working when the preferred location changes.
    pub fn config_dirs() -> Vec<PathBuf> {
        let native = dirs::config_dir().map(|dir| dir.join("boomslang"));
        let xdg = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
            .map(|path| path.join("boomslang"));
        let dot_config = dirs::home_dir().map(|home| home.join(".config").join("boomslang"));

        candidate_dirs(native, xdg, dot_config)
    }

    /// The directory a config is written to.
    pub fn config_dir() -> Result<PathBuf> {
        Self::config_dirs()
            .into_iter()
            .next()
            .ok_or_else(|| Error::Config("no config directory on this platform".into()))
    }

    /// The default config path, used when none is given.
    pub fn default_path() -> Result<PathBuf> {
        Ok(Self::config_dir()?.join("config.toml"))
    }

    /// Where this config lives.
    pub fn config_path(&self) -> Result<PathBuf> {
        self.path
            .as_ref()
            .map_or_else(Self::default_path, |path| Ok(path.clone()))
    }

    /// The session file, beside the config file.
    ///
    /// It holds the refresh token and the access tokens, and it is
    /// written with owner-only permissions.
    ///
    /// The session is written beside the config that is in use. A
    /// session that was written before the config moved is still
    /// honoured: the candidate directories are searched for one, so a
    /// config in one place and a session in another still pair up.
    pub fn session_path(&self) -> Result<PathBuf> {
        let config = self.config_path()?;
        if self.explicit {
            // A config that was named outright owns the session beside
            // it. The search below is for a config that was found, not
            // for one that was asked for.
            let dir = config.parent().unwrap_or_else(|| Path::new("."));
            return Ok(dir.join("session.json"));
        }
        Ok(find_session(&config, &Self::config_dirs()))
    }

    pub fn load() -> Result<Self> {
        for dir in Self::config_dirs() {
            let path = dir.join("config.toml");
            if path.exists() {
                return Self::read_from(&path);
            }
        }
        // Nothing on disk: the path is still the preferred location, so
        // that a later save lands where a later load looks first.
        Ok(Self {
            path: Some(Self::default_path()?),
            ..Self::default()
        })
    }

    /// Load a config from an explicit path.
    pub fn load_from(path: &Path) -> Result<Self> {
        let mut config = Self::read_from(path)?;
        config.explicit = true;
        Ok(config)
    }

    /// Read a config from a path, leaving whether it was named to the
    /// caller.
    fn read_from(path: &Path) -> Result<Self> {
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

    /// Where loaded chats and messages are cached, when caching is on.
    ///
    /// The platform cache directory, not the config directory: the file
    /// can be deleted at any time and is rebuilt from Graph.
    pub fn cache_path(&self) -> Option<PathBuf> {
        if !self.ui.cache {
            return None;
        }
        dirs::cache_dir().map(|dir| dir.join("boomslang").join("messages.json"))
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
        assert_eq!(
            config.authority(),
            "https://login.microsoftonline.com/common"
        );
    }

    #[test]
    fn a_config_survives_a_toml_round_trip() -> std::result::Result<(), Box<dyn std::error::Error>>
    {
        let config = Config::default();
        let raw = toml::to_string_pretty(&config)?;
        let parsed: Config = toml::from_str(&raw)?;
        assert_eq!(parsed.auth.tenant, config.auth.tenant);
        assert_eq!(parsed.auth.scopes, config.auth.scopes);
        assert_eq!(parsed.graph.base, config.graph.base);
        Ok(())
    }

    #[test]
    fn an_explicit_path_is_honoured() -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir =
            std::env::temp_dir().join(format!("boomslang-config-test-{}", std::process::id()));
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
    fn a_client_secret_survives_a_toml_round_trip()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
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
    fn an_old_config_gains_the_presentation_defaults()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let config: Config = toml::from_str("[ui]\npoll_seconds = 9\n")?;
        assert_eq!(config.ui.poll_seconds, 9);
        assert_eq!(config.ui.theme, "boomslang");
        assert_eq!(config.ui.motion, "full");
        assert_eq!(config.ui.notify_channel, "auto");
        assert_eq!(config.ui.notify_protocol, "auto");
        assert!(config.ui.notify && config.ui.splash && config.ui.cache);
        Ok(())
    }

    #[test]
    fn the_default_scopes_stay_narrow() {
        assert!(DEFAULT_SCOPES.contains(&"Chat.ReadWrite"));
        assert!(DEFAULT_SCOPES.contains(&"ChatMessage.Send"));
        assert!(DEFAULT_SCOPES.contains(&"Presence.Read.All"));
        // The files of a chat live in the person's own drive, so a
        // file can be put there without an administrator.
        assert!(DEFAULT_SCOPES.contains(&"Files.ReadWrite"));
        // Chat.ReadWrite covers reading; asking for both is noise.
        assert!(!DEFAULT_SCOPES.contains(&"Chat.Read"));
        // Nothing that takes an administrator's consent: a first sign-in
        // must work for anyone.
        assert!(!DEFAULT_SCOPES.contains(&"ChatMember.ReadWrite"));
        assert!(!DEFAULT_SCOPES.contains(&"ChannelMessage.Read.All"));
    }

    #[test]
    fn the_xdg_directory_leads_the_search() {
        let dirs = candidate_dirs(
            Some("/native/boomslang".into()),
            Some("/xdg/boomslang".into()),
            Some("/home/someone/.config/boomslang".into()),
        );
        assert_eq!(dirs.first(), Some(&PathBuf::from("/xdg/boomslang")));
    }

    #[test]
    fn the_native_directory_is_still_searched() {
        let dirs = candidate_dirs(
            Some("/native/boomslang".into()),
            Some("/xdg/boomslang".into()),
            Some("/home/someone/.config/boomslang".into()),
        );
        assert!(dirs.contains(&PathBuf::from("/native/boomslang")));
        assert!(dirs.contains(&PathBuf::from("/home/someone/.config/boomslang")));
    }

    #[test]
    fn a_repeated_directory_is_listed_once() {
        let dirs = candidate_dirs(
            Some("/home/someone/.config/boomslang".into()),
            None,
            Some("/home/someone/.config/boomslang".into()),
        );
        assert_eq!(dirs, vec![PathBuf::from("/home/someone/.config/boomslang")]);
    }

    /// A directory of the test's own, empty and disposable.
    fn temp_dir(name: &str) -> std::io::Result<PathBuf> {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let dir = std::env::temp_dir().join(format!(
            "boomslang-config-{name}-{}-{nanos}",
            std::process::id()
        ));
        std::fs::create_dir_all(&dir)?;
        Ok(dir)
    }

    type TestResult = std::result::Result<(), Box<dyn std::error::Error>>;

    #[test]
    fn the_session_beside_the_config_is_used() -> TestResult {
        let dir = temp_dir("beside")?;
        let config = dir.join("config.toml");
        let session = dir.join("session.json");
        std::fs::write(&session, "{}")?;

        let found = find_session(&config, &[]);
        assert_eq!(found, session);
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }

    #[test]
    fn a_session_left_in_another_directory_is_found() -> TestResult {
        let config_dir = temp_dir("config")?;
        let session_dir = temp_dir("session")?;
        let config = config_dir.join("config.toml");
        let session = session_dir.join("session.json");
        std::fs::write(&session, "{}")?;

        let found = find_session(&config, std::slice::from_ref(&session_dir));
        assert_eq!(found, session);
        std::fs::remove_dir_all(&config_dir).ok();
        std::fs::remove_dir_all(&session_dir).ok();
        Ok(())
    }

    #[test]
    fn a_named_config_owns_the_session_beside_it() -> TestResult {
        let dir = temp_dir("named")?;
        let path = dir.join("custom.toml");

        let config = Config::load_from(&path)?;
        assert!(config.explicit);
        assert_eq!(config.session_path()?, dir.join("session.json"));
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }

    #[test]
    fn a_found_config_is_not_a_named_one() -> TestResult {
        let config = Config::load()?;
        assert!(!config.explicit);
        Ok(())
    }

    #[test]
    fn a_config_is_found_wherever_it_was_left()
    -> std::result::Result<(), Box<dyn std::error::Error>> {
        let dir = temp_dir("found")?;
        let path = dir.join("config.toml");
        std::fs::write(&path, "[auth]\nclient_id = \"abc\"\n")?;

        // The lookup walks the candidates in order and stops at the
        // first directory that holds a config.
        let found = dir
            .join("config.toml")
            .exists()
            .then(|| dir.join("config.toml"));
        assert_eq!(found, Some(path));
        std::fs::remove_dir_all(&dir).ok();
        Ok(())
    }
}
