//! The viewer's geometry. The document is measured in terminal rows (device pixels / cell height) and captured in
//! tiles of whole rows, each image at most `TILE_BUDGET` bytes of RGB and small enough for the terminal's budget
//! (`raster`). The screen is one placement per visible tile,
//! with a source rect inside that tile: a rect past an image's end would stretch the picture. Whole rows everywhere
//! mean placements need no pixel offsets. Also the `Viewport`'s conversions, the points behind terminal cells and
//! pixels, and the snapshot band: the view's scroll slack and the part of the view a capture or a screenshot takes
//! (`slack`, `Band`, `band`, `image_rows`).

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Geometry {
    pub cols: u16,
    /// All rows of the pane, the top bar included.
    pub rows: u16,
    pub cell_w: u32,
    pub cell_h: u32,
}

/// Above about 12 MiB per image herdr gets much slower (spike: 91 ms at 12 MB, 318 ms at 21.5 MB; 67 MB refused).
pub const TILE_BUDGET: usize = 12 * 1024 * 1024;

/// The bytes of images peek keeps in the terminal at once. Herdr's pane holds 64 MiB of Kitty images (0.9.0 to 0.9.5)
/// and, to take a new one, frees old ones without a word: the unplaced ones first, then placed ones, the oldest first. A
/// tile placed after that shows nothing (Ghostty 1.4.0 holds 320 MB per screen).
pub const TERMINAL_BUDGET: usize = 64 * 1024 * 1024;

/// Tiles held beyond the ones the view spans, room for the prefetch.
pub const SPARE_TILES: u64 = 2;

/// The bytes the tile size leaves room for the selection's images (`overlay`): a selection is a few small images, at
/// most hundreds of KB. A larger one takes more, which the tiles give up (`Tiles::capacity`); what the terminal frees
/// meanwhile the retake of a lost tile covers.
pub const STRIP_RESERVE_BYTES: usize = 1024 * 1024;

/// A tile row's bytes: the pane's width, a cell tall, RGB, 3 a pixel (tiles are opaque).
fn tile_row_bytes(g: &Geometry) -> usize {
    (g.cols as usize * g.cell_w as usize * 3).max(1) * (g.cell_h as usize).max(1)
}

/// Whole cell rows per tile within `budget` bytes of RGB, at least 1.
pub fn tile_rows(g: &Geometry, budget: usize) -> u32 {
    ((budget / tile_row_bytes(g)) as u32).max(1)
}

/// Tile rows below which a raster is not worth keeping: with fewer, a jump would take a capture a few rows tall each.
pub const MIN_TILE_ROWS: u32 = 4;

/// The pixels a page's picture has in the terminal, beside the layout (which stays at the pane's own cell size): `row_px`
/// a cell row (the cell's height, or lower), the picture `width_px` wide, `tile_rows` cell rows to a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Raster {
    pub row_px: u32,
    pub width_px: u32,
    pub tile_rows: u32,
}

/// The largest tile height, in cell rows, at which tiles `width_px` wide and `row_px` a row fit `budget` bytes: at most
/// `TILE_BUDGET`, and few enough that the tiles a view of the pane `g` can span (`ceil(view rows / tile rows) + 1`),
/// `SPARE_TILES` more and `STRIP_RESERVE_BYTES` for the selection's images fit. Tiles count 3 bytes a pixel. `None`
/// when no height of `at_least` rows or more does.
fn largest_fit(g: &Geometry, width_px: u32, row_px: u32, budget: usize, at_least: u32) -> Option<u32> {
    let view = (g.rows as u64).saturating_sub(1).max(1);
    let tile_row = (width_px as usize * 3).max(1) * (row_px as usize).max(1);
    let room = (budget.saturating_sub(STRIP_RESERVE_BYTES) / tile_row) as u64;
    let mut t = ((TILE_BUDGET / tile_row) as u64).max(1);
    while t >= at_least as u64 {
        if (view.div_ceil(t) + 1 + SPARE_TILES) * t <= room {
            return Some(t as u32);
        }
        t -= 1;
    }
    None
}

/// The tile rows at the pane's own density in `budget` bytes (`largest_fit`). At least 1.
pub fn fit_tile_rows(g: &Geometry, budget: usize) -> u32 {
    largest_fit(g, g.cols as u32 * g.cell_w, g.cell_h, budget, 1).unwrap_or(1)
}

