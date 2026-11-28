//! The selection's colour, and rectangles drawn as runs of whole cells: small images stretched over the cells.
mod common;

use common::rgb;
use std::collections::BTreeSet;
use peek::base::geom::Rect;
use peek::services::overlay::*;

const C: [u8; 4] = [255, 255, 255, 71];

#[test]
fn selection_color_is_herdrs() {
    // herdr: dark when the WCAG relative luminance is below 0.5 (white overlay), else light (black overlay)
    let white = [255, 255, 255, 71];
    let black = [0, 0, 0, 71];
    for (base, want) in [
        (0x1e1e2e, white),
        (0x303446, white),
        (0x000000, white),
        (0x808080, white), // L = 0.216: dark by WCAG, although its weighted-sum brightness is 128
        (0xc0c0c0, black), // L = 0.527
        (0xeff1f5, black),
        (0xffffff, black),
    ] {
        assert_eq!(selection_color(rgb(base)), want, "{base:06x}");
    }
    // over the base, the overlay gives herdr's `b + (t - b) * 0.28`, within 1 per channel
    for base in [0x1e1e2e, 0x303446, 0xeff1f5, 0x000000, 0xffffff, 0x808080, 0xc0c0c0] {
        let b = rgb(base);
        let c = selection_color(b);
        let target = c[0] as f64;
        for base_ch in [b.0, b.1, b.2] {
            let ours = ((base_ch as u32 * 184 + c[0] as u32 * 71) as f64 / 255.0).round();
            let herdr = (base_ch as f64 + (target - base_ch as f64) * 0.28).round();
            assert!((ours - herdr).abs() <= 1.0, "{base:06x}: {ours} vs {herdr}");
        }
    }
}

#[test]
fn css_rects_scale_by_dpr() {
    assert_eq!(
        rects_from_css(&[[10.0, 100.5, 20.0, 18.0]], 2.0),
        vec![Rect { x: 20.0, y: 201.0, w: 40.0, h: 36.0 }]
    );
}

#[test]
fn css_rects_take_the_page_zoom_in_their_scale() {
    // dpr 2 at page zoom 150 %: 3 device px per CSS px
    assert_eq!(
        rects_from_css(&[[10.0, 100.0, 20.0, 18.0]], 3.0),
        vec![Rect { x: 30.0, y: 300.0, w: 60.0, h: 54.0 }]
    );
}

const CELL_W: u32 = 16;
const CELL_H: u32 = 36;

fn coloured(px: &[u8], width: u32, cell_h: u32) -> Vec<(u32, u32)> {
    let mut out = Vec::new();
    for y in 0..cell_h {
        for x in 0..width {
            let i = ((y * width + x) * 4) as usize;
            if px[i..i + 4] != [0, 0, 0, 0] {
                assert_eq!(px[i..i + 4], C);
                out.push((x, y));
            }
        }
    }
    out
}

/// The pixels the old one-image-a-row strip had: `color` where a pixel's centre lies inside a rect, transparent
/// elsewhere (set, not blended). The reference the runs must paint exactly.
fn reference_strip(rects: &[Rect], row: u64, width: u32, cell_h: u32, color: [u8; 4]) -> Vec<u8> {
    let covered = |from: f64, len: f64, limit: u32| {
        let lo = (from - 0.5).ceil().clamp(0.0, limit as f64) as u32;
        let hi = (from + len - 0.5).ceil().clamp(0.0, limit as f64) as u32;
        lo..hi.max(lo)
    };
    let top = (row * cell_h as u64) as f64;
    let mut px = vec![0u8; width as usize * cell_h as usize * 4];
    for r in rects {
        let cols = covered(r.x, r.w, width);
        for y in covered(r.y - top, r.h, cell_h) {
            for x in cols.clone() {
                let i = (y as usize * width as usize + x as usize) * 4;
                px[i..i + 4].copy_from_slice(&color);
            }
        }
    }
    px
}

