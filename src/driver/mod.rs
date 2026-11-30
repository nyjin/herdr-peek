//! The viewer's neutral driver (`peek viewer`): it runs the core (`core::Viewer`) on the platform's main loop through
//! `base::platform`'s traits, and imports no adapter. Everything runs on the main loop: each event goes to
//! `Viewer::handle` with the time it is handled, and the effects that come back run in order (`execute`). The input
//! thread, the state thread, the font threads and the file watch only post events to it.
use crate::base::ansi;
use crate::base::geom::{Viewport, TERMINAL_BUDGET};
use crate::base::input::{self, Input, Key};
use crate::base::platform::{CopyError, CopyHandler, Payload, Platform, Png, Poster, Tty};
use crate::core::{Effect, Event, Reading, Viewer};
use crate::services::{herdr, renderers, state, theme};
use std::any::Any;
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

thread_local! {
    /// The core and the platform, while `run` runs.
    static VIEWER: RefCell<Option<(Viewer, Platform)>> = const { RefCell::new(None) };
    /// The viewer log (`Effect::Log`): `$PEEK_LOG`, else the session folder's `viewer.log`.
    static LOG: RefCell<Option<File>> = const { RefCell::new(None) };
    /// The shown file's change events (`Effect::Watch`); dropping the guard stops them.
    static WATCHER: RefCell<Option<Box<dyn Any>>> = const { RefCell::new(None) };
    /// What runs as the viewer quits, after the terminal is left (`before_exit`).
    static BEFORE_EXIT: RefCell<Vec<Box<dyn FnOnce()>>> = const { RefCell::new(Vec::new()) };
    /// The dpr the web view was last given (`set_dpr`), 0 before the first.
    static DPR: std::cell::Cell<f64> = const { std::cell::Cell::new(0.0) };
}

/// Run `f` on the main thread as the viewer quits, after the terminal is left and before `process::exit`, which
/// runs no destructor: for what must be let go of first (the X11 and Wayland clipboard, so a clipboard manager can
/// keep the last copy). Call it on the main thread, before `run`.
pub fn before_exit(f: Box<dyn FnOnce()>) {
    BEFORE_EXIT.with(|hooks| hooks.borrow_mut().push(f));
}

/// One line to the viewer log from outside the core (the engine's start, the web view's refusals, the background
/// update): `{"ev": "note", "what": text}`. On the main thread; lines from before `run` opened the log are lost, so
/// post them to the main loop before `run`.
pub fn note(text: &str) {
    log(serde_json::json!({"ev": "note", "what": text}), None);
}

/// The bytes of images the terminal keeps for the pane: `PEEK_IMAGE_BUDGET_MIB` (`var`) mebibytes when it is a positive
/// whole number, else `TERMINAL_BUDGET`, then with what is wrong with a value that was set. It is how a hand test
/// sees a lower resolution on a screen that fits, and how a herdr with another limit is matched.
pub fn image_budget(var: Option<&str>) -> (usize, Option<String>) {
    match var.map(|v| (v, v.trim().parse::<usize>())) {
        None => (TERMINAL_BUDGET, None),
        Some((_, Ok(mib))) if mib > 0 => (mib.saturating_mul(1024 * 1024), None),
        Some((v, _)) => (TERMINAL_BUDGET, Some(format!("not a positive whole number of MiB: {v:?}"))),
    }
}

/// The viewer's clock: the ms since `run` began.
static START: OnceLock<Instant> = OnceLock::new();
/// The terminal, for leaving it (`leave_terminal`).
static TTY: OnceLock<Arc<dyn Tty + Send + Sync>> = OnceLock::new();
/// The terminal's raw-mode guard (`Tty::raw`): `leave_terminal` drops it, from `quit` and from the panic hook, since
/// `process::exit` and a panic inside a main-loop block (an abort) run no destructors.
static RAW: Mutex<Option<Box<dyn Any + Send>>> = Mutex::new(None);

fn now_ms() -> f64 {
    START.get().map(|s| s.elapsed().as_secs_f64() * 1000.0).unwrap_or(0.0)
}

