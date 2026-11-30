//! Every diagram format drawn in WebKit with page scripts off (`diagram_engine`'s cases), the renderers from
//! `$PEEK_TEST_RENDERERS`. macOS only. Like `mac_snapshot` it runs without the test harness (WebKit needs the main
//! thread's run loop) and returns at once on CI.
#[cfg(target_os = "macos")]
mod common;
#[cfg(target_os = "macos")]
mod diagram_engine;

#[cfg(target_os = "macos")]
fn main() {
    mac::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod mac {
    use super::diagram_engine::{self, Engine};
    use objc2::MainThreadMarker;
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
    use peek::base::platform::{ImageTransport, Payload, WebView};
    use peek::mac::main_loop::MacLoop;
    use peek::mac::webview::MacWebView;
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    struct NoImages;
    impl ImageTransport for NoImages {
        fn stash(&self, _: u32, _: u32, _: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String> {
            Err("no tiles here".into())
        }
        fn discard(&self, _: &Payload) {}
    }

    fn spin(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(60), "{what}: nothing after 60 s");
            let until = NSDate::dateWithTimeIntervalSinceNow(0.005);
            unsafe { NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &until) };
        }
    }

    struct View(MacWebView);

    impl Engine for View {
        fn load(&self, url: &str) {
            self.0.load(url).unwrap();
        }

        /// The answer, nudging out one WebKit holds until the next script, as the viewer does.
        fn eval(&self, js: &str) -> Option<String> {
            let slot = Rc::new(RefCell::new(None::<Option<String>>));
            let s = slot.clone();
            self.0.eval(js, Box::new(move |a| *s.borrow_mut() = Some(a)));
            let last = RefCell::new(Instant::now());
            spin("a script's answer", || {
                if last.borrow().elapsed() > Duration::from_millis(100) {
                    self.0.eval("'nudge'", Box::new(|_| {}));
                    *last.borrow_mut() = Instant::now();
                }
                slot.borrow().is_some()
            });
            let answer = slot.borrow_mut().take().unwrap();
            answer
        }

        fn set_frame(&self, w: f64, h: f64) {
            self.0.set_frame(w, h);
        }

        fn wait(&self, ms: u64) {
            let until = Instant::now() + Duration::from_millis(ms);
            spin("a wait", || Instant::now() >= until);
        }
    }

    pub fn run() {
        if std::env::var_os("CI").is_some() {
            println!("mac_diagrams: skipped on CI: WebKit tests run locally");
            return;
        }
        let Some(root) = diagram_engine::renderers("mac_diagrams") else { return };
        let mtm = MainThreadMarker::new().expect("a harness-less test runs on the main thread");
        let _app = MacLoop::new(mtm);
        let filter = std::env::args().skip(1).find(|a| !a.starts_with('-'));
        let (mut passed, mut filtered) = (0, 0);
        for (name, case) in diagram_engine::CASES {
            if filter.as_ref().is_some_and(|f| !name.contains(f.as_str())) {
                filtered += 1;
                continue;
            }
            let web = MacWebView::new(mtm, Rc::new(NoImages));
            web.set_frame(800.0, 600.0);
            case(&View(web), &root);
            println!("test {name} ... ok");
            passed += 1;
        }
        println!("\ntest result: ok. {passed} passed; 0 failed; 0 ignored; 0 measured; {filtered} filtered out");
    }
}
