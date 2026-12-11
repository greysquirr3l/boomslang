//! Chats pinned to the top of the list.
//!
//! Pins are a preference, not a copy of Graph data, so they live in
//! their own small file beside the config rather than in the message
//! cache, which may be deleted at any time or turned off. Keeping them
//! out of `config.toml` also means pinning never rewrites a hand-written config.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::Result;

/// The pins file, beside the config in use.
pub fn path(config: &Config) -> Option<PathBuf> {
    crate::listfile::path(config, "pins.json")
}

/// The pinned chat ids. A missing or unreadable file means no pins.
pub fn load(path: &Path) -> Vec<String> {
    crate::listfile::load(path)
}

/// Write the pinned chat ids.
pub fn save(path: &Path, pins: &[String]) -> Result<()> {
    crate::listfile::save(path, pins)
}
