//! The web view on headless Chrome (`cdp::webview::CdpWebView`) against a real Chrome: scripts, snapshots at the
//! pane's density, a tile filled below its band, `find` with page scripts off, a page under a folder named with a
//! space and Korean, the selection's rectangles, and the page's height, where scrolling ends. Skipped, with a line
//! saying so, when no Chrome is found. On Linux Chrome may only be started from the main thread, so this file runs
//! without the test harness. The cases share one Chrome (`start`), each on a page of its own.
mod common;

use peek::base::geom::{self, Band, Geometry, Viewport, STRIP_RESERVE_BYTES};
use peek::base::model::{FindQuery, SelOp};
use peek::base::platform::{ImageTransport, MainLoop, Payload, Sink, WebView};
use peek::cdp::launch::{find_for_tests, launch};
use peek::cdp::webview::CdpWebView;
use peek::portable::main_loop::ChannelLoop;
use peek::services::{page, script};
use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;
use std::time::{Duration, Instant};

fn main() {
    if find_for_tests().is_none() {
        common::no_chrome("cdp_webview");
        return;
    }
    // the shared Chrome stops when the run ends, a case's panic included
    let _stop = StopShared;
    common::main_thread_tests(
        &[
            ("cdp_eval_returns_strings", cdp_eval_returns_strings),
            ("cdp_logs_what_chrome_refuses", cdp_logs_what_chrome_refuses),
            ("cdp_snapshot_dpr1_and_2", cdp_snapshot_dpr1_and_2),
            ("cdp_tile_fills_below_the_band_with_bg", cdp_tile_fills_below_the_band_with_bg),
            ("cdp_zoom_lays_the_page_out_again", cdp_zoom_lays_the_page_out_again),
            ("cdp_find_marks_matches", cdp_find_marks_matches),
            ("cdp_scripts_stay_off_in_a_cross_origin_frame", cdp_scripts_stay_off_in_a_cross_origin_frame),
            ("cdp_loads_a_page_under_a_korean_folder", cdp_loads_a_page_under_a_korean_folder),
            ("cdp_selection_rects_over_three_lines", cdp_selection_rects_over_three_lines),
            ("cdp_scroll_ends_at_the_page_end", cdp_scroll_ends_at_the_page_end),
        ],
        Duration::from_secs(60),
    );
}

/// Tiles kept in memory, as RGB, so a test can look at their pixels.
struct Memory;
impl ImageTransport for Memory {
    fn stash(&self, w: u32, h: u32, fill: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String> {
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        fill(&mut rgba);
        let bytes = rgba.chunks_exact(4).flat_map(|px| [px[0], px[1], px[2]]).collect();
        Ok(Payload::Rgb { w, h, bytes })
    }
    fn discard(&self, _: &Payload) {}
}

/// A Chrome, its web view and the loop its answers come back on.
struct View {
    main: ChannelLoop,
    web: CdpWebView,
    /// What the view logged.
    log: Rc<RefCell<Vec<String>>>,
    /// Chrome's process, for the watchdog of each case.
    pid: u32,
    /// The marker of the last page `open` loaded.
    marker: Cell<u64>,
    _profile: tempfile::TempDir,
}

thread_local! {
    /// The one Chrome the cases share, started by the first `start`.
    static SHARED: RefCell<Option<Rc<View>>> = const { RefCell::new(None) };
}

/// Stops the shared Chrome when dropped.
struct StopShared;

impl Drop for StopShared {
    fn drop(&mut self) {
        let view = SHARED.with(|s| s.borrow_mut().take());
        drop(view);
    }
}

/// The shared view as a new one is: frame 800 × 600, density 1, zoom 100 %, an empty log. The first call starts
/// Chrome; each call puts it under the running case's watchdog, which forgets the last case's processes.
fn start() -> Rc<View> {
    let view = SHARED.with(|s| s.borrow_mut().get_or_insert_with(|| Rc::new(launch_view())).clone());
    common::kill_on_timeout(view.pid);
    view.web.set_dpr(1.0);
    view.web.set_zoom(100);
    view.web.set_frame(800.0, 600.0);
    view.log.borrow_mut().clear();
    view
}

fn launch_view() -> View {
    let chrome = find_for_tests().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let main = ChannelLoop::new();
    let launched = launch(&chrome, profile.path(), main.poster()).expect("Chrome starts");
    let pid = launched.child.id();
    let log: Rc<RefCell<Vec<String>>> = Rc::default();
    let lines = log.clone();
    let web = CdpWebView::new(launched, Rc::new(Memory), Box::new(move |line| lines.borrow_mut().push(line)));
    View { main, web, log, pid, marker: Cell::new(100), _profile: profile }
}

impl View {
    /// `js`'s answer.
    fn eval(&self, js: &str) -> Option<String> {
        let slot: Rc<RefCell<Option<Option<String>>>> = Rc::default();
        let s = slot.clone();
        self.web.eval(js, Box::new(move |a| *s.borrow_mut() = Some(a)));
        self.main.run_until(|| slot.borrow().is_some());
        let answer = slot.borrow_mut().take().unwrap();
        answer
    }

