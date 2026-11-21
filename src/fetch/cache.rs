//! Link cache: `~/.cache/peek/links/<sha256 of the URL>.json` holds the fetched page with its fetch time.
use crate::base::fsutil::{private_dir_all, write_atomic};
use crate::base::model::Fetched;
use sha2::{Digest, Sha256};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// `~/.cache/peek/links`.
pub fn links_dir() -> PathBuf {
    let home = std::env::var_os("HOME").map(PathBuf::from).unwrap_or_else(|| PathBuf::from("/"));
    home.join(".cache/peek/links")
}

/// Hex SHA-256 of `text`.
pub fn key(text: &str) -> String {
    format!("{:x}", Sha256::digest(text.as_bytes()))
}

pub fn load(dir: &Path, url: &str) -> Option<Fetched> {
    serde_json::from_slice(&fs::read(page_file(dir, url)).ok()?).ok()
}

/// Written atomically, so a reader never sees half a page. The cache holds private content: folders it creates are
/// the user's only, and so is the cache folder itself when it was already there.
pub fn store(dir: &Path, url: &str, page: &Fetched) -> io::Result<()> {
    private_dir_all(dir)?;
    write_atomic(&page_file(dir, url), &serde_json::to_vec(page)?)
}

fn page_file(dir: &Path, url: &str) -> PathBuf {
    dir.join(format!("{}.json", key(url)))
}
