//! The shown document: the start, an open (waiting for the pane's cell size and the colour answer first), its page
//! built and loaded, the ready poll, late images, the shown file's changes, and a resize while no page is shown.
//! What a measure was for is handed on from here (`measured`).
use super::{log, log_since};
use crate::base::geom::{Density, Geometry};
use crate::base::model::{Item, Mode};
use crate::core::history::Place;
use crate::core::lock::RelayoutReq;
use crate::core::document::{Drawing, PageDiagrams};
use crate::core::{choices, Effect, Measure, OpenAsk, Reading, Reply, Timer, Viewer};
use crate::services::page::{self, Doc};
use crate::services::{diagrams, renderers};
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
/// How long a page's diagrams may take to draw, from the first library (`diagrams::LIMIT_MS`): then the undrawn ones
/// show their code and "renderer timed out", and the page shows.
const DIAGRAMS_MS: f64 = diagrams::LIMIT_MS;
/// When the page has answered nothing by the limit (a renderer holds its thread), it shows this much later anyway.
const SILENT_GRACE_MS: u64 = 500;

impl Viewer {
    /// The start: the colour query, and the pane measured for the web view and the bar (`measured`).
    pub fn start(&mut self) -> Vec<Effect> {
        let mut fx = self.ask_terminal(None);
        fx.push(Effect::Measure(Measure::Start));
        fx
    }

