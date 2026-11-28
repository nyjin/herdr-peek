//! peek's own copies, recognised across processes where the clipboard carries no private mark (X11, Wayland,
//! Windows): the viewer, which copies, writes the SHA-256 of the text to a file every peek process shares, and the
//! watcher compares the clipboard's text with it. The file holds the hash, never the text.
use crate::base::fsutil::write_atomic;
use sha2::{Digest, Sha256};
use std::path::Path;

/// The mark for `text`: its SHA-256 in hex.
fn mark_of(text: &str) -> String {
    Sha256::digest(text.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// Mark `text` as peek's copy in `file`, replacing the last mark; or why it could not.
pub fn write(file: &Path, text: &str) -> Result<(), String> {
    write_atomic(file, mark_of(text).as_bytes())
        .map_err(|e| format!("could not write peek's copy mark {}: {e}", file.display()))
}

/// `file` marks exactly `text`.
pub fn holds(file: &Path, text: &str) -> bool {
    std::fs::read_to_string(file).is_ok_and(|mark| mark.trim() == mark_of(text))
}
