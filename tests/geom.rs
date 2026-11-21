//! Tile and placement arithmetic, and the points behind terminal cells and pixels.
use peek::base::geom::*;

const RETINA: Geometry = Geometry { cols: 176, rows: 51, cell_w: 17, cell_h: 37 };

#[test]
fn tile_rows_from_budget() {
    // 12 MiB / (176 cells * 17 px * 4 bytes) / 37 px per row
    assert_eq!(tile_rows(&RETINA, TILE_BUDGET), (TILE_BUDGET / (176 * 17 * 4) / 37) as u32);
    assert_eq!(tile_rows(&RETINA, TILE_BUDGET), 28);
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
