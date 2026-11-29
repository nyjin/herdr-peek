//! The page's height in real WebKit, the one scrolling stops at (`script::ready`, `script::width_probe`): a page
//! shorter than the web view, which is a tile tall, reports its own height, not the view's, at 100 % and at page zooms
//! where the view's CSS height is fractional. macOS only. Like `mac_snapshot` it runs without the test harness
//! (WebKit needs the main thread's run loop) and returns at once on CI.
#[cfg(target_os = "macos")]
fn main() {
    mac::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
    use peek::base::geom;
    use peek::base::platform::{ImageTransport, Payload, WebView};
    use peek::mac::main_loop::MacLoop;
    use peek::mac::webview::MacWebView;
    use peek::services::script;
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
            assert!(start.elapsed() < Duration::from_secs(30), "{what}: nothing after 30 s");
            let until = NSDate::dateWithTimeIntervalSinceNow(0.02);
            unsafe { NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &until) };
        }
    }

    /// Run `js` and wait for its answer, nudging out one WebKit holds until the next script, as the viewer does.
    fn eval(web: &MacWebView, js: &str) -> String {
        let slot = Rc::new(RefCell::new(None::<Option<String>>));
        let s = slot.clone();
        web.eval(js, Box::new(move |a| *s.borrow_mut() = Some(a)));
        let last = RefCell::new(Instant::now());
        spin(js, || {
            if last.borrow().elapsed() > Duration::from_millis(100) {
                web.eval("'nudge'", Box::new(|_| {}));
                *last.borrow_mut() = Instant::now();
            }
            slot.borrow().is_some()
        });
        let answer = slot.borrow_mut().take().unwrap();
        answer.unwrap_or_else(|| panic!("no answer from: {js}"))
    }

    pub fn run() {
        if std::env::var_os("CI").is_some() {
            println!("mac_page_height: skipped on CI: WebKit tests run locally");
            return;
        }
        let mtm = MainThreadMarker::new().expect("a harness-less test runs on the main thread");
        let _app = MacLoop::new(mtm);
        let dir = tempfile::tempdir().unwrap();
        // a view 600 points tall, a tile's height; pages of 250 CSS px (taller than a pane of 9 rows of 20 px, shorter
        // than the view at every zoom here) and of 700 (taller than the view at every zoom here)
        for css in [250, 700] {
            let web = MacWebView::new(mtm, Rc::new(NoImages));
            web.set_frame(400.0, 600.0);
            let page = dir.path().join(format!("p{css}.html"));
            let html = format!("<!doctype html><body style='margin:0'><div style='height:{css}px'></div></body>");
            std::fs::write(&page, html).unwrap();
            web.load(&format!("file://{}", page.display())).unwrap();
            spin("the page's load", || eval(&web, "location.protocol + document.readyState") == "file:complete");
            // 110 % and 125 % are where WebKit's scrollHeight and innerHeight round a px apart
            for zoom in [100, 110, 125, 150] {
                web.set_zoom(zoom);
                // the zoom has taken effect once the view's CSS height is the frame's (and the slack's) over it
                let z = zoom as f64 / 100.0;
                let inner = ((600.0 + geom::slack(z)) / z).floor().to_string();
                spin("the zoom", || eval(&web, "String(window.innerHeight)") == inner);
                let ready = script::decode::<script::ReadyReply>(Some(eval(&web, &script::ready(0)))).unwrap();
                let width = script::decode::<script::WidthReply>(Some(eval(&web, &script::width_probe()))).unwrap();
                assert_eq!((ready.1, width.1), (css as f64, css as f64), "a page of {css} CSS px at {zoom} %");
            }
            println!("mac_page_height: a page of {css} CSS px reports its height at 100, 110, 125 and 150 %");
        }
        println!("mac_page_height: ok");
    }
}
