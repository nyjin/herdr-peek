//! The relayout after a resize or a zoom (one for both, D14): asked for through the lock, it reads the element at the
//! view's top, applies the new size and zoom, waits for the page's new width, and puts the element back at the top.
//! Also the lock's release and start, which hand it to the relayout or the screenshot that waited.
use super::jobs::held_eval;
use super::log_since;
use crate::base::model::Action;
use crate::core::lock::{Next, RelayoutReq};
use crate::core::row1;
use crate::core::{Effect, Fallback, Measure, Reading, Relayout, Reply, Timer, Viewer};
use crate::services::script::{self, WidthReply};
use serde_json::json;

/// The width poll's period.
const WIDTH_EVERY_MS: u64 = 1;
/// How long the width poll waits for the new width; then it goes on with the last answer's height.
const WIDTH_MS: f64 = 5000.0;

impl Viewer {
    /// Ask for a relayout. It starts now when nothing holds the lock; else it waits, merged with the others asked for
    /// meanwhile (a resize stays asked for, the latest zoom wins), and the holder's release starts it.
    pub(super) fn request_relayout(&mut self, req: RelayoutReq, now_ms: f64) -> Vec<Effect> {
        self.gate.request_relayout(req);
        match self.gate.start() {
            Some(next) => self.start_next(next, now_ms),
            None => Vec::new(),
        }
    }

    /// Start what the lock let through (`Gate::start`, `Gate::release`): the relayout or the screenshot that waited.
    pub(super) fn start_next(&mut self, next: Next, now_ms: f64) -> Vec<Effect> {
        match next {
            Next::Relayout(req) => self.start_relayout(req, now_ms),
            Next::Shot => self.start_shot(now_ms),
        }
    }

    /// The holder lets go of the lock, and what waited in it starts. Every holder does this when its work ends, failed
    /// or not; captures and pointer scripts do not wait in the lock, so the holder tries them again after (`draw`,
    /// `prefetch`, `next_job`).
    pub(super) fn release(&mut self, now_ms: f64) -> Vec<Effect> {
        match self.gate.release() {
            Some(next) => self.start_next(next, now_ms),
            None => Vec::new(),
        }
    }

    /// Change the page zoom by a zoom-row action: keep the element at the top of the screen at the top (a relayout),
    /// and keep the zoom for the next viewer. A press steps from the zoom asked for last, which a relayout may not
    /// have applied yet. Nothing while no page is loaded, the choice list's time included, as on main.
    pub(super) fn zoom(&mut self, action: Action, now_ms: f64) -> Vec<Effect> {
        let old = self.gate.zoom_asked().unwrap_or(self.vp.zoom);
        let new = row1::zoom_for(action, old).unwrap_or(old);
        if old == new || !self.doc.loaded {
            return Vec::new();
        }
        let mut fx = vec![Effect::SaveZoom(new)];
        fx.extend(self.request_relayout(RelayoutReq { zoom: Some(new), resize: false }, now_ms));
        fx
    }

    /// A relayout the lock let through. It holds the lock from its scroll-and-anchor to its restore: read the element
    /// at the top of the screen, apply the new pane size and zoom, wait for the page's new width.
    fn start_relayout(&mut self, req: RelayoutReq, now_ms: f64) -> Vec<Effect> {
        if !(self.doc.loaded && !self.choices.standing()) {
            // the page went (a load, the list) while the relayout waited: the size and zoom apply now, and the next
            // page is laid out with them
            if req.resize {
                return vec![Effect::Measure(Measure::Unloaded(req))];
            }
            return self.relayout_unloaded(req, None, now_ms);
        }
        // the page is still at the old size and zoom while the anchor is read
        let top_css = self.vp.rows_to_css(self.vp.view_top);
        let fallback = match req.resize {
            true => Fallback::Scale { top: self.vp.view_top, rows: self.vp.doc_rows() },
            false => Fallback::Keep,
        };
        let (hold, marker) = (self.gate.hold, self.doc.marker);
        let relayout = Relayout { hold, req, fallback, marker, t0: now_ms, anchor: None };
        held_eval(script::scroll_anchor(top_css), Reply::ScrollAnchor(relayout), hold)
    }

