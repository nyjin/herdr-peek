//! Tile and placement arithmetic, and the points behind terminal cells and pixels.
use peek::base::geom::*;

const RETINA: Geometry = Geometry { cols: 176, rows: 51, cell_w: 17, cell_h: 37 };

#[test]
fn tile_rows_from_budget() {
    // 12 MiB / (176 cells * 17 px * 3 bytes of RGB) / 37 px per row
    assert_eq!(tile_rows(&RETINA, TILE_BUDGET), (TILE_BUDGET / (176 * 17 * 3) / 37) as u32);
    assert_eq!(tile_rows(&RETINA, TILE_BUDGET), 37);
}

#[test]
fn fit_tile_rows_counts_tiles_in_rgb_and_leaves_the_strip_reserve() {
    // The room is TERMINAL_BUDGET less STRIP_RESERVE_BYTES (1 MiB), over a tile row's RGB bytes; the tiles a view
    // spans (ceil(70 / t) + 1) and SPARE_TILES more, t rows each, must fit it.
    // 301 x 71 cells of 16 x 36 px: the 2x built-in screen. A tile row is 4816 x 36 x 3 = 520,128 B; the room is
    // (67,108,864 - 1,048,576) / 520,128 = 127 rows. 18 rows a tile: (4 + 3) x 18 = 126 fit, 19 would take 133.
    let at2x = Geometry { cols: 301, rows: 71, cell_w: 16, cell_h: 36 };
    assert_eq!(fit_tile_rows(&at2x, TERMINAL_BUDGET), 18);
    // the same cells at 1x (8 x 18 px): the 12 MiB cap binds, 12 MiB / (2408 x 18 x 3) = 96 rows, and
    // (ceil(70 / 96) + 3) x 96 = 384 rows fit the 508 the room holds
    let at1x = Geometry { cols: 301, rows: 71, cell_w: 8, cell_h: 18 };
    assert_eq!(fit_tile_rows(&at1x, TERMINAL_BUDGET), 96);
    // 150 x 71 cells of 16 x 36 px: a tile row is 2400 x 36 x 3 = 259,200 B, so the room is
    // (67,108,864 - 1,048,576) / 259,200 = 254 rows. The 12 MiB cap gives 48 rows, and
    // (ceil(70 / 48) + 3) x 48 = 240 fit the 254
    let narrow = Geometry { cols: 150, rows: 71, cell_w: 16, cell_h: 36 };
    assert_eq!(fit_tile_rows(&narrow, TERMINAL_BUDGET), 48);
}

#[test]
fn the_raster_is_native_where_the_view_fits_and_lower_where_it_does_not() {
    // 301 x 71 cells of 16 x 36 px in 64 MiB: native, 18-row tiles (`fit_tile_rows`)
    let at2x = Geometry { cols: 301, rows: 71, cell_w: 16, cell_h: 36 };
    assert_eq!(raster(&at2x, TERMINAL_BUDGET), Raster { row_px: 36, width_px: 4816, tile_rows: 18 });
    // 376 x 94 cells (a 6K screen at 2x, full screen), 1 MiB reserved for the selection. At 34 px a row the raster is
    // 5682 px wide (6016 x 34 / 36 = 5681.8), a tile row 5682 x 34 x 3 = 579,564 B, and the room
    // (67,108,864 - 1,048,576) / 579,564 = 113 rows: 5-row tiles, (ceil(93 / 5) + 3) x 5 = 110 fit, 6 rows would take
    // 114. At 35 px the room is 107 rows and no tile of 4 rows or more fits: (24 + 3) x 4 = 108.
    let big = Geometry { cols: 376, rows: 94, cell_w: 16, cell_h: 36 };
    assert_eq!(raster(&big, TERMINAL_BUDGET), Raster { row_px: 34, width_px: 5682, tile_rows: 5 });
    // a pane so large that not even a quarter fits keeps the quarter (36 / 4 = 9 px a row)
    let huge = Geometry { cols: 2000, rows: 600, cell_w: 16, cell_h: 36 };
    assert_eq!(raster(&huge, TERMINAL_BUDGET).row_px, 9);
}

