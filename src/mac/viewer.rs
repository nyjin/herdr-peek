//! The viewer pane (`peek viewer`): follows the source pane's state file and hands what happens (keys, mouse
//! reports, the terminal's answers, new states, file changes, the web view's answers) to the core (`core::Viewer`),
//! whose effects `driver::execute` runs. Everything runs on the main queue; an input thread, a state thread and the
//! driver's fetch and font threads only post work to it. The terminal's raw mode, the log file and the file watch
//! stay here until the driver owns the loop (Task 12).
use crate::base::ansi;
use crate::base::geom::Viewport;
use crate::base::input::{self, Input, Key, Mouse};
use crate::base::model::{Item, Mode, ViewState};
use crate::base::platform::Platform;
use crate::core::{Call, Effect, Event, Viewer as Core};
use crate::driver;
use crate::services::{herdr, state};
use objc2::MainThreadMarker;
use std::any::Any;
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

struct Viewer {
    /// The state and its rules (`core::Viewer`).
    core: Core,
    /// The platform's adapters (`base::platform`), built by `run`.
    p: Platform,
    /// The shown file's change events (`FileWatch`); dropping the guard stops them.
    watcher: Option<Box<dyn Any>>,
    log: Option<File>,
}

thread_local! { static V: RefCell<Option<Viewer>> = const { RefCell::new(None) }; }
static START: OnceLock<Instant> = OnceLock::new();

/// Run the effects a core method returned (`driver::execute`); what comes back goes to `on_event`. Never inside
/// `with`: a `Call` runs a viewer function at once.
fn exec(effects: Vec<Effect>) {
    if effects.is_empty() {
        return;
    }
    let p = with(|v| v.p.clone());
    driver::execute(&p, effects, on_event);
}

/// What comes back from the effects goes to the core, which drops what is stale; a call runs its viewer function.
fn on_event(ev: Event) {
    let now = now_ms();
    match ev {
        Event::Evaluated(reply, answer) => exec(with(|v| v.core.replied(reply, answer, now))),
        Event::Timer(timer) => exec(with(|v| v.core.timer(timer, now))),
        Event::Copied { chars, result } => {
            log(serde_json::json!({"ev": "copy", "chars": chars, "ok": result.is_ok()}));
            exec(with(|v| v.core.copied(result, now)));
        }
        Event::LoadStarted { marker, result } => exec(with(|v| v.core.load_started(marker, result, now))),
        Event::Snapshotted(reply, result) => exec(with(|v| v.core.snapshotted(reply, result, now))),
        Event::PngCopied { path, result } => exec(with(|v| v.core.png_copied(path, result, now))),
        Event::Fetched { token, url, fetched } => exec(with(|v| v.core.fetched(token, url, fetched, now))),
        Event::FontsRead { id, fonts, ms } => exec(with(|v| v.core.fonts_read(id, fonts, ms))),
        Event::Measured(m, reading) => exec(with(|v| v.core.measured(m, reading, now))),
        Event::Call(c) => match c {
            Call::PointerDone => exec(with(|v| v.core.pointer_done(now))),
            Call::Quit => quit(),
            Call::Log(mut line, since) => {
                if let Some((key, t0)) = since {
                    line[key] = serde_json::json!(now_ms() - t0);
                }
                log(line);
            }
            Call::Watch(path) => watch(path),
        },
    }
}

/// The terminal's raw-mode guard (`Tty::raw`): `leave_terminal` drops it, from `quit` and from the panic hook, since
/// `process::exit` and a panic inside a main-queue block (an abort) run no destructors.
static RAW: Mutex<Option<Box<dyn Any + Send>>> = Mutex::new(None);

fn with<R>(f: impl FnOnce(&mut Viewer) -> R) -> R {
    V.with(|v| f(v.borrow_mut().as_mut().expect("viewer state")))
}

fn now_ms() -> f64 {
    START.get().map(|s| s.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0)
}

fn out(s: &str) {
    let mut o = io::stdout().lock();
    let _ = o.write_all(s.as_bytes());
    let _ = o.flush();
}

/// One JSON line to the viewer log (`$PEEK_LOG` or the session folder's `viewer.log`).
fn log(mut v: serde_json::Value) {
    v["t"] = serde_json::json!((now_ms() * 10.0).round() / 10.0);
    with(|s| {
        if let Some(f) = s.log.as_mut() {
            let _ = writeln!(f, "{v}");
        }
    });
}

