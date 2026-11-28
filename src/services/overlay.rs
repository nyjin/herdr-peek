//! The selection's overlay: its colour, and its rectangles drawn as small transparent RGBA images that lie over the
//! page tiles. Herdr places every image in whole cells, so each cell row of the selection is cut into runs of whole
//! cells (`runs`): consecutive cells the coverage does not change across, left to right, are one image 1 px wide and a
//! cell tall, stretched over the cells; a cell the coverage changes inside (a selection's edge) has an image of its
//! own, a cell large, placed as it is. Images with the same pixels are sent once and placed as often as needed.
//! Platform-neutral.
use crate::base::ansi;
use crate::base::color::Rgb;
use crate::base::geom::Rect;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;

/// WCAG relative luminance, 0 (black) to 1 (white): sRGB channels linearised, weighted 0.2126 / 0.7152 / 0.0722.
fn relative_luminance(c: Rgb) -> f64 {
    let lin = |v: u8| {
        let v = v as f64 / 255.0;
        if v <= 0.03928 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * lin(c.0) + 0.7152 * lin(c.1) + 0.0722 * lin(c.2)
}

/// Herdr's selection colour as an overlay: white at 28 % alpha over a dark background (relative luminance below
/// 0.5, herdr's rule), black over a light one, which gives the background mixed 28 % toward white or black, like herdr's own selection. Non-premultiplied RGBA.
pub fn selection_color(page_bg: Rgb) -> [u8; 4] {
    let v = if relative_luminance(page_bg) < 0.5 { 255 } else { 0 };
    [v, v, v, 71]
}

/// `[x, y, w, h]` rectangles in CSS px as device-pixel `Rect`s, at `scale` device px per CSS px (the device pixel
/// ratio times the page zoom).
pub fn rects_from_css(css: &[[f64; 4]], scale: f64) -> Vec<Rect> {
    css.iter().map(|r| Rect { x: r[0] * scale, y: r[1] * scale, w: r[2] * scale, h: r[3] * scale }).collect()
}

/// The pixel columns or rows of a span whose centres lie inside `from..from + len`, clamped to `0..limit`.
fn covered(from: f64, len: f64, limit: u32) -> Range<u32> {
    let lo = (from - 0.5).ceil().clamp(0.0, limit as f64) as u32;
    let hi = (from + len - 0.5).ceil().clamp(0.0, limit as f64) as u32;
    lo..hi.max(lo)
}

/// A rect's pixels in one document row: the columns and the pixel rows it colours.
struct Span {
    xs: Range<u32>,
    ys: Range<u32>,
}

/// The rects that colour a pixel of document row `row` (`width` x `cell_h` px).
fn spans(rects: &[Rect], row: u64, width: u32, cell_h: u32) -> Vec<Span> {
    let top = (row * cell_h as u64) as f64;
    rects
        .iter()
        .map(|r| Span { xs: covered(r.x, r.w, width), ys: covered(r.y - top, r.h, cell_h) })
        .filter(|s| !s.xs.is_empty() && !s.ys.is_empty())
        .collect()
}

/// The pixel rows (a flag each) coloured in pixel column `x`: the union of the rects that cover it.
fn column_at(spans: &[Span], x: u32, cell_h: u32) -> Vec<bool> {
    let mut rows = vec![false; cell_h as usize];
    for s in spans.iter().filter(|s| s.xs.contains(&x)) {
        for y in s.ys.clone() {
            rows[y as usize] = true;
        }
    }
    rows
}

/// One image of a row of the selection, placed over `cells` cells from cell `col`: `w` x `cell_h` px of RGBA. A
/// column run has `w` 1 (stretched over its cells), a cell image one cell's width, and one cell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub col: u32,
    pub cells: u32,
    pub w: u32,
    pub px: Vec<u8>,
}

/// Document row `row` of the selection `rects` as runs of whole cells (`width` px wide, cells `cell_w` x `cell_h`), left
/// to right: `color` where a pixel's centre lies inside a rect, transparent elsewhere (set, not blended, so
/// overlapping rects never darken). No run for a cell no rect colours; none at all for an empty row.
pub fn runs(rects: &[Rect], row: u64, width: u32, cell_w: u32, cell_h: u32, color: [u8; 4]) -> Vec<Run> {
    let spans = spans(rects, row, width, cell_h);
    let mut out: Vec<Run> = Vec::new();
    if spans.is_empty() || cell_w == 0 {
        return out;
    }
    for col in 0..width.div_ceil(cell_w) {
        let (x0, x1) = (col * cell_w, ((col + 1) * cell_w).min(width));
        // the coverage changes inside the cell when, between two of its pixel columns, the pixel rows coloured differ
        // (a rect that starts where another ends changes nothing)
        let edge = spans
            .iter()
            .flat_map(|s| [s.xs.start, s.xs.end])
            .any(|b| x0 < b && b < x1 && column_at(&spans, b - 1, cell_h) != column_at(&spans, b, cell_h));
        if edge {
            let mut px = vec![0u8; (x1 - x0) as usize * cell_h as usize * 4];
            for s in &spans {
                for y in s.ys.clone() {
                    for x in s.xs.start.max(x0)..s.xs.end.min(x1) {
                        let i = (y as usize * (x1 - x0) as usize + (x - x0) as usize) * 4;
                        px[i..i + 4].copy_from_slice(&color);
                    }
                }
            }
            out.push(Run { col, cells: 1, w: x1 - x0, px });
            continue;
        }
        // the same in every column of the cell: the pixel rows of the rects that cover it
        let rows = column_at(&spans, x0, cell_h);
        if !rows.contains(&true) {
            continue;
        }
        let column: Vec<u8> = rows.iter().flat_map(|on| if *on { color } else { [0; 4] }).collect();
        match out.last_mut() {
            Some(last) if last.w == 1 && last.col + last.cells == col && last.px == column => last.cells += 1,
            _ => out.push(Run { col, cells: 1, w: 1, px: column }),
        }
    }
    out
}