#[test]
fn the_raster_is_the_largest_that_fits() {
    let g = Geometry { cols: 301, rows: 71, cell_w: 16, cell_h: 36 };
    let budget = 24 * 1024 * 1024;
    let r = raster(&g, budget);
    assert!(r.row_px < 36, "{r:?}");
    // the tiles a view spans, `SPARE_TILES` more and the strip reserve fit the budget
    let strips = STRIP_RESERVE_BYTES;
    let fits = |r: &Raster| {
        let spans = 70u64.div_ceil(r.tile_rows as u64) + 1 + SPARE_TILES;
        let tile = r.tile_rows as usize * r.width_px as usize * r.row_px as usize * 3;
        tile <= TILE_BUDGET && spans as usize * tile + strips <= budget
    };
    assert!(r.tile_rows >= MIN_TILE_ROWS && fits(&r), "{r:?}");
    assert_eq!(r.width_px, (4816.0 * r.row_px as f64 / 36.0).round() as u32);
    // one more pixel a row would leave no tile of `MIN_TILE_ROWS` rows or more that fits
    let width = (4816.0 * (r.row_px + 1) as f64 / 36.0).round() as u32;
    let more = |t: u32| Raster { row_px: r.row_px + 1, width_px: width, tile_rows: t };
    assert!((MIN_TILE_ROWS..=70).all(|t| !fits(&more(t))), "{r:?}");
}

#[test]
fn tile_rows_at_least_one() {
    let wide = Geometry { cols: 2000, rows: 5, cell_w: 40, cell_h: 90 };
    assert_eq!(tile_rows(&wide, TILE_BUDGET), 1);
    let tiny = Geometry { cols: 1, rows: 1, cell_w: 1, cell_h: 1 };
    assert!(tile_rows(&tiny, 0) >= 1);
}

#[test]
fn layout_single_tile() {
    let l = layout(3, 10, 28, 2, 1);
    assert_eq!(l.len(), 1);
    let (tile, p) = l[0];
    assert_eq!(tile, 0);
    assert_eq!((p.src_row, p.rows, p.row), (3, 10, 2));
    assert_eq!(p.image, image_id(1, 0));
}

#[test]
fn layout_spans_two_tiles() {
    // view rows 20..50 with 28-row tiles: rows 20..28 of tile 0, then 0..22 of tile 1
    let l = layout(20, 30, 28, 2, 1);
    assert_eq!(l.len(), 2);
    assert_eq!((l[0].0, l[0].1.src_row, l[0].1.rows, l[0].1.row), (0, 20, 8, 2));
    assert_eq!((l[1].0, l[1].1.src_row, l[1].1.rows, l[1].1.row), (1, 0, 22, 10));
}

#[test]
fn source_rect_never_past_tile_end() {
    for top in 0..200u64 {
        for (_, p) in layout(top, 49, 7, 2, 3) {
            assert!(p.src_row + p.rows <= 7, "top {top}: {p:?}");
        }
    }
}

#[test]
fn image_ids_change_with_generation() {
    assert_ne!(image_id(1, 0), image_id(2, 0));
    assert_ne!(image_id(1, 0), image_id(1, 1));
    assert_ne!(image_id(0, 0), 0); // Kitty image id 0 means "none"
}

#[test]
fn page_point_maps_like_a_click_and_clamps() {
    // pixel row 82 is terminal row 3, the page's second row
    assert_eq!(page_point(20, 2 * 36 + 10, 36, 2, 20, 2.0), (10.0, 23.0));
    // above the page (the bar row)
    assert_eq!(page_point(20, 5, 36, 2, 20, 2.0).1, 0.0);
    // below the last row
    assert_eq!(page_point(20, 40 * 36, 36, 2, 20, 2.0).1, (20.0 * 36.0 - 1.0) / 2.0);
}

#[test]
fn page_point_takes_the_page_zoom_in_its_scale() {
    // dpr 2 at page zoom 150 %: 3 device px per CSS px
    assert_eq!(page_point(30, 2 * 36 + 10, 36, 2, 20, 3.0), (10.0, 46.0 / 3.0));
}

