//! The viewer pane (`peek viewer`): follows the source pane's state file, builds each item's page, renders it in
//! the hidden WebKit view and shows it as Kitty tiles below a one-row top bar. Everything runs on the main queue;
//! an input thread and a state thread only post work to it.
use crate::base::geom::{self, Viewport};
use crate::base::input::{self, Gesture, Input, Key, Mouse, MouseKind};
use crate::base::model::{self, Action, Item, Mode, SelOp, ViewState};
use crate::base::platform::{MainLoop, Payload, Platform, Sink};
use crate::base::{ansi, text};
use crate::core::choices::{self, Choices};
use crate::core::document::Document;
use crate::core::history::{History, Place};
use crate::core::last_row::{LastRow, Owner};
use crate::core::lock::{Gate, Lock, Next, RelayoutReq};
use crate::core::pointer::{Job, Pointer};
use crate::core::row1::{self, Row1, Row1State};
use crate::core::selection::Selection;
use crate::core::theme_state::ThemeState;
use crate::core::tiles::Tiles;
use crate::core::FIRST_ROW;
use crate::driver::web;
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
const NOTCH: i64 = 3;

struct Viewer {
    /// The platform's adapters (`base::platform`), built by `run`.
    p: Platform,
    /// The pane, the device pixel ratio, the page zoom, the document's height and the row at the view's top.
    vp: Viewport,
    /// The shown item, its view and title, and its loads.
    doc: Document,
    tiles: Tiles,
    /// The one lock over the web view's scroll position (`core::lock`): a capture, a pointer script, a screenshot or a
    /// relayout holds it; a relayout or a screenshot asked for meanwhile waits in it.
    gate: Gate,
    /// Mouse reports on the page told apart as gestures, and the pointer scripts waiting to run.
    pointer: Pointer,
    sel: Selection,
    /// The last row: a toast, the status row, or the page.
    last: LastRow,
    /// Row 1: the bar, the zoom row or the find row, the item under the pointer, the items' ranges and the caret.
    row1: Row1State,
    /// Colours and code font for pages: asked of the terminal at start and on reload only (`ask_terminal`).
    theme: ThemeState,
    history: History,
    choices: Choices,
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
        *v.borrow_mut() = Some(Viewer {
            vp: Viewport { g: p.tty.size(), dpr: sys.dpr, zoom: state::zoom(), doc_h: 0.0, view_top: 0 },
            doc: Document::new(base),
            tiles: Tiles::default(),
            gate: Gate::default(),
            pointer: Pointer::new(sys.double_click_ms),
            sel: Selection::default(),
            last: LastRow::default(),
            row1: Row1State::default(),
            theme: ThemeState::new(sys.dark),
            history: History::default(),
            choices: Choices::default(),
            watcher: None,
            log,
            p,
        })
    });
    terminal_on();
    ask_terminal(|| {});
    apply_geometry();
    draw_bar();
    with(|v| v.p.web.set_zoom(v.vp.zoom));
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
        v.vp.g = g;
        let (w, h) = v.vp.frame_pt();
        v.p.web.set_frame(w, h);
    });
    log(serde_json::json!({"ev": "measure", "cols": g.cols, "rows": g.rows, "cell": [g.cell_w, g.cell_h]}));
}

/// Row 1: the find row while finding, the zoom row while `…` is open, else the bar; the cursor stands in the find
/// field or is hidden.
fn draw_bar() {
    let (text, caret) = with(|v| {
        let (source, back) = (v.doc.mode == Mode::Source, !v.history.is_empty());
        let text = v.row1.render(&v.doc.title, source, back, v.vp.zoom, v.vp.g.cols);
        (text, v.row1.caret)
    });
    out(&format!("{text}{}", ansi::caret(caret)));
}

/// Rows the page shows (`LastRow::view_rows`).
fn view_rows(v: &Viewer) -> u32 {
    v.last.view_rows(&v.vp.g, v.pointer.gestures.held())
}

/// Whether the status row shows: it owns the last row.
fn status_shown(v: &Viewer) -> bool {
    v.last.owner(v.pointer.gestures.held()) == Owner::Status
}

fn page_options(v: &Viewer, line: Option<u32>) -> PageOptions {
    PageOptions { theme: v.theme.theme.clone(), font_px: v.vp.font_px(), mode: v.doc.mode, line }
}

fn background(v: &Viewer) -> [u8; 3] {
    let b = v.theme.theme.base;
    [b.0, b.1, b.2]
}

