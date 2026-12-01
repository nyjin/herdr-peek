//! peek's default key for "Open a path on screen", written once into herdr's `config.toml`: herdr plugins cannot
//! declare keys (a manifest action has no key field, herdr 0.9.5), so the binding is one `[[keys.command]]` entry in
//! the user's config, appended with every other byte kept.
//!
//! The config file is the one herdr reads: `$HERDR_CONFIG_PATH` when set, else `$XDG_CONFIG_HOME/herdr/config.toml`,
//! else `~/.config/herdr/config.toml` (herdr 0.9.5's `config::io::config_path`, checked by hand on macOS). `herdr config check` validates that same file and exits 1 with its diagnostics on stdout when it finds
//! issues.
//!
//! The key is written only where nothing uses it: the user's `[keys]` values and `[[keys.command]]` keys, and herdr's
//! default keymap (`HERDR_DEFAULTS`, pinned from herdr 0.9.5: herdr has no command that lists effective bindings).
//! The attempt is made once per config file (`ensure_default`); its outcome is kept in the state folder, so a user
//! who removes or changes the binding keeps their choice, and a key freed later is not taken.
use crate::services::{herdr, state};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, TableLike, Value};

/// The command a `[[keys.command]]` entry runs for "Open a path on screen": herdr 0.9.5 finds a keybinding's plugin
/// action by `<plugin id>.<action id>` (or by the action id alone, `ACTION_ID`, when no other plugin has one so named).
pub const ACTION: &str = "nyjin.peek.open-path";
/// The action's id in the manifest.
pub const ACTION_ID: &str = "open-path";
/// The key peek binds by default: free in herdr 0.9.5's keymap (`prefix+p`, the first idea, is `previous_tab`).
pub const DEFAULT_KEY: &str = "prefix+f";

/// herdr 0.9.5's `[keys]` defaults (`src/config/model.rs`, `impl Default for KeysConfig`), action to key; the actions
/// with no default key are left out. A user's `[keys]` entry for an action replaces its default.
pub const HERDR_DEFAULTS: &[(&str, &str)] = &[
    ("prefix", "ctrl+b"),
    ("help", "prefix+?"),
    ("settings", "prefix+s"),
    ("new_workspace", "prefix+shift+n"),
    ("new_worktree", "prefix+shift+g"),
    ("rename_workspace", "prefix+shift+w"),
    ("close_workspace", "prefix+shift+d"),
    ("workspace_picker", "prefix+w"),
    ("goto", "prefix+g"),
    ("navigate_workspace_up", "up"),
    ("navigate_workspace_down", "down"),
    ("navigate_pane_left", "h"),
    ("navigate_pane_down", "j"),
    ("navigate_pane_up", "k"),
    ("navigate_pane_right", "l"),
    ("detach", "prefix+q"),
    ("reload_config", "prefix+shift+r"),
    ("open_notification_target", "prefix+o"),
    ("remote_image_paste", "ctrl+v"),
    ("new_tab", "prefix+c"),
    ("rename_tab", "prefix+shift+t"),
    ("previous_tab", "prefix+p"),
    ("next_tab", "prefix+n"),
    ("switch_tab", "prefix+1..9"),
    ("close_tab", "prefix+shift+x"),
    ("rename_pane", "prefix+shift+p"),
    ("edit_scrollback", "prefix+e"),
    ("copy_mode", "prefix+["),
    ("focus_pane_left", "prefix+h"),
    ("focus_pane_down", "prefix+j"),
    ("focus_pane_up", "prefix+k"),
    ("focus_pane_right", "prefix+l"),
    ("swap_pane_left", "prefix+shift+h"),
    ("swap_pane_down", "prefix+shift+j"),
    ("swap_pane_up", "prefix+shift+k"),
    ("swap_pane_right", "prefix+shift+l"),
    ("cycle_pane_next", "prefix+tab"),
    ("cycle_pane_previous", "prefix+shift+tab"),
    ("split_vertical", "prefix+v"),
    ("split_horizontal", "prefix+minus"),
    ("close_pane", "prefix+x"),
    ("zoom", "prefix+z"),
    ("resize_mode", "prefix+r"),
    ("toggle_sidebar", "prefix+b"),
];

/// What the one attempt to write the default binding came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum KeyOutcome {
    /// The binding was added, and herdr's check passed.
    Written,
    /// A binding (the user's or herdr's default) already uses the key, or the action already has a key: nothing was
    /// written.
    Taken,
    /// herdr's check failed (or the file could not be read, parsed or written): the file is as it was.
    CheckFailed,
}

/// The config file herdr reads.
pub fn config_path() -> PathBuf {
    if let Some(path) = std::env::var_os("HERDR_CONFIG_PATH").filter(|p| !p.is_empty()) {
        return PathBuf::from(path);
    }
    match std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()) {
        Some(dir) => PathBuf::from(dir).join("herdr/config.toml"),
        None => PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config/herdr/config.toml"),
    }
}