    /// A relayout without its page: the pane's new size (`measured`, a resize's measure) and the zoom apply, the bar
    /// is drawn again, and the lock goes. It holds the lock until here, so nothing else starts before the size applies.
    pub(super) fn relayout_unloaded(
        &mut self,
        req: RelayoutReq,
        measured: Option<Reading>,
        now_ms: f64,
    ) -> Vec<Effect> {
        let mut fx = measured.map_or_else(Vec::new, |r| self.apply_geometry(r.size, r.pixels_known));
        fx.extend(self.apply_zoom(req));
        fx.extend(self.draw_bar());
        fx.extend(self.release(now_ms));
        fx.extend(self.next_job());
        fx
    }

    /// A relayout's zoom takes effect in the viewport and the web view together (decision 3), in the lock's order: the
    /// only place either changes after start-up.
    fn apply_zoom(&mut self, req: RelayoutReq) -> Vec<Effect> {
        match req.apply_zoom(&mut self.vp) {
            Some(z) => vec![Effect::SetZoom(z)],
            None => Vec::new(),
        }
    }

    /// The element at the view's top, read: a resize measures the pane first (`measured`), then the new size goes on.
    pub(super) fn anchor_read(&mut self, mut relayout: Relayout, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        if !self.gate.holds(relayout.hold) {
            return Vec::new();
        }
        relayout.anchor = answer;
        if relayout.req.resize {
            return vec![Effect::Measure(Measure::Relayout(relayout))];
        }
        self.relayout_sized(relayout, now_ms)
    }

    /// The relayout's size applied: its zoom takes effect (until now every conversion used the zoom the page still
    /// had), and the page's width is polled until it has the new one, a step of its own.
    pub(super) fn relayout_sized(&mut self, mut relayout: Relayout, now_ms: f64) -> Vec<Effect> {
        relayout.hold = self.gate.step();
        let mut fx = self.apply_zoom(relayout.req);
        // with page zoom the page's own width is the frame width divided by the zoom
        let inner = self.vp.inner_width();
        fx.extend(self.start_width_poll(relayout, inner, now_ms));
        fx
    }

    /// The width poll: each script is a step of its own under `relayout`'s hold, nudged while unanswered, and 5 s of
    /// silence after one ends the poll (`width_failed`), as any step's. Until an answer comes, the page's height is
    /// the one it had.
    fn start_width_poll(&mut self, relayout: Relayout, inner: f64, since: f64) -> Vec<Effect> {
        let last_h = self.vp.doc_h;
        self.poll_width(relayout, inner, since, last_h)
    }

    /// Ask the page for its width, while the relayout holds the step (`relayout.hold`).
    pub(super) fn poll_width(&mut self, relayout: Relayout, inner: f64, since: f64, last_h: f64) -> Vec<Effect> {
        if !self.gate.holds(relayout.hold) {
            return Vec::new();
        }
        let hold = relayout.hold;
        held_eval(script::width_probe(), Reply::Width { relayout, inner, since, last_h }, hold)
    }

