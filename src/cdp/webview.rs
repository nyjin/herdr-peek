//! `WebView` on headless Chrome, with the trait's meaning as `mac/webview.rs` gives it: the frame in points plus the
//! slack, a page zoom that lays the page out again, peek's own scripts with page scripts off, and a rectangle of the
//! view rendered at the pane's density into a tile (the band's rows, `bg` below) or a PNG.
//!
//! The page is a target of its own (`Target.createTarget`) driven through its session (`Target.attachToTarget` with
//! `flatten`). The session comes back asynchronously, so what is asked before it is there waits, in order, until page
//! scripts are off in it. The page zoom is the device metrics': at zoom `z` the layout viewport is the frame's points
//! divided by `z` in CSS px, as WKWebView's page zoom lays the page out. What Chrome refuses (a navigation's error, a
//! frame it will not take) goes to the log the view is given.
use super::launch::Launched;
use super::pipe::Connection;
use crate::base::geom::{self, Band};
use crate::base::platform::{ImageTransport, Payload, Sink, WebView};
use base64::Engine;
use serde_json::{json, Value};
use std::cell::{Cell, RefCell};
use std::process::Child;
use std::rc::Rc;

/// The page's session: being set up (with what waits for it), ready, or failed (with why).
enum Session {
    Waiting(Vec<Box<dyn FnOnce(Result<&str, &str>)>>),
    Ready(String),
    Failed(String),
}

pub struct CdpWebView {
    conn: Rc<Connection>,
    session: Rc<RefCell<Session>>,
    /// Held for its drop: Chrome ends with the view.
    _browser: Browser,
    images: Rc<dyn ImageTransport>,
    /// The viewer's log, for what Chrome refuses.
    log: Rc<dyn Fn(String)>,
    /// The view's size in points, the slack included.
    frame: Cell<(f64, f64)>,
    zoom: Cell<f64>,
}

impl CdpWebView {
    /// The web view on the started Chrome `launched`, stashing tiles in `images` and writing what Chrome refuses to
    /// `log`. Its page target is made at once; page scripts are off from the start.
    pub fn new(launched: Launched, images: Rc<dyn ImageTransport>, log: Box<dyn Fn(String)>) -> CdpWebView {
        let Launched { child, conn, .. } = launched;
        let conn = Rc::new(conn);
        let session = Rc::new(RefCell::new(Session::Waiting(Vec::new())));
        open_session(&conn, &session);
        let web = CdpWebView {
            conn,
            session,
            _browser: Browser(child),
            images,
            log: Rc::from(log),
            frame: Cell::new((800.0, 600.0)),
            zoom: Cell::new(1.0),
        };
        web.set_frame(800.0, 600.0);
        web
    }

    /// Run `f` with the page's session once it is there (at once when it is), or with why it never will be.
    fn in_session(&self, f: impl FnOnce(Result<&str, &str>) + 'static) {
        let mut session = self.session.borrow_mut();
        match &mut *session {
            Session::Waiting(queue) => queue.push(Box::new(f)),
            Session::Ready(id) => {
                let id = id.clone();
                drop(session);
                f(Ok(&id))
            }
            Session::Failed(why) => {
                let why = why.clone();
                drop(session);
                f(Err(&why))
            }
        }
    }

    /// Call `method` in the page's session; `done` gets the result, or why there is none.
    fn page_call(&self, method: &'static str, params: Value, done: Box<dyn FnOnce(Result<Value, String>)>) {
        let conn = self.conn.clone();
        self.in_session(move |session| match session {
            Ok(id) => conn.call_in(Some(id), method, params, done),
            Err(why) => done(Err(why.to_string())),
        });
    }

    /// The device metrics for the frame and zoom: the layout viewport in CSS px.
    fn apply_metrics(&self) {
        let ((w, h), z) = (self.frame.get(), self.zoom.get());
        let params = json!({
            "width": (w / z).round().max(1.0) as u64,
            "height": (h / z).round().max(1.0) as u64,
            "deviceScaleFactor": 1,
            "mobile": false,
        });
        let log = self.log.clone();
        let done = Box::new(move |reply: Result<Value, String>| {
            if let Err(why) = reply {
                log(format!("cdp: setDeviceMetricsOverride failed: {why}"));
            }
        });
        self.page_call("Emulation.setDeviceMetricsOverride", params, done);
    }
}

