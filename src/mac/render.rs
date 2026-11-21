//! Hidden `WKWebView` with page scripts off: load a page and tell when it is ready, capture a band of it into
//! shared memory or a PNG, wait for a new width to take effect, zoom, and run peek's own scripts. Main thread only;
//! every answer comes back through a callback on the main queue.
use crate::base::geom::{self, Band};
use crate::services::script::{self, ReadyReply, WidthReply};
use block2::RcBlock;
use dispatch2::{DispatchQueue, DispatchTime};
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{kCGColorSpaceSRGB, CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_web_kit::{WKSnapshotConfiguration, WKWebView, WKWebViewConfiguration};
use serde::Deserialize;
use serde_json::Value;
use std::cell::RefCell;
use std::time::{Duration, Instant};

/// Run `f` on the main queue after `ms` milliseconds.
pub fn after(ms: u64, f: impl FnOnce() + Send + 'static) {
    let _ = DispatchQueue::main().after(DispatchTime::try_from(Duration::from_millis(ms)).unwrap(), f);
}

pub struct LoadInfo {
    pub doc_h: f64,
    /// A suggested first scroll position in CSS px (the marked source line), 0 otherwise.
    pub top_hint: f64,
}

/// `f` as a closure that may be called again but runs `f` the first time only: WebKit holds a completion block and
/// calls it, once, while the block has to be `Fn`.
fn once<A>(f: impl FnOnce(A)) -> impl Fn(A) {
    let cell = RefCell::new(Some(f));
    move |a| {
        let f = cell.borrow_mut().take();
        if let Some(f) = f {
            f(a)
        }
    }
}

/// A poll in progress (`Renderer::poll`).
struct Poll<T> {
    js: String,
    every_ms: u64,
    timeout: Duration,
    t0: Instant,
    decide: Box<dyn Fn(&Value) -> Option<T>>,
    done: Box<dyn FnOnce(Result<T, Value>)>,
}

#[derive(Clone)]
pub struct Renderer {
    web: Retained<WKWebView>,
}

impl Renderer {
    pub fn new(mtm: MainThreadMarker) -> Renderer {
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        // Page scripts never run; peek's own scripts still do (evaluateJavaScript).
        unsafe { config.defaultWebpagePreferences().setAllowsContentJavaScript(false) };
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, 600.0));
        let web = unsafe { WKWebView::initWithFrame_configuration(mtm.alloc(), frame, &config) };
        Renderer { web }
    }

    /// Size the view in points: `w_pt` wide, a tile (`tile_h_pt`) tall plus the slack of its page zoom.
    pub fn set_frame(&self, w_pt: f64, tile_h_pt: f64) {
        let zoom = unsafe { self.web.pageZoom() };
        self.web.setFrameSize(NSSize::new(w_pt, tile_h_pt + geom::slack(zoom)));
    }

    pub fn frame(&self) -> (f64, f64) {
        let f = self.web.frame();
        (f.size.width, f.size.height)
    }

    /// Run `js` (which evaluates to a string) and hand its result to `done`.
    pub fn eval(&self, js: &str, done: impl FnOnce(Option<String>) + 'static) {
        let done = once(done);
        let block = RcBlock::new(move |r: *mut AnyObject, _e: *mut NSError| {
            // Safety: peek's scripts all evaluate to a string, so a non-null result is an NSString.
            done((!r.is_null()).then(|| unsafe { &*(r as *const NSString) }.to_string()))
        });
        unsafe { self.web.evaluateJavaScript_completionHandler(&NSString::from_str(js), Some(&block)) };
    }

    /// Load the page at `url` (a `file://` URL carrying `?peek=<marker>`); `done` runs once the page is current and
    /// complete, or with an error after 30 s.
    pub fn load(&self, url: &str, marker: u64, done: impl FnOnce(Result<LoadInfo, String>) + 'static) {
        let Some(page) = NSURL::URLWithString(&NSString::from_str(url)) else {
            return done(Err(format!("bad page URL {url}")));
        };
        // The read-access root must cover both the page and the document's folder (relative images).
        let root = NSURL::from_file_path("/").unwrap();
        unsafe { self.web.loadFileURL_allowingReadAccessToURL(&page, &root) };
        let ready = |v: &Value| match ReadyReply::deserialize(v) {
            Ok(ReadyReply(true, doc_h, top_hint)) => Some(LoadInfo { doc_h, top_hint }),
            _ => None,
        };
        let timeout = Duration::from_secs(30);
        self.poll(script::ready(marker), 3, timeout, ready, move |info| {
            done(info.map_err(|_| "the page did not finish loading in 30 s".to_string()))
        });
    }

    /// After a frame or zoom change: `done(doc_h)` once the page reports `inner_width` CSS px; after 5 s with the
    /// height of the last answer.
    pub fn wait_width(&self, inner_width: f64, done: impl FnOnce(f64) + 'static) {
        let width_and_height = |v: &Value| WidthReply::deserialize(v).map_or((-1.0, 0.0), |r| (r.0, r.1));
        let at_width = move |v: &Value| {
            let (w, doc_h) = width_and_height(v);
            ((w - inner_width).abs() <= 1.0).then_some(doc_h)
        };
        self.poll(script::width_probe(), 1, Duration::from_secs(5), at_width, move |doc_h| {
            done(doc_h.unwrap_or_else(|last| width_and_height(&last).1))
        });
    }

    /// Run `js` until `decide` takes its answer (`Some`), `every_ms` apart, and hand `done` what `decide` made; once
    /// `timeout` has passed, `done` gets the last answer instead (`Err`). An answer that is no JSON is `null`.
    fn poll<T: 'static>(
        &self,
        js: String,
        every_ms: u64,
        timeout: Duration,
        decide: impl Fn(&Value) -> Option<T> + 'static,
        done: impl FnOnce(Result<T, Value>) + 'static,
    ) {
        let t0 = Instant::now();
        self.poll_step(Poll { js, every_ms, timeout, t0, decide: Box::new(decide), done: Box::new(done) });
    }

    fn poll_step<T: 'static>(&self, p: Poll<T>) {
        let (me, js) = (self.clone(), p.js.clone());
        self.eval(&js, move |s| {
            let answer = script::decode::<Value>(s).unwrap_or(Value::Null);
            if let Some(t) = (p.decide)(&answer) {
                return (p.done)(Ok(t));
            }
            if p.t0.elapsed() > p.timeout {
                return (p.done)(Err(answer));
            }
            let every_ms = p.every_ms;
            let (me, p) = (SendBox(me), SendBox(p));
            after(every_ms, move || {
                let (me, p) = (me.get(), p.get());
                me.poll_step(p)
            });
        });
    }

    /// Set the page zoom, and the view's slack with it (the tile it holds stays as tall).
    pub fn set_zoom(&self, percent: u32) {
        let (w, h) = self.frame();
        let tile_h = h - geom::slack(unsafe { self.web.pageZoom() });
        unsafe { self.web.setPageZoom(percent as f64 / 100.0) };
        self.set_frame(w, tile_h);
    }

    /// Capture the band of the page from `top_css` (CSS px; a tile tall) into a new POSIX shared memory object
    /// `shm_name` of `w_px` x `h_px` RGBA, the page background `bg` where the document has ended.
    pub fn capture(&self, top_css: f64, w_px: u32, h_px: u32, bg: [u8; 3], shm_name: String, done: impl FnOnce(Result<(), String>) + 'static) {
        let sink = move |image: &NSImage, band: &Band, tile_h_pt: f64| {
            let rows = geom::image_rows(band, tile_h_pt, h_px);
            draw_into_shm(image, &shm_name, w_px as usize, h_px as usize, rows, bg)
        };
        self.snapshot_band(top_css, None, sink, done);
    }

    /// Write the band of the page from `top_css`, `h_css` tall (both CSS px), as a PNG at `path` (screen pixels).
    pub fn snapshot_png(&self, top_css: f64, h_css: f64, path: std::path::PathBuf, done: impl FnOnce(Result<(), String>) + 'static) {
        let sink = move |image: &NSImage, _: &Band, _: f64| write_png(image, &path);
        self.snapshot_band(top_css, Some(h_css), sink, done);
    }

    /// Scroll the view's top to `top_css`, then snapshot the band below where it stopped (`geom::band`): a tile tall,
    /// or `want_h_css` CSS px at the page zoom of that moment. `sink` gets the image, the band and the tile's height in
    /// points; `done` its result.
    fn snapshot_band(
        &self,
        top_css: f64,
        want_h_css: Option<f64>,
        sink: impl FnOnce(&NSImage, &Band, f64) -> Result<(), String> + 'static,
        done: impl FnOnce(Result<(), String>) + 'static,
    ) {
        let me = self.clone();
        self.eval(&script::scroll_probe(top_css), move |s| {
            let scroll_y: f64 = script::decode(s).unwrap_or(top_css);
            // The scroll is in CSS px, the snapshot rect in view points: one CSS px is `pageZoom` points. The view is
            // a tile and the slack tall.
            let zoom = unsafe { me.web.pageZoom() };
            let (vw, shown) = me.frame();
            let band = geom::band(top_css, scroll_y, zoom, shown, want_h_css.map(|h| h * zoom));
            let tile_h_pt = shown - geom::slack(zoom);
            let mtm = MainThreadMarker::new().unwrap();
            let cfg = unsafe { WKSnapshotConfiguration::new(mtm) };
            unsafe {
                let rect = CGRect::new(CGPoint::new(0.0, band.offset_pt), CGSize::new(vw, band.height_pt.max(1.0)));
                cfg.setRect(rect);
                cfg.setSnapshotWidth(Some(&NSNumber::new_f64(vw)));
                cfg.setAfterScreenUpdates(true);
            }
            let finish = once(move |img: *mut NSImage| {
                let result = match unsafe { img.as_ref() } {
                    Some(image) => sink(image, &band, tile_h_pt),
                    None => Err("snapshot failed".to_string()),
                };
                done(result)
            });
            let block = RcBlock::new(move |img: *mut NSImage, _e: *mut NSError| finish(img));
            unsafe { me.web.takeSnapshotWithConfiguration_completionHandler(Some(&cfg), &block) };
        });
    }
}