/// The bytes of the distinct images `rects` give on `view`'s rows: what the terminal will hold for the selection.
pub fn image_bytes(rects: &[Rect], view: StripView) -> usize {
    let mut seen: HashSet<(u32, Vec<u8>)> = HashSet::new();
    for row in view.top..view.top + view.rows as u64 {
        for run in runs(rects, row, view.width, view.cell_w, view.cell_h, [0, 0, 0, 1]) {
            seen.insert((run.w, run.px));
        }
    }
    seen.iter().map(|(_, px)| px.len()).sum()
}

/// What the runs show: the document rows `top..top + rows`, from terminal row `first_screen_row`, over a pane
/// `width` px wide of cells `cell_w` x `cell_h` px.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StripView {
    pub top: u64,
    pub rows: u32,
    pub first_screen_row: u16,
    pub width: u32,
    pub cell_w: u32,
    pub cell_h: u32,
}

/// An image the terminal holds, by its pixels: the geometry it was made for is in them (its width and height).
#[derive(Clone, PartialEq, Eq, Hash)]
struct Key {
    w: u32,
    px: Vec<u8>,
}

struct Image {
    id: u32,
    bytes: usize,
    /// The placement ids (`p=`) in use.
    placements: BTreeSet<u32>,
}

/// A run placed: its image, its placement id and its width in cells.
struct Held {
    key: Key,
    p: u32,
    cells: u32,
}

/// The images the terminal holds for the selection, and where each is placed (per document row and column).
#[derive(Default)]
pub struct Strips {
    images: HashMap<Key, Image>,
    held: BTreeMap<(u64, u32), Held>,
    ids: BTreeSet<u32>,
}

impl Strips {
    /// The Kitty commands that make the terminal show the selection `rects` on `view`: placements no longer wanted
    /// are removed and images nothing places any more are freed; images not held are transmitted (once, however
    /// often they are placed); and every run is placed (moving it if the view scrolled).
    pub fn update(&mut self, rects: &[Rect], view: StripView, color: [u8; 4]) -> String {
        let mut wanted: BTreeMap<(u64, u32), (u32, Key)> = BTreeMap::new();
        for row in view.top..view.top + view.rows as u64 {
            for run in runs(rects, row, view.width, view.cell_w, view.cell_h, color) {
                wanted.insert((row, run.col), (run.cells, Key { w: run.w, px: run.px }));
            }
        }
        let mut out = String::new();
        // removals first: an image's id is free again for a new one in this update
        let stale: Vec<(u64, u32)> = self
            .held
            .iter()
            .filter(|(at, h)| wanted.get(at).is_none_or(|(cells, key)| *cells != h.cells || *key != h.key))
            .map(|(at, _)| *at)
            .collect();
        for at in stale {
            let held = self.held.remove(&at).expect("a held run");
            let image = self.images.get_mut(&held.key).expect("its image");
            image.placements.remove(&held.p);
            if image.placements.is_empty() {
                out.push_str(&ansi::delete_image(image.id));
                self.ids.remove(&image.id);
                self.images.remove(&held.key);
            } else {
                out.push_str(&ansi::delete_placement(image.id, held.p));
            }
        }
        for (at, (cells, key)) in &wanted {
            if self.held.contains_key(at) {
                continue;
            }
            if !self.images.contains_key(key) {
                // the lowest id not in use, below every tile id
                let id = (1..1 << 15).find(|id| !self.ids.contains(id)).unwrap_or(1);
                self.ids.insert(id);
                out.push_str(&ansi::transmit_direct(id, key.w, view.cell_h, &key.px));
                let bytes = key.px.len();
                self.images.insert(key.clone(), Image { id, bytes, placements: BTreeSet::new() });
            }
            let image = self.images.get_mut(key).expect("its image");
            let p = (1..).find(|p| !image.placements.contains(p)).unwrap_or(1);
            image.placements.insert(p);
            self.held.insert(*at, Held { key: key.clone(), p, cells: *cells });
        }
        for ((row, col), held) in &self.held {
            let screen = view.first_screen_row as u64 + (row - view.top);
            out.push_str(&ansi::place_cells(self.images[&held.key].id, held.p, screen as u16, *col, held.cells, 1));
        }
        out
    }

    /// The bytes of the distinct images the terminal holds for the selection.
    pub fn bytes(&self) -> usize {
        self.images.values().map(|i| i.bytes).sum()
    }

    /// Forget what was sent, after the terminal lost its images (a cleared screen, `delete_all`).
    pub fn forget(&mut self) {
        *self = Strips::default();
    }
}