/// Make the page target and attach to it; then page scripts go off and what waited runs, in order.
fn open_session(conn: &Rc<Connection>, session: &Rc<RefCell<Session>>) {
    let (c, s) = (conn.clone(), session.clone());
    conn.call(
        "Target.createTarget",
        json!({"url": "about:blank"}),
        Box::new(move |made| {
            let target = match made {
                Ok(v) => v["targetId"].as_str().map(String::from).ok_or_else(|| "no target id".to_string()),
                Err(e) => Err(e),
            };
            let target = match target {
                Ok(t) => t,
                Err(why) => return settle(&s, Err(format!("making the page: {why}"))),
            };
            let (c2, s2) = (c.clone(), s.clone());
            c.call(
                "Target.attachToTarget",
                json!({"targetId": target, "flatten": true}),
                Box::new(move |attached| {
                    let id = attached.and_then(|v| {
                        v["sessionId"].as_str().map(String::from).ok_or_else(|| "no session id".to_string())
                    });
                    match id {
                        Ok(id) => {
                            // the second layer under `launch`'s `--blink-settings=scriptEnabled=false` (which covers
                            // every frame): what waits (the first load among it) goes only once Chrome has turned
                            // page scripts off here, since a navigation sent with the setting can overtake it
                            let off = json!({"value": true});
                            let (s3, sid) = (s2.clone(), id.clone());
                            let then = Box::new(move |r: Result<Value, String>| match r {
                                Ok(_) => settle(&s3, Ok(sid)),
                                Err(why) => settle(&s3, Err(format!("turning page scripts off: {why}"))),
                            });
                            c2.call_in(Some(&id), "Emulation.setScriptExecutionDisabled", off, then);
                        }
                        Err(why) => settle(&s2, Err(format!("attaching to the page: {why}"))),
                    }
                }),
            );
        }),
    );
}

/// The session is there, or never will be: what waited for it runs now, in order.
fn settle(session: &Rc<RefCell<Session>>, result: Result<String, String>) {
    let next = match &result {
        Ok(id) => Session::Ready(id.clone()),
        Err(why) => Session::Failed(why.clone()),
    };
    let Session::Waiting(queue) = std::mem::replace(&mut *session.borrow_mut(), next) else { return };
    for f in queue {
        match &result {
            Ok(id) => f(Ok(id)),
            Err(why) => f(Err(why)),
        }
    }
}

impl Drop for CdpWebView {
    /// Chrome is asked to close; `Browser`'s drop then makes sure it does.
    fn drop(&mut self) {
        self.conn.call("Browser.close", json!({}), Box::new(|_| {}));
    }
}

/// The Chrome process, the leader of its own process group (`launch`). On drop the group is sent SIGTERM, which
/// Chrome answers by closing cleanly (neither `Browser.close` nor its pipe closing was seen to end it within 10 s);
/// 2 s later the group is killed, so no helper process is left behind (a browser killed alone leaves its renderers
/// on macOS).
struct Browser(Child);

impl Drop for Browser {
    fn drop(&mut self) {
        let group = -(self.0.id() as libc::pid_t);
        // SAFETY: kill(2) takes no pointers; the leader is not reaped yet, so its group is still its own.
        unsafe { libc::kill(group, libc::SIGTERM) };
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        while std::time::Instant::now() < deadline {
            if !matches!(self.0.try_wait(), Ok(None)) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        // the helpers too, whether or not the leader has gone
        unsafe { libc::kill(group, libc::SIGKILL) };
        let _ = self.0.wait();
    }
}

impl WebView for CdpWebView {
    fn load(&self, url: &str) -> Result<(), String> {
        if !url.contains("://") {
            return Err(format!("bad page URL {url}"));
        }
        if let Session::Failed(why) = &*self.session.borrow() {
            return Err(why.clone());
        }
        let log = self.log.clone();
        let done = Box::new(move |reply: Result<Value, String>| match reply {
            Ok(r) => {
                if let Some(error) = r.get("errorText").and_then(Value::as_str).filter(|e| !e.is_empty()) {
                    log(format!("cdp: navigation failed: {error}"));
                }
            }
            Err(why) => log(format!("cdp: Page.navigate failed: {why}")),
        });
        self.page_call("Page.navigate", json!({"url": url}), done);
        Ok(())
    }

    fn eval(&self, js: &str, done: Box<dyn FnOnce(Option<String>)>) {
        let params = json!({"expression": js, "returnByValue": true});
        self.page_call(
            "Runtime.evaluate",
            params,
            Box::new(move |reply| {
                // a string, as every page script evaluates to; anything else, or an exception, is no answer
                let text = reply.ok().filter(|r| r.get("exceptionDetails").is_none()).and_then(|r| {
                    r["result"]["value"].as_str().map(String::from)
                });
                done(text)
            }),
        );
    }

    fn set_frame(&self, w_pt: f64, h_pt: f64) {
        self.frame.set((w_pt, h_pt + geom::slack(self.zoom.get())));
        self.apply_metrics();
    }

    fn set_zoom(&self, pct: u32) {
        let (w, h) = self.frame.get();
        let tile_h = h - geom::slack(self.zoom.get());
        self.zoom.set(pct as f64 / 100.0);
        self.set_frame(w, tile_h);
    }

