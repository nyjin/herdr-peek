//! The page's tiles in the terminal: which are captured (ready) for the current layout, which are placed, and what a
//! draw or an idle moment does next. The ready tiles, with the other images peek keeps there (`reserved`), stay within
//! `geom::TERMINAL_BUDGET`: a terminal over its own limit frees images without a word.
use crate::base::geom::{self, Placement, Viewport, TERMINAL_BUDGET};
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
    /// The bytes of peek's other images in the terminal (the selection's strips), taken from the tiles' budget.
    pub reserved: usize,
    /// The tiles captured again since the view came to `retake_top` because the terminal had lost them (`lost`).
    retaken: HashSet<u64>,
    retake_top: u64,
}

/// What a draw does: capture the first missing tile of the view (and draw again after), or place every tile the
/// view shows and take away the images it no longer shows.
#[derive(Clone, Debug, PartialEq)]
pub struct DrawPlan {
    pub capture: Option<u64>,
    /// The tiles freed for room, the ready ones farthest from the view: for the capture, or, when placing, for the
    /// other images (`reserved`) that grew.
    pub evict: Vec<u64>,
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
        self.retaken.clear();
    }

    /// The terminal let go of every image (`ansi::delete_all`, as a message over the page area does): nothing is
    /// ready or placed. The layout, and so the generation, stays.
    pub fn forget(&mut self) {
        self.ready.clear();
        self.placed.clear();
        self.retaken.clear();
    }

    /// The draw of `view_rows` rows from `vp.view_top` (never past the document's end) at terminal row `first_row`.
    /// When it places, the placed images are recorded as on screen.
    pub fn plan(&mut self, vp: &Viewport, view_rows: u32, first_row: u16) -> DrawPlan {
        let rows = (view_rows as u64).min(vp.doc_rows().saturating_sub(vp.view_top)).max(1) as u32;
        let place = geom::layout(vp.view_top, rows, vp.tile_rows(), first_row, self.generation);
        if let Some(tile) = place.iter().map(|(t, _)| *t).find(|t| !self.ready.contains(t)) {
            let evict = self.make_room(vp, view_rows, None, 1);
            return DrawPlan { capture: Some(tile), evict, place: Vec::new(), unplace: Vec::new() };
        }
        let shown: HashSet<u32> = place.iter().map(|(_, p)| p.image).collect();
        let mut unplace: Vec<u32> = self.placed.difference(&shown).copied().collect();
        unplace.sort();
        self.placed = shown;
        let evict = self.make_room(vp, view_rows, None, 0);
        DrawPlan { capture: None, evict, place, unplace }
    }

    /// The idle work around a view of `view_rows` rows: tiles from a screen above to three below are kept, those
    /// more than two tiles beyond are freed (and no longer ready), and the missing tile nearest the view among the
    /// kept ones is captured (below first, at the same distance). With the budget full, a ready tile farther from the
    /// view than that one is freed for it; when none is, nothing is captured.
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
        // the other images may have grown since the draw
        evict.extend(self.make_room(vp, view_rows, None, 0));
        let above = |x: u64| x < vp.view_top / t;
        let mut capture = (first..=last)
            .filter(|x| !self.ready.contains(x))
            .min_by_key(|x| (distance(vp, view_rows, *x), above(*x)));
        if let Some(tile) = capture {
            let near = distance(vp, view_rows, tile);
            evict.extend(self.make_room(vp, view_rows, Some(near), 1));
            if self.ready.len() >= self.capacity(vp) {
                capture = None;
            }
        }
        PrefetchPlan { evict, capture }
    }

    /// How many tiles the terminal can hold for peek: the budget, less the other images and a strip of headroom (a
    /// strip sent again counts twice for a moment), over a tile's bytes; at least one.
    pub fn capacity(&self, vp: &Viewport) -> usize {
        let room = TERMINAL_BUDGET.saturating_sub(self.reserved + vp.strip_bytes());
        (room / vp.tile_bytes().max(1)).max(1)
    }

    /// Free ready tiles, farthest from the view first (the one above before the one below at the same distance, the
    /// prefetch having taken below first), until `more` more fit in the budget. Tiles the view shows are
    /// kept, and so are those no farther than `beyond` rows (when given). Returns the tiles freed.
    fn make_room(&mut self, vp: &Viewport, view_rows: u32, beyond: Option<u64>, more: usize) -> Vec<u64> {
        let mut freed = Vec::new();
        while self.ready.len() + more > self.capacity(vp) {
            let far = self
                .ready
                .iter()
                .map(|x| (distance(vp, view_rows, *x), std::cmp::Reverse(*x)))
                .filter(|(d, _)| *d > beyond.unwrap_or(0))
                .max();
            let Some((_, std::cmp::Reverse(x))) = far else { break };
            self.ready.remove(&x);
            self.placed.remove(&geom::image_id(self.generation, x));
            freed.push(x);
        }
        freed
    }

    /// The terminal answered that it does not hold image `image` (`ansi::missing_image`): when that is a ready tile of
    /// this layout, not captured again already since the view came to `view_top`, it is no longer ready (a draw
    /// captures it again) and `true` comes back. Once per tile and view top, so a terminal that cannot hold the view
    /// never loops.
    pub fn lost(&mut self, image: u32, view_top: u64) -> bool {
        let Some(tile) = self.ready.iter().copied().find(|x| geom::image_id(self.generation, *x) == image) else {
            return false;
        };
        if self.retake_top != view_top {
            self.retaken.clear();
            self.retake_top = view_top;
        }
        if !self.retaken.insert(tile) {
            return false;
        }
        self.ready.remove(&tile);
        self.placed.remove(&image);
        true
    }
}

/// Rows between tile `tile` and the view of `view_rows` rows; 0 for a tile the view shows.
fn distance(vp: &Viewport, view_rows: u32, tile: u64) -> u64 {
    let t = vp.tile_rows() as u64;
    let (start, end) = (tile * t, (tile + 1) * t);
    let (top, bottom) = (vp.view_top, vp.view_top + view_rows as u64);
    if end <= top {
        top - end + 1
    } else if start >= bottom {
        start - bottom + 1
    } else {
        0
    }
}