/// `source` is the Claude pane this viewer serves; `path`, when given, is shown directly (for trying the viewer
/// outside the link flow).
pub fn run(source: &str, path: Option<&Path>) -> io::Result<()> {
    START.get_or_init(Instant::now);
    let mtm = MainThreadMarker::new().ok_or_else(|| io::Error::other("the viewer must run on the main thread"))?;
    let p = platform(mtm);
    let sys = p.system.values();
    let base = session_base(source);
    // Timings and errors go to `$PEEK_LOG`, else to `viewer.log` in the session folder (started fresh each run).
    let log = match std::env::var_os("PEEK_LOG") {
        Some(p) => File::options().create(true).append(true).open(p).ok(),
        None => File::create(base.join("viewer.log")).ok(),
    };
    V.with(|v| {
        let vp = Viewport { g: p.tty.size(), dpr: sys.dpr, zoom: state::zoom(), doc_h: 0.0, view_top: 0 };
        let core = Core::new(vp, base, sys.double_click_ms, sys.dark);
        *v.borrow_mut() = Some(Viewer { core, watcher: None, log, p })
    });
    terminal_on();
    exec(with(|v| v.core.start()));
    match path {
        Some(p) => {
            let item = Item { label: p.display().to_string(), path: Some(p.to_path_buf()), url: None, line: None };
            exec(with(|v| v.core.open(item, Mode::Rendered, None)));
        }
        None => {
            out("\x1b[3;3HWaiting for a click in the Claude pane ...");
            follow_state(source.to_string());
        }
    }
    read_input();
    let main = with(|v| v.p.main.clone());
    main.run();
    Ok(())
}

/// The macOS platform: WebKit, the main dispatch queue, AppKit's values, the pasteboard, the Keychain, `notify`, the
/// opener and POSIX shared memory. The application is made first (`MacLoop::new`), before AppKit is asked for values.
fn platform(mtm: MainThreadMarker) -> Platform {
    use super::{clipboard::Pasteboard, keychain::Keychain, main_loop::MacLoop, system::MacSystem, webview::MacWebView};
    use crate::portable::{opener::CommandOpener, watch::NotifyWatch};
    use crate::unix::{shm::ShmTransport, tty::UnixTty};
    let main = Rc::new(MacLoop::new(mtm));
    let images: Rc<dyn crate::base::platform::ImageTransport> = Rc::new(ShmTransport::new());
    Platform {
        web: Rc::new(MacWebView::new(mtm, images.clone())),
        main,
        system: Rc::new(MacSystem::new(mtm)),
        clipboard: Rc::new(Pasteboard),
        tokens: Arc::new(Keychain),
        watch: Rc::new(NotifyWatch),
        opener: Arc::new(CommandOpener::from_env()),
        tty: Arc::new(UnixTty::new(&leave_sequence())),
        images,
    }
}

/// The session folder (`/tmp/peek-<uid>/<project>/<session>`) for the source pane, or a private folder under the
/// temp dir when it cannot be made; `pages/`, `browser/` and `screenshots/` are created in it.
fn session_base(source: &str) -> PathBuf {
    let dir = herdr::pane_get(source).ok().and_then(|p| {
        let project = state::project_name(p.foreground_cwd.as_deref().unwrap_or(&p.cwd));
        let session = p.session_id.unwrap_or_else(|| format!("pane-{}", source.replace(':', "-")));
        state::session_dir(&project, &session).ok()
    });
    let dir = dir.unwrap_or_else(|| std::env::temp_dir().join(format!("peek-{}", std::process::id())));
    for sub in ["pages", "browser", "screenshots"] {
        let _ = std::fs::create_dir_all(dir.join(sub));
    }
    dir
}

/// Raw mode, the alternate screen, a hidden cursor and mouse reporting. A panic on the main thread (it aborts the
/// viewer: a main-queue block cannot unwind) leaves the terminal as `quit` does; one on another thread ends only that
/// thread, and the viewer goes on with the terminal as it was.
fn terminal_on() {
    let raw = with(|v| v.p.tty.raw());
    *RAW.lock().unwrap() = Some(raw);
    let main = std::thread::current().id();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == main {
            leave_terminal();
        }
        previous(info);
    }));
    out(&format!("\x1b[?1049h\x1b[?25l\x1b[2J{}", ansi::MOUSE_ON));
}

/// The images and mouse reporting off, the cursor back, the main screen back, then the mode found at start (the guard
/// dropped). Touches no viewer state, so the panic hook can call it whatever was borrowed.
fn leave_terminal() {
    out(&leave_sequence());
    if let Ok(mut raw) = RAW.lock() {
        raw.take();
    }
}

/// What quitting writes: the images and mouse reporting off, the cursor and the main screen back. The terminal adapter
/// writes it too when a signal's clean quit does not come (`UnixTty::new`).
fn leave_sequence() -> String {
    format!("{}{}\x1b[0 q\x1b[?25h\x1b[?1049l", ansi::delete_all(), ansi::MOUSE_OFF)
}

