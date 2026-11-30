//! Every diagram format drawn in headless Chrome with page scripts off (`diagram_engine`'s cases), the renderers
//! from `$PEEK_TEST_RENDERERS`. Skipped, with a line saying so, when no Chrome or no renderers are found. On Linux
//! Chrome may only be started from the main thread, so this file runs without the test harness; the cases share
//! one Chrome.
mod common;
mod diagram_engine;

use diagram_engine::Engine;
use peek::base::platform::{ImageTransport, MainLoop, Payload, WebView};
use peek::cdp::launch::{find_for_tests, launch};
use peek::cdp::webview::CdpWebView;
use peek::portable::main_loop::ChannelLoop;
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

struct NoImages;
impl ImageTransport for NoImages {
    fn stash(&self, _: u32, _: u32, _: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String> {
        Err("no tiles here".into())
    }
    fn discard(&self, _: &Payload) {}
}

struct View {
    main: ChannelLoop,
    web: CdpWebView,
    pid: u32,
    _profile: tempfile::TempDir,
}

impl Engine for View {
    fn load(&self, url: &str) {
        self.web.load(url).unwrap();
    }

    fn eval(&self, js: &str) -> Option<String> {
        let slot: Rc<RefCell<Option<Option<String>>>> = Rc::default();
        let s = slot.clone();
        self.web.eval(js, Box::new(move |a| *s.borrow_mut() = Some(a)));
        self.main.run_until(|| slot.borrow().is_some());
        let answer = slot.borrow_mut().take().unwrap();
        answer
    }

    fn set_frame(&self, w: f64, h: f64) {
        self.web.set_frame(w, h);
    }

    fn wait(&self, ms: u64) {
        let done = Rc::new(RefCell::new(false));
        let d = done.clone();
        self.main.after(ms, Box::new(move || *d.borrow_mut() = true));
        self.main.run_until(|| *done.borrow());
    }
}

thread_local! {
    /// The one Chrome the cases share, and the renderers.
    static SHARED: RefCell<Option<(Rc<View>, PathBuf)>> = const { RefCell::new(None) };
}

fn launch_view() -> View {
    let chrome = find_for_tests().unwrap();
    let profile = tempfile::tempdir().unwrap();
    let main = ChannelLoop::new();
    let launched = launch(&chrome, profile.path(), main.poster()).expect("Chrome starts");
    let pid = launched.child.id();
    let web = CdpWebView::new(launched, Rc::new(NoImages), Box::new(|_| {}));
    web.set_dpr(1.0);
    web.set_zoom(100);
    web.set_frame(800.0, 600.0);
    View { main, web, pid, _profile: profile }
}

/// Run case `i` of `diagram_engine::CASES` on the shared Chrome.
fn case(i: usize) {
    let (view, root) = SHARED.with(|s| s.borrow().clone()).unwrap();
    common::kill_on_timeout(view.pid);
    view.web.set_frame(800.0, 600.0);
    (diagram_engine::CASES[i].1)(&*view, &root);
}

macro_rules! cases {
    ($($i:literal),*) => {
        [$((diagram_engine::CASES[$i].0, { fn c() { case($i) } c as fn() })),*]
    };
}

fn main() {
    if find_for_tests().is_none() {
        common::no_chrome("cdp_diagrams");
        return;
    }
    let Some(root) = diagram_engine::renderers("cdp_diagrams") else { return };
    SHARED.with(|s| *s.borrow_mut() = Some((Rc::new(launch_view()), root)));
    let cases = cases!(0, 1, 2, 3, 4, 5, 6, 7, 8);
    assert_eq!(cases.len(), diagram_engine::CASES.len());
    common::main_thread_tests(&cases, Duration::from_secs(90));
    SHARED.with(|s| s.borrow_mut().take());
}
