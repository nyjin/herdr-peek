//! The driver over fake adapters. `driver::web`: failures reach the caller with their cause (Task 8 ruling B), and
//! the band a capture asks for comes from the view's frame and zoom at the scroll reply. `driver::execute`: effects
//! run in order, and what comes back is posted as events.
use peek::base::geom::{self, Geometry};
use peek::base::platform::{
    Clipboard, FileWatch, ImageTransport, LocalTime, MainLoop, Opener, Payload, Platform, Poster, Sink, System,
    SystemValues, TokenStore, Tty, WebView,
};
use peek::core::{Call, Effect, Event, Reply, Timer};
use peek::driver::{self, web};
use std::any::Any;
use std::cell::RefCell;
use std::path::Path;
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
}

impl WebView for FakeWeb {
    fn load(&self, url: &str) -> Result<(), String> {
        if url.starts_with("file://") { Ok(()) } else { Err(format!("bad page URL {url}")) }
    }
    fn eval(&self, js: &str, done: Box<dyn FnOnce(Option<String>)>) {
        self.evals.borrow_mut().push(js.to_string());
        done(Some(self.reply.clone()))
    }
    fn set_frame(&self, _: f64, _: f64) {}
    fn set_zoom(&self, _: u32) {}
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
}

thread_local! { static SEEN: RefCell<Vec<Seen>> = const { RefCell::new(Vec::new()) }; }

/// The adapters the driver does not touch, but for the terminal's writes, which go to `SEEN`.
struct Unused;
impl System for Unused {
    fn values(&self) -> SystemValues {
        SystemValues { dpr: 2.0, dark: false, double_click_ms: 500.0 }
    }
    fn local_time(&self) -> LocalTime {
        LocalTime { year: 2026, month: 11, day: 22, hour: 0, minute: 0, second: 0 }
    }
}
impl Clipboard for Unused {
    fn change_count(&self) -> isize {
        0
    }
    fn text(&self) -> Option<String> {
        None
    }
    fn copy_text(&self, _: &str) -> Result<(), String> {
        Err("unused".into())
    }
    fn copy_png(&self, _: &Path) -> Result<(), String> {
        Err("unused".into())
    }
}
impl TokenStore for Unused {
    fn get(&self, _: &str) -> Option<String> {
        None
    }
    fn set(&self, _: &str, _: &str) -> std::io::Result<()> {
        Ok(())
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
    fn discard(&self, _: &Payload) {}
}

fn platform(web: Rc<FakeWeb>) -> Platform {
    Platform {
        web,
        main: Rc::new(Loop),
        system: Rc::new(Unused),
        clipboard: Rc::new(Unused),
        tokens: Arc::new(Unused),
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
    })
}

#[test]
fn a_malformed_page_url_fails_at_once() {
    let web = fake("null", Ok(Payload::Png("/x.png".into())));
    let got: Rc<RefCell<Option<Result<f64, String>>>> = Rc::new(RefCell::new(None));
    let g = got.clone();
    web::load_and_wait(&platform(web.clone()), "not a url", 7, move |r| *g.borrow_mut() = Some(r.map(|i| i.doc_h)));
    assert_eq!(*got.borrow(), Some(Err("bad page URL not a url".to_string())));
    assert!(web.evals.borrow().is_empty(), "no readiness poll for a page that never loads");
}

#[test]
fn a_failed_snapshot_says_why_and_the_band_comes_from_the_view() {
    // asked to scroll to 100 CSS px, the view stopped at 98: the band starts 2 CSS px (3 points at 150 %) down
    let web = fake("98", Err("snapshot failed".into()));
    let got: Rc<RefCell<Option<Result<Payload, String>>>> = Rc::new(RefCell::new(None));
    let g = got.clone();
    web::capture_band(&platform(web.clone()), 100.0, None, (1200, 1000), [0; 3], Sink::Tile, move |r| {
        *g.borrow_mut() = Some(r)
    });
    assert_eq!(*got.borrow(), Some(Err("snapshot failed".to_string())));
    let band = geom::band(100.0, 98.0, 1.5, 500.0 + geom::slack(1.5), None);
    assert_eq!(web.rects.borrow().as_slice(), [[0.0, band.offset_pt, 600.0, band.height_pt]]);
    assert_eq!(band.offset_pt, 3.0);
    // a screenshot's height is in CSS px, taken at the zoom of the scroll reply
    let web = fake("100", Ok(Payload::Png("/shot.png".into())));
    web::capture_band(&platform(web.clone()), 100.0, Some(200.0), (0, 0), [0; 3], Sink::Png("/shot.png".into()), |r| {
        assert_eq!(r, Ok(Payload::Png("/shot.png".into())))
    });
    assert_eq!(web.rects.borrow()[0][3], 300.0);
}

#[test]
fn execute_runs_effects_in_order_and_posts_what_comes_back() {
    // the fake view answers every script at once and the fake loop's timers fire at once, so the order is the run's
    let web = fake("[2,0,300]", Err("unused".into()));
    let effects = vec![
        Effect::Write("a".into()),
        Effect::Call(Call::Quit),
        Effect::Eval("find()".into(), Reply::FindClear { marker: 3 }),
        Effect::After(700, Timer::Toast { id: 4 }),
        Effect::Write("b".into()),
    ];
    driver::execute(&platform(web.clone()), effects, |ev| SEEN.with(|seen| seen.borrow_mut().push(Seen::Posted(ev))));
    let expected = vec![
        Seen::Write("a".into()),
        Seen::Posted(Event::Call(Call::Quit)),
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
        Seen::Posted(Event::Copied { chars: 9, result: Err("unused".into()) }),
        Seen::Write("after".into()),
    ];
    assert_eq!(SEEN.with(|seen| seen.take()), expected);
}
