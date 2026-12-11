//! The sidebar sections that are folded away.
//!
//! Folding a section is a preference about how the list looks, not a
//! copy of Graph data, so it lives in its own small file beside the
//! config, the way the pins do.

use std::path::{Path, PathBuf};

use crate::config::Config;
use crate::error::Result;

/// The folded-sections file, beside the config in use.
pub fn path(config: &Config) -> Option<PathBuf> {
    crate::listfile::path(config, "collapsed.json")
}

/// The folded sections. A missing or unreadable file means none.
pub fn load(path: &Path) -> Vec<String> {
    crate::listfile::load(path)
}

/// Write the folded sections.
pub fn save(path: &Path, sections: &[String]) -> Result<()> {
    crate::listfile::save(path, sections)
}