fn write_png(image: &NSImage, path: &std::path::Path) -> Result<(), String> {
    let tiff = image.TIFFRepresentation().ok_or("no image data")?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff).ok_or("no bitmap")?;
    let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }.ok_or("PNG encoding failed")?;
    std::fs::write(path, png.to_vec()).map_err(|e| e.to_string())
}

/// Values handed to `dispatch` closures, which must be `Send`. Only ever used on the main thread.
struct SendBox<T>(T);
unsafe impl<T> Send for SendBox<T> {}

impl<T> SendBox<T> {
    /// Taking the whole box (not its field) keeps closures capturing the `Send` wrapper.
    fn get(self) -> T {
        self.0
    }
}

/// Fill a new shared memory object with the page background, then draw the snapshot over its top `image_h` rows.
fn draw_into_shm(image: &NSImage, name: &str, w: usize, h: usize, image_h: usize, bg: [u8; 3]) -> Result<(), String> {
    let Some(cg) = (unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }) else {
        return Err("no image in the snapshot".into());
    };
    let len = w * h * 4;
    let c = std::ffi::CString::new(name).map_err(|e| e.to_string())?;
    unsafe {
        let fd = libc::shm_open(c.as_ptr(), libc::O_CREAT | libc::O_RDWR | libc::O_EXCL, 0o600);
        if fd < 0 {
            return Err(format!("shm_open {name}: {}", std::io::Error::last_os_error()));
        }
        let ok = libc::ftruncate(fd, len as libc::off_t) == 0;
        let p = if ok { libc::mmap(std::ptr::null_mut(), len, libc::PROT_READ | libc::PROT_WRITE, libc::MAP_SHARED, fd, 0) } else { libc::MAP_FAILED };
        libc::close(fd);
        if p == libc::MAP_FAILED {
            libc::shm_unlink(c.as_ptr());
            return Err(format!("mapping {name} failed"));
        }
        let px = std::slice::from_raw_parts_mut(p as *mut u8, len);
        for chunk in px.chunks_exact_mut(4) {
            chunk.copy_from_slice(&[bg[0], bg[1], bg[2], 255]);
        }
        let space = CGColorSpace::with_name(Some(kCGColorSpaceSRGB));
        if let Some(ctx) = CGBitmapContextCreate(p, w, h, 8, w * 4, space.as_deref(), CGImageAlphaInfo::PremultipliedLast.0) {
            // Bitmap context y grows upwards: the top `image_h` rows of the buffer are y = h - image_h .. h.
            let rect = CGRect::new(CGPoint::new(0.0, (h - image_h.min(h)) as f64), CGSize::new(w as f64, image_h.min(h) as f64));
            CGContext::draw_image(Some(&ctx), rect, Some(&cg));
        }
        libc::munmap(p, len);
    }
    Ok(())
}
