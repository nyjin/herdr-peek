//! The selection, which lives in the page (the selection script's state): its answers drawn as rectangles or copied,
//! its rectangles asked for again after a relayout, and "has a selection" kept when a step fails (decisions 6, 11).
use crate::base::model::SelOp;
use crate::base::platform::CopyError;
use crate::core::pointer::Job;
use crate::core::{Effect, Viewer};
use crate::services::{overlay, script};

impl Viewer {
    /// A selection script's answer to `op`: the selection's new rectangles (CSS px, drawn in device px over the page),
    /// or its text, copied (`Effect::CopyText`; `copied` has the result).
    pub(super) fn selected(&mut self, op: SelOp, answer: Option<String>, now_ms: f64) -> Vec<Effect> {
        match op {
            SelOp::Press { .. } => Vec::new(),
            SelOp::Word { .. } | SelOp::Extend { .. } | SelOp::Rects | SelOp::Clear => {
                let css = script::decode::<Vec<[f64; 4]>>(answer).unwrap_or_default();
                self.sel.set_rects(overlay::rects_from_css(&css, self.vp.css_scale()));
                self.draw(now_ms, now_ms)
            }
            SelOp::Text => {
                // null without a selection, "" for an empty one: nothing to copy then
                match script::decode::<Option<String>>(answer).flatten().filter(|t| !t.is_empty()) {
                    Some(text) => vec![Effect::CopyText(text)],
                    None => Vec::new(),
                }
            }
        }
    }

    /// A selection step that failed (silent for `lock::WATCHDOG_MS`): the script may have run, so the page may hold a
    /// selection. "Has a selection" stays set, so Esc or a click still clears it; the rectangles stay as they were.
    pub(super) fn selection_failed(&mut self) -> Vec<Effect> {
        self.sel.has = true;
        Vec::new()
    }

    /// The copy's result: a toast for 2 s, saying why when it failed, or that copying is not available here.
    pub fn copied(&mut self, result: Result<(), CopyError>, now_ms: f64) -> Vec<Effect> {
        match result {
            Ok(()) => self.toast_for("\u{25cf} Copied to clipboard".into(), 2000, now_ms),
            Err(CopyError::NotAvailable) => {
                self.toast_for("\u{2715} Copying is not available here".into(), 2000, now_ms)
            }
            Err(CopyError::Failed(e)) => self.toast_for(format!("\u{2715} Copy failed: {e}"), 2000, now_ms),
        }
    }

    /// After a relayout or late images the selection's rectangles are stale: ask the page for them again. Until the
    /// answer the selection is not drawn, so it never shows at its old place over the new layout.
    pub fn refresh_selection(&mut self) -> Vec<Effect> {
        if self.sel.begin_refresh() {
            self.job(Job::Sel(SelOp::Rects))
        } else {
            Vec::new()
        }
    }
}
