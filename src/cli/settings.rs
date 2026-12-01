//! `peek settings`: the settings screen (`services::settings_screen`) on this terminal, in raw mode, until `q`, Escape
//! or the pane's end: select to open's switch, the "Open a path on screen" key as herdr's `config.toml` binds it, and
//! the diagram renderers. `peek: settings` opens it at the General section, `peek: diagrams` at the Diagrams section.
//! Whenever it opens, by hand or by itself, it counts as shown for both its notices: select to open's
//! (`state::mark_notice_shown`) and the diagrams offer's (`state::mark_diagrams_offered`).
use crate::base::input::{self, Input, Key};
use crate::base::platform::Tty;
use crate::base::text::{rows_shown, take_width};
use crate::services::herdr;
use crate::services::herdr_keys::{self, KeyOutcome};
use crate::services::renderers::{self, renderer, Kind, Progress, States};
use crate::services::settings_screen::{Apply, General, KeyShown, Screen, ScreenKey, Start};
use crate::services::state;
use crate::unix::{lock::try_lock, tty::UnixTty};
use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

/// How long a screen that opened by itself ignores keys: keys the user was typing elsewhere tick and apply nothing.
pub const GUARD: Duration = Duration::from_millis(500);

/// The columns kept free left and right of the screen's text.
const PAD: usize = 3;

/// What the screen writes when it ends: the cursor shown, the main screen back.
const LEAVE: &str = "\x1b[?25h\x1b[?1049l";

/// Why each renderer's last automatic update failed.
fn errors(cache: &Path) -> [Option<String>; 4] {
    Kind::ALL.map(|k| renderers::last_error(cache, k))
}

/// The General section as herdr's config and peek's state have it now. `first_run`: the showing after peek added the
/// key says so.
fn general(first_run: bool, select_available: bool) -> General {
    let config = herdr_keys::config_path();
    let keys = herdr_keys::peek_keys(&std::fs::read_to_string(&config).unwrap_or_default());
    let added = first_run && state::key_outcome(&state::state_dir(), &config) == Some(KeyOutcome::Written);
    General {
        select_available,
        select_on: state::select_enabled(),
        key: if keys.is_empty() { KeyShown::NoKey } else { KeyShown::Bound(keys) },
        key_added: added,
    }
}

/// The first pane focus after peek is installed or updated (the `pane.focused` hook, `peek watch --ensure`): peek's
/// default key written once (`herdr_keys::ensure_default`), then the settings screen opened once, by itself, at its
/// General section. It is recorded as shown only once herdr opened it (as a popup, or an overlay): when herdr refuses
/// both, nothing is recorded and the next pane focus tries again, so select to open is never left silently off. One
/// run at a time (`notice.lock`): another run finds it held and leaves the work to it.
pub fn first_run() {
    let dir = state::state_dir();
    let Ok(Some(_lock)) = try_lock(&dir.join("notice.lock")) else { return };
    herdr_keys::ensure_default(&dir);
    if state::notice_shown(&dir) {
        return;
    }
    if herdr::open_settings(true).is_ok() {
        state::mark_notice_shown(&dir);
        state::mark_diagrams_offered(&dir);
    }
}

/// The screen, at `start`. `first_run`: it opened by itself, so input is dropped for its first `GUARD`.
/// `select_available`: this session has a clipboard of the user's to watch (`compose::watcher_available`).
pub fn screen(start: Start, first_run: bool, select_available: bool) -> io::Result<()> {
    let opened = Instant::now();
    let dir = state::state_dir();
    state::mark_notice_shown(&dir);
    state::mark_diagrams_offered(&dir);
    let cache = renderers::cache_from_env();
    let cdn = renderers::cdn();
    let tty = UnixTty::new(LEAVE);
    let _raw = tty.raw();
    tty.write("\x1b[?1049h\x1b[?25l");
    let mut s = Screen::new(general(first_run, select_available), States::read(&cache), errors(&cache), start);
    let mut buf: Vec<u8> = Vec::new();
    while !s.closed() && !tty.closed() && !tty.interrupted() {
        draw(&tty, &s);
        let got = tty.read(250);
        if first_run && opened.elapsed() < GUARD {
            continue;
        }
        let fresh = !got.is_empty();
        buf.extend(got);
        let (inputs, used) = if fresh { input::parse(&buf) } else { input::give_up(&buf) };
        buf.drain(..used);
        for i in inputs {
            let Input::Key(k) = i else { continue };
            let key = match k {
                Key::Up | Key::Char('k') => ScreenKey::Up,
                Key::Down | Key::Char('j') => ScreenKey::Down,
                Key::Char(' ') => ScreenKey::Toggle,
                Key::Enter => ScreenKey::Apply,
                Key::Char('q') | Key::Esc => ScreenKey::Close,
                _ => continue,
            };
            if let Some(apply) = s.key(key) {
                run_apply(&tty, &mut s, &cache, &cdn, apply);
            }
        }
    }
    tty.write(LEAVE);
    Ok(())
}

/// What Enter asked for: select to open's switch written as `peek action select-to-open` writes it, then each
/// renderer's progress or failure on its row.
fn run_apply(tty: &UnixTty, s: &mut Screen, cache: &Path, cdn: &str, apply: Apply) {
    if let Some(on) = apply.select {
        let _ = state::set_select_enabled(on);
        s.set_select_on(state::select_enabled());
    }
    for &kind in &apply.remove {
        let note = renderers::remove(cache, kind).err().map(|e| format!("not removed: {e}"));
        s.note(kind, note);
    }
    for &kind in &apply.install {
        let total = renderer(kind).bytes().max(1);
        let mut shown = u64::MAX;
        s.note(kind, Some("downloading".into()));
        draw(tty, s);
        let result = renderers::install(cache, renderer(kind), cdn, &mut |p| {
            let note = match p {
                Progress::Waiting => "waiting for another download".to_string(),
                Progress::Downloaded(n) if n * 100 / total != shown => {
                    shown = n * 100 / total;
                    format!("downloading {shown}%")
                }
                _ => return,
            };
            s.note(kind, Some(note));
            draw(tty, s);
        });
        s.note(kind, result.err().map(|e| format!("failed: {e}")));
    }
    s.refresh(States::read(cache), errors(cache));
}

/// The screen: the title, the sections (the cursor's row in reverse) and the keys line.
fn draw(tty: &UnixTty, s: &Screen) {
    draw_padded(tty, "peek: settings", &s.lines(), s.cursor_line());
}

/// Lines drawn from the top of the terminal with a blank row above the title and `PAD` columns free on each side,
/// the line at `cursor` in reverse. Lines too wide are cut; when they do not all fit below the title, the ones around
/// the cursor are drawn (`base::text::rows_shown`). Also the pick list's (`cli::pick`).
pub fn draw_padded(tty: &UnixTty, title: &str, lines: &[String], cursor: usize) {
    let size = tty.size();
    let (cols, rows) = (size.cols as usize, size.rows as usize);
    let pad = " ".repeat(PAD);
    let mut out = format!("\x1b[H\x1b[2J\r\n{pad}{title}\r\n\r\n");
    for i in rows_shown(lines.len(), rows.saturating_sub(3), cursor) {
        let line = take_width(&lines[i], cols.saturating_sub(2 * PAD), false);
        if i == cursor {
            out.push_str(&format!("{pad}\x1b[7m{line}\x1b[0m\r\n"));
        } else {
            out.push_str(&format!("{pad}{line}\r\n"));
        }
    }
    // no line break after the last row drawn: one would scroll the title off a screen the rows fill
    tty.write(out.strip_suffix("\r\n").unwrap_or(&out));
}