/// Run the viewer pane for the Claude pane `source` on platform `p`; `path`, when given, is shown directly (for
/// trying the viewer outside the link flow). Starts the input thread, and the state thread when no file is given,
/// then runs the main loop, which does not return.
pub fn run(p: Platform, source: &str, path: Option<&Path>) -> io::Result<()> {
    START.get_or_init(Instant::now);
    let sys = p.system.values();
    let base = session_base(source);
    // Timings and errors go to `$PEEK_LOG`, else to `viewer.log` in the session folder (started fresh each run).
    let log = match std::env::var_os("PEEK_LOG") {
        Some(p) => File::options().create(true).append(true).open(p).ok(),
        None => File::create(base.join("viewer.log")).ok(),
    };
    LOG.with(|l| *l.borrow_mut() = log);
    let (budget, bad) = image_budget(std::env::var("PEEK_IMAGE_BUDGET_MIB").ok().as_deref());
    if let Some(bad) = bad {
        self::log(serde_json::json!({"ev": "error", "what": "PEEK_IMAGE_BUDGET_MIB", "error": bad}), None);
    }
    let vp = Viewport { g: p.tty.size(), dpr: sys.dpr, zoom: state::zoom(), doc_h: 0.0, view_top: 0, cell_h_pt: None, budget };
    let mut core = Viewer::new(vp, base, sys.double_click_ms, sys.dark);
    core.density.scales = sys.scales.clone();
    core.density.default_font_pt = sys.default_font_pt;
    let cache = renderers::cache_from_env();
    core.renderers = Some(cache.clone());
    let (main, tty) = (p.main.clone(), p.tty.clone());
    follow_dpr(&p, vp.dpr);
    VIEWER.with(|v| *v.borrow_mut() = Some((core, p)));
    terminal_on(tty.clone());
    dispatch(Event::Start(path.map(Path::to_path_buf)));
    if path.is_none() {
        follow_state(source.to_string(), main.poster());
    }
    let post = main.poster();
    follow_renderers(renderers::stamp(&cache), move |ev| post(Box::new(move || dispatch(ev))));
    update_renderers(cache, main.poster());
    read_input(tty, main.poster());
    main.run();
    Ok(())
}

/// An event goes to the core with the time it is handled, and the effects that answer it run. Never while the core
/// is borrowed: an effect whose answer comes back at once dispatches that answer in its place.
fn dispatch(ev: Event) {
    let now = now_ms();
    let (effects, p) = VIEWER.with(|v| {
        let mut v = v.borrow_mut();
        let (core, p) = v.as_mut().expect("the viewer runs");
        (step(core, p, ev, now), p.clone())
    });
    if !effects.is_empty() {
        execute(&p, effects, dispatch);
    }
}

