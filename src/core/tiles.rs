//! The page's tiles in the terminal: which are captured (ready) for the current layout, which are placed, and what a
//! draw or an idle moment does next.
use crate::base::geom::{self, Placement, Viewport};
use std::collections::HashSet;

#[derive(Default)]
pub struct Tiles {
    /// The tile layout's number; image ids carry it, so a new layout never shows an old image.
    pub generation: u32,
    /// The tiles of this layout the terminal holds.
    pub ready: HashSet<u64>,
    /// The images placed on screen now.
    pub placed: HashSet<u32>,
    /// A draw was asked for while one could not run: draw again when it can.
    pub dirty: bool,
    /// The last shared memory object's number, for unique names.
    pub shm_seq: u64,
}

/// What a draw does: capture the first missing tile of the view (and draw again after), or place every tile the
/// view shows and take away the images it no longer shows.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawPlan {
    pub capture: Option<u64>,
    pub place: Vec<(u64, Placement)>,
    pub unplace: Vec<u32>,
}

/// What an idle moment does: free the tiles far from the view, and capture the nearest missing one around it.
#[derive(Clone, Debug, PartialEq)]
pub struct PrefetchPlan {
    pub evict: Vec<u64>,
    pub capture: Option<u64>,
}

impl Tiles {
    /// Drop every tile (a new layout, new images); the screen keeps its picture until the next draw replaces it.
    pub fn invalidate(&mut self) {
        self.generation += 1;
        self.ready.clear();
    }

    /// The terminal let go of every image (`ansi::delete_all`, as a message over the page area does): nothing is
    /// ready or placed. The layout, and so the generation, stays.
    pub fn forget(&mut self) {
        self.ready.clear();
        self.placed.clear();
    }

    /// The draw of `view_rows` rows from `vp.view_top` (never past the document's end) at terminal row `first_row`.
    /// When it places, the placed images are recorded as on screen.
    pub fn plan(&mut self, vp: &Viewport, view_rows: u32, first_row: u16) -> DrawPlan {
        let rows = (view_rows as u64).min(vp.doc_rows().saturating_sub(vp.view_top)).max(1) as u32;
        let place = geom::layout(vp.view_top, rows, vp.tile_rows(), first_row, self.generation);
        if let Some(tile) = place.iter().map(|(t, _)| *t).find(|t| !self.ready.contains(t)) {
            return DrawPlan { capture: Some(tile), place: Vec::new(), unplace: Vec::new() };
        }
        let shown: HashSet<u32> = place.iter().map(|(_, p)| p.image).collect();
        let mut unplace: Vec<u32> = self.placed.difference(&shown).copied().collect();
        unplace.sort();
        self.placed = shown;
        DrawPlan { capture: None, place, unplace }
    }

    /// The idle work around a view of `view_rows` rows: tiles from a screen above to three below are kept, those
    /// more than two tiles beyond are freed (and no longer ready), and the first missing tile from the view's down to
    /// the last kept one is captured, else the nearest missing one above.
    pub fn prefetch(&mut self, vp: &Viewport, view_rows: u32) -> PrefetchPlan {
        let rows = view_rows as u64;
        let t = vp.tile_rows() as u64;
        let first = vp.view_top.saturating_sub(rows) / t;
        let last = (vp.view_top + 3 * rows).min(vp.doc_rows().max(1) - 1) / t;
        let mut evict: Vec<u64> = self.ready.iter().copied().filter(|x| *x + 2 < first || *x > last + 2).collect();
        evict.sort();
        for x in &evict {
            self.ready.remove(x);
        }
        let below = (vp.view_top / t..=last).find(|x| !self.ready.contains(x));
        let capture = below.or_else(|| (first..vp.view_top / t).rev().find(|x| !self.ready.contains(x)));
        PrefetchPlan { evict, capture }
    }
}
