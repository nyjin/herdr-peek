//! The web view renders a snapshot at the pixel width asked for (`out_px`), whatever scale it believed its snapshots
//! come back at: an image at the wrong density, too wide or too narrow, is measured and the snapshot taken again.
//! macOS only. WebKit needs the main thread and its run loop, so this test runs without the test harness
//! (`harness = false` in `Cargo.toml`): a panic fails it. It runs in a local `cargo test` only: on CI (`$CI` set, as
//! GitHub Actions sets it) it returns at once, so the release's test run never waits on WebKit.
#[cfg(target_os = "macos")]
fn main() {
    mac::run();
}

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
mod mac {
    use objc2::MainThreadMarker;
    use objc2_app_kit::NSScreen;
    use objc2_foundation::{NSDate, NSDefaultRunLoopMode, NSRunLoop};
    use peek::base::platform::{ImageTransport, Payload, Sink, WebView};
    use peek::mac::main_loop::MacLoop;
    use peek::mac::webview::MacWebView;
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    /// A 200 x 100 pt band asked for at 300 px wide: 1.5 px per point, a density no screen has, so the snapshot must
    /// be rendered at it rather than at the screen's scale.
    const RECT: [f64; 4] = [0.0, 0.0, 200.0, 100.0];
    const TARGET: u32 = 300;

    /// Tiles are not taken here; a PNG needs no image transport.
    struct NoImages;
    impl ImageTransport for NoImages {
        fn stash(&self, _: u32, _: u32, _: &mut dyn FnMut(&mut [u8])) -> Result<Payload, String> {
            Err("no tiles here".into())
        }
        fn discard(&self, _: &Payload) {}
    }

    /// Run the main run loop until `done` says so; fail after 30 s.
    fn spin(what: &str, done: impl Fn() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(30), "{what}: nothing after 30 s");
            let until = NSDate::dateWithTimeIntervalSinceNow(0.02);
            unsafe { NSRunLoop::currentRunLoop().runMode_beforeDate(NSDefaultRunLoopMode, &until) };
        }
    }

    /// A PNG's width in pixels, from its header.
    fn png_width(path: &Path) -> u32 {
        let bytes = std::fs::read(path).unwrap();
        u32::from_be_bytes(bytes[16..20].try_into().unwrap())
    }

    /// A screenshot of `RECT` at `TARGET` px from a web view that first believes its snapshots come back at
    /// `believed` px per point: the PNG's width.
    fn screenshot(mtm: MainThreadMarker, page: &str, png: &Path, believed: f64) -> u32 {
        let web = MacWebView::with_scale(mtm, Rc::new(NoImages), believed);
        web.set_frame(RECT[2], RECT[3]);
        web.load(page).unwrap();
        let ready = Rc::new(RefCell::new(None::<String>));
        spin("the page's load", || {
            let r = ready.clone();
            web.eval("document.readyState", Box::new(move |a| *r.borrow_mut() = a));
            let complete = ready.borrow().as_deref() == Some("complete");
            complete
        });
        let result = Rc::new(RefCell::new(None));
        let r = result.clone();
        let sink = Sink::Png(png.to_path_buf());
        web.snapshot(RECT, (TARGET, 0), [255, 255, 255], sink, Box::new(move |p| *r.borrow_mut() = Some(p)));
        spin("the snapshot", || result.borrow().is_some());
        let taken = result.borrow_mut().take().unwrap();
        assert!(taken.is_ok(), "{taken:?}");
        png_width(png)
    }

    pub fn run() {
        if std::env::var_os("CI").is_some() {
            println!("mac_snapshot: skipped on CI: WebKit tests run locally");
            return;
        }
        let mtm = MainThreadMarker::new().expect("a harness-less test runs on the main thread");
        let _app = MacLoop::new(mtm);
        let Some(screen) = NSScreen::mainScreen(mtm) else {
            println!("mac_snapshot: skipped, no screen");
            return;
        };
        let scale = screen.backingScaleFactor();
        let dir = tempfile::tempdir().unwrap();
        let page = dir.path().join("page.html");
        std::fs::write(&page, "<html><body style='margin:0;background:#3a7'><p>density</p></body></html>").unwrap();
        let url = format!("file://{}", page.display());
        // believed below the screen's scale, the first image comes back too wide; above it, too narrow
        for (case, believed) in [("believed below the screen's scale", scale / 2.0), ("believed above it", scale * 2.0)] {
            let width = screenshot(mtm, &url, &dir.path().join(format!("{believed}.png")), believed);
            assert_eq!(width, TARGET, "{case} (screen {scale}, believed {believed})");
            println!("mac_snapshot: {case}: {width} px, as asked");
        }
        println!("mac_snapshot: ok");
    }
}
