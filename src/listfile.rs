//! A small file of strings beside the config.
//!
//! Pins and folded sidebar sections are both preferences rather than
//! copies of Graph data, so both live in a file of their own beside the
//! config — never in the message cache, which may be deleted at any
//! time or turned off — and neither rewrites a hand-written config.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::Result;

/// The file of the given name, beside the config in use.
pub fn path(config: &Config, name: &str) -> Option<PathBuf> {
    let config = config.config_path().ok()?;
    Some(
        config
            .parent()
            .unwrap_or_else(|| Path::new("."))
            .join(name),
    )
}

/// The strings in the file. A missing or unreadable file means none.
pub fn load(path: &Path) -> Vec<String> {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

/// Write the strings to the file.
pub fn save(path: &Path, items: &[String]) -> Result<()> {
    let json = serde_json::to_string_pretty(items)?;
    crate::cache::save(path, &json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strings_survive_a_round_trip() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("boomslang-listfile-{}", std::process::id()));
        let file = dir.join("list.json");
        assert_eq!(load(&file), Vec::<String>::new());
        save(&file, &["a".to_string(), "b".to_string()])?;
        assert_eq!(load(&file), vec!["a".to_string(), "b".to_string()]);
        drop(std::fs::remove_dir_all(&dir));
        Ok(())
    }
}
