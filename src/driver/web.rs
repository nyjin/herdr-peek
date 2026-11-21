//! The web view's loops, over `base::platform`'s `WebView` and `MainLoop`: load a page and wait until it is ready,
//! wait for a new width to take effect, and capture a band of the page (the scroll probe, then `geom::band`).
use crate::base::geom;
use crate::base::platform::{Payload, Platform, Sink};
use crate::services::script::{self, ReadyReply, WidthReply};
use serde::Deserialize;
use serde_json::Value;
use std::time::{Duration, Instant};

pub struct LoadInfo {
    pub doc_h: f64,
    /// A suggested first scroll position in CSS px (the marked source line), 0 otherwise.
    pub top_hint: f64,
}

/// Load the page at `url` (a `file://` URL carrying `?peek=<marker>`); `done` runs once the page is current and
/// complete, or with an error after 30 s.
pub fn load_and_wait(p: &Platform, url: &str, marker: u64, done: impl FnOnce(Result<LoadInfo, String>) + 'static) {
    if let Err(e) = p.web.load(url) {
        return done(Err(e));
    }
    let ready = |v: &Value| match ReadyReply::deserialize(v) {
        Ok(ReadyReply(true, doc_h, top_hint)) => Some(LoadInfo { doc_h, top_hint }),
        _ => None,
    };
    let timeout = Duration::from_secs(30);
    poll(p, script::ready(marker), 3, timeout, ready, move |info| {
        done(info.map_err(|_| "the page did not finish loading in 30 s".to_string()))
    });
}

/// After a frame or zoom change: `done(doc_h)` once the page reports `inner_width` CSS px; after 5 s with the height
/// of the last answer.
pub fn wait_width(p: &Platform, inner_width: f64, done: impl FnOnce(f64) + 'static) {
    let width_and_height = |v: &Value| WidthReply::deserialize(v).map_or((-1.0, 0.0), |r| (r.0, r.1));
    let at_width = move |v: &Value| {
        let (w, doc_h) = width_and_height(v);
        ((w - inner_width).abs() <= 1.0).then_some(doc_h)
    };
    poll(p, script::width_probe(), 1, Duration::from_secs(5), at_width, move |doc_h| {
        done(doc_h.unwrap_or_else(|last| width_and_height(&last).1))
    });
}

/// Scroll the view's top to `top_css`, then snapshot the band below where it stopped (`geom::band`): a tile tall, or
/// `want_h_css` CSS px at the page zoom of that moment, into `sink` (`out_px`: the tile's size). `done` gets the
/// payload, or why the snapshot failed.
pub fn capture_band(
    p: &Platform,
    top_css: f64,
    want_h_css: Option<f64>,
    out_px: (u32, u32),
    bg: [u8; 3],
    sink: Sink,
    done: impl FnOnce(Result<Payload, String>) + 'static,
) {
    let web = p.web.clone();
    p.web.eval(
        &script::scroll_probe(top_css),
        Box::new(move |s| {
            let scroll_y: f64 = script::decode(s).unwrap_or(top_css);
            // The scroll is in CSS px, the snapshot rect in view points: one CSS px is the page zoom in points. The
            // view is a tile and the slack tall.
            let zoom = web.zoom();
            let (vw, shown) = web.frame();
            let band = geom::band(top_css, scroll_y, zoom, shown, want_h_css.map(|h| h * zoom));
            web.snapshot([0.0, band.offset_pt, vw, band.height_pt], out_px, bg, sink, Box::new(done));
        }),
    );
}

/// A poll in progress (`poll`).
struct Poll<T> {
    js: String,
    every_ms: u64,
    timeout: Duration,
    t0: Instant,
    decide: Box<dyn Fn(&Value) -> Option<T>>,
    done: Box<dyn FnOnce(Result<T, Value>)>,
}

/// Run `js` until `decide` takes its answer (`Some`), `every_ms` apart, and hand `done` what `decide` made; once
/// `timeout` has passed, `done` gets the last answer instead (`Err`). An answer that is no JSON is `null`.
fn poll<T: 'static>(
    p: &Platform,
    js: String,
    every_ms: u64,
    timeout: Duration,
    decide: impl Fn(&Value) -> Option<T> + 'static,
    done: impl FnOnce(Result<T, Value>) + 'static,
) {
    let t0 = Instant::now();
    poll_step(p.clone(), Poll { js, every_ms, timeout, t0, decide: Box::new(decide), done: Box::new(done) });
}

fn poll_step<T: 'static>(p: Platform, poll: Poll<T>) {
    let (web, js) = (p.web.clone(), poll.js.clone());
    web.eval(
        &js,
        Box::new(move |s| {
            let answer = script::decode::<Value>(s).unwrap_or(Value::Null);
            if let Some(t) = (poll.decide)(&answer) {
                return (poll.done)(Ok(t));
            }
            if poll.t0.elapsed() > poll.timeout {
                return (poll.done)(Err(answer));
            }
            let (main, every_ms) = (p.main.clone(), poll.every_ms);
            main.after(every_ms, Box::new(move || poll_step(p, poll)));
        }),
    );
}
