//! What each viewer shows (one state file per source pane), viewer bookkeeping, the zoom preference and the
//! private `/tmp` folders.
//!
//! The state folder holds, per source pane `<source>` (a pane id, `/` written as `_`): `<source>.json` (the
//! `ViewState`), `<source>.viewer` (the viewer's pane id) and, while `peek link` checks for a viewer,
//! `<source>.lock`. `zoom` holds the zoom preference, `select` the select-to-open switch, `watch-*.lock` and
//! `watch.log` belong to the clipboard watcher (`cli::watch`).
use crate::base::fsutil::{private_dir, write_atomic};
use crate::base::model::ViewState;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The page zoom's limits and default, in percent.
pub const ZOOM_MIN: u32 = 50;
pub const ZOOM_MAX: u32 = 200;
pub const ZOOM_DEFAULT: u32 = 100;

/// `$PEEK_STATE_DIR` or `~/.local/state/peek`.
///
/// Fixed on purpose rather than herdr's per-plugin state folder: the link handler and the viewer pane must meet
/// in one folder.
pub fn state_dir() -> PathBuf {
    match std::env::var_os("PEEK_STATE_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".local/state/peek"),
    }
}

/// `<state dir>/<source><ext>`.
pub fn state_file(source: &str, ext: &str) -> PathBuf {
    state_dir().join(format!("{}{ext}", source.replace('/', "_")))
}

pub fn read_state(source: &str) -> Option<ViewState> {
    serde_json::from_slice(&fs::read(state_file(source, ".json")).ok()?).ok()
}

/// Atomic write (temp file + rename).
pub fn write_state(source: &str, st: &ViewState) -> io::Result<()> {
    write_atomic(&state_file(source, ".json"), &serde_json::to_vec(st)?)
}

pub fn viewer_of(source: &str) -> Option<String> {
    let pane = fs::read_to_string(state_file(source, ".viewer")).ok()?;
    Some(pane.trim().to_string()).filter(|p| !p.is_empty())
}

pub fn set_viewer(source: &str, pane: &str) -> io::Result<()> {
    write_atomic(&state_file(source, ".viewer"), pane.as_bytes())
}

/// The source pane whose viewer is `pane`, if `pane` is a viewer.
pub fn source_of_viewer(pane: &str) -> Option<String> {
    if pane.is_empty() {
        return None;
    }
    fs::read_dir(state_dir()).ok()?.flatten().find_map(|entry| {
        let name = entry.file_name().into_string().ok()?;
        let source = name.strip_suffix(".viewer")?;
        let viewer = fs::read_to_string(entry.path()).ok()?;
        (viewer.trim() == pane).then(|| source.to_string())
    })
}

/// Claude's project folder name for a directory: every character outside `[A-Za-z0-9]` becomes `-`.
pub fn project_name(dir: &Path) -> String {
    dir.to_string_lossy().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect()
}

/// `/tmp/peek-<uid>/<project>/<session>` with `pages/`, `browser/` and `screenshots/` in it, all created 0700;
/// refused if any part is a link or not ours.
pub fn session_dir(project: &str, session: &str) -> io::Result<PathBuf> {
    for part in [project, session] {
        if part.is_empty() || part == "." || part == ".." || part.contains('/') {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, format!("not a folder name: {part:?}")));
        }
    }
    // SAFETY: getuid(2) cannot fail and touches no memory.
    let uid = unsafe { libc::getuid() };
    let root = PathBuf::from(format!("/tmp/peek-{uid}"));
    let dir = root.join(project).join(session);
    for d in [root.clone(), root.join(project), dir.clone(), dir.join("pages"), dir.join("browser"), dir.join("screenshots")]
    {
        private_dir(&d, uid)?;
    }
    Ok(dir)
}

/// Page zoom in percent, 50..=200, default 100.
pub fn zoom() -> u32 {
    fs::read_to_string(state_dir().join("zoom"))
        .ok()
        .and_then(|text| text.trim().parse::<u32>().ok())
        .map_or(ZOOM_DEFAULT, |z| z.clamp(ZOOM_MIN, ZOOM_MAX))
}

/// Saves the zoom preference, held within 50..=200.
pub fn set_zoom(percent: u32) -> io::Result<()> {
    write_atomic(&state_dir().join("zoom"), percent.clamp(ZOOM_MIN, ZOOM_MAX).to_string().as_bytes())
}

/// The record that the `peek: diagrams` screen was offered, or opened by hand (`diagrams.json`, `{"offered": true}`):
/// it is offered once per user, so it lives with peek's other state and outlasts viewers, restarts and updates.
fn diagrams_record(dir: &Path) -> PathBuf {
    dir.join("diagrams.json")
}

const OFFERED: &[u8] = br#"{"offered": true}"#;

/// Claim the one offer of the `peek: diagrams` screen in state folder `dir`: true for the first caller ever, false
/// after (another viewer's offer, or the screen opened by hand). The record is created at once, so two viewers never
/// both offer it.
pub fn claim_diagrams_offer(dir: &Path) -> bool {
    use std::io::Write;
    let _ = fs::create_dir_all(dir);
    match fs::OpenOptions::new().write(true).create_new(true).open(diagrams_record(dir)) {
        Ok(mut f) => {
            let _ = f.write_all(OFFERED);
            true
        }
        Err(_) => false,
    }
}

/// Give a claimed offer back: the screen could not be opened.
pub fn release_diagrams_offer(dir: &Path) {
    let _ = fs::remove_file(diagrams_record(dir));
}

/// The screen was opened by hand: it needs no offer.
pub fn mark_diagrams_offered(dir: &Path) {
    let _ = write_atomic(&diagrams_record(dir), OFFERED);
}

/// Whether select to open is on: on unless the `select` file says `off`.
pub fn select_enabled() -> bool {
    fs::read_to_string(state_dir().join("select")).map_or(true, |text| text.trim() != "off")
}

pub fn set_select_enabled(on: bool) -> io::Result<()> {
    write_atomic(&state_dir().join("select"), if on { b"on" } else { b"off" })
}
