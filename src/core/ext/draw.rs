//! The page's tiles on screen: the draw (placing the captured tiles, after capturing a missing one), a tile's capture
//! (its scroll probe, the band's snapshot, the pixels to the terminal), the idle prefetch around the view, and scrolls.
use super::jobs::{held_eval, held_snapshot};
use super::{log, log_since, TOAST_MS};
use crate::base::geom;
use crate::base::platform::{Payload, Sink};
use crate::base::{ansi, text};
use crate::core::last_row::Owner;
use crate::core::lock::Lock;
use crate::core::{AfterTile, Effect, Reply, Timer, Viewer, FIRST_ROW};
use crate::services::overlay::{self, StripView};
use crate::services::{script, widgets};
use serde_json::json;

/// The toast when the pane's picture is cut to a lower resolution to fit the terminal's image memory.
pub const LOWER_RESOLUTION: &str = "Lower resolution: the pane is larger than herdr's image memory";

impl Viewer {
    /// Put the view on screen, for the key or event at `t_key`, capturing a missing tile first. Asked for while a
    /// capture, a screenshot or a relayout holds the lock, draws are folded into one, drawn when it is let go; a
    /// pointer script holding it lets the ready tiles be placed, and a missing tile waits for it (its capture would
    /// scroll the view).
    pub fn draw(&mut self, t_key: f64, now_ms: f64) -> Vec<Effect> {
        if !self.doc.loaded || !matches!(self.gate.lock, Lock::Free | Lock::Pointer) {
            self.tiles.dirty = true;
            return Vec::new();
        }
        self.vp.view_top = self.vp.view_top.min(self.vp.max_top(self.last.scroll_rows(&self.vp.g)));
        let (vp, rows) = (self.vp, self.view_rows());
        self.tiles.reserved = self.strip_reserve();
        let plan = self.tiles.plan(&vp, rows, FIRST_ROW);
        if let Some(tile) = plan.capture {
            // the room for it goes first, whether or not it is captured now
            let mut fx = self.free_tiles(&plan.evict);
            if !self.gate.try_take(Lock::Capture(tile)) {
                self.tiles.dirty = true;
                return fx;
            }
            fx.extend(self.capture(tile, AfterTile::Draw(t_key), now_ms));
            return fx;
        }
        // tiles freed for the strips this draw sends, before they are sent
        let generation = self.tiles.generation;
        let mut s: String = plan.evict.iter().map(|x| ansi::delete_image(geom::image_id(generation, *x))).collect();
        for gone in &plan.unplace {
            s.push_str(&ansi::unplace(*gone));
        }
        let (w, raster) = (self.vp.width_px(), self.vp.raster());
        for (_, p) in &plan.place {
            s.push_str(&ansi::place(p, &raster, self.vp.g.cell_h, self.vp.g.cols));
        }
        // the selection over the tiles, on the rows they show
        let rows = plan.place.iter().map(|(_, p)| p.rows).sum();
        let (top, cell_h) = (self.vp.view_top, self.vp.g.cell_h);
        let view = StripView { top, rows, first_screen_row: FIRST_ROW, width: w, cell_w: self.vp.g.cell_w, cell_h };
        let color = overlay::selection_color(self.theme.theme.base);
        s.push_str(&self.sel.strips.update(&self.sel.rects, view, color));
        let (last_row, cols) = (self.vp.g.rows, self.vp.g.cols);
        match (self.last.owner(self.pointer.gestures.held()), &self.last.toast, &self.last.status) {
            (Owner::Toast, Some(toast), _) => s.push_str(&widgets::render_toast(&toast.text, last_row, cols)),
            // `status_text` leaves out the pill's two padding columns
            (Owner::Status, _, Some(href)) => {
                let shown = text::status_text(href, (cols as usize).saturating_sub(2));
                s.push_str(&widgets::render_status(&shown, last_row))
            }
            _ => {}
        }
        // placing tiles moves the cursor: put it back in the find field (or keep it hidden)
        s.push_str(&ansi::caret(self.row1.caret));
        let line = json!({"ev": "draw", "top": top, "tiles": plan.place.len(), "ready": self.tiles.ready.len()});
        let mut fx = vec![Effect::Write(s), log_since(line, "key_to_written", t_key)];
        if std::mem::take(&mut self.tiles.dirty) {
            fx.push(Effect::After(0, Timer::Draw(t_key)));
        } else {
            fx.push(Effect::After(40, Timer::Prefetch));
        }
        // the page is on screen: a page that tells how to turn a renderer on offers the screen, once
        if !plan.place.is_empty() && std::mem::take(&mut self.doc.offer_pending) {
            self.doc.offered = true;
            fx.push(Effect::OfferDiagrams);
        }
        fx
    }

