//! The shown document: the start, an open (waiting for the pane's cell size and the colour answer first), its page
//! built and loaded (a link's page fetched first), the ready poll, late images, the shown file's changes, and a
//! resize while no page is shown. What a measure was for is handed on from here (`measured`).
use super::{log, log_since};
use crate::base::geom::{Density, Geometry};
use crate::base::model::{Fetched, Item, Mode};
use crate::core::history::Place;
use crate::core::lock::RelayoutReq;
use crate::core::{choices, Effect, Measure, OpenAsk, Reading, Reply, Timer, Viewer};
use crate::services::page::{self, Doc};
use crate::services::script::{self, ReadyReply};
use serde_json::json;
use std::path::Path;

/// How long a page may take to load before it counts as failed.
const LOAD_MS: f64 = 30_000.0;
/// The ready poll's period.
const READY_EVERY_MS: u64 = 3;
/// An open waits for the cell size and the colour answer this often, at most `MEASURE_TRIES` times (a second).
const MEASURE_EVERY_MS: u64 = 50;
const MEASURE_TRIES: u32 = 20;
/// Late images are asked about this often, at most `IMAGE_TRIES` times after the load.
const IMAGES_EVERY_MS: u64 = 250;
const IMAGE_TRIES: u32 = 40;

impl Viewer {
    /// The start: the colour query, and the pane measured for the web view and the bar (`measured`).
    pub fn start(&mut self) -> Vec<Effect> {
        let mut fx = self.ask_terminal(None);
        fx.push(Effect::Measure(Measure::Start));
        fx
    }

    /// Show `item`: build its page (fetching a link first), load it, draw it. `keep_top` puts the view back where it
    /// was (reload, back, file changes). The open takes a token (`Document::begin_open`): an open or the list asked
    /// for while it waits makes it stale (decision 8).
    pub fn open(&mut self, item: Item, mode: Mode, keep_top: Option<u64>) -> Vec<Effect> {
        let token = self.doc.begin_open();
        vec![Effect::Measure(Measure::Open(OpenAsk { item, mode, keep_top, token, tries: 0 }))]
    }

    /// What a measure read, handed to what it was for.
    pub fn measured(&mut self, m: Measure, r: Reading, now_ms: f64) -> Vec<Effect> {
        match m {
            Measure::Start => {
                let mut fx = self.apply_geometry(r.size, r.pixels_known);
                fx.extend(self.draw_bar());
                fx.push(Effect::SetZoom(self.vp.zoom));
                fx
            }
            Measure::Open(ask) => self.open_when_measured(ask, r, now_ms),
            Measure::Resize => {
                let mut fx = self.apply_geometry(r.size, r.pixels_known);
                fx.extend(self.draw_bar());
                fx
            }
            Measure::Unloaded(req) => self.relayout_unloaded(req, Some(r), now_ms),
            // a relayout's measure under a hold that has moved on (it went on without it) is stale
            Measure::Relayout(relayout) if !self.gate.holds(relayout.hold) => Vec::new(),
            Measure::Relayout(relayout) => {
                let mut fx = self.apply_geometry(r.size, r.pixels_known);
                fx.extend(self.relayout_sized(relayout, now_ms));
                fx
            }
            Measure::Shot { hold, top_css, h_css, doc, line } => {
                self.shot_named(hold, top_css, h_css, &doc, line, r.time)
            }
        }
    }

    /// The density with its font size marked as pending while the terminal query (which reads it) is in flight.
    fn density_now(&self) -> Density {
        Density { font_pending: self.density.font_pt.is_none() && self.theme.asker.query.in_flight(), ..self.density.clone() }
    }

    /// The pane's size takes effect: the viewport's, and the web view's frame (as wide as the pane, a tile tall).
    /// With a real pixel size, `dpr` follows the cells first (`Viewport::follow_cells`: the window moved to a monitor
    /// with another scale, or the terminal's font size changed), logged as a `scale` line; a resize's relayout then
    /// lays the page out and captures it again at the new density, its font size as it was.
    pub(super) fn apply_geometry(&mut self, g: Geometry, pixels_known: bool) -> Vec<Effect> {
        let density = self.density_now();
        let scaled = self.vp.follow_cells_in(g, pixels_known, &density);
        self.vp.g = g;
        let (w, h) = self.vp.frame_pt();
        let mut fx = vec![Effect::SetFrame(w, h)];
        if let Some((from, to)) = scaled {
            fx.push(log(json!({"ev": "scale", "from": from, "to": to})));
        }
        fx.push(log(json!({"ev": "measure", "cols": g.cols, "rows": g.rows, "cell": [g.cell_w, g.cell_h]})));
        fx
    }

