//! The log, and where it goes.
//!
//! The terminal belongs to the interface. A line written to it while
//! the interface is drawing would be read as part of the drawing, so
//! the log goes to a file beside the config instead, and the terminal
//! is left to the interface.
//!
//! How much of it there is comes from the config file. `RUST_LOG`
//! overrides that for one run, which is the usual way of turning up
//! the detail when something has gone wrong.

use std::fs::OpenOptions;
use std::io;
use std::path::PathBuf;
use std::sync::Mutex;

use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;

use crate::config::{Config, restrict_permissions};
use crate::error::{Error, Result};

/// The name of the file the log is written to.
const LOG_FILE: &str = "boomslang.log";

/// Starts the log.
///
/// The level comes from the config file, and `RUST_LOG` overrides it.
///
/// # Errors
///
/// Returns an error when the log file cannot be opened. The caller may
/// carry on without it: a log that cannot be written is not a reason
/// to refuse to talk to Graph.
pub fn init(config: &Config) -> Result<()> {
    let path = log_path(config)?;
    let file = OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)
        .map_err(|err| {
            Error::Io(io::Error::new(
                err.kind(),
                format!("{}: {err}", path.display()),
            ))
        })?;
    // The log sits beside the session, and is kept to the owner too.
    restrict_permissions(&path)?;
    let filter = filter(config);
    tracing_subscriber::fmt()
        .with_writer(Mutex::new(file))
        .with_env_filter(filter)
        .with_ansi(false)
        .with_target(true)
        .try_init()
        .map_err(|err| Error::Config(format!("the log is already running: {err}")))
}

/// Where the log is written.
fn log_path(config: &Config) -> Result<PathBuf> {
    let dir = config
        .config_path()
        .ok()
        .and_then(|path| path.parent().map(std::path::Path::to_path_buf))
        .map_or_else(Config::config_dir, Ok)?;
    std::fs::create_dir_all(&dir)?;
    Ok(dir.join(LOG_FILE))
}

/// What is written, and how much of it.
///
/// `RUST_LOG` wins when it is set, because that is the way of asking
/// for more detail for one run. The config file is the standing
/// answer.
fn filter(config: &Config) -> EnvFilter {
    if let Ok(value) = std::env::var("RUST_LOG")
        && let Ok(filter) = EnvFilter::try_new(value)
    {
        return filter;
    }
    // The level is one this module wrote out, so the filter built from
    // it cannot be a bad one.
    EnvFilter::new(level_filter(&config.logging.level).to_string())
}

/// The level a name stands for.
///
/// A name that is not one of them is `info`: a typo in the config
/// file should not silence the log entirely.
fn level_filter(name: &str) -> LevelFilter {
    match name.trim().to_ascii_lowercase().as_str() {
        "off" | "none" => LevelFilter::OFF,
        "error" => LevelFilter::ERROR,
        "warn" | "warning" => LevelFilter::WARN,
        "debug" => LevelFilter::DEBUG,
        "trace" => LevelFilter::TRACE,
        _ => LevelFilter::INFO,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_levels_are_the_ones_a_person_would_write() {
        assert_eq!(level_filter("DEBUG"), LevelFilter::DEBUG);
        assert_eq!(level_filter(" warn "), LevelFilter::WARN);
        assert_eq!(level_filter("off"), LevelFilter::OFF);
    }

    #[test]
    fn a_name_that_is_not_a_level_is_info() {
        assert_eq!(level_filter("chatty"), LevelFilter::INFO);
        assert_eq!(level_filter(""), LevelFilter::INFO);
    }
}