fn quit() -> ! {
    leave_terminal();
    std::process::exit(0)
}

/// Follow `path`'s changes (the core's `file_changed`), or none: the watch before ends.
fn watch(path: Option<PathBuf>) {
    with(|v| v.watcher = None);
    let Some(path) = path else { return };
    let (post, fw) = with(|v| (v.p.main.poster(), v.p.watch.clone()));
    let watched = path.clone();
    let w = fw.watch(
        &path,
        Box::new(move || {
            let p = watched.clone();
            post(Box::new(move || exec(with(|v| v.core.file_changed(&p)))));
        }),
    );
    with(|v| v.watcher = Some(w));
}

/// The pane changed size (`core::Viewer::resized`).
fn resized() {
    exec(with(|v| v.core.resized(now_ms())));
}

/// A key (`core::Viewer::on_key`).
fn on_key(k: Key, t: f64) {
    let now = now_ms();
    exec(with(|v| v.core.on_key(k, t, now)));
}

/// A mouse report (`core::Viewer::on_mouse`).
fn on_mouse(m: Mouse, t: f64) {
    let now = now_ms();
    exec(with(|v| v.core.on_mouse(m, t, now)));
}

/// An OSC answer from the terminal (`core::Viewer::on_osc`).
fn on_osc(body: String) {
    exec(with(|v| v.core.on_osc(&body)));
}

/// The terminal's device attributes (`core::Viewer::on_attributes`).
fn on_attributes() {
    exec(with(|v| v.core.on_attributes()));
}

/// A new state from the source pane (`core::Viewer::on_state`).
fn on_state(st: ViewState, first: bool) {
    exec(with(|v| v.core.on_state(st, first, now_ms())));
}

/// Raw input on a thread of its own; parsed input goes to the main queue. A lone escape that stays alone for
/// 30 ms is the Esc key.
fn read_input() {
    let (post, tty) = with(|v| (v.p.main.poster(), v.p.tty.clone()));
    std::thread::spawn(move || {
        let mut pending: Vec<u8> = Vec::new();
        // Since when the head of `pending` has been an incomplete escape sequence.
        let mut stuck: Option<Instant> = None;
        loop {
            let got = tty.read(30);
            if tty.resized() {
                post(Box::new(resized));
            }
            // SIGINT, SIGTERM or SIGHUP, or the pane gone: quit as `q` does, which leaves the terminal as it was found
            if tty.interrupted() || tty.closed() {
                post(Box::new(|| quit()));
                return;
            }
            let mut inputs = Vec::new();
            if !got.is_empty() {
                pending.extend_from_slice(&got);
                let (got, used) = input::parse(&pending);
                pending.drain(..used);
                if used > 0 {
                    stuck = None;
                }
                inputs = got;
            } else if pending == [0x1b] {
                pending.clear();
                inputs.push(Input::Key(Key::Esc));
            }
            // A sequence that never ends (an `ESC ]` from Alt+]) must not hold up the input behind it. Answers and
            // mouse reports arrive whole, so 300 ms never cuts a real one; mouse motion keeps bytes coming, so the
            // limit counts from when the head got stuck, not from the last byte.
            if pending.len() < 2 {
                stuck = None;
            } else if stuck.get_or_insert_with(Instant::now).elapsed() >= Duration::from_millis(300) {
                let (got, used) = input::give_up(&pending);
                pending.drain(..used);
                inputs.extend(got);
                stuck = None;
            }
            if inputs.is_empty() {
                continue;
            }
            let t = now_ms();
            post(Box::new(move || {
                for input in inputs {
                    match input {
                        Input::Key(k) => on_key(k, t),
                        Input::Mouse(m) => on_mouse(m, t),
                        Input::Reply(r) => log(serde_json::json!({"ev": "kitty-reply", "reply": r})),
                        Input::Osc(body) => on_osc(body),
                        Input::Attributes => on_attributes(),
                    }
                }
            }));
        }
    });
}

/// Watch the source pane's state file and act on each new `seq`. Its modification time is checked every 30 ms
/// (a click should show at once) and the file is read only when that changes.
fn follow_state(source: String) {
    let post = with(|v| v.p.main.poster());
    std::thread::spawn(move || {
        let path = state::state_file(&source, ".json");
        let mut last: Option<u128> = None;
        let mut stamp = None;
        loop {
            let now = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
            if now == stamp && last.is_some() {
                std::thread::sleep(Duration::from_millis(30));
                continue;
            }
            stamp = now;
            if let Some(st) = state::read_state(&source) {
                if last != Some(st.seq) {
                    let first = last.is_none();
                    last = Some(st.seq);
                    post(Box::new(move || on_state(st, first)));
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    });
}
