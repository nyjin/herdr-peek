//! The mouse: reports on row 1, the last row and the page; the page's told apart as gestures that queue pointer
//! scripts; and the hit script's answer, which the status row shows (a hover) or which is followed (a click, `links`).
use super::NOTCH;
use crate::base::geom;
use crate::base::input::{Gesture, Mouse, MouseKind};
use crate::base::model::SelOp;
use crate::core::pointer::Job;
use crate::core::{Effect, Timer, Viewer, FIRST_ROW};
use crate::services::script;

/// Row 1's terminal row.
const BAR_ROW: u16 = 1;

impl Viewer {
    /// A mouse report, read at `t` and handled at `now_ms`. A report names a cell (herdr before 0.9.4 sends cells even
    /// when asked for pixels): its centre stands for the pointer, so positions move in steps of a cell.
    pub fn on_mouse(&mut self, m: Mouse, t: f64, now_ms: f64) -> Vec<Effect> {
        let (cell_w, cell_h) = (self.vp.g.cell_w.max(1), self.vp.g.cell_h.max(1));
        let px = geom::cell_center(m.col, m.row, cell_w, cell_h);
        let row = (px.1 / cell_h) as u16 + 1;
        let col = (px.0 / cell_w) as u16 + 1;
        let on_bar = row == BAR_ROW;
        let item = if on_bar { self.row1.item_at(col) } else { None };
        match m.kind {
            MouseKind::WheelUp => self.scroll(-NOTCH, t, now_ms),
            MouseKind::WheelDown => self.scroll(NOTCH, t, now_ms),
            MouseKind::Move => {
                let mut fx = if self.row1.set_hover(item) { self.draw_bar() } else { Vec::new() };
                fx.extend(self.pointer(m, (col, row), px, on_bar, t, now_ms));
                fx
            }
            MouseKind::Press if self.last.toast.is_some() && row == self.vp.g.rows => self.end_toast(now_ms),
            MouseKind::Press if on_bar => item.map_or_else(Vec::new, |n| self.row_click(n, now_ms)),
            // The status row stands for the link it shows: a press on it follows that link and is no press on the page.
            MouseKind::Press if m.button == 0 && self.doc.loaded && row == self.vp.g.rows && self.status_shown() => {
                match self.last.status.clone() {
                    Some(href) => self.follow(&href),
                    None => Vec::new(),
                }
            }
            MouseKind::Press | MouseKind::Release => self.pointer(m, (col, row), px, on_bar, t, now_ms),
        }
    }

    /// A press on the page, or any move or release, as a gesture (every move and release counts, so a drag that leaves
    /// the page still ends): a press starts a selection, a drag extends it, a double-click selects a word, the release
    /// after either copies it; a click takes the selection away and follows the link under it; a resting pointer asks
    /// for the link under it. Points are taken at `px`, the pixel the report stands for, on the page as it stood before
    /// the report (a drag past the page at its nearest row), in document CSS px. Gestures are timed by `t`, when the
    /// report was read.
    fn pointer(
        &mut self,
        m: Mouse,
        cell: (u16, u16),
        px: (u32, u32),
        on_bar: bool,
        t: f64,
        now_ms: f64,
    ) -> Vec<Effect> {
        let was = self.status_shown();
        let held = self.pointer.gestures.held();
        let (cell_h, rows, scale) = (self.vp.g.cell_h, self.view_rows(), self.vp.css_scale());
        let (x, y) = geom::page_point(px.0, px.1, cell_h, FIRST_ROW, rows, scale);
        let (x, y) = (x, y + self.vp.rows_to_css(self.vp.view_top));
        let gesture = self.pointer.gestures.on(m.kind, m.button, cell, t);
        if on_bar && m.kind == MouseKind::Move && m.button == 3 {
            // the bar's tooltips take over from the status row
            self.last.status = None;
            self.pointer.drop_hover();
        }
        // the toast's row, and the status row while it stands, are not the page's
        let on_page = cell.1 >= FIRST_ROW && u32::from(cell.1 - FIRST_ROW) < self.view_rows();
        let mut fx = Vec::new();
        // a press hides the status row (the page takes its row back), a release brings it back
        if was != self.status_shown() {
            fx.extend(self.redraw_status(was, now_ms));
        }
        match gesture {
            Gesture::Hover if on_page => fx.extend(self.job(Job::Hover { x, y })),
            Gesture::Press => fx.extend(self.job(Job::Sel(SelOp::Press { x, y }))),
            Gesture::Word => fx.extend(self.job(Job::Sel(SelOp::Word { x, y }))),
            Gesture::Extend => fx.extend(self.job(Job::Sel(SelOp::Extend { x, y }))),
            Gesture::Copy => fx.extend(self.job(Job::Sel(SelOp::Text))),
            Gesture::Click => {
                if let Some(clear) = self.sel.clear_job() {
                    fx.extend(self.job(clear));
                }
                fx.extend(self.job(Job::Click { x, y }));
            }
            _ => {}
        }
        // `prefetch` waits while the button is held: start it again once it is not
        if held && !self.pointer.gestures.held() {
            fx.push(Effect::After(40, Timer::Prefetch));
        }
        fx
    }

    /// The hit script's answer: the link under the point, for the status row (a hover) or to follow (a `click`).
    pub(super) fn hit_answered(&mut self, click: bool, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        let href = script::decode::<Option<String>>(answer).flatten();
        match (click, href) {
            (false, href) => self.hovered(href, now_ms),
            (true, Some(href)) => self.follow(&href),
            (true, None) => Vec::new(),
        }
    }

    /// A hover's answer: the status row shows the link's destination, or goes when there is none.
    fn hovered(&mut self, href: Option<String>, now_ms: f64) -> Vec<Effect> {
        if self.last.status == href {
            return Vec::new();
        }
        let was = self.status_shown();
        self.last.status = href;
        if was || self.status_shown() {
            self.redraw_status(was, now_ms)
        } else {
            Vec::new()
        }
    }
}