/// Ask the terminal for its colours (herdr answers with the outer terminal's) and read Ghostty's font, then build the
/// page theme and run `then`. Only at start and on reload: a theme change while the viewer is open is not followed.
/// A query already in flight takes `then` along; when it is done is `theme::Asker`'s rule, with a 300 ms deadline.
fn ask_terminal(then: impl FnOnce() + 'static) {
    let id = with(|v| v.theme.ask(Box::new(then)));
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
            with(|v| v.theme.fonts(id, fonts));
            finish_asking(None);
        }));
    });
    after(300, move || finish_asking(Some(id)));
}

fn on_osc(body: String) {
    // An answer with no query in flight (late, or not asked for) changes nothing.
    if with(|v| v.theme.asker.query.answer(&body)) {
        finish_asking(None);
    }
}

fn on_attributes() {
    with(|v| v.theme.asker.query.attributes());
    finish_asking(None);
}

/// Build the theme once the query in flight is done, or when `deadline` names it (its 300 ms are up): fonts not read
/// by then stay as they were until they come.
fn finish_asking(deadline: Option<u64>) {
    let done = with(|v| {
        let built = v.theme.finish(deadline)?;
        Some((built, v.theme.theme.dark, v.theme.theme.code_fonts.clone()))
    });
    let Some((built, dark, fonts)) = done else { return };
    log(serde_json::json!({"ev": "theme", "answered": built.answered, "dark": dark, "fonts": fonts}));
    for f in built.waiters {
        f();
    }
}

/// Clear the page area and say something there (loading, errors, the choice list).
fn message(lines: &[String]) {
    let mut s = format!("{}\x1b[{FIRST_ROW};1H\x1b[J", ansi::delete_all());
    for (n, l) in lines.iter().enumerate() {
        s.push_str(&format!("\x1b[{};3H{l}", FIRST_ROW as usize + 1 + n));
    }
    // `delete_all` took the images with the placements (herdr frees every image left without one, placed or not):
    // the tiles captured and the selection's strips are gone
    with(|v| {
        v.tiles.forget();
        v.sel.strips.forget();
    });
    out(&s);
}

/// Show `item`: build its page (fetching a link first), load it, draw it. `keep_top` puts the view back where it
/// was (reload, back, file changes).
fn open(item: Item, mode: Mode, keep_top: Option<u64>) {
    let token = with(|v| v.doc.begin_open());
    open_when_measured(item, mode, keep_top, token, 0);
}

/// The page's font size comes from the cell size, which herdr reports a moment after the pane starts: wait for
/// it (up to a second) before the first page is built.
/// `token` is the open's (`Document::begin_open`): a later open or the list, asked for while it waits, makes it stale.
fn open_when_measured(item: Item, mode: Mode, keep_top: Option<u64>, token: u64, tries: u32) {
    if with(|v| v.doc.asked != token) {
        return;
    }
    if (!with(|v| v.p.tty.pixel_size_known()) || with(|v| v.theme.asker.query.in_flight())) && tries < 20 {
        return after(50, move || open_when_measured(item, mode, keep_top, token, tries + 1));
    }
    // The size may have arrived since the viewer measured at start: measure again before building the page.
    if with(|v| v.vp.g != v.p.tty.size()) {
        apply_geometry();
        draw_bar();
    }
    open_now(item, mode, keep_top);
}