/// A row composed from its runs: each column run's 1 px image stretched over its cells, each cell image as it is.
fn painted(rects: &[Rect], row: u64, width: u32, cell_w: u32, cell_h: u32) -> Vec<u8> {
    let mut px = vec![0u8; width as usize * cell_h as usize * 4];
    for run in runs(rects, row, width, cell_w, cell_h, C) {
        assert_eq!(run.px.len(), (run.w * cell_h * 4) as usize, "{run:?}");
        for y in 0..cell_h {
            for dx in 0..run.cells * cell_w {
                let x = run.col * cell_w + dx;
                let sx = if run.w == 1 { 0 } else { dx };
                let from = ((y * run.w + sx) * 4) as usize;
                let i = ((y * width + x) * 4) as usize;
                px[i..i + 4].copy_from_slice(&run.px[from..from + 4]);
            }
        }
    }
    px
}

#[test]
fn a_run_colours_only_the_rect() {
    let rects = [Rect { x: 10.0, y: 36.0, w: 5.0, h: 36.0 }];
    assert!(runs(&rects, 0, 40, 8, 36, C).is_empty());
    assert!(runs(&rects, 2, 40, 8, 36, C).is_empty());
    let px = painted(&rects, 1, 40, 8, 36);
    let want: Vec<(u32, u32)> = (0..36).flat_map(|y| (10..15).map(move |x| (x, y))).collect();
    assert_eq!(coloured(&px, 40, 36), want);
}

#[test]
fn rect_across_rows_and_past_the_edge() {
    let rects = [Rect { x: 30.0, y: 20.0, w: 50.0, h: 40.0 }];
    let row0 = painted(&rects, 0, 40, 8, 36);
    let want0: Vec<(u32, u32)> = (20..36).flat_map(|y| (30..40).map(move |x| (x, y))).collect();
    assert_eq!(coloured(&row0, 40, 36), want0);
    let row1 = painted(&rects, 1, 40, 8, 36);
    let want1: Vec<(u32, u32)> = (0..24).flat_map(|y| (30..40).map(move |x| (x, y))).collect();
    assert_eq!(coloured(&row1, 40, 36), want1);
}

#[test]
fn overlapping_rects_set_rather_than_blend() {
    let rects = [Rect { x: 0.0, y: 0.0, w: 10.0, h: 36.0 }, Rect { x: 5.0, y: 0.0, w: 10.0, h: 36.0 }];
    let px = painted(&rects, 0, 20, 4, 36);
    assert_eq!(coloured(&px, 20, 36).len(), 15 * 36);
}

const WIDTH: u32 = CELL_W * 20;

/// The named shapes of a selection, each a set of rectangles over rows 0..4.
fn shapes() -> Vec<(&'static str, Vec<Rect>)> {
    let r = |x: f64, y: f64, w: f64, h: f64| Rect { x, y, w, h };
    vec![
        ("a full line", vec![r(0.0, 36.0, WIDTH as f64, 36.0)]),
        ("a line ending mid-cell", vec![r(0.0, 36.0, 150.5, 36.0)]),
        ("a line starting and ending mid-cell", vec![r(21.3, 0.0, 200.2, 36.0)]),
        ("a line box boundary inside the row", vec![r(0.0, 20.4, 300.0, 36.0), r(0.0, 56.4, 300.0, 36.0)]),
        ("overlapping rects", vec![r(10.0, 5.0, 100.0, 20.0), r(60.0, 15.0, 100.0, 20.0), r(0.0, 0.0, 40.0, 100.0)]),
        ("an empty row", vec![r(0.0, 72.0, WIDTH as f64, 36.0)]),
        ("a sliver with no pixel centre", vec![r(10.0, 5.0, 0.3, 36.0)]),
        ("past the edges", vec![r(-20.0, -10.0, 1000.0, 400.0)]),
        ("abutting token rects", tokens(0.3, 30, 17.7)),
        ("abutting token rects of two heights", {
            let mut t = tokens(0.3, 12, 17.7);
            t.extend(tokens(12.0 * 17.7 + 0.3, 12, 8.6).into_iter().map(|t| Rect { y: 1.0, h: 30.0, ..t }));
            t
        }),
    ]
}