#[test]
fn a_reported_cell_stands_for_the_pixel_at_its_centre() {
    // herdr 0.9.4's `cell_center_px` rule, up to integer rounding; a 194 x 69 pane of 8 x 18 px cells
    assert_eq!(cell_center(1, 1, 8, 18), (4, 9));
    assert_eq!(cell_center(194, 69, 8, 18), (1548, 1233));
    // a report never names column or row 0; if one did, it would stand for the first cell
    assert_eq!(cell_center(0, 0, 8, 18), (4, 9));
}

/// dpr 2, a pane of `cols` x 30 cells of 13 x `cell_h` px, at `zoom` %, a document `doc_h` CSS px tall.
fn viewport(cols: u16, cell_h: u32, zoom: u32, doc_h: f64) -> Viewport {
    Viewport { g: Geometry { cols, rows: 30, cell_w: 13, cell_h }, dpr: 2.0, zoom, doc_h, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET }
}

#[test]
fn viewport_conversions_at_100_and_150_percent() {
    let (at100, at150) = (viewport(77, 20, 100, 0.0), viewport(77, 20, 150, 0.0));
    assert_eq!((at100.css_scale(), at150.css_scale()), (2.0, 3.0));
    assert_eq!((at100.rows_to_css(3), at150.rows_to_css(3)), (30.0, 20.0));
    // "bring into view" takes the row the point is in, "restore" the nearest row start
    assert_eq!((at100.row_at(29.9), at100.row_nearest(29.9)), (2, 3));
    assert_eq!((at150.row_at(29.9), at150.row_nearest(29.9)), (4, 4));
    // tiles of whole rows: tile 2 starts 2 tiles of rows down
    let t = at150.tile_rows();
    assert_eq!(t, tile_rows(&at150.g, TILE_BUDGET));
    assert_eq!(at150.tile_top_css(2), (2 * t) as f64 * 20.0 / 3.0);
    // a 1001 px pane (77 cells of 13 px) is 500 CSS px wide at dpr 2; at 150 % the page is round(500 * 100 / 150)
    assert_eq!((at150.width_px(), at150.css_w()), (1001, 500.0));
    assert_eq!((at100.inner_width(), at150.inner_width()), (500.0, 333.0));
    // the web view: as wide as the pane and a tile tall, in points (the renderer adds its slack)
    assert_eq!(at150.frame_pt(), (500.0, t as f64 * 20.0 / 2.0));
    // text about as tall as the terminal's (a cell is about 1.35 times the font size), within 10..=28 px
    assert_eq!(viewport(77, 40, 100, 0.0).font_px(), (40.0 / 2.0 / 1.35) as f32);
    assert_eq!(at100.font_px(), 10.0);
}

#[test]
fn viewport_max_top_and_doc_rows() {
    // 1000 CSS px at 2 device px each are 100 rows of 20 px, 150 at 150 %; a partial last row counts
    assert_eq!(viewport(77, 20, 100, 1000.0).doc_rows(), 100);
    assert_eq!(viewport(77, 20, 150, 1000.0).doc_rows(), 150);
    assert_eq!(viewport(77, 20, 100, 1001.0).doc_rows(), 101);
    // the view stops where the document's last row reaches the last scroll row; a short document does not scroll
    assert_eq!(viewport(77, 20, 100, 1001.0).max_top(29), 72);
    assert_eq!(viewport(77, 20, 100, 100.0).max_top(29), 0);
}

