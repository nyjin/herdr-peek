//! `peek link` (the link handler action), `peek action <name>` (herdr actions) and `run_select` (a selection the
//! clipboard watcher saw).
//!
//! Nothing opens without a click or a selection: they write the source pane's state file and open the viewer pane
//! when the source pane has none. The viewer follows the state file.
use crate::base::model::{classify, Action, Item, Mode, Target, ViewState};
use crate::base::text::is_web_address;
use crate::services::resolve::{self, Context};
use crate::services::select::{self, Screen};
use crate::base::platform::Opener;
use crate::services::{herdr, state};
use crate::unix::lock::SourceLock;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Classify and resolve the clicked text from pane `pane`, write the state, open the viewer if needed. A web address
/// goes to `opener`; Claude's temp folders are under `tmp_root` (`compose::claude_tmp_root`).
pub fn run_link(clicked: &str, pane: &str, opener: &dyn Opener, tmp_root: &Path) -> io::Result<()> {
    if pane.is_empty() {
        return Err(not_in_herdr("HERDR_PANE_ID"));
    }
    if clicked.trim().is_empty() {
        return Err(not_in_herdr("HERDR_PLUGIN_CLICKED_URL"));
    }
    let Target { text, line } = classify(clicked);
    // A web address, a GitHub PR among them, goes to the browser, also one that only looks like a file
    // (…/blob/main/README.md).
    if is_web_address(&text) {
        return opener.open(&text);
    }
    let ctx = context(&herdr::pane_get(pane)?, tmp_root);
    let found = resolve::candidates(&text, &ctx);
    if found.is_empty() {
        herdr::notify(&format!("File not found: {text}"));
        return Ok(());
    }
    show(pane, found.into_iter().map(|p| Item { label: label(&p, &ctx.home), path: Some(p), line }).collect())
}

/// Send `name` (one of `Action::COMMANDS`) to the viewer that belongs to `pane` (a Claude pane or the viewer itself).
pub fn run_action(name: &str, pane: &str) -> io::Result<()> {
    if !name.parse::<Action>().is_ok_and(|a| Action::COMMANDS.contains(&a)) {
        let names: Vec<&str> = Action::COMMANDS.iter().map(|a| a.as_str()).collect();
        let msg = format!("unknown action {name:?}; one of: {}", names.join(", "));
        return Err(io::Error::new(io::ErrorKind::InvalidInput, msg));
    }
    if pane.is_empty() {
        return Err(not_in_herdr("HERDR_PANE_ID"));
    }
    let source = state::source_of_viewer(pane).unwrap_or_else(|| pane.to_string());
    let Some(mut st) = state::read_state(&source) else { return Ok(()) };
    st.seq = next_seq(Some(&st));
    st.command = Some(name.to_string());
    state::write_state(&source, &st)
}

/// A selection herdr copied (`text`, from the clipboard): when a pane of the shown tab shows it and it resolves to
/// files, open them beside that pane like a click. Returns what was opened (`<label> beside <pane>`), or `None` when
/// the text is no path on screen. Claude's temp folders are under `tmp_root`.
pub fn run_select(text: &str, tmp_root: &Path) -> io::Result<Option<String>> {
    let Some(text) = select::usable(text) else { return Ok(None) };
    let panes = herdr::panes()?;
    let tab = panes.iter().find(|p| p.focused).map(|p| p.tab_id.clone());
    let shown: Vec<(&herdr::PaneEntry, String)> = panes
        .iter()
        .filter(|p| tab.as_ref().is_none_or(|t| &p.tab_id == t))
        .filter(|p| state::source_of_viewer(&p.pane_id).is_none())
        .filter_map(|p| herdr::pane_text(&p.pane_id).ok().map(|text| (p, text)))
        .collect();
    let screens: Vec<Screen> =
        shown.iter().map(|(p, text)| Screen { pane: &p.pane_id, focused: p.focused, text }).collect();
    let Some(pane) = select::source_pane(text, &screens) else { return Ok(None) };
    let ctx = context(&herdr::pane_get(pane)?, tmp_root);
    let Some((found, line)) = select::resolve(text, &ctx) else { return Ok(None) };
    let opened = format!("{} beside {pane}", label(&found[0], &ctx.home));
    let items = found.into_iter().map(|p| Item { label: label(&p, &ctx.home), path: Some(p), line }).collect();
    show(pane, items)?;
    Ok(Some(opened))
}

/// `peek action select-to-open`: turns select to open on or off and says which; where the session has no
/// clipboard to watch (`available` false: over SSH, at a console), says it is not available and changes nothing.
pub fn toggle_select(available: bool) -> io::Result<()> {
    if !available {
        herdr::notify("Select to open is not available here: this session has no clipboard of yours to watch");
        return Ok(());
    }
    let on = !state::select_enabled();
    state::set_select_enabled(on)?;
    herdr::notify(&select_notice(on, &crate::cli::watch::last_log()));
    Ok(())
}

/// What turning select to open `on` (or off) says, given the last watcher's log `watch_log`: on, and why its watcher
/// cannot run when the last one left for that (`cli::watch::unavailable_reason`).
pub fn select_notice(on: bool, watch_log: &str) -> String {
    match (on, crate::cli::watch::unavailable_reason(watch_log)) {
        (false, _) => "Select to open: off".into(),
        (true, None) => "Select to open: on".into(),
        (true, Some(why)) => format!("Select to open: on, but its watcher cannot run: {why}"),
    }
}

fn not_in_herdr(var: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("{var} is not set: peek link runs from a herdr link handler"))
}

/// Where a path shown in `pane` is looked for.
pub fn context(pane: &herdr::PaneInfo, tmp_root: &Path) -> Context {
    let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
    Context {
        // foreground_cwd, not cwd: a session that moved into a worktree still has its old cwd.
        cwd: pane.foreground_cwd.clone().unwrap_or_else(|| pane.cwd.clone()),
        session_id: pane.session_id.clone(),
        tmp_root: tmp_root.to_path_buf(),
        projects_root: home.join(".claude/projects"),
        home,
    }
}

/// `path` as the viewer names it: under the home folder as `~/…`.
pub fn label(path: &Path, home: &Path) -> String {
    match path.strip_prefix(home) {
        Ok(rest) if !home.as_os_str().is_empty() => format!("~/{}", rest.display()),
        _ => path.display().to_string(),
    }
}

/// Shows `items` in `source`'s viewer, opening one beside `source` when it has none.
pub fn show(source: &str, items: Vec<Item>) -> io::Result<()> {
    let prev = state::read_state(source);
    let st = ViewState {
        seq: next_seq(prev.as_ref()),
        items,
        mode: prev.map_or(Mode::Rendered, |p| p.mode),
        command: None,
    };
    state::write_state(source, &st)?;
    // Check and open under the lock, and record the new pane before letting go, so a click right behind this one
    // sees the viewer and does not open a second one.
    let _lock = SourceLock::take(&state::state_file(source, ".lock"));
    if let Some(viewer) = state::viewer_of(source) {
        if herdr::pane_ids()?.contains(&viewer) {
            return Ok(());
        }
    }
    let pane = herdr::open_viewer(source)?;
    state::set_viewer(source, &pane)
}

/// Now in nanoseconds, and always past the previous state's `seq`.
fn next_seq(prev: Option<&ViewState>) -> u128 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    prev.map_or(now, |p| now.max(p.seq + 1))
}
