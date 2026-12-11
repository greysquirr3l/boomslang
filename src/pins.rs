//! Chats pinned to the top of the list.
//!
//! Pins are a preference, not a copy of Graph data, so they live in their
//! own small file beside the config rather than in the message cache,
//! which may be deleted at any time or turned off. Keeping them out of
//! `config.toml` also means pinning never rewrites a hand-written config.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::Result;

/// The pins file, beside the config in use.
pub fn path(config: &Config) -> Option<PathBuf> {
    let config = config.config_path().ok()?;
    Some(config.parent().unwrap_or_else(|| Path::new(".")).join("pins.json"))
}

/// The pinned chat ids. A missing or unreadable file means no pins.
pub fn load(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Write the pinned chat ids.
pub fn save(path: &Path, pins: &[String]) -> Result<()> {
    let json = serde_json::to_string_pretty(pins)?;
    crate::cache::save(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_survive_a_round_trip() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("boomslang-pins-{}", std::process::id()));
        let file = dir.join("pins.json");
        assert_eq!(load(&file), Vec::<String>::new());
        save(&file, &["a".to_string(), "b".to_string()])?;
        assert_eq!(load(&file), vec!["a", "b"]);
        drop(std::fs::remove_dir_all(&dir));
        Ok(())
    }
}