/// `n` rects of one text line, each `w` wide, abutting, with fractional boundaries: the client rects of the tokens of
/// highlighted code.
fn tokens(x: f64, n: usize, w: f64) -> Vec<Rect> {
    (0..n).map(|i| Rect { x: x + i as f64 * w, y: 0.0, w, h: CELL_H as f64 }).collect()
}

#[test]
fn the_runs_paint_what_the_strip_painted() {
    for (name, rects) in shapes() {
        for row in 0..4 {
            let want = reference_strip(&rects, row, WIDTH, CELL_H, C);
            assert!(painted(&rects, row, WIDTH, CELL_W, CELL_H) == want, "{name}, row {row}");
        }
    }
    // many generated sets: rectangles with fractional edges, a few per set, and cells of other widths
    let mut seed = 0x2545_f491_4f6c_dd1d_u64;
    let mut next = |max: f64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % 100_000) as f64 / 100_000.0 * max
    };
    for set in 0..300 {
        let (cell_w, cell_h) = [(16, 36), (8, 18), (7, 15), (13, 29)][set % 4];
        let width = cell_w * 24;
        let rects: Vec<Rect> = (0..1 + set % 5)
            .map(|_| Rect {
                x: next(width as f64 * 1.1) - 10.0,
                y: next(cell_h as f64 * 3.0),
                w: next(width as f64),
                h: next(cell_h as f64 * 2.0),
            })
            .collect();
        for row in 0..3 {
            let want = reference_strip(&rects, row, width, cell_h, C);
            assert!(painted(&rects, row, width, cell_w, cell_h) == want, "set {set} {rects:?}, row {row}");
        }
    }
}

#[test]
fn a_full_line_is_one_stretched_image_and_an_edge_cell_has_its_own() {
    let line = [Rect { x: 0.0, y: 0.0, w: WIDTH as f64, h: CELL_H as f64 }];
    let one = runs(&line, 0, WIDTH, CELL_W, CELL_H, C);
    assert_eq!(one.len(), 1);
    assert_eq!((one[0].col, one[0].cells, one[0].w), (0, 20, 1));
    // a line ending in the middle of cell 9: columns 0..9 stretched, cell 9 as it is
    let short = [Rect { x: 0.0, y: 0.0, w: 150.5, h: CELL_H as f64 }];
    let two = runs(&short, 0, WIDTH, CELL_W, CELL_H, C);
    let shape: Vec<_> = two.iter().map(|r| (r.col, r.cells, r.w)).collect();
    assert_eq!(shape, vec![(0, 9, 1), (9, 1, CELL_W)]);
}

fn count(s: &str, needle: &str) -> usize {
    s.matches(needle).count()
}

fn view(rows: u32) -> StripView {
    StripView { top: 0, rows, first_screen_row: 2, width: WIDTH, cell_w: CELL_W, cell_h: CELL_H }
}

#[test]
fn a_paragraph_selection_sends_few_images() {
    // 20 line boxes at 2x full width (301 columns of 16 x 36 px): tops and edges inside cells, so the first and last
    // rows are partial, and each row has an edge cell at its left and right
    let width = 301 * CELL_W;
    let rects: Vec<Rect> =
        (0..20).map(|i| Rect { x: 10.3, y: 17.3 + i as f64 * 34.2, w: width as f64 - 31.7, h: 34.2 }).collect();
    let v = StripView { top: 0, rows: 22, first_screen_row: 2, width, cell_w: CELL_W, cell_h: CELL_H };
    let mut s = Strips::default();
    let out = s.update(&rects, v, C);
    let images = count(&out, "a=t");
    assert!(images <= 12, "{images} images");
    assert!(s.bytes() < 100_000, "{} bytes", s.bytes());
    assert_eq!(s.bytes(), image_bytes(&rects, v), "the bytes a draw reserves are the bytes it sends");
    // and a placement for every piece: 20 rows of a stretched run and two edge cells
    assert!(count(&out, "a=p") >= 20 * 3, "{}", count(&out, "a=p"));
    // the same selection as one image a row would have been 20 x 301 x 16 x 36 x 4 = 13.9 MB
}