/// Run `effects` in order through the platform. Answers come back through `post` as events: a script's as
/// `Event::Evaluated` with its reply, a snapshot's as `Event::Snapshotted`, a timer's as `Event::Timer`, a file
/// change as `Event::FileChanged`; a load's start, a copy's result, a measure and a `PointerDone` at once; the
/// fonts from a thread of their own, posted to the main loop. Call this outside any borrow of the core,
/// as `post` may borrow it.
pub fn execute(p: &Platform, effects: Vec<Effect>, post: impl Fn(Event) + Clone + Send + 'static) {
    for effect in effects {
        match effect {
            Effect::Write(s) => p.tty.write(&s),
            Effect::Load { url, marker } => post(Event::LoadStarted { marker, result: p.web.load(&url) }),
            Effect::Eval(js, reply) => {
                let post = post.clone();
                p.web.eval(&js, Box::new(move |answer| post(Event::Evaluated(reply, answer))));
            }
            Effect::Snapshot { rect, out, bg, sink, reply } => {
                let post = post.clone();
                p.web.snapshot(rect, out, bg, sink, Box::new(move |result| post(Event::Snapshotted(reply, result))));
            }
            Effect::Transmit(id, Payload::Shm { name, w, h }) => p.tty.write(&ansi::transmit_shm(id, &name, w, h)),
            Effect::Transmit(id, Payload::Rgb { w, h, bytes }) => {
                p.tty.write(&ansi::transmit_direct_rgb(id, w, h, &bytes))
            }
            // a PNG is a file, not a tile: the core never sends one
            Effect::Transmit(_, Payload::Png(_)) => {}
            Effect::Discard(payload) => p.images.discard(&payload),
            Effect::SetFrame(w, h) => p.web.set_frame(w, h),
            Effect::SetZoom(pct) => p.web.set_zoom(pct),
            Effect::SaveZoom(pct) => {
                let _ = state::set_zoom(pct);
            }
            Effect::After(ms, timer) => {
                let post = post.clone();
                p.main.after(ms, Box::new(move || post(Event::Timer(timer))));
            }
            Effect::CopyText(text) => {
                let result = copy(p.copy_text.as_deref(), text.as_str());
                post(Event::Copied { chars: text.chars().count(), result });
            }
            Effect::CopyPng(path) => {
                let png = Png(path);
                let result = copy(p.copy_image.as_deref(), &png);
                post(Event::PngCopied { path: png.0, result });
            }
            Effect::Open(target) => {
                // the opener waits for its command: never on the main thread
                let opener = p.opener.clone();
                std::thread::spawn(move || {
                    let _ = opener.open(&target);
                });
            }
            Effect::Notify(body) => herdr::notify(&body),
            Effect::OfferDiagrams => {
                std::thread::spawn(|| {
                    let dir = state::state_dir();
                    if state::claim_diagrams_offer(&dir) && herdr::open_diagrams().is_err() {
                        // no herdr to open it in (a viewer outside herdr): the offer waits for one that can
                        state::release_diagrams_offer(&dir);
                    }
                });
            }
            Effect::ReadFonts(id) => read_fonts(p, id, post.clone()),
            Effect::Measure(m) => {
                let reading =
                    Reading { size: p.tty.size(), pixels_known: p.tty.pixel_size_known(), time: p.system.local_time() };
                post(Event::Measured(m, reading))
            }
            Effect::PointerDone => post(Event::PointerDone),
            Effect::Log(line, since) => log(line, since),
            Effect::Watch(path) => watch(p, path, post.clone()),
            Effect::Quit => quit(),
        }
    }
}

/// A copy through `handler`: not available without one, failed with the handler's cause.
fn copy<T: ?Sized>(handler: Option<&dyn CopyHandler<T>>, item: &T) -> Result<(), CopyError> {
    handler.ok_or(CopyError::NotAvailable)?.copy(item).map_err(CopyError::Failed)
}

/// Read Ghostty's code fonts off the main thread, then post them as `Event::FontsRead`.
fn read_fonts(p: &Platform, id: u64, post: impl Fn(Event) + Send + 'static) {
    let poster = p.main.poster();
    std::thread::spawn(move || {
        let t0 = Instant::now();
        let (fonts, font_pt) = theme::read_code_config();
        let ms = t0.elapsed().as_secs_f64() * 1000.0;
        poster(Box::new(move || post(Event::FontsRead { id, fonts, font_pt, ms })));
    });
}

/// One JSON line to the viewer log, with its time `t`; with `(key, t0)` also `key`: the ms from `t0` to now.
fn log(mut line: serde_json::Value, since: Option<(&str, f64)>) {
    let now = now_ms();
    if let Some((key, t0)) = since {
        line[key] = serde_json::json!(now - t0);
    }
    line["t"] = serde_json::json!((now * 10.0).round() / 10.0);
    LOG.with(|f| {
        if let Some(f) = f.borrow_mut().as_mut() {
            let _ = writeln!(f, "{line}");
        }
    });
}

/// Follow `path`'s changes, posted as `Event::FileChanged`, or none: the watch before ends.
fn watch(p: &Platform, path: Option<PathBuf>, post: impl Fn(Event) + Clone + Send + 'static) {
    WATCHER.with(|w| *w.borrow_mut() = None);
    let Some(path) = path else { return };
    let (poster, watched) = (p.main.poster(), path.clone());
    let guard = p.watch.watch(
        &path,
        Box::new(move || {
            let (post, path) = (post.clone(), watched.clone());
            poster(Box::new(move || post(Event::FileChanged(path))));
        }),
    );
    WATCHER.with(|w| *w.borrow_mut() = Some(guard));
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
/// viewer: a main-loop block cannot unwind) leaves the terminal as `quit` does; one on another thread ends only that
/// thread, and the viewer goes on with the terminal as it was.
fn terminal_on(tty: Arc<dyn Tty + Send + Sync>) {
    *RAW.lock().unwrap() = Some(tty.raw());
    let _ = TTY.set(tty.clone());
    let main = std::thread::current().id();
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if std::thread::current().id() == main {
            leave_terminal();
        }
        previous(info);
    }));
    tty.write(&ansi::enter());
}

