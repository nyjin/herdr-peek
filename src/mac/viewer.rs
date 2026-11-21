//! The viewer pane (`peek viewer`): follows the source pane's state file, builds each item's page, renders it in
//! the hidden WebKit view and shows it as Kitty tiles below a one-row top bar. Everything runs on the main queue;
//! an input thread and a state thread only post work to it.
use crate::base::geom::{self, Viewport};
use crate::base::input::{self, Gesture, Input, Key, Mouse, MouseKind};
use crate::base::model::{self, Action, Item, Mode, SelOp, ViewState};
use crate::base::platform::{MainLoop, Payload, Platform, Sink};
use crate::base::{ansi, text};
use crate::core::choices;
use crate::core::ext::NOTCH;
use crate::core::history::Place;
use crate::core::last_row::Owner;
use crate::core::lock::{Lock, Next, RelayoutReq};
use crate::core::pointer::Job;
use crate::core::row1;
use crate::core::{Call, Effect, Event, Viewer as Core, FIRST_ROW};
use crate::driver::{self, web};
use crate::services::fetch::{self, Endpoints};
use crate::services::overlay::{self, StripView};
use crate::services::page::{self, Doc, PageOptions};
use crate::services::theme;
use crate::services::{herdr, script, state, widgets};
use objc2::MainThreadMarker;
use std::any::Any;
use std::cell::RefCell;
use std::fs::File;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

const BAR_ROW: u16 = 1;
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

thread_local! {
    /// The platform's main loop, for `after`: callable inside `with` too.
    static MAIN: RefCell<Option<Rc<dyn MainLoop>>> = const { RefCell::new(None) };
}

/// Run `f` on the main loop after `ms` milliseconds.
fn after(ms: u64, f: impl FnOnce() + 'static) {
    let main = MAIN.with(|m| m.borrow().clone()).expect("the main loop");
    main.after(ms, Box::new(f));
}

/// Run `js` in the web view and hand its result to `done`.
fn eval(js: &str, done: impl FnOnce(Option<String>) + 'static) {
    let web = with(|v| v.p.web.clone());
    web.eval(js, Box::new(done));
}

/// Run the effects a core method returned (`driver::execute`); what comes back goes to `on_event`. Never inside
/// `with`: a `Call` runs a viewer function at once.
fn exec(effects: Vec<Effect>) {
    if effects.is_empty() {
        return;
    }
    let p = with(|v| v.p.clone());
    driver::execute(&p, effects, on_event);
}

