//! The guarantee that a copy of this tree is not a copy of somebody's
//! identity.
//!
//! boomslang takes the client id, the tenant and the client secret from a
//! configuration file that lives outside the repository and is readable
//! only by its owner. Nothing in the repository names the registration or
//! the tenant it belongs to, so a copy of this tree cannot sign in as the
//! person who built it.
//!
//! This test reads the local configuration — when there is one — and
//! proves that none of its values appear in the tree. It reads the
//! configuration rather than naming a client id, because a test that named
//! one would put one in the tree.

use std::path::{Path, PathBuf};

use boomslang::config::Config;

/// The result type the tests use.
type TestResult = Result<(), Box<dyn std::error::Error>>;

/// The directories that hold no source.
const SKIPPED: [&str; 2] = [".git", "target"];

/// The file extensions that are read.
const READ: [&str; 6] = ["rs", "toml", "md", "json", "txt", "yml"];

/// The tenant names that are not a tenant.
const DIRECTORIES: [&str; 3] = ["common", "organizations", "consumers"];

/// The root of this repository.
fn repository_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// Collects the files in the tree that are worth reading.
fn source_files(directory: &Path, found: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(directory)? {
        let path = entry?.path();
        if path.is_dir() {
            let name = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default();
            if SKIPPED.contains(&name) {
                continue;
            }
            source_files(&path, found)?;
        } else if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| READ.contains(&extension))
        {
            found.push(path);
        }
    }
    Ok(())
}

#[test]
fn no_local_credential_appears_in_this_repository() -> TestResult {
    let root = repository_root();
    let config = Config::load()?;
    let config_path = config.config_path()?;

    if !config_path.exists() {
        // There is no configuration on this machine, so there is nothing
        // that could be in the tree.
        return Ok(());
    }

    assert!(
        !config_path.starts_with(&root),
        "the configuration file is inside the repository; move it out",
    );

    let mut credentials: Vec<String> = Vec::new();

    let client_id = config.auth.client_id.trim();
    if !client_id.is_empty() {
        credentials.push(client_id.to_owned());
    }

    let tenant = config.auth.tenant.trim();
    if !tenant.is_empty() && !DIRECTORIES.contains(&tenant) {
        credentials.push(tenant.to_owned());
    }

    if let Some(secret) = config.auth.client_secret.as_ref() {
        credentials.push(secret.expose().clone());
    }

    if credentials.is_empty() {
        return Ok(());
    }

    let mut files = Vec::new();
    source_files(&root, &mut files)?;

    for file in files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for credential in &credentials {
            assert!(
                !text.contains(credential.as_str()),
                "{} carries a credential that belongs to the local configuration",
                file.display(),
            );
        }
    }

    Ok(())
}