fn open_now(item: Item, mode: Mode, keep_top: Option<u64>) {
    let name = with(|v| {
        v.doc.loaded = false;
        v.doc.mode = mode;
        v.doc.item = Some(item.clone());
        v.doc.title = v.doc.file_name(&item.label);
        choices::page_opens(&mut v.choices, &mut v.doc, keep_top);
        v.row1.close_find();
        v.watcher = None;
        v.doc.title.clone()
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
    let token = with(|v| v.doc.asked);
    let (tokens, post) = with(|v| (v.p.tokens.clone(), v.p.main.poster()));
    std::thread::spawn(move || {
        let t = model::classify(&url);
        let fetched = match fetch::fetch(&t, &*tokens, &cache, fresh, &Endpoints::default()) {
            Ok(f) => f,
            Err(e) => fetch::error_page(&e, &t),
        };
        post(Box::new(move || {
            if with(|v| v.doc.asked != token) {
                return;
            }
            // the bar names the issue, page or PR rather than the last part of its address
            with(|v| v.doc.title = fetched.title.clone());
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
        let marker = crate::core::begin_page(&mut v.doc, &mut v.tiles);
        (v.doc.base.join("pages"), marker)
    });
    let file = pages.join(format!("{marker}.html"));
    if let Err(e) = std::fs::write(&file, html) {
        return message(&[format!("Cannot write {}: {e}", file.display())]);
    }
    if let Some(old) = with(|v| v.doc.page_file.replace(file.clone())) {
        let _ = std::fs::remove_file(old);
    }
    let t0 = now_ms();
    let p = with(|v| v.p.clone());
    web::load_and_wait(&p, &page::page_url(&file, marker), marker, move |res| match res {
        Ok(info) => {
            if with(|v| v.doc.marker != marker) {
                return;
            }
            with(|v| {
                v.vp.doc_h = info.doc_h;
                v.doc.loaded = true;
                v.doc.loaded_at = now_ms();
                // the new page's layout: no tile captured while it loaded is its
                v.tiles.invalidate();
                v.vp.view_top = v.doc.keep_top.take().unwrap_or(v.vp.row_at(info.top_hint));
                // pointer scripts, the status row and the selection were about the page that went
                v.pointer.jobs.clear();
                v.last.status = None;
                v.sel.clear();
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
    if with(|v| v.doc.item.as_ref().and_then(|i| i.path.as_deref()) != Some(path)) {
        return;
    }
    if !path.exists() {
        with(|v| v.doc.title = "File was removed".into());
        return draw_bar();
    }
    if let Some(place) = with(|v| Place::current(&v.doc, &v.vp)) {
        open(place.item, place.mode, Some(place.top));
    }
}

/// Images that finish after the first capture: once none is pending, capture the tiles again.
fn watch_images(marker: u64, tries: u32, had_pending: bool) {
    if tries > 40 || with(|v| v.doc.marker != marker) {
        return;
    }
    eval(&script::images_pending(), move |s| {
        let pending: u64 = script::decode(s).unwrap_or(0);
        if pending > 0 {
            return after(250, move || watch_images(marker, tries + 1, true));
        }
        if had_pending && with(|v| v.doc.marker == marker) {
            invalidate();
            // the images moved the text: the selection's rectangles are asked for again, as after a re-layout
            refresh_selection();
            draw(now_ms());
        }
    });
}

/// Drop every tile (new layout, new images); the screen keeps its picture until the next draw replaces it.
fn invalidate() {
    with(|v| v.tiles.invalidate());
}

/// Put the view on screen, capturing missing tiles first. Requests while a capture, a screenshot or a relayout holds
/// the lock are folded into one, drawn when it is let go; a pointer script holding it lets the ready tiles be placed,
/// and a missing tile waits for it (its capture would scroll the view).
fn draw(t_key: f64) {
    let go = with(|v| {
        if !v.doc.loaded || !matches!(v.gate.lock, Lock::Free | Lock::Pointer) {
            v.tiles.dirty = true;
            return false;
        }
        v.vp.view_top = v.vp.view_top.min(v.vp.max_top(v.last.scroll_rows(&v.vp.g)));
        true
    });
    if !go {
        return;
    }
    let plan = with(|v| {
        let (vp, rows) = (v.vp, view_rows(v));
        v.tiles.plan(&vp, rows, FIRST_ROW)
    });
    if let Some(tile) = plan.capture {
        let taken = with(|v| {
            let taken = v.gate.try_take(Lock::Capture(tile));
            v.tiles.dirty |= !taken;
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
        let w = v.vp.width_px();
        for (_, p) in &plan.place {
            s.push_str(&ansi::place(p, w, v.vp.g.cell_h));
        }
        // the selection over the tiles, on the rows they show
        let rows = plan.place.iter().map(|(_, p)| p.rows).sum();
        let view = StripView { top: v.vp.view_top, rows, first_screen_row: FIRST_ROW, width: w, cell_h: v.vp.g.cell_h };
        let color = overlay::selection_color(v.theme.theme.base);
        s.push_str(&v.sel.strips.update(&v.sel.rects, view, color));
        let (last_row, cols) = (v.vp.g.rows, v.vp.g.cols);
        match (v.last.owner(v.pointer.gestures.held()), &v.last.toast, &v.last.status) {
            (Owner::Toast, Some(toast), _) => s.push_str(&widgets::render_toast(&toast.text, last_row, cols)),
            // `status_text` leaves out the pill's two padding columns
            (Owner::Status, _, Some(href)) => {
                let shown = text::status_text(href, (cols as usize).saturating_sub(2));
                s.push_str(&widgets::render_status(&shown, last_row))
            }
            _ => {}
        }
        // placing tiles moves the cursor: put it back in the find field (or keep it hidden)
        s.push_str(&ansi::caret(v.row1.caret));
        (v.vp.view_top, v.tiles.ready.len())
    });
    out(&s);
    log(serde_json::json!({"ev": "draw", "top": shown, "tiles": plan.place.len(), "ready": captured, "key_to_written": now_ms() - t_key}));
    let again = with(|v| std::mem::replace(&mut v.tiles.dirty, false));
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
            v.tiles.generation,
            v.vp.tile_top_css(tile),
            v.vp.width_px(),
            v.vp.tile_rows() * v.vp.g.cell_h,
            background(v),
        )
    });
    let t0 = now_ms();
    let images = p.images.clone();
    web::capture_band(&p, top_css, None, (w, h), bg, Sink::Tile, move |res| {
        let current = with(|v| v.tiles.generation == generation);
        let id = geom::image_id(generation, tile);
        let ok = match res {
            Ok(Payload::Shm { name, w, h }) if current => {
                out(&ansi::transmit_shm(id, &name, w, h));
                with(|v| v.tiles.ready.insert(tile));
                true
            }
            Ok(Payload::Rgba { w, h, bytes }) if current => {
                out(&ansi::transmit_direct(id, w, h, &bytes));
                with(|v| v.tiles.ready.insert(tile));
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
        if v.gate.lock != Lock::Free || !v.doc.loaded || v.pointer.gestures.held() {
            return None;
        }
        let (vp, rows) = (v.vp, view_rows(v));
        let plan = v.tiles.prefetch(&vp, rows);
        let s: String = plan.evict.iter().map(|x| ansi::delete_image(geom::image_id(v.tiles.generation, *x))).collect();
        if !s.is_empty() {
            out(&s);
        }
        plan.capture.filter(|tile| v.gate.try_take(Lock::Capture(*tile)))
    });
    if let Some(tile) = todo {
        capture(tile, |_| {
            release();
            let dirty = with(|v| std::mem::replace(&mut v.tiles.dirty, false));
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
        let max_top = v.vp.max_top(v.last.scroll_rows(&v.vp.g)) as i64;
        v.vp.view_top = (v.vp.view_top as i64 + rows).clamp(0, max_top.max(0)) as u64;
    });
    draw(t_key);
}

/// The pane changed size: keep the element at the top of the screen at the top (a relayout).
fn resized() {
    if !with(|v| v.doc.loaded) {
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
        v.gate.request_relayout(req);
        v.gate.start()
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
    start_next(with(|v| v.gate.release()));
}

/// A relayout the lock let through. It holds the lock from its scroll-and-anchor to its restore (`relayout`): read
/// the element at the top of the screen, apply the new pane size and zoom, wait for the page's new width.
fn start_relayout(req: RelayoutReq) {
    if !with(|v| v.doc.loaded && !v.choices.standing()) {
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
        let top_css = v.vp.rows_to_css(v.vp.view_top);
        let fallback = match req.resize {
            true => Fallback::Scale { top: v.vp.view_top, rows: v.vp.doc_rows() },
            false => Fallback::Keep,
        };
        (top_css, fallback, v.doc.marker)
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
            (v.p.clone(), v.vp.inner_width())
        });
        web::wait_width(&p, inner, move |doc_h| {
            if relayout_stale(marker) {
                return;
            }
            with(|v| v.vp.doc_h = doc_h);
            relayout(anchor, fallback, marker, t0);
        });
    });
}

/// A relayout's zoom takes effect in the viewport and the web view together (decision 3), in the lock's order: the
/// only place either changes after start-up.
fn apply_zoom(v: &mut Viewer, req: RelayoutReq) {
    if let Some(z) = req.apply_zoom(&mut v.vp) {
        v.p.web.set_zoom(z);
    }
}

/// A relayout begun for page epoch `marker` finds the list or another page in its place (decision 8): it leaves the
/// view, the screen and the list's text alone, lets go of the lock and runs what is owed. True then.
fn relayout_stale(marker: u64) -> bool {
    if with(|v| v.doc.marker == marker) {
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

/// A key's, an item's or a herdr action's action; a row's own (close, the find options and steps) is `row_act`'s.
fn act(action: Action) {
    let place = with(|v| Place::current(&v.doc, &v.vp));
    match action {
        // Reload reads the terminal's colours and Ghostty's font again first, even with nothing shown. Its open is
        // asked for at the press, when there is a page to reload: an open or the list asked for during that wait
        // makes it stale (decision 8). With nothing shown it asks for no open, so the start-up open still waiting
        // stays current.
        Action::Reload => {
            let token = place.is_some().then(|| with(|v| v.doc.begin_open()));
            ask_terminal(move || {
                let (Some(place), Some(token)) = (place, token) else { return };
                if with(|v| v.doc.asked != token) {
                    return;
                }
                match place {
                    Place { item, top, .. } if item.path.is_none() && item.url.is_some() => {
                        // fetched again without `open_now`: the list, if it stood, is done as well (decision 9)
                        with(|v| choices::page_opens(&mut v.choices, &mut v.doc, Some(top)));
                        fetch_link(item.url.unwrap(), true)
                    }
                    p => open(p.item, p.mode, Some(p.top)),
                }
            })
        }
        Action::Toggle => {
            if let Some(p) = place {
                open(p.item, if p.mode == Mode::Rendered { Mode::Source } else { Mode::Rendered }, None);
            }
        }
        Action::Find => {
            with(|v| v.row1.open_find());
            draw_bar();
        }
        Action::More => {
            with(|v| v.row1.open_more());
            draw_bar();
        }
        Action::ZoomIn | Action::ZoomOut | Action::ZoomReset => zoom(move |z| row1::zoom_for(action, z).unwrap_or(z)),
        Action::Screenshot => screenshot(),
        Action::Browser => browser(),
        Action::Back => {
            if let Some(p) = with(|v| v.history.pop()) {
                history_changed();
                open(p.item, p.mode, Some(p.top));
            }
        }
        Action::Close | Action::Case | Action::Word | Action::Regex | Action::Prev | Action::Next => {}
    }
}

/// A row's own item or key: the find row's options, steps and close, the zoom row's close; anything else is `act`'s.
fn row_act(action: Action) {
    match action {
        Action::Close if with(|v| v.row1.find().is_some()) => close_find(),
        Action::Close => close_menu(),
        Action::Case | Action::Word | Action::Regex => find_option(action),
        Action::Prev => find_step(-1),
        Action::Next => find_step(1),
        other => act(other),
    }
}

/// Run the find query again and move to the current match; highlights change the page, so tiles are recaptured.
fn run_find() {
    let Some((q, index)) = with(|v| v.row1.find().map(|f| (f.q.clone(), f.index))) else { return };
    let t0 = now_ms();
    eval(&script::find(&q, index), move |s| {
        let (count, index, y) = script::decode::<script::FindReply>(s).map_or((0, 0, -1.0), |r| (r.0, r.1, r.2));
        with(|w| {
            if let Some(f) = w.row1.find_mut() {
                f.count = count;
                f.index = index;
            }
            if y >= 0.0 {
                // the match a third of the way down the screen
                let row = w.vp.row_at(y);
                w.vp.view_top = row.saturating_sub(view_rows(w) as u64 / 3);
            }
        });
        invalidate();
        draw_bar();
        draw(t0);
        // WebKit paints highlights set in the first half second after a load only later: capture again then.
        let (since, marker) = with(|w| (now_ms() - w.doc.loaded_at, w.doc.marker));
        if since < 700.0 {
            after((700.0 - since) as u64, move || {
                if with(|w| w.doc.marker == marker && w.row1.find().is_some()) {
                    invalidate();
                    draw(now_ms());
                }
            });
        }
    });
}

fn close_find() {
    with(|v| v.row1.close_find());
    draw_bar();
    eval(&script::find_clear(), |_| {
        invalidate();
        draw_bar();
        draw(now_ms());
    });
}

/// Change the page zoom, keep the element at the top of the screen at the top (a relayout), remember the zoom. A press
/// steps from the zoom asked for last, which a relayout may not have applied yet. Under the choice list it is a
/// relayout too: it merges with one already asked for, and `start_relayout` only applies the zoom, for the next page.
fn zoom(f: impl FnOnce(u32) -> u32) {
    let (old, loaded, listed) =
        with(|v| (v.gate.zoom_asked().unwrap_or(v.vp.zoom), v.doc.loaded, v.choices.standing()));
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
            v.vp.view_top = match (script::decode::<f64>(y), fallback) {
                (Some(y), _) => v.vp.row_nearest(y),
                (None, Fallback::Keep) => v.vp.view_top,
                (None, Fallback::Scale { top, rows }) if rows > 0 => top * v.vp.doc_rows() / rows,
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
    if with(|v| v.sel.begin_refresh()) {
        job(Job::Sel(SelOp::Rects));
    }
}

/// The screen as a PNG under `screenshots/`, copied to the clipboard; a toast says where it went. It holds the lock
/// from its line probe to its snapshot: it waits its turn behind whatever holds it (the scrolls would mix), each
/// request its own screenshot, and nothing else scrolls the view until it is taken.
fn screenshot() {
    let next = with(|v| {
        if !v.doc.loaded {
            return None;
        }
        v.gate.request_shot();
        v.gate.start()
    });
    start_next(next);
}

/// A screenshot the lock let through.
fn start_shot() {
    if !with(|v| v.doc.loaded) {
        // the page went while the screenshot waited (on main the waiting screenshot gave up then too)
        release();
        return next_job();
    }
    let (top_css, h_css, doc) = with(|v| {
        let doc = v.doc.file_name("");
        (v.vp.rows_to_css(v.vp.view_top), v.vp.rows_to_css(view_rows(v) as u64), doc)
    });
    eval(&script::top_source_line(top_css), move |line| {
        let line = script::decode::<Option<String>>(line).flatten();
        let stamp = timestamp();
        let name = match line {
            Some(n) => format!("{stamp}-{doc}-L{n}.png"),
            None => format!("{stamp}-{doc}.png"),
        };
        let (p, path) = with(|v| (v.p.clone(), v.doc.base.join("screenshots").join(name.replace('/', "_"))));
        let shown = path.clone();
        let (clipboard, bg) = (p.clipboard.clone(), with(|v| background(v)));
        web::capture_band(&p, top_css, Some(h_css), (0, 0), bg, Sink::Png(path), move |res| {
            release();
            match res {
                Ok(_) => {
                    let copied = clipboard.copy_png(&shown).is_ok();
                    let (head, tail) = ("\u{25cf} Screenshot saved to ", if copied { " \u{b7} copied to clipboard" } else { "" });
                    let room = with(|v| v.vp.g.cols as usize).saturating_sub(2 + text::display_width(head) + text::display_width(tail));
                    toast(format!("{head}{}{tail}", text::shorten_path(&shown.to_string_lossy(), room)));
                    log(serde_json::json!({"ev": "screenshot", "path": shown}));
                }
                Err(e) => toast(format!("\u{2715} Screenshot failed: {e}")),
            }
            next_job();
        });
    });
}

/// How long a toast stays on the last row.
const TOAST_MS: u64 = 5000;

/// Show `text` on the last row for `TOAST_MS` (the page draws one row shorter meanwhile); a click on it takes it
/// away sooner.
fn toast(text: String) {
    toast_for(text, TOAST_MS);
}

/// A toast that stands for `ms`.
fn toast_for(text: String, ms: u64) {
    let id = with(|v| v.last.show_toast(text));
    draw(now_ms());
    after(ms, move || {
        if with(|v| v.last.end_toast_if(id)) {
            row_back_to_page();
        }
    });
}

/// End the toast (a click on it) and give its row back to the page.
fn end_toast() {
    with(|v| v.last.toast = None);
    row_back_to_page();
}

/// Clear the last row a toast stood on and draw the page there again.
fn row_back_to_page() {
    let rows = with(|v| v.vp.g.rows);
    out(&ansi::clear_row(rows));
    draw(now_ms());
}

/// `YYYYMMDD-HHMMSS` in local time.
fn timestamp() -> String {
    let t = with(|v| v.p.system.local_time());
    format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second)
}

/// A local document: its page with absolute references under `browser/`, opened in the browser (`open_target`). A
/// link: the original address.
fn browser() {
    let Some(item) = with(|v| v.doc.item.clone()) else { return };
    let target = match (&item.path, &item.url) {
        (Some(path), _) => {
            let opts = with(|v| page_options(v, item.line));
            let file = with(|v| v.doc.base.join("browser").join(format!("{}.html", v.doc.file_name("page"))));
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
        if v.doc.loaded && !v.choices.standing() {
            v.pointer.push(j);
        }
    });
    next_job();
}

/// Run the first waiting pointer script (it scrolls the page to its point itself), holding the lock for its eval.
/// Never while anything else holds it or a relayout or screenshot waits in it (the holder's end calls this again),
/// nor while a page loads; each reply, once handled, starts the next.
fn next_job() {
    let next = with(|v| {
        if !v.doc.loaded || v.pointer.jobs.is_empty() || !v.gate.try_take(Lock::Pointer) {
            return None;
        }
        let j = v.pointer.next().expect("a job waits");
        Some((v.doc.marker, j))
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
        if with(|v| v.doc.marker == marker) {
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
        if with(|v| std::mem::take(&mut v.tiles.dirty)) {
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
                let rects = overlay::rects_from_css(&css, v.vp.css_scale());
                v.sel.set_rects(rects);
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
        if v.last.status == href {
            return None;
        }
        let was = status_shown(v);
        v.last.status = href;
        (was || status_shown(v)).then_some(was)
    });
    if let Some(was) = redraw {
        redraw_status(was);
    }
}

/// Draw again after the status row came, went or changed; a row the page takes back is cleared first, as the page
/// may end above it.
fn redraw_status(was_shown: bool) {
    let (shown, rows, caret) = with(|v| (status_shown(v), v.vp.g.rows, v.row1.caret));
    if was_shown && !shown {
        out(&format!("{}{}", ansi::clear_row(rows), ansi::caret(caret)));
    }
    draw(now_ms());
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
    let same_doc = with(|v| v.doc.item.as_ref().and_then(|i| i.path.as_ref()).and_then(|p| p.parent()) == Some(path.as_path()) || v.doc.item.as_ref().and_then(|i| i.path.as_ref()) == Some(&path));
    if let (Some(frag), true) = (fragment.as_ref(), same_doc || path.is_dir()) {
        return scroll_to_anchor(frag);
    }
    if path.is_file() {
        if let Some(place) = with(|v| Place::current(&v.doc, &v.vp)) {
            with(|v| v.history.push(place));
            history_changed();
        }
        open(Item { label: path.display().to_string(), path: Some(path), url: None, line: None }, Mode::Rendered, None);
    }
}

/// Scroll to the element with id `frag` in the shown page.
fn scroll_to_anchor(frag: &str) {
    eval(&script::element_top(&text::percent_decode(frag)), |y| {
        if let Some(y) = script::decode::<f64>(y).filter(|y| *y >= 0.0) {
            with(|v| v.vp.view_top = v.vp.row_at(y));
            draw(now_ms());
        }
    });
}

/// Keys while the find row is open; returns true when the key was used. Typing always goes into the query, as in an
/// editor's find field. The row's items name its keys (Enter and Down step to the next match, Shift+Enter and Up to
/// the previous one, Esc closes, Alt-c, Alt-w and Alt-r turn the options on and off); page keys (PageUp, PageDown,
/// Home, End) and anything else fall through to the page.
fn on_find_key(k: &Key) -> bool {
    if with(|v| v.row1.find().is_none()) {
        return false;
    }
    let steps = match k {
        Key::Down => Some(Action::Next),
        Key::Up => Some(Action::Prev),
        _ => None,
    };
    match (widgets::key_action(&widgets::find_items(), k).or(steps), k) {
        (Some(action), _) => row_act(action),
        (None, Key::Backspace) => find_edit(|text| {
            text.pop();
        }),
        (None, Key::Char(c)) => find_edit(|text| text.push(*c)),
        _ => return false,
    }
    true
}

/// Turn a find option on or off (`FindQuery::toggle`: whole word and regular expression exclude each other).
fn find_option(option: Action) {
    with(|v| v.row1.find_mut().map(|f| f.q.toggle(option)));
    draw_bar();
    run_find();
}

fn find_step(by: i64) {
    with(|v| v.row1.find_mut().map(|f| f.index += by));
    draw_bar();
    run_find();
}

fn find_edit(change: impl FnOnce(&mut String)) {
    with(|v| {
        if let Some(f) = v.row1.find_mut() {
            change(&mut f.q.text);
            f.index = 0;
        }
    });
    draw_bar();
    run_find();
}

/// The bar's Back item came or went: the items moved, so the one under the pointer is no longer known.
fn history_changed() {
    with(|v| v.row1.set_hover(None));
    draw_bar();
}

/// Leave the zoom row for the bar.
fn close_menu() {
    with(|v| v.row1.close_more());
    draw_bar();
}

/// A click on item `n` of the row 1 shows now.
fn row_click(n: usize) {
    let action = with(|v| v.row1.items(v.doc.mode == Mode::Source, !v.history.is_empty()).get(n).map(|i| i.action));
    if let Some(action) = action {
        row_act(action);
    }
}

fn on_key(k: Key, t: f64) {
    if on_find_key(&k) {
        return;
    }
    if k == Key::Esc && with(|v| v.row1.row == Row1::More) {
        return close_menu();
    }
    let page = with(|v| view_rows(v) as i64 - 2).max(1);
    match k {
        Key::Char('q') => quit(),
        Key::Char('j') | Key::Down => scroll(NOTCH, t),
        Key::Char('k') | Key::Up => scroll(-NOTCH, t),
        Key::Char(' ') | Key::PageDown => scroll(page, t),
        Key::Char('b') | Key::PageUp => scroll(-page, t),
        Key::Char('g') | Key::Home => scroll(i64::MIN / 2, t),
        Key::Char('G') | Key::End => scroll(i64::MAX / 2, t),
        Key::Esc => {
            if let Some(clear) = with(|v| v.sel.clear_job()) {
                job(clear);
            }
        }
        // `=` is `+` without shift; Backspace goes back as `h` does
        Key::Char('=') => act(Action::ZoomIn),
        Key::Backspace => act(Action::Back),
        k => {
            // the bar's and the zoom row's keys, as their items name them (in either view, Back included)
            let items: Vec<_> = widgets::bar_items(false, true).into_iter().chain(widgets::more_items()).collect();
            if let Some(action) = widgets::key_action(&items, &k) {
                return act(action);
            }
            if let Key::Char(c @ '1'..='9') = k {
                let choice = with(|v| v.choices.items.get((c as usize).wrapping_sub('1' as usize)).cloned());
                if let Some(item) = choice {
                    open(item, Mode::Rendered, None);
                }
            }
        }
    }
}

fn on_mouse(m: Mouse, t: f64) {
    let (cell_w, cell_h) = with(|v| (v.vp.g.cell_w.max(1), v.vp.g.cell_h.max(1)));
    // A report names a cell (herdr before 0.9.4 sends cells even when asked for pixels): its centre stands for the
    // pointer, so positions move in steps of a cell.
    let px = geom::cell_center(m.col, m.row, cell_w, cell_h);
    let row = (px.1 / cell_h) as u16 + 1;
    let col = (px.0 / cell_w) as u16 + 1;
    let on_bar = row == BAR_ROW;
    let item = if on_bar { with(|v| v.row1.item_at(col)) } else { None };
    match m.kind {
        MouseKind::WheelUp => scroll(-NOTCH, t),
        MouseKind::WheelDown => scroll(NOTCH, t),
        MouseKind::Move => {
            if with(|v| v.row1.set_hover(item)) {
                draw_bar();
            }
            pointer(m, (col, row), px, on_bar, t);
        }
        MouseKind::Press if with(|v| v.last.toast.is_some() && row == v.vp.g.rows) => end_toast(),
        MouseKind::Press if on_bar => {
            if let Some(n) = item {
                row_click(n);
            }
        }
        // The status row stands for the link it shows: a press on it follows that link and is no press on the page.
        MouseKind::Press if m.button == 0 && with(|v| v.doc.loaded && row == v.vp.g.rows && status_shown(v)) => {
            if let Some(href) = with(|v| v.last.status.clone()) {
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
        let was = status_shown(v);
        let held = v.pointer.gestures.held();
        let (x, y) = geom::page_point(px.0, px.1, v.vp.g.cell_h, FIRST_ROW, view_rows(v), v.vp.css_scale());
        let point = (x, y + v.vp.rows_to_css(v.vp.view_top));
        let gesture = v.pointer.gestures.on(m.kind, m.button, cell, t);
        if on_bar && m.kind == MouseKind::Move && m.button == 3 {
            // the bar's tooltips take over from the status row
            v.last.status = None;
            v.pointer.drop_hover();
        }
        // the toast's row, and the status row while it stands, are not the page's
        let on_page = cell.1 >= FIRST_ROW && u32::from(cell.1 - FIRST_ROW) < view_rows(v);
        (gesture, point, was, held, on_page)
    });
    // a press hides the status row (the page takes its row back), a release brings it back
    if was != with(|v| status_shown(v)) {
        redraw_status(was);
    }
    match gesture {
        Gesture::Hover if on_page => job(Job::Hover { x, y }),
        Gesture::Press => job(Job::Sel(SelOp::Press { x, y })),
        Gesture::Word => job(Job::Sel(SelOp::Word { x, y })),
        Gesture::Extend => job(Job::Sel(SelOp::Extend { x, y })),
        Gesture::Copy => job(Job::Sel(SelOp::Text)),
        Gesture::Click => {
            if let Some(clear) = with(|v| v.sel.clear_job()) {
                job(clear);
            }
            job(Job::Click { x, y });
        }
        _ => {}
    }
    // `prefetch` waits while the button is held: start it again once it is not
    if held && !with(|v| v.pointer.gestures.held()) {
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
                choices::show(items, &mut v.choices, &mut v.doc, &mut v.tiles, &mut v.pointer, &mut v.last, &mut v.sel);
                v.watcher = None;
            });
            draw_bar();
            message(&lines);
        }
    }
}