    /// Write `html` to `dir/name`, load it as the viewer does (`page::page_url`), and wait until it is complete. Each
    /// load takes a new marker, so the last case's page, still shown until the load starts, never passes for it.
    fn open(&self, dir: &Path, name: &str, html: &str) {
        let path = dir.join(name);
        std::fs::write(&path, html).unwrap();
        let marker = self.marker.get() + 1;
        self.marker.set(marker);
        self.web.load(&page::page_url(&path, marker)).unwrap();
        let loaded = format!("?peek={marker} complete");
        let start = Instant::now();
        while self.eval("location.search + ' ' + document.readyState").as_deref() != Some(loaded.as_str()) {
            assert!(start.elapsed() < Duration::from_secs(20), "the page did not load");
            self.wait(20);
        }
    }

    /// Let the loop run for `ms`.
    fn wait(&self, ms: u64) {
        let done = Rc::new(RefCell::new(false));
        let d = done.clone();
        self.main.after(ms, Box::new(move || *d.borrow_mut() = true));
        self.main.run_until(|| *done.borrow());
    }

    fn snapshot(&self, rect: [f64; 4], out: (u32, u32), bg: [u8; 3], sink: Sink) -> Result<Payload, String> {
        let slot: Rc<RefCell<Option<Result<Payload, String>>>> = Rc::default();
        let s = slot.clone();
        self.web.snapshot(rect, out, bg, sink, Box::new(move |p| *s.borrow_mut() = Some(p)));
        self.main.run_until(|| slot.borrow().is_some());
        let answer = slot.borrow_mut().take().unwrap();
        answer
    }
}

/// A page whose top 300 CSS px are red and the rest blue, on a white body.
const BANDS: &str = "<html><body style='margin:0;background:#fff'>\
    <div style='height:300px;background:#f00'></div><div style='height:3000px;background:#00f'></div></body></html>";

fn rgb(payload: &Payload) -> (u32, u32, &[u8]) {
    let Payload::Rgb { w, h, bytes } = payload else { panic!("a tile in memory: {payload:?}") };
    (*w, *h, bytes)
}

fn pixel(bytes: &[u8], w: u32, x: u32, y: u32) -> [u8; 3] {
    let i = (y as usize * w as usize + x as usize) * 3;
    [bytes[i], bytes[i + 1], bytes[i + 2]]
}

fn cdp_eval_returns_strings() {
    let v = start();
    assert_eq!(v.eval("'a' + 1").as_deref(), Some("a1"));
    assert_eq!(v.eval("JSON.stringify([1, 'b'])").as_deref(), Some("[1,\"b\"]"));
    // a script that is no string, or throws, is no answer
    assert_eq!(v.eval("1 + 1"), None);
    assert_eq!(v.eval("(() => { throw new Error('no') })()"), None);
}

fn cdp_logs_what_chrome_refuses() {
    // a page that is not there, and a frame Chrome will not take: both reach the viewer's log
    let v = start();
    let dir = tempfile::tempdir().unwrap();
    v.web.load(&page::page_url(&dir.path().join("missing.html"), 1)).unwrap();
    v.web.set_frame(20_000_000.0, 600.0);
    let start = Instant::now();
    let logged = |what: &str| v.log.borrow().iter().any(|l| l.contains(what));
    while !(logged("ERR_FILE_NOT_FOUND") && logged("setDeviceMetricsOverride")) {
        assert!(start.elapsed() < Duration::from_secs(10), "not logged: {:?}", v.log.borrow());
        v.wait(20);
    }
}

fn cdp_snapshot_dpr1_and_2() {
    let v = start();
    let dir = tempfile::tempdir().unwrap();
    v.web.set_frame(800.0, 600.0);
    v.open(dir.path(), "bands.html", BANDS);
    assert_eq!(v.web.frame(), (800.0, 600.0));
    for (dpr, out) in [(1, (800, 600)), (2, (1600, 1200))] {
        // the page sees the pane's density, as a Retina pane's pages do in WebKit
        v.web.set_dpr(dpr as f64);
        assert_eq!(v.eval("String(devicePixelRatio)"), Some(dpr.to_string()), "devicePixelRatio at dpr {dpr}");
        let tile = v.snapshot([0.0, 0.0, 800.0, 600.0], out, [9, 9, 9], Sink::Tile).expect("a tile");
        let (w, h, bytes) = rgb(&tile);
        assert_eq!((w, h), out, "at dpr {dpr}");
        // the page's red top, not the background
        assert_eq!(pixel(bytes, w, w / 2, 2), [255, 0, 0], "at dpr {dpr}");
        assert_eq!(pixel(bytes, w, w / 2, h - 2), [0, 0, 255], "at dpr {dpr}");
        // a PNG is the picture at that width
        let path = dir.path().join(format!("shot-{dpr}.png"));
        let png = v.snapshot([0.0, 0.0, 800.0, 600.0], out, [9, 9, 9], Sink::Png(path.clone())).expect("a PNG");
        assert_eq!(png, Payload::Png(path.clone()));
        let header = std::fs::read(&path).unwrap();
        let png_w = u32::from_be_bytes(header[16..20].try_into().unwrap());
        assert_eq!(png_w, out.0, "at dpr {dpr}");
    }
    // a raster lowered below the density (adaptive resolution) is still rendered at the size asked for
    let tile = v.snapshot([0.0, 0.0, 800.0, 600.0], (1200, 900), [9, 9, 9], Sink::Tile).expect("a lowered tile");
    let (w, h, bytes) = rgb(&tile);
    assert_eq!((w, h), (1200, 900));
    assert_eq!(pixel(bytes, w, w / 2, 2), [255, 0, 0]);
    assert_eq!(pixel(bytes, w, w / 2, h - 2), [0, 0, 255], "the band's bottom is the page's, not the background");
    // rendered at the density, not a 1x picture scaled up: a CSS px half red, half blue is two pixels at 2x
    let half = "<html><body style='margin:0;background:#fff'><div style='width:1px;height:1px;\
        background:linear-gradient(90deg, #f00 50%, #00f 50%)'></div></body></html>";
    v.open(dir.path(), "half.html", half);
    let tile = v.snapshot([0.0, 0.0, 800.0, 600.0], (1600, 1200), [9, 9, 9], Sink::Tile).expect("a tile");
    let (w, _, bytes) = rgb(&tile);
    let (left, right) = (pixel(bytes, w, 0, 0), pixel(bytes, w, 1, 0));
    assert!(left[0] > 200 && left[2] < 60, "the pixel's left half is red: {left:?}");
    assert!(right[2] > 200 && right[0] < 60, "its right half is blue: {right:?}");
}

fn cdp_zoom_lays_the_page_out_again() {
    let v = start();
    let dir = tempfile::tempdir().unwrap();
    v.web.set_frame(800.0, 600.0);
    v.open(dir.path(), "bands.html", BANDS);
    v.web.set_zoom(150);
    // the frame keeps its points, plus the slack at a zoom other than 100 %
    assert_eq!((v.web.frame(), v.web.zoom()), ((800.0, 600.0 + geom::slack(1.5)), 1.5));
    assert_eq!(v.eval("String(window.innerWidth)").as_deref(), Some("533"), "800 pt at 150 % is 533 CSS px");
    // 300 CSS px of red are 450 points tall
    let tile = v.snapshot([0.0, 0.0, 800.0, 600.0], (800, 600), [9, 9, 9], Sink::Tile).expect("a tile");
    let (w, _, bytes) = rgb(&tile);
    assert_eq!(pixel(bytes, w, 400, 440), [255, 0, 0]);
    assert_eq!(pixel(bytes, w, 400, 460), [0, 0, 255]);
    v.web.set_zoom(100);
    assert_eq!((v.web.frame(), v.web.zoom()), ((800.0, 600.0), 1.0));
    assert_eq!(v.eval("String(window.innerWidth)").as_deref(), Some("800"));
}

fn cdp_tile_fills_below_the_band_with_bg() {
    let v = start();
    let dir = tempfile::tempdir().unwrap();
    v.web.set_frame(800.0, 600.0);
    v.open(dir.path(), "bands.html", BANDS);
    // the document ends 200 pt into the view: a band of 200 pt fills the tile's top third, the rest is `bg`
    let bg = [1, 2, 3];
    let tile = v.snapshot([0.0, 0.0, 800.0, 200.0], (800, 600), bg, Sink::Tile).expect("a tile");
    let (w, h, bytes) = rgb(&tile);
    let rows = geom::image_rows(&Band { offset_pt: 0.0, height_pt: 200.0 }, 600.0, 600) as u32;
    assert_eq!(rows, 200);
    assert_eq!(pixel(bytes, w, 400, 0), [255, 0, 0]);
    assert_eq!(pixel(bytes, w, 400, rows - 1), [255, 0, 0]);
    for y in [rows, rows + 1, h / 2, h - 1] {
        assert_eq!(pixel(bytes, w, 400, y), bg, "row {y}");
    }
    // and a band taken lower in the view: the scrolled page's own pixels, from the view's top
    assert_eq!(v.eval("window.scrollTo(0, 250); String(window.scrollY)").as_deref(), Some("250"));
    let tile = v.snapshot([0.0, 0.0, 800.0, 600.0], (800, 600), bg, Sink::Tile).expect("a tile");
    let (w, _, bytes) = rgb(&tile);
    assert_eq!(pixel(bytes, w, 400, 10), [255, 0, 0], "50 px of red left at the top");
    assert_eq!(pixel(bytes, w, 400, 100), [0, 0, 255], "then blue");
    let tile = v.snapshot([0.0, 100.0, 800.0, 100.0], (800, 600), bg, Sink::Tile).expect("a tile");
    let (w, _, bytes) = rgb(&tile);
    assert_eq!(pixel(bytes, w, 400, 10), [0, 0, 255], "a band from the view's point 100");
}

/// `find`'s small page: blocks, a script, a table with line numbers (`td.n`, skipped), as in `mac_selection`.
const SMALL: &str = "<html><body style='margin:8px;font:16px serif'><h1>Title</h1><p id=p>alpha <b>bold</b> beta</p>\
    <script>var x = 1;</script><ul id=u><li>one</li><li>two <i>it</i> end</li></ul>\
    <table><tr><td class=n>1</td><td class=c>code one</td></tr><tr><td class=n>2</td><td class=c>code two</td></tr>\
    </table><hr><p id=q>last paragraph</p></body></html>";

fn cdp_find_marks_matches() {
    let v = start();
    let dir = tempfile::tempdir().unwrap();
    v.web.set_frame(600.0, 400.0);
    v.open(dir.path(), "small.html", SMALL);
    let q = |text: &str| FindQuery { text: text.into(), case: false, word: false, regex: false };
    let reply = v.eval(&script::find(&q("code"), 0)).expect("find answers");
    let [count, index, y]: [i64; 3] = serde_json::from_str(&reply).unwrap();
    assert_eq!((count, index), (2, 0), "{reply}");
    assert!(y > 0, "{reply}");
    // the same counts as on WebKit (`mac_selection`): the script and the line numbers are passed over
    let counts: Vec<i64> = ["e", "1", "alpha bold", "two"]
        .iter()
        .map(|t| serde_json::from_str::<[i64; 3]>(&v.eval(&script::find(&q(t), 0)).unwrap()).unwrap()[0])
        .collect();
    assert_eq!(counts, [7, 0, 1, 2]);
    // and the matches are marked
    assert_eq!(v.eval("String(CSS.highlights.get('peek-find').size)").as_deref(), Some("2"));
    // the page's own script never ran: page scripts are off
    assert_eq!(v.eval("typeof x").as_deref(), Some("undefined"));
    // skipped elements that are last children (as `mac_selection` checks on WebKit): the walk climbs out of them
    v.open(dir.path(), "ends.html", ENDS);
    let counts: Vec<[i64; 2]> = [("part", 0), ("div", 1), ("div end", 0), ("2", 0), ("3", 0)]
        .iter()
        .map(|(t, i)| {
            let reply = v.eval(&script::find(&q(t), *i)).unwrap();
            let [count, index, _] = serde_json::from_str::<[i64; 3]>(&reply).unwrap();
            [count, index]
        })
        .collect();
    assert_eq!(counts, [[1, 0], [2, 1], [1, 0], [0, 0], [0, 0]]);
    // and its scripts did not run either: page scripts stay off on a later load
    assert_eq!(v.eval("typeof y + ' ' + typeof z").as_deref(), Some("undefined undefined"));
}

fn cdp_scripts_stay_off_in_a_cross_origin_frame() {
    // an HTML file embedding a remote frame (a video, a widget): WebKit runs none of the frame's scripts, nor may
    // Chrome. The frame's script would ask for `/ran` at once; the image after it, `/after`, shows the frame loaded.
    let frame = |path: &str| match path {
        "/frame" => common::Reply::Body(
            b"<html><body><script>new Image().src = '/ran';</script><img src='/after'></body></html>".to_vec(),
        ),
        _ => common::Reply::Body(Vec::new()),
    };
    let (port, asked) = common::serve(frame);
    let v = start();
    let dir = tempfile::tempdir().unwrap();
    v.web.set_frame(600.0, 400.0);
    let page = format!("<html><body><iframe src='http://127.0.0.1:{port}/frame'></iframe></body></html>");
    v.open(dir.path(), "framed.html", &page);
    let start = Instant::now();
    while !asked.lock().unwrap().iter().any(|p| p == "/after") {
        assert!(start.elapsed() < Duration::from_secs(20), "the frame did not load: {:?}", asked.lock().unwrap());
        v.wait(20);
    }
    // a script that ran asked for `/ran` before the image after it: give a late request time to arrive
    v.wait(500);
    let asked = asked.lock().unwrap().clone();
    assert!(!asked.iter().any(|p| p == "/ran"), "the frame's script ran: {asked:?}");
}

/// The last view top is the page's last rows on the pane's last row, also for a page shorter than the web view: the
/// view is a tile tall, so a page between the pane and a tile in height is where `scrollHeight` (never less than the
/// view) would give the tile's height. Cells of 9 x 20 px, as herdr reports them; the budget makes a tile 30 rows.
fn cdp_scroll_ends_at_the_page_end() {
    let v = start();
    let dir = tempfile::tempdir().unwrap();
    let g = Geometry { cols: 40, rows: 10, cell_w: 9, cell_h: 20 };
    let (scroll_rows, tile_row_bytes) = (9u32, 40 * 9 * 3 * 20);
    let budget = STRIP_RESERVE_BYTES + 120 * tile_row_bytes;
    // pages of 15 rows (taller than the pane, shorter than a tile) and of 31 (just over a tile)
    for dpr in [1.0, 2.0] {
        let mut vp = Viewport { g, dpr, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget };
        assert_eq!(vp.tile_rows(), 30);
        let (w, h) = vp.frame_pt();
        v.web.set_frame(w, h);
        v.web.set_dpr(dpr);
        for rows in [15u64, 31] {
            let css = vp.rows_to_css(rows);
            // a doctype, as peek's own pages have (`page`): in quirks mode the root is as tall as the viewport
            let html = format!("<!doctype html><body style='margin:0'><div style='height:{css}px'></div></body>");
            v.open(dir.path(), &format!("p{rows}-{dpr}.html"), &html);
            let ready = script::decode::<script::ReadyReply>(v.eval(&script::ready(7))).expect("a ready reply");
            let width = script::decode::<script::WidthReply>(v.eval(&script::width_probe())).expect("a width reply");
            assert_eq!((ready.1, width.1), (css, css), "the page's height, {rows} rows at dpr {dpr}");
            vp.doc_h = ready.1;
            assert_eq!(vp.max_top(scroll_rows), rows - scroll_rows as u64, "{rows} rows at dpr {dpr}");
        }
    }
}

/// The trailing-skips page of `mac_selection`: a script ending a `div` (text after it) and one ending the body.
const ENDS: &str = "<html><body style='margin:8px;font:16px serif'><div><p>first part</p>text in div\
    <script>var y = 2;</script></div>after the div <b>end</b><script>var z = 3;</script></body></html>";

fn cdp_loads_a_page_under_a_korean_folder() {
    let v = start();
    let root = tempfile::tempdir().unwrap();
    // "Korean docs" written in Korean, with a space: the page and its image under it load by their file:// URLs
    let dir = root.path().join("\u{d55c}\u{ae00} \u{bb38}\u{c11c}");
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("\u{adf8}\u{b9bc} 1.png"), tiny_png()).unwrap();
    v.web.set_frame(600.0, 400.0);
    let html = "<html><body><p>\u{c548}\u{b155}</p><img id=i src='\u{adf8}\u{b9bc}%201.png'></body></html>";
    v.open(&dir, "\u{bb38}\u{c11c}.html", html);
    assert_eq!(v.eval("document.body.innerText.trim()").as_deref(), Some("\u{c548}\u{b155}"));
    let image = "const i = document.getElementById('i'); i.complete + ' ' + i.naturalWidth + 'x' + i.naturalHeight";
    assert_eq!(v.eval(image).as_deref(), Some("true 3x2"));
}