    fn frame(&self) -> (f64, f64) {
        self.frame.get()
    }

    fn zoom(&self) -> f64 {
        self.zoom.get()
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
        let z = self.zoom.get();
        let tile_h_pt = self.frame.get().1 - geom::slack(z);
        let (w_css, h_css) = (w / z, h.max(1.0) / z);
        // rendered as many pixels wide as the pane's density asks for, not scaled from another density
        let scale = if out_px.0 > 0 { out_px.0 as f64 / w_css } else { 1.0 };
        let images = self.images.clone();
        let conn = self.conn.clone();
        self.in_session(move |session| {
            let id = match session {
                Ok(id) => id.to_string(),
                Err(why) => return done(Err(format!("snapshot failed: {why}"))),
            };
            // the clip is in the document's CSS px: the view's point plus where the page is scrolled
            let (c, sid) = (conn.clone(), id.clone());
            conn.call_in(
                Some(&id),
                "Page.getLayoutMetrics",
                json!({}),
                Box::new(move |metrics| {
                    let viewport = match metrics {
                        Ok(m) => m["cssVisualViewport"].clone(),
                        Err(e) => return done(Err(format!("snapshot failed: {e}"))),
                    };
                    let page = |k: &str| viewport[k].as_f64().unwrap_or(0.0);
                    let clip = json!({
                        "x": x / z + page("pageX"),
                        "y": y / z + page("pageY"),
                        "width": w_css,
                        "height": h_css,
                        "scale": scale,
                    });
                    let finish = move |shot: Result<Value, String>| {
                        let png = shot.and_then(|v| {
                            let data = v["data"].as_str().ok_or("no image in the snapshot")?;
                            base64::engine::general_purpose::STANDARD.decode(data).map_err(|e| e.to_string())
                        });
                        let result = png.and_then(|png| match sink {
                            Sink::Tile => {
                                let band = Band { offset_pt: y, height_pt: h };
                                draw_tile(&png, &*images, out_px, geom::image_rows(&band, tile_h_pt, out_px.1), bg)
                            }
                            Sink::Png(path) => {
                                std::fs::write(&path, &png).map(|()| Payload::Png(path)).map_err(|e| e.to_string())
                            }
                        });
                        done(result.map_err(|e| format!("snapshot failed: {e}")))
                    };
                    let params = json!({"format": "png", "clip": clip});
                    c.call_in(Some(&sid), "Page.captureScreenshot", params, Box::new(finish));
                }),
            );
        });
    }
}

/// A stashed `w` x `h` tile: the page background, with the snapshot `png` drawn over its top `rows` rows, stretched
/// to them as `mac/webview.rs` draws it (a rendering a pixel off in either direction is not cut or left short).
fn draw_tile(
    png: &[u8],
    images: &dyn ImageTransport,
    (w, h): (u32, u32),
    rows: usize,
    bg: [u8; 3],
) -> Result<Payload, String> {
    let (iw, ih, rgba) = decode(png)?;
    let (wu, hu) = (w as usize, h as usize);
    let rows = rows.min(hu);
    images.stash(w, h, &mut |px: &mut [u8]| {
        for (i, chunk) in px.chunks_exact_mut(4).enumerate() {
            let (col, row) = (i % wu, i / wu);
            if row < rows && iw > 0 && ih > 0 {
                let (sx, sy) = (col * iw / wu, row * ih / rows);
                let at = (sy * iw + sx) * 4;
                chunk.copy_from_slice(&rgba[at..at + 4]);
                chunk[3] = 255;
            } else {
                chunk.copy_from_slice(&[bg[0], bg[1], bg[2], 255]);
            }
        }
    })
}

/// A PNG's pixels as 8-bit RGBA, with its width and height.
fn decode(png: &[u8]) -> Result<(usize, usize, Vec<u8>), String> {
    let mut decoder = png::Decoder::new(std::io::Cursor::new(png));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().map_err(|e| e.to_string())?;
    let mut buf = vec![0u8; reader.output_buffer_size().ok_or("an image too large")?];
    let info = reader.next_frame(&mut buf).map_err(|e| e.to_string())?;
    let (w, h) = (info.width as usize, info.height as usize);
    let rgba = match info.color_type {
        png::ColorType::Rgba => buf[..w * h * 4].to_vec(),
        png::ColorType::Rgb => buf[..w * h * 3].chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect(),
        png::ColorType::GrayscaleAlpha => {
            buf[..w * h * 2].chunks_exact(2).flat_map(|p| [p[0], p[0], p[0], p[1]]).collect()
        }
        png::ColorType::Grayscale => buf[..w * h].iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return Err("an indexed PNG after expansion".into()),
    };
    Ok((w, h, rgba))
}