    /// Capture tile `tile` of the current layout, holding the lock (the caller took it): first scroll the view to
    /// its top (`tile_probed` has where the view stopped). `then` follows the capture.
    fn capture(&mut self, tile: u64, then: AfterTile, now_ms: f64) -> Vec<Effect> {
        let (hold, generation, top_css) = (self.gate.hold, self.tiles.generation, self.vp.tile_top_css(tile));
        let probe = Reply::TileProbe { hold, generation, tile, top_css, then, t0: now_ms };
        held_eval(script::scroll_probe(top_css), probe, hold)
    }

    /// A tile's scroll probe answered: snapshot the band below where the view stopped, a tile tall (the capture's next
    /// step).
    pub(super) fn tile_probed(
        &mut self,
        hold: u64,
        generation: u32,
        tile: u64,
        top_css: f64,
        then: AfterTile,
        t0: f64,
        answer: Option<String>,
    ) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        let hold = self.gate.step();
        let scroll_y = script::decode(answer).unwrap_or(top_css);
        let rect = self.band_rect(top_css, scroll_y, None);
        let raster = self.vp.raster();
        let out = (raster.width_px, raster.tile_rows * raster.row_px);
        let reply = Reply::Tile { hold, generation, tile, then, t0 };
        let snapshot = Effect::Snapshot { rect, out, bg: self.background(), sink: Sink::Tile, reply: reply.clone() };
        held_snapshot(snapshot, reply)
    }

    /// The part of the view to snapshot once a scroll to `top_css` stopped at `scroll_y` (`geom::band`): the view is
    /// as wide as the pane and a tile tall, plus the slack at its zoom, one CSS px being the zoom in points. A tile
    /// tall, or `want_h_css` (a screenshot's height).
    pub(super) fn band_rect(&self, top_css: f64, scroll_y: f64, want_h_css: Option<f64>) -> [f64; 4] {
        let zoom = self.vp.zoom as f64 / 100.0;
        let (w, tile_h) = self.vp.frame_pt();
        let band = geom::band(top_css, scroll_y, zoom, tile_h + geom::slack(zoom), want_h_css.map(|h| h * zoom));
        [0.0, band.offset_pt, w, band.height_pt]
    }

    /// The page's background, which fills a tile below the document's end.
    pub(super) fn background(&self) -> [u8; 3] {
        let b = self.theme.theme.base;
        [b.0, b.1, b.2]
    }

    /// A tile's snapshot, or a step of its capture that failed (`result` says why): its pixels go to the terminal while
    /// its layout is current, else they are freed; a failure is logged with its cause. Then the lock goes and what the
    /// capture was for runs (a draw captures a tile still missing again).
    pub(super) fn tile_snapped(
        &mut self,
        hold: u64,
        generation: u32,
        tile: u64,
        then: AfterTile,
        t0: f64,
        result: Result<Payload, String>,
        now_ms: f64,
    ) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            // the step was given up on: nothing reads these pixels
            return result.map_or_else(|_| Vec::new(), |p| vec![Effect::Discard(p)]);
        }
        let mut fx = Vec::new();
        match result {
            Ok(p @ (Payload::Shm { .. } | Payload::Rgb { .. })) if self.tiles.generation == generation => {
                fx.push(Effect::Transmit(geom::image_id(generation, tile), p));
                self.tiles.ready.insert(tile);
            }
            // a newer layout replaced this one while capturing: the terminal never reads it, so free it
            Ok(p) => fx.push(Effect::Discard(p)),
            Err(e) => fx.push(log(json!({"ev": "error", "what": "capture", "error": e}))),
        }
        let bytes = self.vp.tile_bytes() as u64;
        fx.push(log_since(json!({"ev": "capture", "tile": tile, "bytes": bytes}), "ms", t0));
        fx.extend(self.release(now_ms));
        match then {
            AfterTile::Draw(t_key) => fx.extend(self.draw(t_key, now_ms)),
            AfterTile::Prefetch if std::mem::take(&mut self.tiles.dirty) => fx.extend(self.draw(now_ms, now_ms)),
            AfterTile::Prefetch => fx.push(Effect::After(10, Timer::Prefetch)),
        }
        fx.extend(self.next_job());
        fx
    }

    /// While idle (nothing holds the lock), capture the tiles around the view (a screen above, two below) and free the
    /// ones far away. Not while the button is held: the release starts it again.
    pub fn prefetch(&mut self, now_ms: f64) -> Vec<Effect> {
        // while the button is held its captures would hold the selection's scripts back
        if self.gate.lock != Lock::Free || !self.doc.loaded || self.pointer.gestures.held() {
            return Vec::new();
        }
        let (vp, rows) = (self.vp, self.view_rows());
        self.tiles.reserved = self.strip_reserve();
        let plan = self.tiles.prefetch(&vp, rows);
        let mut fx = self.free_tiles(&plan.evict);
        if let Some(tile) = plan.capture.filter(|tile| self.gate.try_take(Lock::Capture(*tile))) {
            fx.extend(self.capture(tile, AfterTile::Prefetch, now_ms));
        }
        fx
    }

    /// The bytes the selection's images take in the terminal: those sent, or those the view's selection is about to
    /// send, whichever is more.
    fn strip_reserve(&self) -> usize {
        let view = StripView {
            top: self.vp.view_top,
            rows: self.view_rows(),
            first_screen_row: FIRST_ROW,
            width: self.vp.width_px(),
            cell_w: self.vp.g.cell_w,
            cell_h: self.vp.g.cell_h,
        };
        let coming = overlay::image_bytes(&self.sel.rects, view);
        self.sel.strips.bytes().max(coming)
    }

    /// A new layout's raster (`Viewport::raster`) is the one shown: nothing when it is the last layout's, else its
    /// `raster` log line, and, when it is below the pane's own density and the last was not (or there was none), the
    /// toast that says so. The caller makes the new generation of tiles and draws, which shows the toast; the draw is
    /// what a toast otherwise starts (`toast_up`).
    pub(super) fn settle_raster(&mut self) -> Vec<Effect> {
        let (raster, cell_h) = (self.vp.raster(), self.vp.g.cell_h);
        let reduced = raster.row_px < cell_h;
        let before = self.raster.replace((raster, reduced));
        if before == Some((raster, reduced)) {
            return Vec::new();
        }
        let line = json!({"ev": "raster", "row_px": raster.row_px, "cell_h": cell_h, "tile_rows": raster.tile_rows});
        let mut fx = vec![log(line)];
        if reduced && !before.is_some_and(|(_, was)| was) {
            fx.push(self.toast_up(LOWER_RESOLUTION.into(), TOAST_MS));
        }
        fx
    }

    /// The terminal frees `tiles` of this layout (no longer ready).
    fn free_tiles(&self, tiles: &[u64]) -> Vec<Effect> {
        let generation = self.tiles.generation;
        let s: String = tiles.iter().map(|x| ansi::delete_image(geom::image_id(generation, *x))).collect();
        if s.is_empty() { Vec::new() } else { vec![Effect::Write(s)] }
    }

    /// The terminal answered that it does not hold image `image` (a placement's `ENOENT`): a tile it lost is captured
    /// again (`Tiles::lost`).
    pub fn image_missing(&mut self, image: u32, now_ms: f64) -> Vec<Effect> {
        if self.tiles.lost(image, self.vp.view_top) {
            return self.draw(now_ms, now_ms);
        }
        Vec::new()
    }

    /// Scroll the view by `rows` (never past the top or the last view top), for the key or wheel read at `t_key`.
    pub fn scroll(&mut self, rows: i64, t_key: f64, now_ms: f64) -> Vec<Effect> {
        let max_top = self.vp.max_top(self.last.scroll_rows(&self.vp.g)) as i64;
        self.vp.view_top = (self.vp.view_top as i64 + rows).clamp(0, max_top.max(0)) as u64;
        self.draw(t_key, now_ms)
    }
}