#[test]
fn band_matches_the_capture_and_screenshot_arithmetic() {
    // the slack: none at 100 %, which stays as it was; 4 points at any other zoom
    assert_eq!(SCROLL_SLACK_PT, 4.0);
    assert_eq!((slack(1.0), slack(1.5), slack(0.9)), (0.0, 4.0, 4.0));
    // at 100 % the view is a tile tall: a scroll that reaches its point takes the whole tile from the top
    assert_eq!(band(1000.0, 1000.0, 1.0, 740.0, None), Band { offset_pt: 0.0, height_pt: 740.0 });
    // at 150 % the view is a tile and the slack tall (744 points); a scroll 2 CSS px short puts the band 3 points down,
    // still a whole tile
    assert_eq!(band(1000.0, 998.0, 1.5, 744.0, None), Band { offset_pt: 3.0, height_pt: 740.0 });
    // near the document's end the scroll stops far short: the band is what is shown below the offset
    assert_eq!(band(1000.0, 600.0, 1.5, 744.0, None), Band { offset_pt: 600.0, height_pt: 144.0 });
    // an offset past the view is held at its bottom: nothing left to take
    assert_eq!(band(1000.0, 0.0, 1.5, 744.0, None), Band { offset_pt: 744.0, height_pt: 0.0 });
    // the screenshot's height (`h_css` times the zoom) is clamped the same way
    assert_eq!(band(1000.0, 998.0, 1.5, 744.0, Some(500.0)), Band { offset_pt: 3.0, height_pt: 500.0 });
    assert_eq!(band(1000.0, 600.0, 1.5, 744.0, Some(500.0)), Band { offset_pt: 600.0, height_pt: 144.0 });
    // the image rows a band fills in a tile image of 1480 px: 144 of 740 points
    assert_eq!(image_rows(&band(1000.0, 600.0, 1.5, 744.0, None), 740.0, 1480), 288);
    assert_eq!(image_rows(&band(1000.0, 998.0, 1.5, 744.0, None), 740.0, 1480), 1480);
}

// The monitor's scale (the 2026-11-22 short design): `dpr` follows the pane's cell size in pixels, anchored to the
// cell height in points from the first measurement with a real pixel size.

/// A 120 x 40 pane of `cell_w` x `cell_h` px cells.
fn cells(cell_w: u32, cell_h: u32) -> Geometry {
    Geometry { cols: 120, rows: 40, cell_w, cell_h }
}

/// A viewport at `dpr` with `g`, no anchor yet.
fn at(g: Geometry, dpr: f64) -> Viewport {
    Viewport { g, dpr, zoom: 100, doc_h: 4000.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET }
}

/// `vp` takes `g` the way the core does: `dpr` follows first, then the geometry applies.
fn measure(vp: &mut Viewport, g: Geometry, pixels_known: bool) -> Option<(f64, f64)> {
    let changed = vp.follow_cells(g, pixels_known);
    vp.g = g;
    changed
}

#[test]
fn cells_doubled_doubles_dpr_and_keeps_css_width_and_font() {
    let mut vp = at(cells(9, 18), 1.0);
    assert_eq!(measure(&mut vp, cells(9, 18), true), None);
    let (css_w, font) = (vp.css_w(), vp.font_px());
    assert_eq!(measure(&mut vp, cells(18, 36), true), Some((1.0, 2.0)));
    assert_eq!(vp.dpr, 2.0);
    assert_eq!((vp.css_w(), vp.font_px()), (css_w, font));
}

#[test]
fn cells_halved_halves_dpr() {
    // from a 2x monitor to a 1x one: half the pixels per cell, half the dpr, the same page width and font
    let mut vp = at(cells(18, 36), 2.0);
    assert_eq!(measure(&mut vp, cells(18, 36), true), None);
    let (css_w, font) = (vp.css_w(), vp.font_px());
    assert_eq!(measure(&mut vp, cells(9, 18), true), Some((2.0, 1.0)));
    assert_eq!(vp.dpr, 1.0);
    assert_eq!((vp.css_w(), vp.font_px()), (css_w, font));
}

#[test]
fn unknown_pixels_never_change_dpr() {
    // the 8 x 18 px cells peek falls back to when the pane reports no pixels
    let mut vp = at(cells(17, 37), 2.0);
    measure(&mut vp, cells(17, 37), true);
    assert_eq!(measure(&mut vp, cells(8, 18), false), None);
    assert_eq!(vp.dpr, 2.0);
    // and the real size afterwards changes nothing either: it is the anchor's
    assert_eq!(measure(&mut vp, cells(17, 37), true), None);
    assert_eq!(vp.dpr, 2.0);
}

