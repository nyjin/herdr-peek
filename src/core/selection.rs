//! The selection on the page, as the viewer draws it: its rectangles, the strips the terminal holds, and whether there
//! is a selection at all. That last is its own field (behaviour decision 6): while the rectangles are asked for again
//! after a relayout, the empty list does not mean "no selection".
use crate::base::geom::Rect;
use crate::base::model::SelOp;
use crate::core::pointer::Job;
use crate::services::overlay::Strips;

#[derive(Default)]
pub struct Selection {
    /// The rectangles in device px from the document's top; empty while they are asked for again.
    pub rects: Vec<Rect>,
    /// The strips the terminal holds (`overlay::Strips`), placed with every draw.
    pub strips: Strips,
    pub has: bool,
}

impl Selection {
    /// After a relayout the rectangles are stale: they go (so the selection never shows at its old place over the
    /// new layout) and the selection stays. True when there is one, whose rectangles the caller asks for again.
    pub fn begin_refresh(&mut self) -> bool {
        self.rects.clear();
        self.has
    }

    /// The rectangles a selection script answered: none means no selection.
    pub fn set_rects(&mut self, rects: Vec<Rect>) {
        self.has = !rects.is_empty();
        self.rects = rects;
    }

    /// What Esc or a click on the page sends: the selection script's clear, when there is a selection, also while its
    /// rectangles are asked for again (decision 6).
    pub fn clear_job(&self) -> Option<Job> {
        self.has.then_some(Job::Sel(SelOp::Clear))
    }

    pub fn clear(&mut self) {
        self.rects.clear();
        self.has = false;
    }
}