    /// Show `item`: build its page, load it, draw it. `keep_top` puts the view back where it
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
        // the shown file is followed for changes
        let mut fx = vec![Effect::Watch(item.path.clone())];
        fx.extend(self.draw_bar());
        if keep_top.is_none() {
            let name = self.doc.title.clone();
            fx.extend(self.message(&[format!("Loading {name} ...")]));
        }
        let Some(path) = item.path else {
            fx.extend(self.message(&["Nothing to show".into()]));
            return fx;
        };
        let built = page::build_page(&Doc::File(path.clone()), &self.page_options(item.line));
        fx.extend(match built {
            Ok(b) => {
                let dark = self.theme.theme.dark;
                self.doc.diagrams =
                    PageDiagrams { draws: b.draws, uses: b.uses, states: Some(b.states), keys: b.keys, dark, offer: b.offer };
                self.load_page(b.html, now_ms)
            }
            Err(e) => self.message(&[format!("Cannot show {}: {e}", path.display())]),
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
            Some(ReadyReply(true, doc_h, top_hint)) if self.doc.drawing == Drawing::Idle && self.has_draws() => {
                self.begin_drawing(marker, doc_h, top_hint, now_ms)
            }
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
        self.doc.offer_pending = self.doc.diagrams.offer && !self.doc.offered;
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
        if self.doc.drawing != Drawing::Idle {
            fx.push(Effect::Eval(diagrams::drawn(), Reply::Drawn { marker }));
        }
        fx
    }

    /// Whether the latest page has renderers to run, and a cache to run them from.
    fn has_draws(&self) -> bool {
        self.renderers.is_some() && !self.doc.diagrams.draws.is_empty()
    }

    /// Load `marker`'s page is complete and has diagrams to draw: the shim, each library and the run, then the
    /// progress poll. A library that cannot be read is logged; its blocks fail in the page.
    fn begin_drawing(&mut self, marker: u64, doc_h: f64, top_hint: f64, now_ms: f64) -> Vec<Effect> {
        self.doc.drawing = Drawing::Running { since: now_ms, doc_h, top_hint };
        let Some(cache) = self.renderers.clone() else { return Vec::new() };
        let draws = self.doc.diagrams.draws.clone();
        let mut fx = vec![Effect::Eval(diagrams::shim().to_string(), Reply::Drawing { marker })];
        for &kind in &draws {
            match diagrams::library(&cache, kind) {
                Ok(lib) => fx.push(Effect::Eval(lib.to_string(), Reply::Drawing { marker })),
                Err(e) => fx.push(log(json!({"ev": "diagrams", "renderer": kind.id(), "error": e.to_string()}))),
            }
        }
        fx.push(Effect::Eval(diagrams::run(&draws, self.doc.diagrams.dark), Reply::Drawing { marker }));
        fx.extend(self.poll_diagrams(marker));
        fx.push(Effect::After(DIAGRAMS_MS as u64 + SILENT_GRACE_MS, Timer::DiagramsLimit { marker }));
        fx
    }

    /// Load `marker`'s drawing has had its time and the grace after it, and the page has not said it is done (its
    /// thread is held): the rest is given up, and the page shows with the height it had before the drawings.
    pub(super) fn diagrams_limit(&mut self, marker: u64, now_ms: f64) -> Vec<Effect> {
        let Drawing::Running { doc_h, top_hint, .. } = self.doc.drawing else { return Vec::new() };
        if marker != self.doc.marker {
            return Vec::new();
        }
        self.doc.drawing = Drawing::Done;
        let mut fx = vec![
            log(json!({"ev": "diagrams", "silent": true})),
            Effect::Eval(diagrams::give_up(), Reply::Drawing { marker }),
        ];
        fx.extend(self.page_ready(marker, doc_h, top_hint, now_ms));
        fx
    }

    /// Ask load `marker`'s page how its drawing goes (running the timers that are due); nothing once another page
    /// has begun loading.
    pub(super) fn poll_diagrams(&mut self, marker: u64) -> Vec<Effect> {
        if marker != self.doc.marker {
            return Vec::new();
        }
        vec![Effect::Eval(diagrams::progress(), Reply::Diagrams { marker })]
    }

    /// A step of the drawing answered: logged when it did not run through.
    pub(super) fn drawing_step(&mut self, marker: u64, answer: Option<String>) -> Vec<Effect> {
        if marker != self.doc.marker || answer.as_deref() == Some("ok") {
            return Vec::new();
        }
        vec![log(json!({"ev": "diagrams", "step": "failed", "answer": answer}))]
    }

    /// The progress poll's answer: once nothing is left, or the time limit has passed (the rest given up), the page's
    /// height is read again and the page shows; else it is asked again `READY_EVERY_MS` later.
    pub(super) fn diagrams_answered(&mut self, marker: u64, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        let Drawing::Running { since, .. } = self.doc.drawing else { return Vec::new() };
        if marker != self.doc.marker {
            return Vec::new();
        }
        let left = script::decode::<(u64, u64)>(answer);
        let mut fx = Vec::new();
        match left {
            Some((0, failed)) => fx.push(log(json!({"ev": "diagrams", "failed": failed}))),
            _ if now_ms - since > DIAGRAMS_MS => {
                fx.push(log(json!({"ev": "diagrams", "timed_out": left.map(|l| l.0)})));
                fx.push(Effect::Eval(diagrams::give_up(), Reply::Drawing { marker }));
            }
            _ => return vec![Effect::After(READY_EVERY_MS, Timer::Diagrams { marker })],
        }
        self.doc.drawing = Drawing::Done;
        fx.extend(self.poll_ready(marker));
        fx
    }

    /// The drawings made on load `marker`, kept in the drawings cache: only those under a key the page's build
    /// issued (a container the document's own HTML made up is not kept).
    pub(super) fn drawn_answered(&mut self, marker: u64, answer: Option<String>) -> Vec<Effect> {
        let Some(cache) = self.renderers.as_ref().filter(|_| marker == self.doc.marker) else { return Vec::new() };
        let drawn: Vec<(String, String, String)> = script::decode(answer).unwrap_or_default();
        let d = &self.doc.diagrams;
        // the key is derived again from the text drawn: a container the document's HTML made up under a real key,
        // holding other text, does not put its drawing there
        let drew = |key: &str, text: &str| {
            d.keys.iter().any(|k| k == key)
                && d.draws.iter().any(|&kind| renderers::svg_key(kind, renderers::renderer(kind).version, d.dark, text) == key)
        };
        let kept: Vec<(String, String)> =
            drawn.into_iter().filter(|(k, text, _)| drew(k, text)).map(|(k, _, html)| (k, html)).collect();
        if kept.is_empty() {
            return Vec::new();
        }
        match renderers::cache_svgs(cache, &kept) {
            Ok(()) => vec![log(json!({"ev": "diagrams", "cached": kept.len()}))],
            Err(e) => vec![log(json!({"ev": "diagrams", "cache_error": e.to_string()}))],
        }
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

    /// A renderer was installed, updated or removed: the page is shown again where the reader was when a format it
    /// has changed state; otherwise nothing.
    pub fn renderers_changed(&mut self, _now_ms: f64) -> Vec<Effect> {
        let Some(cache) = self.renderers.as_ref() else { return Vec::new() };
        let now = renderers::States::read(cache);
        let Some(was) = self.doc.diagrams.states.replace(now) else { return Vec::new() };
        if !self.doc.diagrams.uses.iter().any(|&k| now.get(k) != was.get(k)) {
            return Vec::new();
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