/// The raster of a pane in `budget` bytes of the terminal's image memory. Native (`row_px` the cell's height) when some
/// tile height of `MIN_TILE_ROWS` rows or more fits; else the largest whole number of pixels a row at which one does,
/// but not below a quarter of the cell's height (a pane so large that even that does not fit keeps the quarter, and
/// the retake of a lost tile covers the rest). The width follows the row height, rounded; the tiles are the largest
/// that fit at that raster.
pub fn raster(g: &Geometry, budget: usize) -> Raster {
    let (native, cell_h) = (g.cols as u32 * g.cell_w, g.cell_h.max(1));
    let width = |row_px: u32| (native as f64 * row_px as f64 / cell_h as f64).round() as u32;
    let floor = cell_h.div_ceil(4);
    for row_px in (floor..=cell_h).rev() {
        let width_px = if row_px == cell_h { native } else { width(row_px) };
        if let Some(tile_rows) = largest_fit(g, width_px, row_px, budget, MIN_TILE_ROWS) {
            return Raster { row_px, width_px, tile_rows };
        }
    }
    let width_px = width(floor);
    Raster { row_px: floor, width_px, tile_rows: largest_fit(g, width_px, floor, budget, 1).unwrap_or(1) }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Placement {
    pub image: u32,
    /// First row of the tile shown, and how many rows; `src_row + rows` never exceeds the tile's rows.
    pub src_row: u32,
    pub rows: u32,
    /// 1-based terminal row where the placement starts.
    pub row: u16,
}

/// Placements that show `view_rows` rows of the document from `view_top_row`, starting at terminal row
/// `first_screen_row`: `(tile index, placement)` per visible tile, top to bottom.
pub fn layout(view_top_row: u64, view_rows: u32, tile_rows: u32, first_screen_row: u16, generation: u32) -> Vec<(u64, Placement)> {
    let tile_rows = tile_rows.max(1) as u64;
    let mut out = Vec::new();
    let (mut doc_row, mut screen_row, end) = (view_top_row, first_screen_row as u64, view_top_row + view_rows as u64);
    while doc_row < end {
        let tile = doc_row / tile_rows;
        let src_row = doc_row % tile_rows;
        let rows = (tile_rows - src_row).min(end - doc_row);
        out.push((tile, Placement { image: image_id(generation, tile), src_row: src_row as u32, rows: rows as u32, row: screen_row as u16 }));
        doc_row += rows;
        screen_row += rows;
    }
    out
}

/// Image id for a tile of one document layout (`generation`), so a new layout never shows an old image. Never 0.
pub fn image_id(generation: u32, tile: u64) -> u32 {
    (((generation % 65_535) + 1) << 15) | (tile % 32_768) as u32
}

/// A terminal cell's height over its font size, about (Ghostty at `font-size = 14`: 18 px on a 1x screen, 37 px on a
/// 2x one, measured 2026-11-28; the screens' scales are a factor of 2 apart or more, so a crude ratio chooses).
pub const CELL_H_PER_FONT: f64 = 1.3;

/// How near a measured ratio is to a screen's scale to be taken for it.
pub const SNAP: f64 = 0.04;

/// What chooses the starting `dpr`: the connected screens' scales and the terminal's font size in points.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Density {
    /// The distinct backing scales of the connected screens.
    pub scales: Vec<f64>,
    /// The terminal's font size (`font-size` of `ghostty +show-config`), once read.
    pub font_pt: Option<f64>,
    /// The font size is still being read: nothing is anchored yet.
    pub font_pending: bool,
    /// The font size assumed when the terminal tells none (`SystemValues::default_font_pt`).
    pub default_font_pt: Option<f64>,
}

impl Density {
    /// The screen scale for which cells `cell_h` px tall are closest, in ratio, to the font's expected height in
    /// points: the terminal's font size, else the assumed one (`default_font_pt`). `None` with neither, or fewer than
    /// two distinct scales (nothing to choose: today's rule).
    pub fn scale_for(&self, cell_h: u32) -> Option<f64> {
        let font = self.font_pt.filter(|f| *f > 0.0).or(self.default_font_pt).filter(|f| *f > 0.0)?;
        let mut scales = self.scales.clone();
        scales.sort_by(f64::total_cmp);
        scales.dedup();
        if scales.len() < 2 || cell_h == 0 {
            return None;
        }
        let want = font * CELL_H_PER_FONT;
        let off = |s: &f64| (cell_h as f64 / s / want).ln().abs();
        scales.into_iter().min_by(|a, b| off(a).total_cmp(&off(b)))
    }

