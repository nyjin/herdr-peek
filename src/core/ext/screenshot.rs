//! The screenshot: the screen as a PNG under `screenshots/`, copied to the clipboard, with a toast saying where it
//! went. It holds the lock from its line probe to its snapshot: it waits its turn behind whatever holds it (the
//! scrolls would mix), each request is its own screenshot, and nothing else scrolls the view until it is taken.
use super::jobs::{held_eval, held_snapshot};
use super::log;
use crate::base::platform::{CopyError, LocalTime, Payload, Sink};
use crate::base::text;
use crate::core::{Effect, Measure, Reply, Viewer};
use crate::services::script;
use serde_json::json;
use std::path::PathBuf;

impl Viewer {
    /// Ask for a screenshot of the shown page: it starts now when nothing holds the lock, else when the holder lets go.
    pub fn screenshot(&mut self, now_ms: f64) -> Vec<Effect> {
        if !self.doc.loaded {
            return Vec::new();
        }
        self.gate.request_shot();
        match self.gate.start() {
            Some(next) => self.start_next(next, now_ms),
            None => Vec::new(),
        }
    }

    /// A screenshot the lock let through: the source line at the view's top names it (`top_source_line`).
    pub(super) fn start_shot(&mut self, now_ms: f64) -> Vec<Effect> {
        if !self.doc.loaded {
            // the page went while the screenshot waited (on main the waiting screenshot gave up then too)
            let mut fx = self.release(now_ms);
            fx.extend(self.next_job());
            return fx;
        }
        let doc = self.doc.file_name("");
        let (top_css, h_css) = (self.vp.rows_to_css(self.vp.view_top), self.vp.rows_to_css(self.view_rows() as u64));
        let hold = self.gate.hold;
        held_eval(script::top_source_line(top_css), Reply::ShotLine { hold, top_css, h_css, doc }, hold)
    }

    /// The line probe's answer: the file is named with the local time (`measured`).
    pub(super) fn shot_line(
        &mut self,
        hold: u64,
        top_css: f64,
        h_css: f64,
        doc: String,
        answer: Option<String>,
    ) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        let line = script::decode::<Option<String>>(answer).flatten();
        vec![Effect::Measure(Measure::Shot { hold, top_css, h_css, doc, line })]
    }

    /// The screenshot's name, `YYYYMMDD-HHMMSS-<doc>[-L<line>].png` in local time: the view is scrolled to its top
    /// again before the snapshot (`shot_probed`), the screenshot's next step.
    pub(super) fn shot_named(
        &mut self,
        hold: u64,
        top_css: f64,
        h_css: f64,
        doc: &str,
        line: Option<String>,
        t: LocalTime,
    ) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        let hold = self.gate.step();
        let stamp = format!("{:04}{:02}{:02}-{:02}{:02}{:02}", t.year, t.month, t.day, t.hour, t.minute, t.second);
        let name = match line {
            Some(n) => format!("{stamp}-{doc}-L{n}.png"),
            None => format!("{stamp}-{doc}.png"),
        };
        let path = self.doc.base.join("screenshots").join(name.replace('/', "_"));
        held_eval(script::scroll_probe(top_css), Reply::ShotProbe { hold, top_css, h_css, path }, hold)
    }

    /// The scroll probe's answer: snapshot the view's rows below where it stopped, into the PNG (the last step).
    pub(super) fn shot_probed(
        &mut self,
        hold: u64,
        top_css: f64,
        h_css: f64,
        path: PathBuf,
        answer: Option<String>,
    ) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        let hold = self.gate.step();
        let scroll_y = script::decode(answer).unwrap_or(top_css);
        let rect = self.band_rect(top_css, scroll_y, Some(h_css));
        // the PNG is the band at the pane's density, as the tiles are
        let out = ((rect[2] * self.vp.dpr).round() as u32, (rect[3] * self.vp.dpr).round() as u32);
        let (bg, sink, reply) = (self.background(), Sink::Png(path.clone()), Reply::Png { hold, path });
        held_snapshot(Effect::Snapshot { rect, out, bg, sink, reply: reply.clone() }, reply)
    }

    /// The PNG written, or why not: the lock goes; a saved PNG is copied (`png_copied` has the result), a failure
    /// toasts its cause. A PNG written after its step failed is left where it is, uncopied.
    pub(super) fn png_snapped(
        &mut self,
        hold: u64,
        path: PathBuf,
        result: Result<Payload, String>,
        now_ms: f64,
    ) -> Vec<Effect> {
        match result {
            Ok(_) if self.gate.holds(hold) => {
                let mut fx = self.release(now_ms);
                fx.push(Effect::CopyPng(path));
                fx
            }
            Ok(_) => Vec::new(),
            Err(e) => self.shot_failed(hold, &e, now_ms),
        }
    }

    /// A step of the screenshot under lock hold `hold` failed (`cause`): the lock goes, and the toast says why.
    pub(super) fn shot_failed(&mut self, hold: u64, cause: &str, now_ms: f64) -> Vec<Effect> {
        if !self.gate.holds(hold) {
            return Vec::new();
        }
        let mut fx = self.release(now_ms);
        fx.extend(self.toast(format!("\u{2715} Screenshot failed: {cause}"), now_ms));
        fx.extend(self.next_job());
        fx
    }

    /// The PNG's copy to the clipboard came back: the toast says where it went, and whether it was copied (not when
    /// the copy failed or there is no image copy here: the screenshot is saved all the same).
    pub fn png_copied(&mut self, path: PathBuf, result: Result<(), CopyError>, now_ms: f64) -> Vec<Effect> {
        let tail = if result.is_ok() { " \u{b7} copied to clipboard" } else { "" };
        let head = "\u{25cf} Screenshot saved to ";
        let used = 2 + text::display_width(head) + text::display_width(tail);
        let room = (self.vp.g.cols as usize).saturating_sub(used);
        let mut fx = self.toast(format!("{head}{}{tail}", text::shorten_path(&path.to_string_lossy(), room)), now_ms);
        fx.push(log(json!({"ev": "screenshot", "path": path})));
        fx.extend(self.next_job());
        fx
    }
}