#[test]
fn anchor_comes_from_the_first_real_measurement() {
    // a start without pixels (the fallback) sets no anchor; the first real size does, at the system's dpr
    let mut vp = at(cells(8, 18), 2.0);
    assert_eq!(measure(&mut vp, cells(8, 18), false), None);
    assert_eq!(vp.cell_h_pt, None);
    assert_eq!(measure(&mut vp, cells(17, 37), true), None);
    assert_eq!((vp.cell_h_pt, vp.dpr), (Some(18.5), 2.0));
    assert_eq!(measure(&mut vp, cells(34, 74), true), Some((2.0, 4.0)));
    assert_eq!(vp.cell_h_pt, Some(18.5));
}

#[test]
fn repeated_moves_do_not_drift() {
    let mut vp = at(cells(9, 18), 1.0);
    measure(&mut vp, cells(9, 18), true);
    for _ in 0..5 {
        measure(&mut vp, cells(18, 36), true);
        measure(&mut vp, cells(9, 18), true);
    }
    assert_eq!(measure(&mut vp, cells(18, 36), true), Some((1.0, 2.0)));
    assert_eq!(vp.dpr, 2.0);
}

// The starting scale (the Task 14 follow-up): the screen showing the terminal's window, found from the window's
// bounds in Quartz coordinates and the screens' frames in Cocoa's. The screens are the ones seen on the user's Mac: a
// 1x external monitor as the primary screen and the built-in 2x screen to its right.
const SCREENS: [([f64; 4], f64); 2] = [([0.0, 0.0, 2560.0, 1440.0], 1.0), ([2560.0, 249.0, 1728.0, 1117.0], 2.0)];

#[test]
fn quartz_bounds_flip_on_the_primary_screen_height() {
    // Quartz measures y down from the primary screen's top, Cocoa up from its bottom
    assert_eq!(quartz_to_cocoa([100.0, 50.0, 800.0, 600.0], 1440.0), [100.0, 790.0, 800.0, 600.0]);
    assert_eq!(quartz_to_cocoa([2700.0, 340.0, 1000.0, 700.0], 1440.0), [2700.0, 400.0, 1000.0, 700.0]);
}

#[test]
fn the_screen_holding_the_window_centre_gives_the_scale() {
    // on the built-in screen, on the external one, across both (its centre on the external), and on none
    assert_eq!(scale_at([2700.0, 400.0, 1000.0, 700.0], &SCREENS), Some(2.0));
    assert_eq!(scale_at([100.0, 790.0, 800.0, 600.0], &SCREENS), Some(1.0));
    assert_eq!(scale_at([1800.0, 400.0, 1000.0, 700.0], &SCREENS), Some(1.0));
    assert_eq!(scale_at([5000.0, 400.0, 100.0, 100.0], &SCREENS), None);
    // from Quartz bounds, as the adapter takes them
    assert_eq!(scale_at(quartz_to_cocoa([2700.0, 340.0, 1000.0, 700.0], 1440.0), &SCREENS), Some(2.0));
}

// The starting density (2026-11-28): the scale is chosen among the screens' scales by the cell height against the
// terminal's font size, not taken from whichever window is in front.

fn density(scales: &[f64], font_pt: Option<f64>) -> Density {
    Density { scales: scales.to_vec(), font_pt, ..Density::default() }
}

/// A density on a system that assumes `default_font_pt` when the terminal says no font size (Linux: 14 pt).
fn assuming(scales: &[f64], font_pt: Option<f64>, default_font_pt: Option<f64>) -> Density {
    Density { default_font_pt, ..density(scales, font_pt) }
}

#[test]
fn cell_height_alone_picks_2_at_37_px_and_1_at_18_px() {
    // a terminal that does not tell its font size (WezTerm, among others): the cell height against an assumed 14 pt
    let d = assuming(&[1.0, 2.0], None, Some(14.0));
    assert_eq!(d.scale_for(37), Some(2.0));
    assert_eq!(d.scale_for(18), Some(1.0));
    // the terminal's own font size, when it tells one, comes first
    assert_eq!(assuming(&[1.0, 2.0], Some(9.0), Some(14.0)).scale_for(24), Some(2.0));
}