    /// `ratio`, or the screen scale within `SNAP` of it.
    pub fn snap(&self, ratio: f64) -> f64 {
        self.scales.iter().copied().find(|s| (ratio / s - 1.0).abs() <= SNAP).unwrap_or(ratio)
    }
}

/// What a page's picture on the pane is measured by: the pane (`g`), device px per point (`dpr`), the page zoom in
/// percent, the document's height in CSS px (`doc_h`), and the document row at the view's top (`view_top`). Every
/// conversion between terminal rows, device px and CSS px goes through it.
///
/// Rows from CSS px come in two rules: "bring into view" takes the row a point lies in (`row_at`: the load's top
/// hint, a find match, an anchor), "restore a position" the nearest row start (`row_nearest`: after a resize or a
/// zoom).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Viewport {
    pub g: Geometry,
    pub dpr: f64,
    pub zoom: u32,
    pub doc_h: f64,
    pub view_top: u64,
    /// The cell height in points, from the first measurement with a real pixel size (`follow_cells`).
    pub cell_h_pt: Option<f64>,
    /// The bytes of images the terminal keeps for the pane (`TERMINAL_BUDGET`, or the override the viewer started with):
    /// what the raster is fitted to.
    pub budget: usize,
}

impl Viewport {
    /// Device px per CSS px of the page: the device pixel ratio times the page zoom (at zoom Z % one CSS px is Z / 100
    /// view points, while `scrollTo`, `scrollY`, `scrollHeight` and client rects stay in CSS px).
    pub fn css_scale(&self) -> f64 {
        self.dpr * self.zoom as f64 / 100.0
    }

    /// The document's height in rows, a partial last row counted.
    pub fn doc_rows(&self) -> u64 {
        (self.doc_h * self.css_scale() / self.g.cell_h as f64).ceil() as u64
    }

    /// The rows a draw may show: the document's, but at least the first tile's, which is captured whole, the page's
    /// background below its end, so a page shorter than the pane still fills it. Scrolling stops at `doc_rows`.
    pub fn drawn_rows(&self) -> u64 {
        self.doc_rows().max(self.tile_rows() as u64)
    }

    /// The raster the pane's picture has in the terminal (`raster`). The layout does not follow it: rows, the web view's
    /// frame, hit tests, the selection and its strips stay at the pane's own cell size.
    pub fn raster(&self) -> Raster {
        raster(&self.g, self.budget)
    }

    /// Cell rows per tile (`raster`).
    pub fn tile_rows(&self) -> u32 {
        self.raster().tile_rows
    }

    /// A tile's bytes of RGB in the terminal, at the raster.
    pub fn tile_bytes(&self) -> usize {
        let r = self.raster();
        r.width_px as usize * r.tile_rows as usize * r.row_px as usize * 3
    }

    /// The web view's width in points: the pane's width in device px over the device pixel ratio, whole.
    pub fn css_w(&self) -> f64 {
        (self.g.cols as f64 * self.g.cell_w as f64 / self.dpr).floor()
    }

    /// The page's own width at its zoom (`window.innerWidth` once a frame or zoom change has taken effect): the view's
    /// width divided by the zoom.
    pub fn inner_width(&self) -> f64 {
        (self.css_w() * 100.0 / self.zoom as f64).round()
    }

    /// The pane's own width in device px (not the raster's).
    pub fn width_px(&self) -> u32 {
        self.g.cols as u32 * self.g.cell_w
    }

    /// `rows` terminal rows in CSS px.
    pub fn rows_to_css(&self, rows: u64) -> f64 {
        rows as f64 * self.g.cell_h as f64 / self.css_scale()
    }

    /// The top of tile `tile` in CSS px.
    pub fn tile_top_css(&self, tile: u64) -> f64 {
        self.rows_to_css(tile * self.tile_rows() as u64)
    }

