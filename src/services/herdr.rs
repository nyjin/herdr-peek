//! Calls to the herdr CLI: `$PEEK_HERDR` (may hold arguments, split on whitespace), `$HERDR_BIN_PATH` or `herdr`.
use crate::base::proc::output_within;
use serde_json::Value;
use std::io;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

const PLUGIN_ID: &str = "nyjin.peek";
/// A click must not hang on a herdr (or git) that does not answer.
const TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq)]
pub struct PaneInfo {
    pub pane_id: String,
    pub cwd: PathBuf,
    pub foreground_cwd: Option<PathBuf>,
    /// `agent_session.value` when a Claude session runs in the pane.
    pub session_id: Option<String>,
}

pub fn pane_get(pane: &str) -> io::Result<PaneInfo> {
    let result = call(&["pane", "get", pane])?;
    let p = &result["pane"];
    if !p.is_object() {
        return Err(bad_reply("pane get", &result));
    }
    let text = |v: &Value| v.as_str().filter(|s| !s.is_empty()).map(String::from);
    Ok(PaneInfo {
        pane_id: text(&p["pane_id"]).unwrap_or_else(|| pane.to_string()),
        cwd: text(&p["cwd"]).map(PathBuf::from).unwrap_or_default(),
        foreground_cwd: text(&p["foreground_cwd"]).map(PathBuf::from),
        session_id: text(&p["agent_session"]["value"]),
    })
}

/// A pane in `herdr pane list`.
#[derive(Clone, Debug, PartialEq)]
pub struct PaneEntry {
    pub pane_id: String,
    pub tab_id: String,
    pub focused: bool,
}

pub fn panes() -> io::Result<Vec<PaneEntry>> {
    let result = call(&["pane", "list"])?;
    let panes = result["panes"].as_array().ok_or_else(|| bad_reply("pane list", &result))?;
    Ok(panes
        .iter()
        .filter_map(|p| {
            Some(PaneEntry {
                pane_id: p["pane_id"].as_str()?.to_string(),
                tab_id: p["tab_id"].as_str().unwrap_or_default().to_string(),
                focused: p["focused"].as_bool().unwrap_or(false),
            })
        })
        .collect())
}

/// The rows the pane shows now (`herdr pane read --source visible`), as text.
pub fn pane_text(pane: &str) -> io::Result<String> {
    let out = run(&["pane", "read", pane, "--source", "visible", "--lines", "500"])?;
    Ok(String::from_utf8_lossy(&out).into_owned())
}

/// The text the pane shows with its wrapped lines joined, for "Open a path on screen": `herdr pane read --source
/// recent-unwrapped` for as many lines as the pane has rows (`pane get`'s `scroll.viewport_rows`, 50 when it does not
/// say). Checked against herdr 0.9.5: `--source visible` gives the rows as drawn, so a path longer than the pane is
/// wide comes back in pieces, while `recent-unwrapped` gives it whole; its `--lines` counts unwrapped lines, so the
/// text may reach a little above the screen. A herdr without that source gets the visible rows.
pub fn pane_screen_text(pane: &str) -> io::Result<String> {
    let rows = call(&["pane", "get", pane]).ok().and_then(|r| r["pane"]["scroll"]["viewport_rows"].as_u64()).unwrap_or(50);
    match run(&["pane", "read", pane, "--source", "recent-unwrapped", "--lines", &rows.to_string()]) {
        Ok(out) => Ok(String::from_utf8_lossy(&out).into_owned()),
        Err(_) => pane_text(pane),
    }
}

/// The ids of the panes in `herdr pane list`.
pub fn pane_ids() -> io::Result<Vec<String>> {
    Ok(panes()?.into_iter().map(|p| p.pane_id).collect())
}

/// Opens the viewer pane to the right of `source` without taking focus; returns its pane id.
pub fn open_viewer(source: &str) -> io::Result<String> {
    let env = format!("PEEK_SOURCE={source}");
    let args = [
        "plugin", "pane", "open", "--plugin", PLUGIN_ID, "--entrypoint", "viewer", "--placement", "split",
        "--target-pane", source, "--direction", "right", "--no-focus", "--env", &env,
    ];
    let result = call(&args)?;
    result["plugin_pane"]["pane"]["pane_id"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| bad_reply("plugin pane open", &result))
}