/// The images and mouse reporting off, the cursor back, the main screen back (`ansi::leave`), then the mode found at
/// start (the guard dropped). Touches no viewer state, so the panic hook can call it whatever was borrowed.
fn leave_terminal() {
    if let Some(tty) = TTY.get() {
        tty.write(&ansi::leave());
    }
    if let Ok(mut raw) = RAW.lock() {
        raw.take();
    }
}

/// One event through the core, at `now`: its effects, and the web view told the pane's dpr when the event changed it,
/// before those effects run (a snapshot among them renders at it). What `dispatch` does under its borrow.
pub fn step(core: &mut Viewer, p: &Platform, ev: Event, now: f64) -> Vec<Effect> {
    let effects = core.handle(ev, now);
    follow_dpr(p, core.vp.dpr);
    effects
}

/// The web view told the pane's dpr when it changed, before the effects that may render at it.
fn follow_dpr(p: &Platform, dpr: f64) {
    if DPR.with(|d| d.replace(dpr)) != dpr {
        p.web.set_dpr(dpr);
    }
}

fn quit() -> ! {
    leave_terminal();
    for hook in BEFORE_EXIT.with(|hooks| std::mem::take(&mut *hooks.borrow_mut())) {
        hook();
    }
    std::process::exit(0)
}

/// Raw input on a thread of its own; parsed input goes to the main loop, a read's inputs in one block. A lone escape
/// that stays alone for 30 ms is the Esc key.
fn read_input(tty: Arc<dyn Tty + Send + Sync>, post: Poster) {
    std::thread::spawn(move || {
        let mut pending: Vec<u8> = Vec::new();
        // Since when the head of `pending` has been an incomplete escape sequence.
        let mut stuck: Option<Instant> = None;
        loop {
            let got = tty.read(30);
            if tty.resized() {
                post(Box::new(|| dispatch(Event::Resized)));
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
                    dispatch(Event::Input(input, t));
                }
            }));
        }
    });
}

/// Follow the renderers' change stamp (`renderers::stamp`): each change of its modification time, checked every
/// 500 ms, posts `Event::RenderersChanged`. A popup's install has no pane to tell, so the stamp is the signal.
pub fn follow_renderers(stamp: PathBuf, post: impl Fn(Event) + Send + 'static) {
    std::thread::spawn(move || {
        let read = || std::fs::metadata(&stamp).and_then(|m| m.modified()).ok();
        let mut last = read();
        loop {
            std::thread::sleep(Duration::from_millis(500));
            let now = read();
            if now != last {
                last = now;
                post(Event::RenderersChanged);
            }
        }
    });
}

/// The automatic update at the start (spec "Updates"): a ticked renderer whose pinned version is not there yet is
/// downloaded in the background, and the result logged in one line; nothing when every ticked one is ready.
fn update_renderers(cache: PathBuf, post: Poster) {
    std::thread::spawn(move || {
        let results = renderers::update_ticked(&cache, &renderers::cdn());
        if results.is_empty() {
            return;
        }
        let parts: Vec<String> = results
            .iter()
            .map(|(kind, r)| match r {
                Ok(()) => format!("{} updated", kind.label()),
                Err(e) => format!("{} not updated: {e}", kind.label()),
            })
            .collect();
        let line = format!("renderers: {}", parts.join("; "));
        post(Box::new(move || note(&line)));
    });
}

/// Watch the source pane's state file and post each new `seq` as `Event::StateChanged`. Its modification time is
/// checked every 30 ms (a click should show at once) and the file is read only when that changes.
fn follow_state(source: String, post: Poster) {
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
                    post(Box::new(move || dispatch(Event::StateChanged { state: st, first })));
                }
            }
            std::thread::sleep(Duration::from_millis(30));
        }
    });
}