#[test]
fn the_boundary_between_1_and_2() {
    // the geometric middle of 18.2 and 36.4 px (14 pt x CELL_H_PER_FONT at 1x and 2x): about 25.7 px
    let middle = (14.0 * peek::base::geom::CELL_H_PER_FONT * 14.0 * peek::base::geom::CELL_H_PER_FONT * 2.0_f64).sqrt();
    assert!((middle - 25.74).abs() < 0.01, "{middle}");
    let d = assuming(&[1.0, 2.0], None, Some(14.0));
    assert_eq!(d.scale_for(25), Some(1.0));
    assert_eq!(d.scale_for(26), Some(2.0));
}

#[test]
fn mac_without_font_size_keeps_todays_rule() {
    // macOS assumes no font size: without the terminal's, nothing is chosen (the starting dpr stays the system's)
    assert_eq!(assuming(&[1.0, 2.0], None, None).scale_for(37), None);
    assert_eq!(assuming(&[1.0, 2.0], None, None).scale_for(18), None);
}

#[test]
fn the_scale_for_cells_is_the_screens_whose_points_match_the_font() {
    // Ghostty at font-size 14: cells 8 x 18 px on a 1x screen, 17 x 37 px on a 2x one (measured 2026-11-28)
    let d = density(&[1.0, 2.0], Some(14.0));
    assert_eq!(d.scale_for(18), Some(1.0));
    assert_eq!(d.scale_for(37), Some(2.0));
    // another font size moves the cells but not the choice
    assert_eq!(density(&[1.0, 2.0], Some(11.0)).scale_for(15), Some(1.0));
    assert_eq!(density(&[1.0, 2.0], Some(18.0)).scale_for(47), Some(2.0));
}

#[test]
fn nothing_to_choose_without_a_font_or_among_equal_scales() {
    assert_eq!(density(&[1.0, 2.0], None).scale_for(18), None);
    assert_eq!(density(&[2.0], Some(14.0)).scale_for(18), None);
    assert_eq!(density(&[], Some(14.0)).scale_for(18), None);
}

#[test]
fn a_wrong_start_is_corrected_at_the_first_real_measurement() {
    // the frontmost window was on the 2x screen, the pane is on the 1x one
    let d = density(&[1.0, 2.0], Some(14.0));
    let mut vp = at(cells(8, 18), 2.0);
    assert_eq!(vp.follow_cells_in(cells(8, 18), true, &d), Some((2.0, 1.0)));
    assert_eq!((vp.dpr, vp.cell_h_pt), (1.0, Some(18.0)));
}

#[test]
fn a_right_start_changes_nothing() {
    let d = density(&[1.0, 2.0], Some(14.0));
    let mut vp = at(cells(17, 37), 2.0);
    assert_eq!(vp.follow_cells_in(cells(17, 37), true, &d), None);
    assert_eq!((vp.dpr, vp.cell_h_pt), (2.0, Some(18.5)));
}

#[test]
fn the_anchor_waits_for_the_font() {
    let mut d = density(&[1.0, 2.0], None);
    d.font_pending = true;
    let mut vp = at(cells(8, 18), 2.0);
    assert_eq!(vp.follow_cells_in(cells(8, 18), true, &d), None);
    assert_eq!((vp.dpr, vp.cell_h_pt), (2.0, None));
}

#[test]
fn a_first_measurement_from_another_screen_is_followed_to_a_whole_scale() {
    // 17 x 37 px first (a tab never shown), then the real 8 x 18: the ratio lands on 1.0, not 0.973
    let d = density(&[1.0, 2.0], Some(14.0));
    let mut vp = at(cells(17, 37), 2.0);
    vp.follow_cells_in(cells(17, 37), true, &d);
    assert_eq!(vp.follow_cells_in(cells(8, 18), true, &d), Some((2.0, 1.0)));
}

#[test]
fn without_screens_the_ratio_is_the_cells_own() {
    let mut vp = at(cells(9, 18), 1.0);
    vp.follow_cells_in(cells(9, 18), true, &Density::default());
    assert_eq!(vp.follow_cells_in(cells(17, 37), true, &Density::default()), Some((1.0, 37.0 / 18.0)));
}