    /// The row a point at `y_css` lies in ("bring into view").
    pub fn row_at(&self, y_css: f64) -> u64 {
        (y_css * self.css_scale() / self.g.cell_h as f64) as u64
    }

    /// The row start nearest to `y_css` ("restore a position").
    pub fn row_nearest(&self, y_css: f64) -> u64 {
        (y_css * self.css_scale() / self.g.cell_h as f64).round() as u64
    }

    /// The last view top: the document's last row on the last of `scroll_rows` rows, or 0 for a short document.
    pub fn max_top(&self, scroll_rows: u32) -> u64 {
        self.doc_rows().saturating_sub(scroll_rows as u64)
    }

    /// A page's font size in CSS px, about as tall as the terminal's text (a cell is about 1.35 times the font size),
    /// within 10..=28.
    pub fn font_px(&self) -> f32 {
        (self.g.cell_h as f64 / self.dpr / 1.35).clamp(10.0, 28.0) as f32
    }

    /// Follow the pane's cell size in pixels, which changes when the window moves to a monitor with another scale or
    /// the terminal's font size changes. With a real pixel size (`pixels_known`), the first measurement anchors the
    /// cell height in points (`cell_h_pt`, at the `dpr` the viewer started with); a later one with another cell height
    /// sets `dpr` to `cell_h / cell_h_pt`, the same ratio as the cells', so the page's font size and row height stay as
    /// they were (its CSS width too while the cells keep their proportions) and repeated moves do not drift. A
    /// measurement without a real pixel size (the 8 x 18 px fallback) changes nothing. The old and new `dpr` when it
    /// changed. It leaves `g` to the caller.
    pub fn follow_cells(&mut self, g: Geometry, pixels_known: bool) -> Option<(f64, f64)> {
        self.follow_cells_in(g, pixels_known, &Density::default())
    }

    /// `follow_cells` knowing the screens' scales and the terminal's font size (`Density`). The first measurement
    /// with a real pixel size chooses `dpr` among the screens' scales by the cell height against the font size, not
    /// by the starting `dpr`, which is the scale of whichever window was in front when peek started; that is the
    /// first change returned. It waits while the font size is still being read. A later measurement's ratio snaps to a
    /// screen's scale within `SNAP`, so cells of 8 x 18 px after 17 x 37 px give 1.0 and not 0.973.
    pub fn follow_cells_in(&mut self, g: Geometry, pixels_known: bool, d: &Density) -> Option<(f64, f64)> {
        if pixels_known && self.cell_h_pt.is_none() {
            if d.font_pending {
                return None;
            }
            let old = self.dpr;
            self.dpr = d.scale_for(g.cell_h).unwrap_or(old);
            self.cell_h_pt = Some(g.cell_h as f64 / self.dpr);
            return (self.dpr != old).then_some((old, self.dpr));
        }
        let dpr = self.dpr_for_in(g, pixels_known, d)?;
        let old = std::mem::replace(&mut self.dpr, dpr);
        Some((old, dpr))
    }

    /// The `dpr` that cells `g` give when it differs from the current one (`follow_cells`), once anchored.
    pub fn dpr_for(&self, g: Geometry, pixels_known: bool) -> Option<f64> {
        self.dpr_for_in(g, pixels_known, &Density::default())
    }

    /// `dpr_for` with the screens' scales (`follow_cells_in`).
    pub fn dpr_for_in(&self, g: Geometry, pixels_known: bool, d: &Density) -> Option<f64> {
        let dpr = d.snap(g.cell_h as f64 / self.cell_h_pt?);
        (pixels_known && dpr != self.dpr).then_some(dpr)
    }

    /// The web view's frame in points: as wide as the pane, a tile tall (the renderer adds the `slack`).
    pub fn frame_pt(&self) -> (f64, f64) {
        (self.css_w(), self.tile_rows() as f64 * self.g.cell_h as f64 / self.dpr)
    }
}

/// Points the view is taller than a tile at a page zoom other than 100 %. WebKit stops a scroll at whole CSS px and
/// whole points, short of a fractional position (up to `pageZoom + 1` points short, measured at 100, 110 and 150 %),
/// and a tile's top in CSS px is fractional at most zooms: the slack keeps the rest of the tile in view, so a capture
/// is never cut short in the middle of the document.
pub const SCROLL_SLACK_PT: f64 = 4.0;