    /// The page's font size comes from the cell size, which herdr reports a moment after the pane starts: an open
    /// waits for it (and for the colour answer) up to a second before the first page is built. Nothing once a later
    /// open or the list made it stale.
    fn open_when_measured(&mut self, ask: OpenAsk, r: Reading, now_ms: f64) -> Vec<Effect> {
        if self.doc.asked != ask.token {
            return Vec::new();
        }
        if (!r.pixels_known || self.theme.asker.query.in_flight()) && ask.tries < MEASURE_TRIES {
            return vec![Effect::After(MEASURE_EVERY_MS, Timer::Open(OpenAsk { tries: ask.tries + 1, ..ask }))];
        }
        // the size may have arrived since the pane was measured: it applies before the page is built. A real pixel size
        // equal to the one held still anchors the cell height (`follow_cells`): the 8 x 18 px fallback can be real
        let mut fx = Vec::new();
        if self.vp.g != r.size || self.vp.dpr_for_in(r.size, r.pixels_known, &self.density_now()).is_some() {
            fx.extend(self.apply_geometry(r.size, r.pixels_known));
            fx.extend(self.draw_bar());
        } else {
            let density = self.density_now();
            self.vp.follow_cells_in(r.size, r.pixels_known, &density);
        }
        fx.extend(self.open_now(ask.item, ask.mode, ask.keep_top, now_ms));
        fx
    }

    fn open_now(&mut self, item: Item, mode: Mode, keep_top: Option<u64>, now_ms: f64) -> Vec<Effect> {
        self.doc.loaded = false;
        self.doc.mode = mode;
        self.doc.item = Some(item.clone());
        self.doc.title = self.doc.file_name(&item.label);
        choices::page_opens(&mut self.choices, &mut self.doc, keep_top);
        self.row1.close_find();
        // a file is followed for changes; a link is not
        let mut fx = vec![Effect::Watch(item.path.clone())];
        fx.extend(self.draw_bar());
        if keep_top.is_none() {
            let name = self.doc.title.clone();
            fx.extend(self.message(&[format!("Loading {name} ...")]));
        }
        if let Some(path) = item.path {
            let built = page::build(&Doc::File(path.clone()), &self.page_options(item.line));
            fx.extend(match built {
                Ok(html) => self.load_page(html, now_ms),
                Err(e) => self.message(&[format!("Cannot show {}: {e}", path.display())]),
            });
            return fx;
        }
        match item.url {
            Some(url) => fx.extend(self.fetch_link(url, false)),
            None => fx.extend(self.message(&["Nothing to show".into()])),
        }
        fx
    }

    /// Fetch a GitHub link's page off the main thread (`Effect::Fetch`), for the open asked for last: a later open or
    /// the list, asked for before it is done, makes it stale.
    pub(super) fn fetch_link(&mut self, url: String, fresh: bool) -> Vec<Effect> {
        vec![Effect::Fetch { url, fresh, token: self.doc.asked }]
    }

    /// A link's page fetched for open `token` (an error page when the fetch failed): shown under its title, unless a
    /// later open or the list made it stale.
    pub fn fetched(&mut self, token: u64, url: String, fetched: Fetched, now_ms: f64) -> Vec<Effect> {
        if self.doc.asked != token {
            return Vec::new();
        }
        // the bar names the issue, page or PR rather than the last part of its address
        self.doc.title = fetched.title.clone();
        let mut fx = self.draw_bar();
        let opts = self.page_options(None);
        fx.extend(match page::build(&Doc::Fetched(fetched), &opts) {
            Ok(html) => self.load_page(html, now_ms),
            Err(e) => self.message(&[format!("Cannot show {url}: {e}")]),
        });
        fx
    }

    /// Write `html` as the next page file (a new page epoch) and load it; the old page file goes.
    fn load_page(&mut self, html: String, now_ms: f64) -> Vec<Effect> {
        let marker = crate::core::begin_page(&mut self.doc, &mut self.tiles);
        let file = self.doc.base.join("pages").join(format!("{marker}.html"));
        if let Err(e) = std::fs::write(&file, html) {
            return self.message(&[format!("Cannot write {}: {e}", file.display())]);
        }
        if let Some(old) = self.doc.page_file.replace(file.clone()) {
            let _ = std::fs::remove_file(old);
        }
        self.doc.load_t0 = now_ms;
        vec![Effect::Load { url: page::page_url(&file, marker), marker }]
    }

    /// The web view took load `marker`'s page (its readiness is polled), or why not.
    pub fn load_started(&mut self, marker: u64, result: Result<(), String>, _now_ms: f64) -> Vec<Effect> {
        if marker != self.doc.marker {
            return Vec::new();
        }
        match result {
            Ok(()) => self.poll_ready(marker),
            Err(e) => self.message(&[e]),
        }
    }