    /// The width poll's answer: at the new width (or after `WIDTH_MS` from `since`, with this last answer's height, 0
    /// for one that gives none, as on base) the page's height is taken (`width_done`); else asked again
    /// `WIDTH_EVERY_MS` later, a new step, so the answered script's nudges and watchdog stop and the silence counts
    /// from the next one. The re-poll keeps this answer's height as `last_h`, or the one before when this answer gives
    /// none (a failed eval). Dropped once its step has failed.
    pub(super) fn width_answered(
        &mut self,
        relayout: Relayout,
        inner: f64,
        since: f64,
        last_h: f64,
        answer: Option<String>,
        now_ms: f64,
    ) -> Vec<Effect> {
        if !self.gate.holds(relayout.hold) {
            return Vec::new();
        }
        let reply = script::decode::<WidthReply>(answer);
        let (w, doc_h) = reply.map_or((-1.0, 0.0), |r| (r.0, r.1));
        if (w - inner).abs() > 1.0 && now_ms - since <= WIDTH_MS {
            let hold = self.gate.step();
            let last_h = reply.map_or(last_h, |r| r.1);
            let again = Timer::Width { relayout: Relayout { hold, ..relayout }, inner, since, last_h };
            return vec![Effect::After(WIDTH_EVERY_MS, again)];
        }
        self.width_done(relayout, doc_h, now_ms)
    }

    /// A width poll script silent for `lock::WATCHDOG_MS` (behaviour decision 11): the poll ends as its own timeout
    /// does, with the last height an answer gave (`last_h`), else the page's height as it was.
    pub(super) fn width_failed(&mut self, relayout: Relayout, last_h: f64, now_ms: f64) -> Vec<Effect> {
        if !self.gate.holds(relayout.hold) {
            return Vec::new();
        }
        self.width_done(relayout, last_h, now_ms)
    }

    /// The page has its new width (or the poll gave up): its height is `doc_h`, and the anchored element is looked
    /// up (the last step).
    fn width_done(&mut self, relayout: Relayout, doc_h: f64, now_ms: f64) -> Vec<Effect> {
        if let Some(fx) = self.relayout_stale(relayout.marker, now_ms) {
            return fx;
        }
        self.vp.doc_h = doc_h;
        let hold = self.gate.step();
        let js = script::restore(relayout.anchor.as_deref().unwrap_or("null"));
        held_eval(js, Reply::Restore(Relayout { hold, ..relayout }), hold)
    }

    /// The end of a relayout (the page has its new width): put the anchored element back at the top (else as the
    /// fallback says), drop the tiles and draw.
    pub(super) fn restored(&mut self, relayout: Relayout, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        if !self.gate.holds(relayout.hold) {
            return Vec::new();
        }
        if let Some(fx) = self.relayout_stale(relayout.marker, now_ms) {
            return fx;
        }
        self.vp.view_top = match (script::decode::<f64>(answer), relayout.fallback) {
            (Some(y), _) => self.vp.row_nearest(y),
            (None, Fallback::Keep) => self.vp.view_top,
            (None, Fallback::Scale { top, rows }) if rows > 0 => top * self.vp.doc_rows() / rows,
            (None, Fallback::Scale { .. }) => 0,
        };
        self.tiles.invalidate();
        let mut fx = self.message(&[]);
        fx.extend(self.settle_raster());
        fx.extend(self.draw_bar());
        fx.push(log_since(json!({"ev": "relayout"}), "ms", relayout.t0));
        // done with the view: what waited for the lock starts, and the selection's script may run
        fx.extend(self.release(now_ms));
        fx.extend(self.refresh_selection());
        fx.extend(self.draw(relayout.t0, now_ms));
        fx
    }

    /// A relayout begun for page epoch `marker` finds the list or another page in its place (decision 8): it leaves the
    /// view, the screen and the list's text alone, lets go of the lock and runs what is owed (`Some`).
    fn relayout_stale(&mut self, marker: u64, now_ms: f64) -> Option<Vec<Effect>> {
        if self.doc.marker == marker {
            return None;
        }
        // the new geometry is applied, so its raster is the one the next draw shows (a no-op when it did not change)
        let mut fx = self.settle_raster();
        fx.extend(self.release(now_ms));
        // a page that finished loading meanwhile found the lock held and left its draw owed; under the list this only
        // marks it owed
        fx.extend(self.draw(now_ms, now_ms));
        fx.extend(self.next_job());
        Some(fx)
    }
}