/// Opens the plugin's pane `entrypoint` with `placement` (and a size, where the placement takes one), focused.
pub fn open_plugin_pane(entrypoint: &str, placement: &str, width: Option<u16>, height: Option<u16>) -> io::Result<()> {
    let (w, h) = (width.map(|w| w.to_string()), height.map(|h| h.to_string()));
    let mut args = vec!["plugin", "pane", "open", "--plugin", PLUGIN_ID, "--entrypoint", entrypoint, "--placement", placement];
    if let Some(w) = &w {
        args.extend(["--width", w]);
    }
    if let Some(h) = &h {
        args.extend(["--height", h]);
    }
    args.push("--focus");
    run(&args).map(|_| ())
}

/// The settings screen's popup: wide enough for its General section's longest line (75 columns) with 3 free on each
/// side, inside herdr's frame; tall enough for both sections with a blank row above and below.
const SETTINGS_SIZE: (u16, u16) = (84, 26);

/// The plugin pane `entrypoint` (a settings screen) as a popup over the current tab; an older herdr that knows no
/// popup gets it as an overlay.
fn open_screen(entrypoint: &str) -> io::Result<()> {
    let (w, h) = SETTINGS_SIZE;
    open_plugin_pane(entrypoint, "popup", Some(w), Some(h)).or_else(|_| open_plugin_pane(entrypoint, "overlay", None, None))
}

/// The `peek: settings` screen at its General section; `first_run`: opened by itself (its pane drops keys for a
/// moment, `cli::settings::GUARD`).
pub fn open_settings(first_run: bool) -> io::Result<()> {
    open_screen(if first_run { "settings-first" } else { "settings" })
}

/// The settings screen at its Diagrams section (`peek: diagrams`).
pub fn open_diagrams() -> io::Result<()> {
    open_screen("diagrams")
}

/// `herdr config check`: herdr's verdict on the config file it reads (the one `herdr_keys::config_path` names).
/// `Err` with herdr's diagnostics when it found issues (it exits 1 and prints them on stdout).
pub fn config_check() -> io::Result<()> {
    let out = output_within(&mut command(&["config", "check"]), TIMEOUT)?;
    if out.status.success() {
        return Ok(());
    }
    let said = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    Err(io::Error::other(format!("herdr config check failed: {}", said.trim())))
}

/// `herdr server reload-config`: the running server reads its config again.
pub fn reload_config() -> io::Result<()> {
    run(&["server", "reload-config"]).map(drop)
}

/// The "Open a path on screen" pick list of `rows` paths as a popup over the current tab; an older herdr that knows
/// no popup gets it as an overlay.
pub fn open_pick(rows: usize) -> io::Result<()> {
    // a blank row, the title, a blank row, the rows, a blank row, the keys line and a blank row, inside herdr's frame
    let height = (rows + 8).clamp(10, 30) as u16;
    open_plugin_pane("pick", "popup", Some(84), Some(height)).or_else(|_| open_plugin_pane("pick", "overlay", None, None))
}

/// A herdr notification; failures are ignored.
pub fn notify(body: &str) {
    let _ = try_notify(body);
}

/// A herdr notification, or why herdr did not show it (`herdr notification show failed: ...`).
pub fn try_notify(body: &str) -> io::Result<()> {
    run(&["notification", "show", "peek", "--body", body]).map(|_| ())
}

fn command(args: &[&str]) -> Command {
    let words: Vec<String> = match std::env::var("PEEK_HERDR") {
        Ok(v) if !v.trim().is_empty() => v.split_whitespace().map(String::from).collect(),
        _ => vec![std::env::var("HERDR_BIN_PATH").ok().filter(|p| !p.is_empty()).unwrap_or_else(|| "herdr".into())],
    };
    let mut cmd = Command::new(&words[0]);
    cmd.args(&words[1..]).args(args);
    cmd
}

/// Runs herdr and returns its output; an exit other than success is an error with herdr's message
/// (`herdr pane list failed: ...`).
fn run(args: &[&str]) -> io::Result<Vec<u8>> {
    let out = output_within(&mut command(args), TIMEOUT)?;
    if !out.status.success() {
        let err = String::from_utf8_lossy(&out.stderr);
        return Err(io::Error::other(format!("herdr {} failed: {}", args[..2].join(" "), err.trim())));
    }
    Ok(out.stdout)
}

/// Runs herdr and returns the `result` of its JSON reply.
fn call(args: &[&str]) -> io::Result<Value> {
    let reply: Value = serde_json::from_slice(&run(args)?)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, format!("herdr {}: {e}", args[..2].join(" "))))?;
    Ok(reply["result"].clone())
}

fn bad_reply(what: &str, result: &Value) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("herdr {what}: unexpected reply {result}"))
}