/// `key` as herdr compares it: case and spaces do not count.
fn norm(key: &str) -> String {
    key.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

/// The keys a binding `item` holds: one string, or an array of them.
fn keys_of(item: Option<&Item>) -> Vec<String> {
    match item {
        Some(Item::Value(Value::String(s))) => vec![s.value().clone()],
        Some(Item::Value(Value::Array(a))) => a.iter().filter_map(|v| v.as_str().map(String::from)).collect(),
        _ => Vec::new(),
    }
}

/// The `[[keys.command]]` entries of `keys` (or `command = [{ ... }]` written inline).
fn commands(keys: &dyn TableLike) -> Vec<&dyn TableLike> {
    match keys.get("command") {
        Some(Item::ArrayOfTables(a)) => a.iter().map(|t| t as &dyn TableLike).collect(),
        Some(Item::Value(Value::Array(a))) => a.iter().filter_map(|v| v.as_inline_table()).map(|t| t as &dyn TableLike).collect(),
        _ => Vec::new(),
    }
}

/// Whether binding `bound` covers `key`: equal, or a digit range (`prefix+1..9`) holding it.
fn covers(bound: &str, key: &str) -> bool {
    let (bound, key) = (norm(bound), norm(key));
    if bound == key {
        return true;
    }
    let Some((head, range)) = bound.rsplit_once('+') else { return false };
    let Some((from, to)) = range.split_once("..") else { return false };
    let (Ok(from), Ok(to)) = (from.parse::<u32>(), to.parse::<u32>()) else { return false };
    key.strip_prefix(&format!("{head}+")).and_then(|d| d.parse::<u32>().ok()).is_some_and(|d| (from..=to).contains(&d))
}

/// Whether a binding in `config` (a `config.toml`'s text) or one of herdr's defaults the user did not replace already
/// uses `key`. A config that does not parse counts every default and nothing else.
pub fn key_taken(config: &str, key: &str) -> bool {
    let doc = config.parse::<DocumentMut>().ok();
    let keys = doc.as_ref().and_then(|d| d.get("keys")).and_then(Item::as_table_like);
    let set_by_user = |action: &str| keys.is_some_and(|k| k.contains_key(action));
    let defaults = HERDR_DEFAULTS.iter().filter(|(action, _)| !set_by_user(action)).map(|(_, k)| k.to_string());
    let mut used: Vec<String> = defaults.collect();
    if let Some(keys) = keys {
        for (action, item) in keys.iter() {
            if action != "command" && action != "indexed" {
                used.extend(keys_of(Some(item)));
            }
        }
        for command in commands(keys) {
            used.extend(keys_of(command.get("key")));
        }
    }
    used.iter().any(|bound| covers(bound, key))
}

/// The keys `config` binds to peek's action (`[[keys.command]]` entries whose `command` is `ACTION` or `ACTION_ID`),
/// as written.
pub fn peek_keys(config: &str) -> Vec<String> {
    let Ok(doc) = config.parse::<DocumentMut>() else { return Vec::new() };
    let Some(keys) = doc.get("keys").and_then(Item::as_table_like) else { return Vec::new() };
    commands(keys)
        .into_iter()
        .filter(|c| c.get("command").and_then(Item::as_str).is_some_and(|cmd| cmd == ACTION || cmd == ACTION_ID))
        .flat_map(|c| keys_of(c.get("key")))
        .collect()
}

/// `config` with one `[[keys.command]]` entry for peek's action on `key` appended after `# added by peek`, in the
/// file's own line ends; every byte before it unchanged. `Err` when the result would not parse as one more entry
/// (the config does not parse, or holds `keys.command` in a form an appended table cannot extend).
pub fn with_binding(config: &str, key: &str) -> Result<String, String> {
    let nl = if config.contains("\r\n") { "\r\n" } else { "\n" };
    let mut out = config.to_string();
    if !out.is_empty() {
        if !out.ends_with('\n') {
            out.push_str(nl);
        }
        out.push_str(nl);
    }
    let entry = [
        "# added by peek".to_string(),
        "[[keys.command]]".to_string(),
        format!("key = {}", Value::from(key)),
        "type = \"plugin_action\"".to_string(),
        format!("command = {}", Value::from(ACTION)),
        "description = \"peek: open a path on screen\"".to_string(),
    ];
    for line in entry {
        out.push_str(&line);
        out.push_str(nl);
    }
    let count = |text: &str| -> Result<usize, String> {
        let doc = text.parse::<DocumentMut>().map_err(|e| e.to_string())?;
        Ok(doc.get("keys").and_then(Item::as_table_like).map_or(0, |k| commands(k).len()))
    };
    if count(&out)? != count(config)? + 1 {
        return Err("the config's keys.command cannot take another entry".into());
    }
    Ok(out)
}

/// Writes the default binding into the config file at `path` (created when missing, written in place so a linked
/// file stays linked), then asks herdr to check it: on a failed check the file is put back byte for byte (or removed,
/// if peek created it); on a passed one herdr is asked to reload its config (a failed reload changes nothing).
pub fn write_default(path: &Path) -> KeyOutcome {
    let old = match fs::read(path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == io::ErrorKind::NotFound => None,
        Err(_) => return KeyOutcome::CheckFailed,
    };
    let Ok(text) = String::from_utf8(old.clone().unwrap_or_default()) else { return KeyOutcome::CheckFailed };
    // a key the user already gave the action (a config synced from another machine) is their choice
    if key_taken(&text, DEFAULT_KEY) || !peek_keys(&text).is_empty() {
        return KeyOutcome::Taken;
    }
    let Ok(new) = with_binding(&text, DEFAULT_KEY) else { return KeyOutcome::CheckFailed };
    if let Some(dir) = path.parent() {
        let _ = fs::create_dir_all(dir);
    }
    if fs::write(path, new).is_err() || herdr::config_check().is_err() {
        let _ = match &old {
            Some(bytes) => fs::write(path, bytes),
            None => fs::remove_file(path),
        };
        return KeyOutcome::CheckFailed;
    }
    let _ = herdr::reload_config();
    KeyOutcome::Written
}

/// The one attempt for the config file herdr reads (`config_path`), unless one was made for it already; its outcome
/// recorded in state folder `state_dir`. The caller keeps two runs from attempting at once.
pub fn ensure_default(state_dir: &Path) {
    let path = config_path();
    if state::key_outcome(state_dir, &path).is_some() {
        return;
    }
    let outcome = write_default(&path);
    let _ = state::set_key_outcome(state_dir, &path, outcome);
}