/// A 3 x 2 red PNG.
fn tiny_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, 3, 2);
    enc.set_color(png::ColorType::Rgb);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header().unwrap().write_image_data(&[255, 0, 0].repeat(6)).unwrap();
    out
}

fn cdp_selection_rects_over_three_lines() {
    let v = start();
    let dir = tempfile::tempdir().unwrap();
    v.web.set_frame(300.0, 400.0);
    // three lines whatever the fonts: broken by hand
    let html = "<html><body style='margin:0;font:16px/20px serif'><p id=p style='margin:0'>\
        one two three<br>four five six<br>seven eight nine</p></body></html>";
    v.open(dir.path(), "lines.html", html);
    let set = "const p = document.getElementById('p'); const r = new Range(); r.setStart(p.firstChild, 0); \
        r.setEnd(p.lastChild, p.lastChild.data.length); window.peekSel = { anchor: null, range: r }; 'ok'";
    assert_eq!(v.eval(set).as_deref(), Some("ok"));
    let rects: Vec<[f64; 4]> = serde_json::from_str(&v.eval(&script::selection(SelOp::Rects)).unwrap()).unwrap();
    let mut tops: Vec<f64> = rects.iter().map(|r| r[1]).collect();
    tops.dedup_by(|a, b| (*a - *b).abs() < 1.0);
    assert_eq!(tops.len(), 3, "{rects:?}");
    assert!(tops.windows(2).all(|t| (t[1] - t[0] - 20.0).abs() < 1.0), "a line apart: {rects:?}");
}
