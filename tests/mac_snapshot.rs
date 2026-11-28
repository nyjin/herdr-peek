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
    use peek::unix::shm::ShmTransport;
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

    /// Load `page` into `web`, at the size of `RECT`, and wait until it is complete.
    fn load_page(web: &MacWebView, page: &str) {
        web.set_frame(RECT[2], RECT[3]);
        web.load(page).unwrap();
        let ready = Rc::new(RefCell::new(None::<String>));
        spin("the page's load", || {
            let r = ready.clone();
            web.eval("document.readyState", Box::new(move |a| *r.borrow_mut() = a));
            let complete = ready.borrow().as_deref() == Some("complete");
            complete
        });
    }

    /// The `len` bytes of the POSIX shared memory object `name`, as the terminal reads them.
    fn read_shm(name: &str, len: usize) -> Vec<u8> {
        let c = std::ffi::CString::new(name).unwrap();
        // SAFETY: open, map, copy and unmap an object a tile stash made, of at least `len` bytes.
        unsafe {
            let fd = libc::shm_open(c.as_ptr(), libc::O_RDONLY, 0);
            assert!(fd >= 0, "the tile's shared memory exists");
            let p = libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ, libc::MAP_SHARED, fd, 0);
            libc::close(fd);
            assert_ne!(p, libc::MAP_FAILED);
            let bytes = std::slice::from_raw_parts(p as *const u8, len).to_vec();
            libc::munmap(p, len);
            bytes
        }
    }

    /// A tile of a page with a red block in its top left corner, on a white background, goes to shared memory as RGB:
    /// the block is red bytes (255, 0, 0), the rest white, 3 bytes a pixel.
    fn tile_is_rgb(mtm: MainThreadMarker, scale: f64, dir: &Path) {
        let page = dir.join("red.html");
        let html = "<html><body style='margin:0;background:#fff'><div style='width:100px;height:50px;background:#f00'></div></body></html>";
        std::fs::write(&page, html).unwrap();
        let images = Rc::new(ShmTransport::new());
        let web = MacWebView::with_scale(mtm, images.clone(), scale);
        load_page(&web, &format!("file://{}", page.display()));
        // a snapshot taken the moment the load completes can come back blank (the viewer probes the page first): take
        // it again until it has a pixel that is not the background, within a bound
        let (w, h) = (TARGET, 150);
        let start = Instant::now();
        let taken = loop {
            let result = Rc::new(RefCell::new(None));
            let r = result.clone();
            web.snapshot(RECT, (w, h), [255, 255, 255], Sink::Tile, Box::new(move |p| *r.borrow_mut() = Some(p)));
            spin("the tile's snapshot", || result.borrow().is_some());
            let taken = result.borrow_mut().take().unwrap().expect("a tile");
            let Payload::Shm { name, .. } = &taken else { panic!("a tile in shared memory: {taken:?}") };
            let painted = read_shm(name, w as usize * h as usize * 3).chunks_exact(3).any(|px| px != [255, 255, 255]);
            if painted {
                break taken;
            }
            images.discard(&taken);
            assert!(start.elapsed() < Duration::from_secs(30), "the page stayed blank for 30 s");
        };
        let Payload::Shm { name, w, h } = taken else { panic!("a tile in shared memory: {taken:?}") };
        let rgb = read_shm(&name, w as usize * h as usize * 3);
        let at = |x: usize, y: usize| rgb[(y * w as usize + x) * 3..][..3].to_vec();
        // the block is 100 x 50 pt at 1.5 px a point: 150 x 75 px
        assert_eq!(at(10, 10), vec![255, 0, 0], "inside the red block");
        assert_eq!(at(w as usize - 10, h as usize - 10), vec![255, 255, 255], "the page's background");
        let not_white = rgb.chunks_exact(3).filter(|px| *px != [255, 255, 255]).count();
        assert_eq!(not_white, 150 * 75, "only the block differs from the background");
        images.discard(&Payload::Shm { name, w, h });
        println!("mac_snapshot: a tile is RGB: red stays red");
    }

    /// A screenshot of `RECT` at `TARGET` px from a web view that first believes its snapshots come back at
    /// `believed` px per point: the PNG's width.
    fn screenshot(mtm: MainThreadMarker, page: &str, png: &Path, believed: f64) -> u32 {
        let web = MacWebView::with_scale(mtm, Rc::new(NoImages), believed);
        load_page(&web, page);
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
        tile_is_rgb(mtm, scale, dir.path());
        println!("mac_snapshot: ok");
    }
}