#[test]
fn images_with_the_same_pixels_are_sent_once_and_placed_under_their_own_ids() {
    let mut s = Strips::default();
    // rows 1 and 2 are the same full line: one image, two placements
    let rects = [Rect { x: 0.0, y: 36.0, w: WIDTH as f64, h: 72.0 }];
    let out = s.update(&rects, view(6), C);
    assert_eq!((count(&out, "a=t"), count(&out, "a=p")), (1, 2));
    assert!(out.contains(",p=1,") && out.contains(",p=2,"), "{out}");
    assert!(out.contains("\x1b[3;1H") && out.contains("\x1b[4;1H"), "rows 1 and 2 at first_screen_row + 1, + 2: {out}");
    assert_eq!(s.bytes(), CELL_H as usize * 4);
    // again: nothing sent, everything placed
    let out = s.update(&rects, view(6), C);
    assert_eq!((count(&out, "a=t"), count(&out, "a=p"), count(&out, "a=d")), (0, 2, 0));
}

#[test]
fn a_selection_that_changes_removes_the_placements_it_stops_using_and_frees_unplaced_images() {
    let mut s = Strips::default();
    let line = |row: f64, w: f64| Rect { x: 0.0, y: row * 36.0, w, h: 36.0 };
    s.update(&[line(1.0, 320.0), line(2.0, 320.0)], view(6), C);
    // row 2 goes: its placement is removed, the image row 1 still places stays
    let out = s.update(&[line(1.0, 320.0)], view(6), C);
    assert_eq!((count(&out, "a=d,d=i,"), count(&out, "a=d,d=I"), count(&out, "a=t")), (1, 0, 0), "{out}");
    assert!(out.contains(",p=2,"), "the second placement goes: {out}");
    // row 1 shortens: the old image has no placement left, so its data is freed, and the new one is sent
    let out = s.update(&[line(1.0, 100.5)], view(6), C);
    assert_eq!(count(&out, "a=d,d=I"), 1, "{out}");
    assert!(count(&out, "a=t") >= 1);
    // no rects: everything is freed
    let out = s.update(&[], view(6), C);
    assert!(count(&out, "a=d,d=I") >= 1 && count(&out, "a=p") == 0, "{out}");
    assert_eq!(s.bytes(), 0);
}

#[test]
fn placements_follow_the_view_and_images_stay_below_the_tiles() {
    let mut s = Strips::default();
    let rects = [Rect { x: 0.0, y: 3.0 * 36.0, w: WIDTH as f64, h: 36.0 }];
    let out = s.update(&rects, view(10), C);
    assert!(out.contains("\x1b[5;1H"), "{out}");
    // scrolling to top 2: the same image, placed again 2 rows higher, nothing sent or freed
    let out = s.update(&rects, StripView { top: 2, ..view(10) }, C);
    assert!(out.contains("\x1b[3;1H"), "{out}");
    assert_eq!((count(&out, "a=t"), count(&out, "a=d")), (0, 0));
    // every id is below the tiles' (`geom::image_id` starts at 1 << 15)
    for id in out.split("i=").skip(1).filter_map(|t| t.split(',').next()?.parse::<u32>().ok()) {
        assert!(id >= 1 && id < 1 << 15, "{id}");
    }
    // forget(): the terminal's images are gone, so the next update sends again
    s.forget();
    let out = s.update(&rects, StripView { top: 2, ..view(10) }, C);
    assert_eq!(count(&out, "a=t"), 1);
}

#[test]
fn the_bytes_a_draw_reserves_count_distinct_images() {
    let rects = [Rect { x: 0.0, y: 36.0, w: WIDTH as f64, h: 108.0 }];
    // three identical full lines: one 1 x 36 image
    assert_eq!(image_bytes(&rects, view(6)), 36 * 4);
    assert_eq!(image_bytes(&[], view(6)), 0);
    // a view that shows none of them
    assert_eq!(image_bytes(&rects, StripView { top: 10, ..view(6) }), 0);
}