/// The slack at page zoom `zoom` (1.0 is 100 %): none at 100 %, which stays as it was (a tile's top is fractional there
/// only when a tile is an odd number of device px tall).
pub fn slack(zoom: f64) -> f64 {
    if zoom == 1.0 { 0.0 } else { SCROLL_SLACK_PT }
}

/// The part of the view a snapshot takes, in view points from its top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Band {
    pub offset_pt: f64,
    pub height_pt: f64,
}

/// The band to snapshot once the view was asked to scroll to `top_css` and stopped at `scroll_y` (both CSS px): the
/// scroll stops short of a fractional position, and near the document's end short of the end, so the band starts
/// below the offset. One CSS px is `zoom` points; the view is `frame_h_pt` points tall (a tile and the slack). The
/// band is a tile tall (`want_h_pt` `None`: the slack left out) or `want_h_pt` (a screenshot's height in points),
/// either cut short where the view ends.
pub fn band(top_css: f64, scroll_y: f64, zoom: f64, frame_h_pt: f64, want_h_pt: Option<f64>) -> Band {
    let offset_pt = ((top_css - scroll_y) * zoom).clamp(0.0, frame_h_pt);
    let want = want_h_pt.unwrap_or(frame_h_pt - slack(zoom));
    Band { offset_pt, height_pt: want.min(frame_h_pt - offset_pt) }
}

/// The rows of a tile image `h_px` tall that a band fills, the tile being `tile_h_pt` points: the rest is page
/// background (the document has ended).
pub fn image_rows(band: &Band, tile_h_pt: f64, h_px: u32) -> usize {
    ((band.height_pt / tile_h_pt) * h_px as f64).round() as usize
}

/// A rectangle in device pixels, `y` from the document's top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// The pixel (from the pane's top left) at the centre of the 1-based cell `(col, row)` of `cell_w` x `cell_h` px: the
/// pointer a cell report stands for, as herdr 0.9.4 and later turn a cell into pixels (`cell_center_px`).
pub fn cell_center(col: u32, row: u32, cell_w: u32, cell_h: u32) -> (u32, u32) {
    // saturating: the numbers come from the terminal
    let centre = |n: u32, size: u32| n.saturating_sub(1).saturating_mul(size).saturating_add(size / 2);
    (centre(col, cell_w), centre(row, cell_h))
}

/// The page point (CSS pixels, from the page view's top left) under the terminal pixel `(x_px, y_px)`. The view
/// starts at 1-based terminal row `first_row`, is `view_rows` rows of `cell_h` pixels tall and is drawn at `scale`
/// device pixels per CSS pixel (the device pixel ratio times the page zoom). A point above or below the view lands
/// on its first or last pixel row.
pub fn page_point(x_px: u32, y_px: u32, cell_h: u32, first_row: u16, view_rows: u32, scale: f64) -> (f64, f64) {
    let top = (first_row as u32).saturating_sub(1) * cell_h;
    let y_in_view = y_px.saturating_sub(top).min((view_rows * cell_h).saturating_sub(1));
    (x_px as f64 / scale, y_in_view as f64 / scale)
}

/// A window's bounds `[x, y, w, h]` from Quartz's coordinates (y down from the primary screen's top, as
/// `CGWindowListCopyWindowInfo` gives them) to Cocoa's (y up from the primary screen's bottom, as `NSScreen` frames
/// are), given the primary screen's height.
pub fn quartz_to_cocoa(bounds: [f64; 4], primary_h: f64) -> [f64; 4] {
    let [x, y, w, h] = bounds;
    [x, primary_h - y - h, w, h]
}

/// The scale of the screen that holds `rect`'s centre, among `screens` (each its frame and its scale, all in Cocoa's
/// coordinates); none when no screen does.
pub fn scale_at(rect: [f64; 4], screens: &[([f64; 4], f64)]) -> Option<f64> {
    let (x, y) = (rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0);
    let holds = |f: &[f64; 4]| x >= f[0] && x < f[0] + f[2] && y >= f[1] && y < f[1] + f[3];
    screens.iter().find(|(frame, _)| holds(frame)).map(|&(_, scale)| scale)
}
