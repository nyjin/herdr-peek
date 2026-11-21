//! The viewer's geometry. The document is measured in terminal rows (device pixels / cell height) and captured in
//! tiles of whole rows, each image at most `TILE_BUDGET` bytes of RGBA. The screen is one placement per visible tile,
//! with a source rect inside that tile: a rect past an image's end would stretch the picture. Whole rows everywhere
//! mean placements need no pixel offsets. Also the points behind terminal cells and pixels.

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

/// Whole cell rows per tile within `budget` bytes of RGBA, at least 1.
pub fn tile_rows(g: &Geometry, budget: usize) -> u32 {
    let row_bytes = (g.cols as usize * g.cell_w as usize * 4).max(1) * (g.cell_h as usize).max(1);
    ((budget / row_bytes) as u32).max(1)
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
