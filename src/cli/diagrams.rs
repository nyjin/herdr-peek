//! `peek diagrams`: turn diagram renderers on and off. With no option, the screen (`services::diagram_screen`) on this
//! terminal; `--open` opens it in a herdr popup; `--install <id>…` downloads each renderer with its progress drawn,
//! `--remove <id>…` removes them. The store is `services::renderers`'.
use crate::base::input::{self, Input, Key};
use crate::base::platform::Tty;
use crate::services::diagram_screen::{Apply, Screen, ScreenKey};
use crate::services::{herdr, state};
use crate::services::renderers::{self, renderer, Kind, Progress, States};
use crate::unix::tty::UnixTty;
use std::io;
use std::path::Path;

/// The kinds `names` name (`Kind::id`), or the first name that is none.
pub fn kinds(names: &[String]) -> Result<Vec<Kind>, String> {
    names.iter().map(|n| Kind::from_id(n).ok_or_else(|| n.clone())).collect()
}

/// `peek diagrams --install <kinds>`: each downloaded in turn; the first failure stops it, naming the renderer.
pub fn install(kinds: &[Kind]) -> io::Result<()> {
    let cache = renderers::cache_from_env();
    let cdn = renderers::cdn();
    for &kind in kinds {
        install_drawn(&cache, kind, &cdn)
            .map_err(|e| io::Error::new(e.kind(), format!("{} renderer: {e}", kind.label())))?;
    }
    Ok(())
}

/// `peek diagrams --remove <kinds>`.
pub fn remove(kinds: &[Kind]) -> io::Result<()> {
    let cache = renderers::cache_from_env();
    for &kind in kinds {
        renderers::remove(&cache, kind)?;
        eprintln!("peek: {} renderer removed", kind.label());
    }
    Ok(())
}

/// One renderer installed with its progress drawn on stderr, as Chrome's download is.
pub fn install_drawn(cache: &Path, kind: Kind, cdn: &str) -> io::Result<()> {
    use indicatif::{ProgressBar, ProgressStyle};
    let r = renderer(kind);
    let bar = ProgressBar::new(r.bytes());
    let template = "  [{bar:28}] {percent:>3}%  {binary_bytes}/{binary_total_bytes}  {binary_bytes_per_sec}";
    if let Ok(style) = ProgressStyle::with_template(template) {
        bar.set_style(style.progress_chars("\u{2588}\u{2588}\u{2591}"));
    }
    eprintln!("peek: downloading the {} renderer {} \u{b7} {}", kind.label(), r.version, indicatif::BinaryBytes(r.bytes()));
    let result = renderers::install(cache, r, cdn, &mut |p| match p {
        Progress::Waiting => bar.println("  another peek is downloading; waiting\u{2026}"),
        Progress::Downloaded(n) => bar.set_position(n),
        Progress::File { .. } | Progress::Done(_) => {}
    });
    bar.finish_and_clear();
    if result.is_ok() {
        eprintln!("  done");
    }
    result
}

/// `peek diagrams --open`, the herdr action: the screen in a popup over the current tab; an older herdr that knows no
/// popup gets it as an overlay.
pub fn open() -> io::Result<()> {
    herdr::open_diagrams()
}

/// What the screen writes when it ends: the cursor shown, the main screen back.
const LEAVE: &str = "\x1b[?25h\x1b[?1049l";

/// Why each renderer's last automatic update failed.
fn errors(cache: &Path) -> [Option<String>; 4] {
    Kind::ALL.map(|k| renderers::last_error(cache, k))
}

/// `peek diagrams`: the screen, in raw mode on this terminal, until `q`, Escape or the pane's end.
pub fn screen() -> io::Result<()> {
    let cache = renderers::cache_from_env();
    let cdn = renderers::cdn();
    // whoever has seen the screen needs no viewer to offer it
    state::mark_diagrams_offered(&state::state_dir());
    let tty = UnixTty::new(LEAVE);
    let _raw = tty.raw();
    tty.write("\x1b[?1049h\x1b[?25l");
    let mut s = Screen::new(States::read(&cache), errors(&cache));
    let mut buf: Vec<u8> = Vec::new();
    while !s.closed() && !tty.closed() && !tty.interrupted() {
        draw(&tty, &s);
        let got = tty.read(250);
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

/// What Enter asked for, each renderer's progress or failure on its row.
fn run_apply(tty: &UnixTty, s: &mut Screen, cache: &Path, cdn: &str, apply: Apply) {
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

/// The screen, from the top of the terminal: the title, the rows (the cursor's in reverse) and the keys line.
fn draw(tty: &UnixTty, s: &Screen) {
    let cols = tty.size().cols as usize;
    let mut out = String::from("\x1b[H\x1b[2J  peek: diagrams\r\n\r\n");
    for (i, line) in s.lines().iter().enumerate() {
        let line: String = line.chars().take(cols.saturating_sub(3)).collect();
        if i == s.cursor() {
            out.push_str(&format!("  \x1b[7m{line}\x1b[0m\r\n"));
        } else {
            out.push_str(&format!("  {line}\r\n"));
        }
    }
    tty.write(&out);
}
