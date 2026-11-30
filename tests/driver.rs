//! The driver over fake adapters: `driver::execute` runs effects in order, and what comes back is posted as events;
//! failures reach the core with their cause (Task 8 ruling B).
mod common;

use peek::base::ansi;
use peek::base::geom::{self, Geometry};
use peek::base::platform::{
    CopyError, CopyHandler, FileWatch, ImageTransport, LocalTime, MainLoop, Opener, Payload, Platform, Png, Poster,
    Sink, System, SystemValues, Tty, WebView,
};
use peek::core::{AfterTile, Effect, Event, Measure, Reading, Reply, Timer};
use peek::driver;
use std::any::Any;
use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;

/// A web view that answers at once: every eval with `reply`, every snapshot with `snapshot`; it records what it was
/// asked.
struct FakeWeb {
    reply: String,
    frame: (f64, f64),
    zoom: f64,
    snapshot: Result<Payload, String>,
    evals: RefCell<Vec<String>>,
    rects: RefCell<Vec<[f64; 4]>>,
    sizes: RefCell<Vec<(f64, f64, u32)>>,
    dprs: RefCell<Vec<f64>>,
}

impl WebView for FakeWeb {
    fn load(&self, url: &str) -> Result<(), String> {
        if url.starts_with("file://") { Ok(()) } else { Err(format!("bad page URL {url}")) }
    }
    fn eval(&self, js: &str, done: Box<dyn FnOnce(Option<String>)>) {
        self.evals.borrow_mut().push(js.to_string());
        done(Some(self.reply.clone()))
    }
    fn set_frame(&self, w: f64, h: f64) {
        self.sizes.borrow_mut().push((w, h, 0));
    }
    fn set_zoom(&self, pct: u32) {
        self.sizes.borrow_mut().push((0.0, 0.0, pct));
    }
    fn set_dpr(&self, dpr: f64) {
        self.dprs.borrow_mut().push(dpr);
    }
    fn frame(&self) -> (f64, f64) {
        self.frame
    }
    fn zoom(&self) -> f64 {
        self.zoom
    }
    fn snapshot(
        &self, rect: [f64; 4], _: (u32, u32), _: [u8; 3], _: Sink, done: Box<dyn FnOnce(Result<Payload, String>)>,
    ) {
        self.rects.borrow_mut().push(rect);
        done(self.snapshot.clone())
    }
}

struct Loop;
impl MainLoop for Loop {
    fn post(&self, f: Box<dyn FnOnce() + Send>) {
        f()
    }
    fn after(&self, _: u64, f: Box<dyn FnOnce()>) {
        f()
    }
    fn run(&self) {}
    fn poster(&self) -> Poster {
        Arc::new(|f| f())
    }
}

/// What the terminal was given and what was posted back, in order (`execute`'s test).
#[derive(Debug, PartialEq)]
enum Seen {
    Write(String),
    Posted(Event),
    Discarded(Payload),
}

thread_local! { static SEEN: RefCell<Vec<Seen>> = const { RefCell::new(Vec::new()) }; }