    /// Ask the page of load `marker` whether it is ready; nothing once another page has begun loading.
    pub(super) fn poll_ready(&mut self, marker: u64) -> Vec<Effect> {
        if marker != self.doc.marker {
            return Vec::new();
        }
        vec![Effect::Eval(script::ready(marker), Reply::Ready { marker })]
    }

    /// The ready poll's answer: the page shown once it is current and complete; asked again `READY_EVERY_MS` later
    /// until then, for at most `LOAD_MS`. Dropped once another page has begun loading.
    pub(super) fn ready_answered(&mut self, marker: u64, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        if marker != self.doc.marker {
            return Vec::new();
        }
        match script::decode::<ReadyReply>(answer) {
            Some(ReadyReply(true, doc_h, top_hint)) => self.page_ready(marker, doc_h, top_hint, now_ms),
            _ if now_ms - self.doc.load_t0 > LOAD_MS => {
                self.message(&["the page did not finish loading in 30 s".into()])
            }
            _ => vec![Effect::After(READY_EVERY_MS, Timer::Ready { marker })],
        }
    }

    /// Load `marker`'s page is ready: its layout and height, the view where it was kept or at the page's hint, drawn;
    /// late images are watched.
    fn page_ready(&mut self, marker: u64, doc_h: f64, top_hint: f64, now_ms: f64) -> Vec<Effect> {
        self.vp.doc_h = doc_h;
        self.doc.loaded = true;
        self.doc.loaded_at = now_ms;
        // the new page's layout: no tile captured while it loaded is its
        self.tiles.invalidate();
        self.vp.view_top = self.doc.keep_top.take().unwrap_or(self.vp.row_at(top_hint));
        // pointer scripts, the status row and the selection were about the page that went
        self.pointer.jobs.clear();
        self.last.status = None;
        self.sel.clear();
        let mut fx = vec![log_since(json!({"ev": "loaded", "doc_h": doc_h}), "ms", self.doc.load_t0)];
        fx.extend(self.message(&[]));
        fx.extend(self.settle_raster());
        fx.extend(self.draw(now_ms, now_ms));
        fx.extend(self.watch_images(marker, 0, false));
        fx
    }

    /// Images that finish after the first capture: asked about while the page of load `marker` stays, at most
    /// `IMAGE_TRIES` times.
    pub(super) fn watch_images(&mut self, marker: u64, tries: u32, had_pending: bool) -> Vec<Effect> {
        if tries > IMAGE_TRIES || marker != self.doc.marker {
            return Vec::new();
        }
        vec![Effect::Eval(script::images_pending(), Reply::Images { marker, tries, had_pending })]
    }

    /// The late-image watch's answer: asked again while an image loads; once none does, after one did, the tiles are
    /// captured again (the images moved the text).
    pub(super) fn images_answered(
        &mut self,
        marker: u64,
        tries: u32,
        had_pending: bool,
        answer: Option<String>,
        now_ms: f64,
    ) -> Vec<Effect> {
        if marker != self.doc.marker {
            return Vec::new();
        }
        let pending: u64 = script::decode(answer).unwrap_or(0);
        if pending > 0 {
            return vec![Effect::After(IMAGES_EVERY_MS, Timer::Images { marker, tries: tries + 1, had_pending: true })];
        }
        if !had_pending {
            return Vec::new();
        }
        self.tiles.invalidate();
        // the selection's rectangles are asked for again, as after a relayout
        let mut fx = self.refresh_selection();
        fx.extend(self.draw(now_ms, now_ms));
        fx
    }

    /// The file at `path` changed on disk: when it is the shown one, it is shown again where the reader was; a removed
    /// file keeps its last picture, and the bar says so.
    pub fn file_changed(&mut self, path: &Path) -> Vec<Effect> {
        if self.doc.item.as_ref().and_then(|i| i.path.as_deref()) != Some(path) {
            return Vec::new();
        }
        if !path.exists() {
            self.doc.title = "File was removed".into();
            return self.draw_bar();
        }
        match Place::current(&self.doc, &self.vp) {
            Some(place) => self.open(place.item, place.mode, Some(place.top)),
            None => Vec::new(),
        }
    }

    /// The pane changed size: with a page shown, keep the element at the top of the screen at the top (a relayout);
    /// with none, measure it and draw the bar again.
    pub fn resized(&mut self, now_ms: f64) -> Vec<Effect> {
        if !self.doc.loaded {
            return vec![Effect::Measure(Measure::Resize)];
        }
        self.request_relayout(RelayoutReq { zoom: None, resize: true }, now_ms)
    }
}