/// A terminal's image store as the commands in `out` leave it: the ids held, and the placements `(id, p)` shown. Fails
/// on a placement of an image the store does not hold.
fn replay(out: &str, store: &mut BTreeSet<u32>, placed: &mut BTreeSet<(u32, u32)>) {
    for cmd in out.split("\x1b_G").skip(1) {
        let body = cmd.split('\x1b').next().unwrap();
        let keys = body.split(';').next().unwrap();
        let get = |k: &str| keys.split(',').find_map(|kv| kv.strip_prefix(k)?.strip_prefix('=')?.parse::<u32>().ok());
        let (id, p) = (get("i").unwrap_or(0), get("p"));
        match keys.split(',').next().unwrap() {
            "a=t" => {
                store.insert(id);
            }
            "a=p" => {
                assert!(store.contains(&id), "placed image {id}, which the terminal does not hold: {out}");
                placed.insert((id, p.unwrap()));
            }
            "a=d" if keys.contains("d=I") => {
                store.remove(&id);
                placed.retain(|(i, _)| *i != id);
            }
            "a=d" => {
                placed.remove(&(id, p.unwrap()));
            }
            other => panic!("{other}"),
        }
    }
}

#[test]
fn every_placement_is_of_an_image_the_terminal_holds_along_any_selection_and_scroll() {
    use std::collections::BTreeSet;
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = |max: f64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % 100_000) as f64 / 100_000.0 * max
    };
    let mut s = Strips::default();
    let (mut store, mut placed) = (BTreeSet::new(), BTreeSet::new());
    for step in 0..400 {
        // a ragged selection of up to 12 lines, edges inside cells, the view scrolling a few rows at a time
        let lines = 1 + (next(12.0) as usize);
        let top_line = next(20.0);
        let rects: Vec<Rect> = (0..lines)
            .map(|i| Rect {
                x: next(40.0),
                y: (top_line + i as f64) * 34.2 + 3.0,
                w: next(WIDTH as f64) + 20.0,
                h: 34.2,
            })
            .collect();
        let v = StripView { top: (step % 7) as u64, ..view(24) };
        let out = s.update(&rects, v, C);
        replay(&out, &mut store, &mut placed);
        // what the terminal holds is what Strips counts, no more
        let held: usize = store.len();
        assert!(held <= 24 * 3, "step {step}: {held} images");
        if step % 50 == 49 {
            s.forget();
            store.clear();
            placed.clear();
        }
    }
}

#[test]
fn abutting_token_rects_are_one_run_and_at_most_two_edge_cells() {
    // 30 tokens of a code line, the boundaries between them inside cells: the coverage does not change at them
    let line = tokens(0.3, 30, 17.7);
    let got = runs(&line, 0, WIDTH * 2, CELL_W, CELL_H, C);
    let (columns, cells): (Vec<_>, Vec<_>) = got.iter().partition(|r| r.w == 1);
    assert!(columns.len() == 1 && cells.len() <= 2, "{:?}", got.iter().map(|r| (r.col, r.cells, r.w)).collect::<Vec<_>>());
    assert!(painted(&line, 0, WIDTH * 2, CELL_W, CELL_H) == reference_strip(&line, 0, WIDTH * 2, CELL_H, C));
}

#[test]
fn a_code_selection_at_2x_is_a_few_hundred_placements() {
    // 70 lines of highlighted code at 2x full width: a rect per token, 4 to 40 characters each
    let width = 301 * CELL_W;
    let mut rects = Vec::new();
    for line in 0..70 {
        let mut x = 10.3;
        let mut n = 0;
        while x < width as f64 - 60.0 {
            let w = (4 + (n * 7 + line * 3) % 37) as f64 * 9.37;
            rects.push(Rect { x, y: line as f64 * CELL_H as f64 + 0.4, w, h: CELL_H as f64 - 0.8 });
            x += w;
            n += 1;
        }
    }
    let v = StripView { top: 0, rows: 70, first_screen_row: 2, width, cell_w: CELL_W, cell_h: CELL_H };
    let mut s = Strips::default();
    let out = s.update(&rects, v, C);
    let placements = count(&out, "a=p");
    eprintln!("code selection: {placements} placements, {} bytes of escapes", out.len());
    assert!(placements <= 400, "{placements} placements");
    assert!(out.len() < 100_000, "{} bytes of escapes", out.len());
}