/// The adapters the driver does not touch, but for the terminal's writes, which go to `SEEN`.
struct Unused;
impl System for Unused {
    fn values(&self) -> SystemValues {
        SystemValues { dpr: 2.0, scales: vec![2.0], dark: false, double_click_ms: 500.0, default_font_pt: None }
    }
    fn local_time(&self) -> LocalTime {
        LocalTime { year: 2026, month: 11, day: 22, hour: 0, minute: 0, second: 0 }
    }
}
impl CopyHandler<str> for Unused {
    fn copy(&self, _: &str) -> Result<(), String> {
        Err("unused".into())
    }
}
impl CopyHandler<Png> for Unused {
    fn copy(&self, _: &Png) -> Result<(), String> {
        Err("unused".into())
    }
}
impl FileWatch for Unused {
    fn watch(&self, _: &Path, _: Box<dyn Fn() + Send>) -> Box<dyn Any> {
        Box::new(())
    }
}
impl Opener for Unused {
    fn open(&self, _: &str) -> std::io::Result<()> {
        Ok(())
    }
}
impl Tty for Unused {
    fn raw(&self) -> Box<dyn Any + Send> {
        Box::new(())
    }
    fn size(&self) -> Geometry {
        Geometry { cols: 80, rows: 24, cell_w: 8, cell_h: 18 }
    }
    fn pixel_size_known(&self) -> bool {
        true
    }
    fn resized(&self) -> bool {
        false
    }
    fn interrupted(&self) -> bool {
        false
    }
    fn read(&self, _: u64) -> Vec<u8> {
        Vec::new()
    }
    fn closed(&self) -> bool {
        false
    }
    fn write(&self, s: &str) {
        SEEN.with(|seen| seen.borrow_mut().push(Seen::Write(s.into())));
    }
}
impl ImageTransport for Unused {
    fn stash(&self, _: u32, _: u32, _: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String> {
        Err("unused".into())
    }
    fn discard(&self, payload: &Payload) {
        SEEN.with(|seen| seen.borrow_mut().push(Seen::Discarded(payload.clone())));
    }
}

fn platform(web: Rc<FakeWeb>) -> Platform {
    Platform {
        web,
        main: Rc::new(Loop),
        system: Rc::new(Unused),
        copy_text: Some(Rc::new(Unused)),
        copy_image: Some(Rc::new(Unused)),
        watch: Rc::new(Unused),
        opener: Arc::new(Unused),
        tty: Arc::new(Unused),
        images: Rc::new(Unused),
    }
}

fn fake(reply: &str, snapshot: Result<Payload, String>) -> Rc<FakeWeb> {
    Rc::new(FakeWeb {
        reply: reply.into(),
        frame: (600.0, 500.0 + geom::slack(1.5)),
        zoom: 1.5,
        snapshot,
        evals: RefCell::new(Vec::new()),
        rects: RefCell::new(Vec::new()),
        sizes: RefCell::new(Vec::new()),
        dprs: RefCell::new(Vec::new()),
    })
}

/// Run `effects` through the fakes; what the terminal and the image transport got and what was posted, in order.
fn run(web: Rc<FakeWeb>, effects: Vec<Effect>) -> Vec<Seen> {
    driver::execute(&platform(web), effects, |ev| SEEN.with(|seen| seen.borrow_mut().push(Seen::Posted(ev))));
    SEEN.with(|seen| seen.take())
}

#[test]
fn a_load_comes_back_at_once_with_whether_it_took() {
    let web = fake("null", Err("unused".into()));
    let effects = vec![
        Effect::Load { url: "not a url".into(), marker: 7 },
        Effect::Load { url: "file:///p/8.html?peek=8".into(), marker: 8 },
        Effect::Write("after".into()),
    ];
    assert_eq!(run(web.clone(), effects), vec![
        Seen::Posted(Event::LoadStarted { marker: 7, result: Err("bad page URL not a url".into()) }),
        Seen::Posted(Event::LoadStarted { marker: 8, result: Ok(()) }),
        Seen::Write("after".into()),
    ]);
    assert!(web.evals.borrow().is_empty(), "the core polls the page, not the driver");
}

#[test]
fn a_snapshot_comes_back_with_its_pixels_or_its_cause() {
    let web = fake("null", Err("snapshot failed".into()));
    let reply = Reply::Tile { hold: 3, generation: 1, tile: 0, then: AfterTile::Prefetch, t0: 0.0 };
    let rect = [0.0, 3.0, 600.0, 500.0];
    let snapshot = Effect::Snapshot { rect, out: (1200, 1000), bg: [0; 3], sink: Sink::Tile, reply: reply.clone() };
    assert_eq!(run(web.clone(), vec![snapshot]), vec![Seen::Posted(Event::Snapshotted(
        reply,
        Err("snapshot failed".into())
    ))]);
    assert_eq!(web.rects.borrow().as_slice(), [rect]);
}

#[test]
fn tiles_go_to_the_terminal_and_stale_pixels_are_freed() {
    let shm = Payload::Shm { name: "peek-1".into(), w: 4, h: 2 };
    let rgb = Payload::Rgb { w: 1, h: 1, bytes: vec![1, 2, 3] };
    let effects =
        vec![Effect::Transmit(9, shm.clone()), Effect::Transmit(10, rgb.clone()), Effect::Discard(shm.clone())];
    assert_eq!(run(fake("null", Err("unused".into())), effects), vec![
        Seen::Write(ansi::transmit_shm(9, "peek-1", 4, 2)),
        Seen::Write(ansi::transmit_direct_rgb(10, 1, 1, &[1, 2, 3])),
        Seen::Discarded(shm),
    ]);
    assert!(ansi::transmit_direct_rgb(10, 1, 1, &[1, 2, 3]).contains("f=24"), "an in-memory tile is RGB");
}

#[test]
fn a_measure_and_a_png_copy_come_back_at_once() {
    let web = fake("null", Err("unused".into()));
    let effects = vec![
        Effect::SetFrame(600.0, 1310.0),
        Effect::SetZoom(150),
        Effect::Measure(Measure::Resize),
        Effect::CopyPng("/shots/a.png".into()),
        Effect::Write("after".into()),
    ];
    let reading = Reading {
        size: Geometry { cols: 80, rows: 24, cell_w: 8, cell_h: 18 },
        pixels_known: true,
        time: LocalTime { year: 2026, month: 11, day: 22, hour: 0, minute: 0, second: 0 },
    };
    assert_eq!(run(web.clone(), effects), vec![
        Seen::Posted(Event::Measured(Measure::Resize, reading)),
        Seen::Posted(Event::PngCopied { path: "/shots/a.png".into(), result: Err(CopyError::Failed("unused".into())) }),
        Seen::Write("after".into()),
    ]);
    assert_eq!(web.sizes.borrow().as_slice(), [(600.0, 1310.0, 0), (0.0, 0.0, 150)]);
}

#[test]
fn execute_runs_effects_in_order_and_posts_what_comes_back() {
    // the fake view answers every script at once and the fake loop's timers fire at once, so the order is the run's
    let web = fake("[2,0,300]", Err("unused".into()));
    let effects = vec![
        Effect::Write("a".into()),
        Effect::PointerDone,
        Effect::Eval("find()".into(), Reply::FindClear { marker: 3 }),
        Effect::After(700, Timer::Toast { id: 4 }),
        Effect::Write("b".into()),
    ];
    driver::execute(&platform(web.clone()), effects, |ev| SEEN.with(|seen| seen.borrow_mut().push(Seen::Posted(ev))));
    let expected = vec![
        Seen::Write("a".into()),
        Seen::Posted(Event::PointerDone),
        Seen::Posted(Event::Evaluated(Reply::FindClear { marker: 3 }, Some("[2,0,300]".into()))),
        Seen::Posted(Event::Timer(Timer::Toast { id: 4 })),
        Seen::Write("b".into()),
    ];
    assert_eq!(SEEN.with(|seen| seen.take()), expected);
    assert_eq!(web.evals.borrow().as_slice(), ["find()"]);
}

#[test]
fn a_copy_comes_back_with_its_result() {
    // the fake clipboard refuses with "unused": the cause reaches the core, which puts it in the toast
    let web = fake("null", Err("unused".into()));
    let effects = vec![Effect::CopyText("two words".into()), Effect::Write("after".into())];
    driver::execute(&platform(web), effects, |ev| SEEN.with(|seen| seen.borrow_mut().push(Seen::Posted(ev))));
    let expected = vec![
        Seen::Posted(Event::Copied { chars: 9, result: Err(CopyError::Failed("unused".into())) }),
        Seen::Write("after".into()),
    ];
    assert_eq!(SEEN.with(|seen| seen.take()), expected);
}

#[test]
fn a_copy_without_a_handler_is_not_available() {
    // a platform with no clipboard to copy to: both copies come back at once as not available
    let p = Platform { copy_text: None, copy_image: None, ..platform(fake("null", Err("unused".into()))) };
    let effects = vec![Effect::CopyText("two words".into()), Effect::CopyPng("/shots/a.png".into())];
    driver::execute(&p, effects, |ev| SEEN.with(|seen| seen.borrow_mut().push(Seen::Posted(ev))));
    let expected = vec![
        Seen::Posted(Event::Copied { chars: 9, result: Err(CopyError::NotAvailable) }),
        Seen::Posted(Event::PngCopied { path: "/shots/a.png".into(), result: Err(CopyError::NotAvailable) }),
    ];
    assert_eq!(SEEN.with(|seen| seen.take()), expected);
}

/// A file watch that reports one change at once, and says when its guard is dropped.
struct OneChange(Rc<RefCell<Vec<String>>>);
impl FileWatch for OneChange {
    fn watch(&self, path: &Path, on_change: Box<dyn Fn() + Send>) -> Box<dyn Any> {
        self.0.borrow_mut().push(format!("watch {}", path.display()));
        on_change();
        Box::new(Dropped(self.0.clone()))
    }
}

struct Dropped(Rc<RefCell<Vec<String>>>);
impl Drop for Dropped {
    fn drop(&mut self) {
        self.0.borrow_mut().push("dropped".into());
    }
}

#[test]
fn a_watch_posts_the_file_changes_until_the_next_watch_ends_it() {
    let watched = Rc::new(RefCell::new(Vec::new()));
    let mut p = platform(fake("", Err("unused".into())));
    p.watch = Rc::new(OneChange(watched.clone()));
    let post = |ev| SEEN.with(|seen: &RefCell<Vec<Seen>>| seen.borrow_mut().push(Seen::Posted(ev)));
    let a = PathBuf::from("/x/a.md");
    driver::execute(&p, vec![Effect::Watch(Some(a.clone()))], post);
    assert_eq!(SEEN.with(|seen| seen.take()), vec![Seen::Posted(Event::FileChanged(a))]);
    assert_eq!(watched.borrow().as_slice(), ["watch /x/a.md"]);
    driver::execute(&p, vec![Effect::Watch(None)], post);
    assert_eq!(watched.borrow().as_slice(), ["watch /x/a.md", "dropped"]);
    assert_eq!(SEEN.with(|seen| seen.take()), vec![]);
}

#[test]
fn the_image_budget_is_the_terminals_unless_a_positive_number_of_mib_says_otherwise() {
    use peek::base::geom::TERMINAL_BUDGET;
    use peek::driver::image_budget;
    assert_eq!(image_budget(None), (TERMINAL_BUDGET, None));
    assert_eq!(image_budget(Some("16")), (16 * 1024 * 1024, None));
    assert_eq!(image_budget(Some(" 1024 ")), (1024 * 1024 * 1024, None));
    // a value that is not a positive whole number is ignored, and says why
    for bad in ["0", "-3", "1.5", "lots", ""] {
        let (budget, why) = image_budget(Some(bad));
        assert_eq!(budget, TERMINAL_BUDGET, "{bad:?}");
        assert!(why.is_some_and(|w| w.contains("positive whole number")), "{bad:?}");
    }
}

#[test]
fn the_web_view_follows_the_cores_dpr() {
    // `driver::step` is what each event goes through: the core handles it, then the web view is told the pane's dpr
    // when it changed, before the effects run (a snapshot among them renders at it)
    use peek::base::geom::Viewport;
    use peek::core::Viewer;
    let web = fake("", Err("none".into()));
    let p = platform(web.clone());
    let vp = Viewport { g: p.tty.size(), dpr: 1.0, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget: 1 << 24 };
    let base = tempfile::tempdir().unwrap();
    let mut core = Viewer::new(vp, base.path().to_path_buf(), 400.0, false);
    driver::step(&mut core, &p, Event::PointerDone, 0.0);
    assert_eq!(*web.dprs.borrow(), [1.0], "the first dpr is given");
    driver::step(&mut core, &p, Event::PointerDone, 1.0);
    assert_eq!(*web.dprs.borrow(), [1.0], "an unchanged dpr is not given again");
    core.vp.dpr = 2.0;
    driver::step(&mut core, &p, Event::PointerDone, 2.0);
    assert_eq!(*web.dprs.borrow(), [1.0, 2.0], "a changed dpr is given");
}

#[test]
fn the_stamp_reaches_the_viewer() {
    let tmp = common::Temp::new();
    let stamp = tmp.root.join("renderers/changed");
    std::fs::create_dir_all(stamp.parent().unwrap()).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let tx = std::sync::Mutex::new(tx);
    driver::follow_renderers(stamp.clone(), move |ev| tx.lock().unwrap().send(ev).unwrap());
    // the follower has read the stamp's time (none yet) before it changes
    std::thread::sleep(std::time::Duration::from_millis(700));
    std::fs::write(&stamp, "").unwrap();
    let ev = rx.recv_timeout(std::time::Duration::from_secs(2)).expect("the change is posted within 2 s");
    assert_eq!(ev, Event::RenderersChanged);
}
