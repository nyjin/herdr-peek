//! The hidden `WKWebView` with page scripts off (`WebView`): load, run peek's own scripts, size, zoom, and snapshot a
//! rectangle into a tile (drawn with CoreGraphics into the `ImageTransport`'s buffer) or a PNG. The loops and the band
//! arithmetic around these are `driver::web`'s. Main thread only; every answer comes back on the main queue.
use crate::base::geom::{self, Band};
use crate::base::platform::{ImageTransport, Payload, Sink, WebView};
use block2::RcBlock;
use objc2::rc::Retained;
use objc2::runtime::AnyObject;
use objc2::MainThreadMarker;
use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSImage};
use objc2_core_foundation::{CGPoint, CGRect, CGSize};
use objc2_core_graphics::{kCGColorSpaceSRGB, CGBitmapContextCreate, CGColorSpace, CGContext, CGImageAlphaInfo};
use objc2_foundation::{NSDictionary, NSError, NSNumber, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_web_kit::{WKSnapshotConfiguration, WKWebView, WKWebViewConfiguration};
use std::cell::RefCell;
use std::rc::Rc;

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

pub struct MacWebView {
    web: Retained<WKWebView>,
    /// Where tile snapshots are drawn.
    images: Rc<dyn ImageTransport>,
}

impl MacWebView {
    pub fn new(mtm: MainThreadMarker, images: Rc<dyn ImageTransport>) -> MacWebView {
        let config = unsafe { WKWebViewConfiguration::new(mtm) };
        // Page scripts never run; peek's own scripts still do (evaluateJavaScript).
        unsafe { config.defaultWebpagePreferences().setAllowsContentJavaScript(false) };
        let frame = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(800.0, 600.0));
        let web = unsafe { WKWebView::initWithFrame_configuration(mtm.alloc(), frame, &config) };
        MacWebView { web, images }
    }
}

impl WebView for MacWebView {
    fn load(&self, url: &str) -> Result<(), String> {
        let page = NSURL::URLWithString(&NSString::from_str(url)).ok_or_else(|| format!("bad page URL {url}"))?;
        // The read-access root must cover both the page and the document's folder (relative images).
        let root = NSURL::from_file_path("/").unwrap();
        unsafe { self.web.loadFileURL_allowingReadAccessToURL(&page, &root) };
        Ok(())
    }

    fn eval(&self, js: &str, done: Box<dyn FnOnce(Option<String>)>) {
        let done = once(done);
        // Safety: WebKit passes the result object, or null, for the length of the call.
        let block = RcBlock::new(move |r: *mut AnyObject, _e: *mut NSError| done(reply_text(unsafe { r.as_ref() })));
        unsafe { self.web.evaluateJavaScript_completionHandler(&NSString::from_str(js), Some(&block)) };
    }

    fn set_frame(&self, w_pt: f64, h_pt: f64) {
        self.web.setFrameSize(NSSize::new(w_pt, h_pt + geom::slack(self.zoom())));
    }

    fn set_zoom(&self, pct: u32) {
        let (w, h) = self.frame();
        let tile_h = h - geom::slack(self.zoom());
        unsafe { self.web.setPageZoom(pct as f64 / 100.0) };
        self.set_frame(w, tile_h);
    }

    fn frame(&self) -> (f64, f64) {
        let f = self.web.frame();
        (f.size.width, f.size.height)
    }

    fn zoom(&self) -> f64 {
        unsafe { self.web.pageZoom() }
    }

    fn snapshot(
        &self,
        rect_pt: [f64; 4],
        out_px: (u32, u32),
        bg: [u8; 3],
        sink: Sink,
        done: Box<dyn FnOnce(Result<Payload, String>)>,
    ) {
        let [x, y, w, h] = rect_pt;
        // The tile's height in points: the view is a tile and the slack tall.
        let tile_h_pt = self.frame().1 - geom::slack(self.zoom());
        let mtm = MainThreadMarker::new().unwrap();
        let cfg = unsafe { WKSnapshotConfiguration::new(mtm) };
        unsafe {
            cfg.setRect(CGRect::new(CGPoint::new(x, y), CGSize::new(w, h.max(1.0))));
            cfg.setSnapshotWidth(Some(&NSNumber::new_f64(w)));
            cfg.setAfterScreenUpdates(true);
        }
        let images = self.images.clone();
        let finish = once(move |img: *mut NSImage| {
            let result = match unsafe { img.as_ref() } {
                None => Err("snapshot failed".to_string()),
                Some(image) => match sink {
                    Sink::Tile => {
                        let rows = geom::image_rows(&Band { offset_pt: y, height_pt: h }, tile_h_pt, out_px.1);
                        draw_tile(image, &*images, out_px, rows, bg)
                    }
                    Sink::Png(path) => write_png(image, &path).map(|()| Payload::Png(path)),
                },
            };
            done(result)
        });
        let block = RcBlock::new(move |img: *mut NSImage, _e: *mut NSError| finish(img));
        unsafe { self.web.takeSnapshotWithConfiguration_completionHandler(Some(&cfg), &block) };
    }
}

/// A script's answer as text. Every page script evaluates to a string; any other result (a number, an object) or
/// none reads as no answer, as a failed eval does.
pub fn reply_text(reply: Option<&AnyObject>) -> Option<String> {
    reply?.downcast_ref::<NSString>().map(|s| s.to_string())
}

fn write_png(image: &NSImage, path: &std::path::Path) -> Result<(), String> {
    let tiff = image.TIFFRepresentation().ok_or("no image data")?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff).ok_or("no bitmap")?;
    let png = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }
        .ok_or("PNG encoding failed")?;
    std::fs::write(path, png.to_vec()).map_err(|e| e.to_string())
}

/// A stashed `w` x `h` tile: the page background, with the snapshot drawn over its top `image_h` rows.
fn draw_tile(
    image: &NSImage,
    images: &dyn ImageTransport,
    (w, h): (u32, u32),
    image_h: usize,
    bg: [u8; 3],
) -> Result<Payload, String> {
    let Some(cg) = (unsafe { image.CGImageForProposedRect_context_hints(std::ptr::null_mut(), None, None) }) else {
        return Err("no image in the snapshot".into());
    };
    let (wu, hu) = (w as usize, h as usize);
    images.stash(w, h, &mut |px: &mut [u8]| {
        for chunk in px.chunks_exact_mut(4) {
            chunk.copy_from_slice(&[bg[0], bg[1], bg[2], 255]);
        }
        let space = CGColorSpace::with_name(Some(unsafe { kCGColorSpaceSRGB }));
        let data = px.as_mut_ptr() as *mut std::ffi::c_void;
        // SAFETY: the context draws into `px`, which is `wu * hu * 4` bytes, `wu * 4` per row, and outlives it.
        let alpha = CGImageAlphaInfo::PremultipliedLast.0;
        let ctx = unsafe { CGBitmapContextCreate(data, wu, hu, 8, wu * 4, space.as_deref(), alpha) };
        if let Some(ctx) = ctx {
            // Bitmap context y grows upwards: the top `image_h` rows of the buffer are y = h - image_h .. h.
            let rows = image_h.min(hu);
            let rect = CGRect::new(CGPoint::new(0.0, (hu - rows) as f64), CGSize::new(wu as f64, rows as f64));
            CGContext::draw_image(Some(&ctx), rect, Some(&cg));
        }
    })
}