/// What comes back from the effects: a script's answer and a timer go to the core, which drops a stale one; a call
/// runs its viewer function.
fn on_event(ev: Event) {
    match ev {
        Event::Evaluated(reply, answer) => exec(with(|v| v.core.replied(reply, answer, now_ms()))),
        Event::Timer(timer) => exec(with(|v| v.core.timer(timer, now_ms()))),
        Event::Call(c) => match c {
            Call::Draw(t) => draw(t),
            Call::Scroll(rows, t) => scroll(rows, t),
            Call::Open { item, mode, keep_top } => open(item, mode, keep_top),
            Call::Reload { place, token } => reload(place, token),
            Call::Zoom(action) => zoom(move |z| row1::zoom_for(action, z).unwrap_or(z)),
            Call::Screenshot => screenshot(),
            Call::Browser => browser(),
            Call::HistoryChanged => history_changed(),
            Call::Job(j) => job(j),
            Call::Quit => quit(),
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
    MAIN.with(|m| *m.borrow_mut() = Some(p.main.clone()));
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
    ask_terminal(|| {});
    apply_geometry();
    draw_bar();
    with(|v| v.p.web.set_zoom(v.core.vp.zoom));
    match path {
        Some(p) => open(Item { label: p.display().to_string(), path: Some(p.to_path_buf()), url: None, line: None }, Mode::Rendered, None),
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

/// Re-measure the pane and size the web view: as wide as the pane, as tall as one tile.
fn apply_geometry() {
    let g = with(|v| v.p.tty.size());
    with(|v| {
        v.core.vp.g = g;
        let (w, h) = v.core.vp.frame_pt();
        v.p.web.set_frame(w, h);
    });
    log(serde_json::json!({"ev": "measure", "cols": g.cols, "rows": g.rows, "cell": [g.cell_w, g.cell_h]}));
}

/// Row 1 (`core::Viewer::draw_bar`).
fn draw_bar() {
    exec(with(|v| v.core.draw_bar()));
}

fn page_options(v: &Viewer, line: Option<u32>) -> PageOptions {
    PageOptions { theme: v.core.theme.theme.clone(), font_px: v.core.vp.font_px(), mode: v.core.doc.mode, line }
}

fn background(v: &Viewer) -> [u8; 3] {
    let b = v.core.theme.theme.base;
    [b.0, b.1, b.2]
}

/// Ask the terminal for its colours (herdr answers with the outer terminal's) and read Ghostty's font, then build the
/// page theme and run `then`. Only at start and on reload: a theme change while the viewer is open is not followed.
/// A query already in flight takes `then` along; when it is done is `theme::Asker`'s rule, with a 300 ms deadline.
fn ask_terminal(then: impl FnOnce() + 'static) {
    let id = with(|v| v.core.theme.ask(Box::new(then)));
    let Some(id) = id else { return };
    out(&ansi::color_query());
    let post = with(|v| v.p.main.poster());
    std::thread::spawn(move || {
        let t0 = now_ms();
        let fonts = theme::read_code_fonts();
        let ms = now_ms() - t0;
        post(Box::new(move || {
            log(serde_json::json!({"ev": "fonts", "id": id, "ms": ms, "fonts": fonts}));
            // Read after the deadline: the theme built without them takes them now, so later pages show them.
            with(|v| v.core.theme.fonts(id, fonts));
            finish_asking(None);
        }));
    });
    after(300, move || finish_asking(Some(id)));
}

fn on_osc(body: String) {
    // An answer with no query in flight (late, or not asked for) changes nothing.
    if with(|v| v.core.theme.asker.query.answer(&body)) {
        finish_asking(None);
    }
}

fn on_attributes() {
    with(|v| v.core.theme.asker.query.attributes());
    finish_asking(None);
}

/// Build the theme once the query in flight is done, or when `deadline` names it (its 300 ms are up): fonts not read
/// by then stay as they were until they come.
fn finish_asking(deadline: Option<u64>) {
    let done = with(|v| {
        let built = v.core.theme.finish(deadline)?;
        Some((built, v.core.theme.theme.dark, v.core.theme.theme.code_fonts.clone()))
    });
    let Some((built, dark, fonts)) = done else { return };
    log(serde_json::json!({"ev": "theme", "answered": built.answered, "dark": dark, "fonts": fonts}));
    for f in built.waiters {
        f();
    }
}

/// Clear the page area and say something there (`core::Viewer::message`).
fn message(lines: &[String]) {
    exec(with(|v| v.core.message(lines)));
}

/// Show `item`: build its page (fetching a link first), load it, draw it. `keep_top` puts the view back where it
/// was (reload, back, file changes).
fn open(item: Item, mode: Mode, keep_top: Option<u64>) {
    let token = with(|v| v.core.doc.begin_open());
    open_when_measured(item, mode, keep_top, token, 0);
}

/// The page's font size comes from the cell size, which herdr reports a moment after the pane starts: wait for
/// it (up to a second) before the first page is built.
/// `token` is the open's (`Document::begin_open`): a later open or the list, asked for while it waits, makes it stale.
fn open_when_measured(item: Item, mode: Mode, keep_top: Option<u64>, token: u64, tries: u32) {
    if with(|v| v.core.doc.asked != token) {
        return;
    }
    if (!with(|v| v.p.tty.pixel_size_known()) || with(|v| v.core.theme.asker.query.in_flight())) && tries < 20 {
        return after(50, move || open_when_measured(item, mode, keep_top, token, tries + 1));
    }
    // The size may have arrived since the viewer measured at start: measure again before building the page.
    if with(|v| v.core.vp.g != v.p.tty.size()) {
        apply_geometry();
        draw_bar();
    }
    open_now(item, mode, keep_top);
}

fn open_now(item: Item, mode: Mode, keep_top: Option<u64>) {
    let name = with(|v| {
        v.core.doc.loaded = false;
        v.core.doc.mode = mode;
        v.core.doc.item = Some(item.clone());
        v.core.doc.title = v.core.doc.file_name(&item.label);
        choices::page_opens(&mut v.core.choices, &mut v.core.doc, keep_top);
        v.core.row1.close_find();
        v.watcher = None;
        v.core.doc.title.clone()
    });
    draw_bar();
    if keep_top.is_none() {
        message(&[format!("Loading {name} ...")]);
    }
    if let Some(path) = item.path.clone() {
        let opts = with(|v| page_options(v, item.line));
        let built = page::build(&Doc::File(path.clone()), &opts);
        let (watched, post, watch) = (path.clone(), with(|v| v.p.main.poster()), with(|v| v.p.watch.clone()));
        let w = watch.watch(
            &path,
            Box::new(move || {
                let p = watched.clone();
                post(Box::new(move || file_changed(&p)));
            }),
        );
        with(|v| v.watcher = Some(w));
        return match built {
            Ok(html) => load_page(html),
            Err(e) => message(&[format!("Cannot show {}: {e}", path.display())]),
        };
    }
    let Some(url) = item.url.clone() else { return message(&["Nothing to show".into()]) };
    fetch_link(url, false);
}

/// Fetch a GitHub PR link off the main thread, then show it (an error page when it fails). The cache makes its own
/// folder, private, when it stores a page.
fn fetch_link(url: String, fresh: bool) {
    let cache = fetch::cache::links_dir();
    // the open the fetch is for: a later open or the list, asked for before it is done, makes it stale
    let token = with(|v| v.core.doc.asked);
    let (tokens, post) = with(|v| (v.p.tokens.clone(), v.p.main.poster()));
    std::thread::spawn(move || {
        let t = model::classify(&url);
        let fetched = match fetch::fetch(&t, &*tokens, &cache, fresh, &Endpoints::default()) {
            Ok(f) => f,
            Err(e) => fetch::error_page(&e, &t),
        };
        post(Box::new(move || {
            if with(|v| v.core.doc.asked != token) {
                return;
            }
            // the bar names the issue, page or PR rather than the last part of its address
            with(|v| v.core.doc.title = fetched.title.clone());
            draw_bar();
            let opts = with(|v| page_options(v, None));
            match page::build(&Doc::Fetched(fetched), &opts) {
                Ok(html) => load_page(html),
                Err(e) => message(&[format!("Cannot show {url}: {e}")]),
            }
        }));
    });
}

/// Write `html` as the next page file and load it.
fn load_page(html: String) {
    let (pages, marker) = with(|v| {
        let marker = crate::core::begin_page(&mut v.core.doc, &mut v.core.tiles);
        (v.core.doc.base.join("pages"), marker)
    });
    let file = pages.join(format!("{marker}.html"));
    if let Err(e) = std::fs::write(&file, html) {
        return message(&[format!("Cannot write {}: {e}", file.display())]);
    }
    if let Some(old) = with(|v| v.core.doc.page_file.replace(file.clone())) {
        let _ = std::fs::remove_file(old);
    }
    let t0 = now_ms();
    let p = with(|v| v.p.clone());
    web::load_and_wait(&p, &page::page_url(&file, marker), marker, move |res| match res {
        Ok(info) => {
            if with(|v| v.core.doc.marker != marker) {
                return;
            }
            with(|v| {
                v.core.vp.doc_h = info.doc_h;
                v.core.doc.loaded = true;
                v.core.doc.loaded_at = now_ms();
                // the new page's layout: no tile captured while it loaded is its
                v.core.tiles.invalidate();
                v.core.vp.view_top = v.core.doc.keep_top.take().unwrap_or(v.core.vp.row_at(info.top_hint));
                // pointer scripts, the status row and the selection were about the page that went
                v.core.pointer.jobs.clear();
                v.core.last.status = None;
                v.core.sel.clear();
            });
            log(serde_json::json!({"ev": "loaded", "ms": now_ms() - t0, "doc_h": info.doc_h}));
            message(&[]);
            draw(now_ms());
            watch_images(marker, 0, false);
        }
        Err(e) => message(&[e]),
    });
}

/// The shown file changed on disk: show it again where the reader was; a removed file keeps its last picture.
fn file_changed(path: &Path) {
    if with(|v| v.core.doc.item.as_ref().and_then(|i| i.path.as_deref()) != Some(path)) {
        return;
    }
    if !path.exists() {
        with(|v| v.core.doc.title = "File was removed".into());
        return draw_bar();
    }
    if let Some(place) = with(|v| Place::current(&v.core.doc, &v.core.vp)) {
        open(place.item, place.mode, Some(place.top));
    }
}

/// Images that finish after the first capture: once none is pending, capture the tiles again.
fn watch_images(marker: u64, tries: u32, had_pending: bool) {
    if tries > 40 || with(|v| v.core.doc.marker != marker) {
        return;
    }
    eval(&script::images_pending(), move |s| {
        let pending: u64 = script::decode(s).unwrap_or(0);
        if pending > 0 {
            return after(250, move || watch_images(marker, tries + 1, true));
        }
        if had_pending && with(|v| v.core.doc.marker == marker) {
            invalidate();
            // the images moved the text: the selection's rectangles are asked for again, as after a re-layout
            refresh_selection();
            draw(now_ms());
        }
    });
}

/// Drop every tile (new layout, new images); the screen keeps its picture until the next draw replaces it.
fn invalidate() {
    with(|v| v.core.tiles.invalidate());
}

/// Put the view on screen, capturing missing tiles first. Requests while a capture, a screenshot or a relayout holds
/// the lock are folded into one, drawn when it is let go; a pointer script holding it lets the ready tiles be placed,
/// and a missing tile waits for it (its capture would scroll the view).
fn draw(t_key: f64) {
    let go = with(|v| {
        if !v.core.doc.loaded || !matches!(v.core.gate.lock, Lock::Free | Lock::Pointer) {
            v.core.tiles.dirty = true;
            return false;
        }
        v.core.vp.view_top = v.core.vp.view_top.min(v.core.vp.max_top(v.core.last.scroll_rows(&v.core.vp.g)));
        true
    });
    if !go {
        return;
    }
    let plan = with(|v| {
        let (vp, rows) = (v.core.vp, v.core.view_rows());
        v.core.tiles.plan(&vp, rows, FIRST_ROW)
    });
    if let Some(tile) = plan.capture {
        let taken = with(|v| {
            let taken = v.core.gate.try_take(Lock::Capture(tile));
            v.core.tiles.dirty |= !taken;
            taken
        });
        if !taken {
            return;
        }
        return capture(tile, move |_| {
            release();
            draw(t_key);
            next_job();
        });
    }
    let mut s = String::new();
    let (shown, captured) = with(|v| {
        for gone in &plan.unplace {
            s.push_str(&ansi::unplace(*gone));
        }
        let w = v.core.vp.width_px();
        for (_, p) in &plan.place {
            s.push_str(&ansi::place(p, w, v.core.vp.g.cell_h));
        }
        // the selection over the tiles, on the rows they show
        let rows = plan.place.iter().map(|(_, p)| p.rows).sum();
        let (top, cell_h) = (v.core.vp.view_top, v.core.vp.g.cell_h);
        let view = StripView { top, rows, first_screen_row: FIRST_ROW, width: w, cell_h };
        let color = overlay::selection_color(v.core.theme.theme.base);
        s.push_str(&v.core.sel.strips.update(&v.core.sel.rects, view, color));
        let (last_row, cols) = (v.core.vp.g.rows, v.core.vp.g.cols);
        match (v.core.last.owner(v.core.pointer.gestures.held()), &v.core.last.toast, &v.core.last.status) {
            (Owner::Toast, Some(toast), _) => s.push_str(&widgets::render_toast(&toast.text, last_row, cols)),
            // `status_text` leaves out the pill's two padding columns
            (Owner::Status, _, Some(href)) => {
                let shown = text::status_text(href, (cols as usize).saturating_sub(2));
                s.push_str(&widgets::render_status(&shown, last_row))
            }
            _ => {}
        }
        // placing tiles moves the cursor: put it back in the find field (or keep it hidden)
        s.push_str(&ansi::caret(v.core.row1.caret));
        (v.core.vp.view_top, v.core.tiles.ready.len())
    });
    out(&s);
    log(serde_json::json!({"ev": "draw", "top": shown, "tiles": plan.place.len(), "ready": captured, "key_to_written": now_ms() - t_key}));
    let again = with(|v| std::mem::replace(&mut v.core.tiles.dirty, false));
    if again {
        after(0, move || draw(t_key));
    } else {
        after(40, prefetch);
    }
}

/// Capture tile `tile` of the current layout and transmit it; `done(ok)` afterwards.
fn capture(tile: u64, done: impl FnOnce(bool) + 'static) {
    let (p, generation, top_css, w, h, bg) = with(|v| {
        (
            v.p.clone(),
            v.core.tiles.generation,
            v.core.vp.tile_top_css(tile),
            v.core.vp.width_px(),
            v.core.vp.tile_rows() * v.core.vp.g.cell_h,
            background(v),
        )
    });
    let t0 = now_ms();
    let images = p.images.clone();
    web::capture_band(&p, top_css, None, (w, h), bg, Sink::Tile, move |res| {
        let current = with(|v| v.core.tiles.generation == generation);
        let id = geom::image_id(generation, tile);
        let ok = match res {
            Ok(Payload::Shm { name, w, h }) if current => {
                out(&ansi::transmit_shm(id, &name, w, h));
                with(|v| v.core.tiles.ready.insert(tile));
                true
            }
            Ok(Payload::Rgba { w, h, bytes }) if current => {
                out(&ansi::transmit_direct(id, w, h, &bytes));
                with(|v| v.core.tiles.ready.insert(tile));
                true
            }
            Ok(payload) => {
                // A newer layout replaced this one while capturing: the terminal never reads it, so free it.
                images.discard(&payload);
                false
            }
            Err(e) => {
                log(serde_json::json!({"ev": "error", "what": "capture", "error": e}));
                false
            }
        };
        log(serde_json::json!({"ev": "capture", "tile": tile, "ms": now_ms() - t0, "bytes": w as u64 * h as u64 * 4}));
        done(ok)
    });
}

/// While idle (nothing holds the lock), capture the tiles around the view (a screen above, two below) and free the
/// ones far away. Not while the button is held: the release starts it again.
fn prefetch() {
    let todo = with(|v| {
        // while the button is held its captures would hold the selection's scripts back
        if v.core.gate.lock != Lock::Free || !v.core.doc.loaded || v.core.pointer.gestures.held() {
            return None;
        }
        let (vp, rows) = (v.core.vp, v.core.view_rows());
        let plan = v.core.tiles.prefetch(&vp, rows);
        let generation = v.core.tiles.generation;
        let s: String = plan.evict.iter().map(|x| ansi::delete_image(geom::image_id(generation, *x))).collect();
        if !s.is_empty() {
            out(&s);
        }
        plan.capture.filter(|tile| v.core.gate.try_take(Lock::Capture(*tile)))
    });
    if let Some(tile) = todo {
        capture(tile, |_| {
            release();
            let dirty = with(|v| std::mem::replace(&mut v.core.tiles.dirty, false));
            if dirty {
                draw(now_ms());
            } else {
                after(10, prefetch);
            }
            next_job();
        });
    }
}

fn scroll(rows: i64, t_key: f64) {
    with(|v| {
        let max_top = v.core.vp.max_top(v.core.last.scroll_rows(&v.core.vp.g)) as i64;
        v.core.vp.view_top = (v.core.vp.view_top as i64 + rows).clamp(0, max_top.max(0)) as u64;
    });
    draw(t_key);
}

/// The pane changed size: keep the element at the top of the screen at the top (a relayout).
fn resized() {
    if !with(|v| v.core.doc.loaded) {
        apply_geometry();
        draw_bar();
        return;
    }
    request_relayout(RelayoutReq { zoom: None, resize: true });
}

/// Ask for a relayout. It starts now when nothing holds the lock; else it waits, merged with the others asked for
/// meanwhile (a resize stays asked for, the latest zoom wins), and the holder's release starts it.
fn request_relayout(req: RelayoutReq) {
    let next = with(|v| {
        v.core.gate.request_relayout(req);
        v.core.gate.start()
    });
    start_next(next);
}

/// Start what the lock let through (`Gate::start`, `Gate::release`): the relayout or the screenshot that waited.
fn start_next(next: Option<Next>) {
    match next {
        Some(Next::Relayout(req)) => start_relayout(req),
        Some(Next::Shot) => start_shot(),
        None => {}
    }
}

/// The holder lets go of the lock, and what waited in it starts. Every holder calls this when its work ends, failed
/// or not; captures and pointer scripts do not wait in the lock, so the caller tries them again (`draw`, `prefetch`,
/// `next_job`).
fn release() {
    start_next(with(|v| v.core.gate.release()));
}

/// A relayout the lock let through. It holds the lock from its scroll-and-anchor to its restore (`relayout`): read
/// the element at the top of the screen, apply the new pane size and zoom, wait for the page's new width.
fn start_relayout(req: RelayoutReq) {
    if !with(|v| v.core.doc.loaded && !v.core.choices.standing()) {
        // the page went (a load, the list) while the relayout waited: the size and zoom apply now, and the next page is
        // laid out with them
        if req.resize {
            apply_geometry();
        }
        with(|v| apply_zoom(v, req));
        draw_bar();
        release();
        return next_job();
    }
    let (top_css, fallback, marker) = with(|v| {
        // the page is still at the old size and zoom while the anchor is read
        let top_css = v.core.vp.rows_to_css(v.core.vp.view_top);
        let fallback = match req.resize {
            true => Fallback::Scale { top: v.core.vp.view_top, rows: v.core.vp.doc_rows() },
            false => Fallback::Keep,
        };
        (top_css, fallback, v.core.doc.marker)
    });
    let t0 = now_ms();
    eval(&script::scroll_anchor(top_css), move |anchor| {
        if req.resize {
            apply_geometry();
        }
        let (p, inner) = with(|v| {
            // until now every conversion used the zoom the page still had
            apply_zoom(v, req);
            // with page zoom the page's own width is the frame width divided by the zoom
            (v.p.clone(), v.core.vp.inner_width())
        });
        web::wait_width(&p, inner, move |doc_h| {
            if relayout_stale(marker) {
                return;
            }
            with(|v| v.core.vp.doc_h = doc_h);
            relayout(anchor, fallback, marker, t0);
        });
    });
}

/// A relayout's zoom takes effect in the viewport and the web view together (decision 3), in the lock's order: the
/// only place either changes after start-up.
fn apply_zoom(v: &mut Viewer, req: RelayoutReq) {
    if let Some(z) = req.apply_zoom(&mut v.core.vp) {
        v.p.web.set_zoom(z);
    }
}

/// A relayout begun for page epoch `marker` finds the list or another page in its place (decision 8): it leaves the
/// view, the screen and the list's text alone, lets go of the lock and runs what is owed. True then.
fn relayout_stale(marker: u64) -> bool {
    if with(|v| v.core.doc.marker == marker) {
        return false;
    }
    release();
    // a page that finished loading meanwhile found the lock held and left its draw owed; under the list this only
    // marks it owed
    draw(now_ms());
    next_job();
    true
}

/// Where a relayout puts the view when the anchored element is gone.
#[derive(Clone, Copy)]
enum Fallback {
    /// Where it was (a zoom alone).
    Keep,
    /// At the same share of the document (a resize, with or without a zoom): row `top` of the `rows` rows before.
    Scale { top: u64, rows: u64 },
}

/// A key's, an item's or a herdr action's action (`core::Viewer::act`).
fn act(action: Action) {
    exec(with(|v| v.core.act(action)));
}

/// A reload, its open token taken at the press (`core::Viewer::act`): read the terminal's colours and Ghostty's font
/// again, then open `place` again, unless an open or the list asked for meanwhile made the token stale (decision 8).
fn reload(place: Option<Place>, token: Option<u64>) {
    ask_terminal(move || {
        let (Some(place), Some(token)) = (place, token) else { return };
        if with(|v| v.core.doc.asked != token) {
            return;
        }
        match place {
            Place { item, top, .. } if item.path.is_none() && item.url.is_some() => {
                // fetched again without `open_now`: the list, if it stood, is done as well (decision 9)
                with(|v| choices::page_opens(&mut v.core.choices, &mut v.core.doc, Some(top)));
                fetch_link(item.url.unwrap(), true)
            }
            p => open(p.item, p.mode, Some(p.top)),
        }
    })
}

/// Change the page zoom, keep the element at the top of the screen at the top (a relayout), remember the zoom. A press
/// steps from the zoom asked for last, which a relayout may not have applied yet. Under the choice list it is a
/// relayout too: it merges with one already asked for, and `start_relayout` only applies the zoom, for the next page.
fn zoom(f: impl FnOnce(u32) -> u32) {
    let (old, loaded, listed) =
        with(|v| (v.core.gate.zoom_asked().unwrap_or(v.core.vp.zoom), v.core.doc.loaded, v.core.choices.standing()));
    let new = f(old);
    if old == new || !(loaded || listed) {
        return;
    }
    let _ = state::set_zoom(new);
    request_relayout(RelayoutReq { zoom: Some(new), resize: false });
}

/// The end of a re-layout (a resize or a zoom; the page has its new width): put the anchored element back at the top
/// (else as `fallback` says), drop the tiles and draw.
fn relayout(anchor: Option<String>, fallback: Fallback, marker: u64, t0: f64) {
    eval(&script::restore(anchor.as_deref().unwrap_or("null")), move |y| {
        if relayout_stale(marker) {
            return;
        }
        with(|v| {
            v.core.vp.view_top = match (script::decode::<f64>(y), fallback) {
                (Some(y), _) => v.core.vp.row_nearest(y),
                (None, Fallback::Keep) => v.core.vp.view_top,
                (None, Fallback::Scale { top, rows }) if rows > 0 => top * v.core.vp.doc_rows() / rows,
                (None, Fallback::Scale { .. }) => 0,
            };
        });
        invalidate();
        message(&[]);
        draw_bar();
        log(serde_json::json!({"ev": "relayout", "ms": now_ms() - t0}));
        // done with the view: what waited for the lock starts, and the selection's script may run
        release();
        refresh_selection();
        draw(t0);
    });
}

/// After a re-layout the selection's rectangles are stale: ask the page for them again. Until the answer the
/// selection is not drawn, so it never shows at its old place over the new layout.
fn refresh_selection() {
    if with(|v| v.core.sel.begin_refresh()) {
        job(Job::Sel(SelOp::Rects));
    }
}

/// The screen as a PNG under `screenshots/`, copied to the clipboard; a toast says where it went. It holds the lock
/// from its line probe to its snapshot: it waits its turn behind whatever holds it (the scrolls would mix), each
/// request its own screenshot, and nothing else scrolls the view until it is taken.
fn screenshot() {
    let next = with(|v| {
        if !v.core.doc.loaded {
            return None;
        }
        v.core.gate.request_shot();
        v.core.gate.start()
    });
    start_next(next);
}

/// A screenshot the lock let through.
fn start_shot() {
    if !with(|v| v.core.doc.loaded) {
        // the page went while the screenshot waited (on main the waiting screenshot gave up then too)
        release();
        return next_job();
    }
    let (top_css, h_css, doc) = with(|v| {
        let doc = v.core.doc.file_name("");
        (v.core.vp.rows_to_css(v.core.vp.view_top), v.core.vp.rows_to_css(v.core.view_rows() as u64), doc)
    });
    eval(&script::top_source_line(top_css), move |line| {
        let line = script::decode::<Option<String>>(line).flatten();
        let stamp = timestamp();
        let name = match line {
            Some(n) => format!("{stamp}-{doc}-L{n}.png"),
            None => format!("{stamp}-{doc}.png"),
        };
        let (p, path) = with(|v| (v.p.clone(), v.core.doc.base.join("screenshots").join(name.replace('/', "_"))));
        let shown = path.clone();
        let (clipboard, bg) = (p.clipboard.clone(), with(|v| background(v)));
        web::capture_band(&p, top_css, Some(h_css), (0, 0), bg, Sink::Png(path), move |res| {
            release();
            match res {
                Ok(_) => {
                    let copied = clipboard.copy_png(&shown).is_ok();
                    let (head, tail) = ("\u{25cf} Screenshot saved to ", if copied { " \u{b7} copied to clipboard" } else { "" });
                    let room = with(|v| v.core.vp.g.cols as usize).saturating_sub(2 + text::display_width(head) + text::display_width(tail));
                    toast(format!("{head}{}{tail}", text::shorten_path(&shown.to_string_lossy(), room)));
                    log(serde_json::json!({"ev": "screenshot", "path": shown}));
                }
                Err(e) => toast(format!("\u{2715} Screenshot failed: {e}")),
            }
            next_job();
        });
    });
}

/// A toast for 5 s (`core::Viewer::toast`).
fn toast(text: String) {
    exec(with(|v| v.core.toast(text, now_ms())));
}

/// A toast that stands for `ms` (`core::Viewer::toast_for`).
fn toast_for(text: String, ms: u64) {
    exec(with(|v| v.core.toast_for(text, ms, now_ms())));
}

/// End the toast, a click on it (`core::Viewer::end_toast`).
fn end_toast() {
    exec(with(|v| v.core.end_toast(now_ms())));
}

/// `YYYYMMDD-HHMMSS` in local time.
fn timestamp() -> String {
    let t = with(|v| v.p.system.local_time());
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

/// A local document: its page with absolute references under `browser/`, opened in the browser (`open_target`). A
/// link: the original address.
fn browser() {
    let Some(item) = with(|v| v.core.doc.item.clone()) else { return };
    let target = match (&item.path, &item.url) {
        (Some(path), _) => {
            let opts = with(|v| page_options(v, item.line));
            let file = with(|v| v.core.doc.base.join("browser").join(format!("{}.html", v.core.doc.file_name("page"))));
            match page::browser_page(&Doc::File(path.clone()), &opts).and_then(|h| std::fs::write(&file, h)) {
                Ok(()) => file.display().to_string(),
                Err(e) => return herdr::notify(&format!("Cannot open in the browser: {e}")),
            }
        }
        (None, Some(url)) => url.clone(),
        _ => return,
    };
    open_target(target);
}

/// Queue a pointer script for the shown page; none while a page loads (the pointer meant the page that went) or
/// while the choice list stands over it. A newer hover replaces one still waiting, and a drag's newer point one
/// waiting at the back.
fn job(j: Job) {
    with(|v| {
        if v.core.doc.loaded && !v.core.choices.standing() {
            v.core.pointer.push(j);
        }
    });
    next_job();
}

/// Run the first waiting pointer script (it scrolls the page to its point itself), holding the lock for its eval.
/// Never while anything else holds it or a relayout or screenshot waits in it (the holder's end calls this again),
/// nor while a page loads; each reply, once handled, starts the next.
fn next_job() {
    let next = with(|v| {
        if !v.core.doc.loaded || v.core.pointer.jobs.is_empty() || !v.core.gate.try_take(Lock::Pointer) {
            return None;
        }
        let j = v.core.pointer.next().expect("a job waits");
        Some((v.core.doc.marker, j))
    });
    let Some((marker, j)) = next else { return };
    let js = match j {
        Job::Hover { x, y } | Job::Click { x, y } => script::hit(x, y),
        Job::Sel(op) => script::selection(op),
    };
    eval(&js, move |reply| {
        // done with the view: what waited for the lock starts
        release();
        // a reply about a page that has been replaced since is dropped
        if with(|v| v.core.doc.marker == marker) {
            match j {
                Job::Hover { .. } => hovered(hit_href(reply)),
                Job::Click { .. } => {
                    // a link to a local file opens here (with history), a web address in the browser, an anchor in
                    // the same document scrolls to it
                    if let Some(href) = hit_href(reply) {
                        follow(&href);
                    }
                }
                Job::Sel(op) => selected(op, reply),
            }
        }
        // a draw whose missing tile waited for the script runs now; else the tiles around the view are fetched
        if with(|v| std::mem::take(&mut v.core.tiles.dirty)) {
            draw(now_ms());
        } else {
            after(40, prefetch);
        }
        next_job();
    });
}

/// A selection script's answer: the selection's new rectangles, drawn over the page, or its text, copied.
fn selected(op: SelOp, reply: Option<String>) {
    match op {
        SelOp::Press { .. } => {}
        SelOp::Word { .. } | SelOp::Extend { .. } | SelOp::Rects | SelOp::Clear => {
            let css = script::decode::<Vec<[f64; 4]>>(reply).unwrap_or_default();
            with(|v| {
                let rects = overlay::rects_from_css(&css, v.core.vp.css_scale());
                v.core.sel.set_rects(rects);
            });
            draw(now_ms());
        }
        SelOp::Text => {
            // null without a selection, "" for an empty one: nothing to copy then
            let text = script::decode::<Option<String>>(reply).flatten();
            let Some(text) = text.filter(|t| !t.is_empty()) else { return };
            let copied = with(|v| v.p.clipboard.clone()).copy_text(&text);
            log(serde_json::json!({"ev": "copy", "chars": text.chars().count(), "ok": copied.is_ok()}));
            match copied {
                Ok(()) => toast_for("\u{25cf} Copied to clipboard".into(), 2000),
                Err(e) => toast_for(format!("\u{2715} Copy failed: {e}"), 2000),
            }
        }
    }
}

/// The link a `script::hit` reply names, if any.
fn hit_href(reply: Option<String>) -> Option<String> {
    script::decode::<Option<String>>(reply).flatten()
}

/// A hover's answer: the status row shows the link's destination, or goes when there is none.
fn hovered(href: Option<String>) {
    let redraw = with(|v| {
        if v.core.last.status == href {
            return None;
        }
        let was = v.core.status_shown();
        v.core.last.status = href;
        (was || v.core.status_shown()).then_some(was)
    });
    if let Some(was) = redraw {
        redraw_status(was);
    }
}

/// Draw again after the status row came, went or changed (`core::Viewer::redraw_status`).
fn redraw_status(was_shown: bool) {
    exec(with(|v| v.core.redraw_status(was_shown, now_ms())));
}

/// Open `target` (a web address, a `mailto:` link, or a page's browser copy) with the platform's opener: `$PEEK_OPEN`
/// first, else the system's (decision 4). Off the main thread, since the opener waits for its command.
fn open_target(target: String) {
    let opener = with(|v| v.p.opener.clone());
    std::thread::spawn(move || {
        let _ = opener.open(&target);
    });
}

fn follow(href: &str) {
    if let Some(frag) = href.strip_prefix('#') {
        return scroll_to_anchor(frag);
    }
    if text::is_web_address(href) || href.starts_with("mailto:") {
        open_target(href.to_string());
        return;
    }
    let Some(rest) = href.strip_prefix("file://") else { return };
    let (path, fragment) = match rest.split_once('#') {
        Some((p, f)) => (text::percent_decode(p), Some(f.to_string())),
        None => (text::percent_decode(rest), None),
    };
    let path = PathBuf::from(path);
    let same_doc = with(|v| v.core.doc.item.as_ref().and_then(|i| i.path.as_ref()).and_then(|p| p.parent()) == Some(path.as_path()) || v.core.doc.item.as_ref().and_then(|i| i.path.as_ref()) == Some(&path));
    if let (Some(frag), true) = (fragment.as_ref(), same_doc || path.is_dir()) {
        return scroll_to_anchor(frag);
    }
    if path.is_file() {
        if let Some(place) = with(|v| Place::current(&v.core.doc, &v.core.vp)) {
            with(|v| v.core.history.push(place));
            history_changed();
        }
        open(Item { label: path.display().to_string(), path: Some(path), url: None, line: None }, Mode::Rendered, None);
    }
}

/// Scroll to the element with id `frag` in the shown page.
fn scroll_to_anchor(frag: &str) {
    eval(&script::element_top(&text::percent_decode(frag)), |y| {
        if let Some(y) = script::decode::<f64>(y).filter(|y| *y >= 0.0) {
            with(|v| v.core.vp.view_top = v.core.vp.row_at(y));
            draw(now_ms());
        }
    });
}

/// The bar's Back item came or went: the items moved, so the one under the pointer is no longer known.
fn history_changed() {
    with(|v| v.core.row1.set_hover(None));
    draw_bar();
}

/// A click on item `n` of the row 1 shows now (`core::Viewer::row_click`).
fn row_click(n: usize, t: f64) {
    exec(with(|v| v.core.row_click(n, t)));
}

/// A key (`core::Viewer::on_key`).
fn on_key(k: Key, t: f64) {
    exec(with(|v| v.core.on_key(k, t)));
}

fn on_mouse(m: Mouse, t: f64) {
    let (cell_w, cell_h) = with(|v| (v.core.vp.g.cell_w.max(1), v.core.vp.g.cell_h.max(1)));
    // A report names a cell (herdr before 0.9.4 sends cells even when asked for pixels): its centre stands for the
    // pointer, so positions move in steps of a cell.
    let px = geom::cell_center(m.col, m.row, cell_w, cell_h);
    let row = (px.1 / cell_h) as u16 + 1;
    let col = (px.0 / cell_w) as u16 + 1;
    let on_bar = row == BAR_ROW;
    let item = if on_bar { with(|v| v.core.row1.item_at(col)) } else { None };
    match m.kind {
        MouseKind::WheelUp => scroll(-NOTCH, t),
        MouseKind::WheelDown => scroll(NOTCH, t),
        MouseKind::Move => {
            if with(|v| v.core.row1.set_hover(item)) {
                draw_bar();
            }
            pointer(m, (col, row), px, on_bar, t);
        }
        MouseKind::Press if with(|v| v.core.last.toast.is_some() && row == v.core.vp.g.rows) => end_toast(),
        MouseKind::Press if on_bar => {
            if let Some(n) = item {
                row_click(n, t);
            }
        }
        // The status row stands for the link it shows: a press on it follows that link and is no press on the page.
        MouseKind::Press
            if m.button == 0 && with(|v| v.core.doc.loaded && row == v.core.vp.g.rows && v.core.status_shown()) =>
        {
            if let Some(href) = with(|v| v.core.last.status.clone()) {
                follow(&href);
            }
        }
        MouseKind::Press | MouseKind::Release => pointer(m, (col, row), px, on_bar, t),
    }
}

/// A press on the page, or any move or release, as a gesture (every move and release counts, so a drag that leaves
/// the page still ends): a press starts a selection, a drag extends it, a double-click selects a word, the release
/// after either copies it; a click takes the selection away and follows the link under it; a resting pointer asks
/// for the link under it. Points are taken at `px`, the pixel the report stands for, on the page as it stood before
/// the report (a drag past the page at its nearest row), in document CSS px.
fn pointer(m: Mouse, cell: (u16, u16), px: (u32, u32), on_bar: bool, t: f64) {
    let (gesture, (x, y), was, held, on_page) = with(|v| {
        let was = v.core.status_shown();
        let held = v.core.pointer.gestures.held();
        let (cell_h, rows, scale) = (v.core.vp.g.cell_h, v.core.view_rows(), v.core.vp.css_scale());
        let (x, y) = geom::page_point(px.0, px.1, cell_h, FIRST_ROW, rows, scale);
        let point = (x, y + v.core.vp.rows_to_css(v.core.vp.view_top));
        let gesture = v.core.pointer.gestures.on(m.kind, m.button, cell, t);
        if on_bar && m.kind == MouseKind::Move && m.button == 3 {
            // the bar's tooltips take over from the status row
            v.core.last.status = None;
            v.core.pointer.drop_hover();
        }
        // the toast's row, and the status row while it stands, are not the page's
        let on_page = cell.1 >= FIRST_ROW && u32::from(cell.1 - FIRST_ROW) < v.core.view_rows();
        (gesture, point, was, held, on_page)
    });
    // a press hides the status row (the page takes its row back), a release brings it back
    if was != with(|v| v.core.status_shown()) {
        redraw_status(was);
    }
    match gesture {
        Gesture::Hover if on_page => job(Job::Hover { x, y }),
        Gesture::Press => job(Job::Sel(SelOp::Press { x, y })),
        Gesture::Word => job(Job::Sel(SelOp::Word { x, y })),
        Gesture::Extend => job(Job::Sel(SelOp::Extend { x, y })),
        Gesture::Copy => job(Job::Sel(SelOp::Text)),
        Gesture::Click => {
            if let Some(clear) = with(|v| v.core.sel.clear_job()) {
                job(clear);
            }
            job(Job::Click { x, y });
        }
        _ => {}
    }
    // `prefetch` waits while the button is held: start it again once it is not
    if held && !with(|v| v.core.pointer.gestures.held()) {
        after(40, prefetch);
    }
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

/// A new state: run its command, or show its items. On the viewer's first read a command is skipped: it was
/// meant for an earlier viewer.
fn on_state(st: ViewState, first: bool) {
    if let Some(cmd) = st.command.as_deref() {
        if !first {
            if let Ok(action) = cmd.parse() {
                act(action);
            }
            return;
        }
    }
    match st.items.len() {
        0 => {}
        1 => open(st.items[0].clone(), st.mode, None),
        _ => {
            let mut lines = vec!["Several files match. Press a number:".to_string(), String::new()];
            for (n, item) in st.items.iter().take(9).enumerate() {
                lines.push(format!("{}  {}", n + 1, item.label));
            }
            with(|v| {
                // the list covers the page and takes its place (`choices::show`): the old file is not followed either
                let items = st.items.clone();
                let c = &mut v.core;
                choices::show(items, &mut c.choices, &mut c.doc, &mut c.tiles, &mut c.pointer, &mut c.last, &mut c.sel);
                v.watcher = None;
            });
            draw_bar();
            message(&lines);
        }
    }
}
