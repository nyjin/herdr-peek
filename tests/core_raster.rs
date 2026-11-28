//! The raster beside the layout: a pane whose picture cannot fit herdr's image memory is captured and placed at a
//! lower resolution (`geom::raster`), and nothing else about it changes. Each test feeds a pane at a size and a budget
//! through the real open, the measure and the ready answer.
mod common;

use common::Temp;
use peek::base::geom::{Geometry, Raster, Viewport, TERMINAL_BUDGET};
use peek::base::input::{Key, Mouse, MouseKind};
use peek::base::model::{Item, Mode};
use peek::base::platform::{LocalTime, Sink};
use peek::core::lock::Lock;
use peek::core::{Effect, Measure, Reading, Reply, Viewer};
use serde_json::Value;
use std::path::PathBuf;

const TIME: LocalTime = LocalTime { year: 2026, month: 11, day: 28, hour: 1, minute: 2, second: 3 };
const TOAST: &str = "Lower resolution: the pane is larger than herdr's image memory";
/// 6K at 2x, full screen: its picture needs a lower raster in 64 MiB (`geom::raster`: 34 px a row).
const BIG: Geometry = Geometry { cols: 376, rows: 94, cell_w: 16, cell_h: 36 };
/// The built-in screen at 2x: native.
const SMALL: Geometry = Geometry { cols: 301, rows: 71, cell_w: 16, cell_h: 36 };

struct Env {
    _dir: Temp,
    base: PathBuf,
    doc: PathBuf,
}

fn env() -> Env {
    let dir = Temp::new();
    let base = dir.root.join("session");
    for sub in ["pages", "screenshots"] {
        std::fs::create_dir_all(base.join(sub)).unwrap();
    }
    let doc = common::write_file(&dir.root, "doc.md", "# Doc\n\nsome text\n");
    Env { _dir: dir, base, doc }
}

fn item(e: &Env) -> Item {
    Item { label: e.doc.display().to_string(), path: Some(e.doc.clone()), url: None, line: None }
}

fn reading(size: Geometry) -> Reading {
    Reading { size, pixels_known: true, time: TIME }
}

fn viewer(e: &Env, g: Geometry, budget: usize) -> Viewer {
    let vp = Viewport { g, dpr: 2.0, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget };
    Viewer::new(vp, e.base.clone(), 500.0, false)
}

/// `doc.md` opened through the real path in pane `g`: the effects of the ready answer (a page 60,000 CSS px tall).
fn load(v: &mut Viewer, e: &Env, g: Geometry) -> Vec<Effect> {
    let fx = v.open(item(e), Mode::Rendered, None);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(g), 1.0);
    let Some(Effect::Load { marker, .. }) = fx.last() else { panic!("{fx:?}") };
    let marker = *marker;
    v.load_started(marker, Ok(()), 2.0);
    v.replied(Reply::Ready { marker }, Some("[true,60000,0]".into()), 3.0)
}

fn logged(fx: &[Effect], ev: &str) -> Option<Value> {
    fx.iter().find_map(|e| match e {
        Effect::Log(line, _) if line["ev"] == ev => Some(line.clone()),
        _ => None,
    })
}

fn snapshot_in(fx: &[Effect]) -> ((u32, u32), Reply) {
    fx.iter()
        .find_map(|e| match e {
            Effect::Snapshot { out, reply, .. } => Some((*out, reply.clone())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no snapshot in {fx:?}"))
}

/// The tile snapshot's `out` the capture `fx` started asks for, once its probe is answered.
fn tile_out(v: &mut Viewer, fx: &[Effect], now: f64) -> (u32, u32) {
    let probe = fx
        .iter()
        .find_map(|e| match e {
            Effect::Eval(_, r @ Reply::TileProbe { .. }) => Some(r.clone()),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no probe in {fx:?}"));
    let Reply::TileProbe { top_css, .. } = probe else { unreachable!() };
    snapshot_in(&v.replied(probe, Some(top_css.to_string()), now)).0
}

/// The terminal's writes in `fx`, joined.
fn written(fx: &[Effect]) -> String {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Write(s) => Some(s.as_str()),
            _ => None,
        })
        .collect()
}

/// The placements among `fx`'s writes.
fn placements(fx: &[Effect]) -> Vec<String> {
    written(fx).split("\x1b[").filter(|s| s.contains("a=p,i=")).map(String::from).collect()
}

#[test]
fn a_pane_larger_than_the_budget_is_captured_and_placed_at_a_lower_resolution() {
    let e = env();
    let mut v = viewer(&e, BIG, TERMINAL_BUDGET);
    let fx = load(&mut v, &e, BIG);
    // the raster is logged, and the user told once
    let line = logged(&fx, "raster").expect("a raster line");
    assert_eq!((line["row_px"].as_u64(), line["cell_h"].as_u64(), line["tile_rows"].as_u64()), (Some(34), Some(36), Some(5)));
    assert_eq!(v.last.toast.as_ref().map(|t| t.text.as_str()), Some(TOAST));
    // the first tile is snapshotted at the raster's size: 5682 px wide, 5 rows of 34 px
    assert_eq!(tile_out(&mut v, &fx, 4.0), (5682, 170));
    v.gate.lock = Lock::Free;
    // the view's tiles placed: each placement stretches its source over the pane's 376 columns
    let tiles = 0..(v.vp.view_top + 93).div_ceil(5) + 2;
    v.tiles.ready.extend(tiles);
    let fx = v.draw(5.0, 5.0);
    let placed = placements(&fx);
    assert!(!placed.is_empty(), "{fx:?}");
    assert!(placed.iter().all(|p| p.contains(",w=5682,") && p.contains(",c=376,r=")), "{placed:?}");
}

/// The pane resized to `g` through the real relayout, from `t` ms on: the effects of its last step.
fn resize_to(v: &mut Viewer, g: Geometry, t: f64) -> Vec<Effect> {
    let find = |fx: &[Effect], want: fn(&Reply) -> bool| {
        fx.iter()
            .find_map(|x| match x {
                Effect::Eval(_, r) if want(r) => Some(r.clone()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("{fx:?}"))
    };
    let fx = v.resized(t);
    let anchor = find(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    let fx = v.replied(anchor, Some("[3,0.5]".into()), t + 1.0);
    let [Effect::Measure(m @ Measure::Relayout(_))] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(g), t + 2.0);
    let width = find(&fx, |r| matches!(r, Reply::Width { .. }));
    let Reply::Width { inner, .. } = width.clone() else { unreachable!() };
    let fx = v.replied(width, Some(format!("[{inner},60000]")), t + 3.0);
    let restore = find(&fx, |r| matches!(r, Reply::Restore(_)));
    v.replied(restore, Some("null".into()), t + 4.0)
}

#[test]
fn coming_back_to_native_after_a_resize_shows_nothing_and_places_as_before() {
    let e = env();
    let mut v = viewer(&e, BIG, TERMINAL_BUDGET);
    load(&mut v, &e, BIG);
    v.gate.lock = Lock::Free;
    v.tiles.ready.extend(0..30);
    v.last.toast = None;
    // the pane shrinks to 301 x 71: a relayout, as any resize, and a new generation of tiles
    let generation = v.tiles.generation;
    let fx = resize_to(&mut v, SMALL, 10.0);
    assert!(v.tiles.generation > generation, "a raster change is a new layout");
    let line = logged(&fx, "raster").expect("a raster line");
    assert_eq!((line["row_px"].as_u64(), line["cell_h"].as_u64(), line["tile_rows"].as_u64()), (Some(36), Some(36), Some(18)));
    assert!(v.last.toast.is_none(), "no toast on the way back");
    assert_eq!(v.vp.raster(), Raster { row_px: 36, width_px: 4816, tile_rows: 18 });
    // the capture asks for the native size (a tile of 18 rows of 36 px) and the placements carry no cells
    assert_eq!(tile_out(&mut v, &fx, 15.0), (4816, 648));
    v.gate.lock = Lock::Free;
    v.tiles.ready.extend(0..30);
    let placed = placements(&v.draw(16.0, 16.0));
    assert!(!placed.is_empty());
    assert!(placed.iter().all(|p| !p.contains(",c=") && p.contains(",w=4816,")), "{placed:?}");
}

#[test]
fn the_toast_comes_once_and_a_native_pane_has_none() {
    let e = env();
    let mut v = viewer(&e, SMALL, TERMINAL_BUDGET);
    let fx = load(&mut v, &e, SMALL);
    assert!(v.last.toast.is_none(), "no toast at native");
    // the first layout is logged too
    assert_eq!(logged(&fx, "raster").unwrap()["row_px"], 36);
    assert_eq!(tile_out(&mut v, &fx, 4.0), (4816, 648));
}

#[test]
fn a_click_on_a_cell_gives_the_same_page_point_at_any_raster() {
    let e = env();
    let click = |budget: usize| {
        let mut v = viewer(&e, BIG, budget);
        load(&mut v, &e, BIG);
        v.gate.lock = Lock::Free;
        v.tiles.ready.extend(0..40);
        let at = |kind| Mouse { kind, button: 0, col: 100, row: 30 };
        let fx = v.on_mouse(at(MouseKind::Press), 20.0, 20.0);
        let js = fx.iter().find_map(|x| match x {
            Effect::Eval(js, Reply::Hit { .. } | Reply::Sel { .. }) => Some(js.clone()),
            _ => None,
        });
        (v.vp.raster().row_px, js.unwrap_or_else(|| panic!("{fx:?}")))
    };
    let (reduced, a) = click(TERMINAL_BUDGET);
    let (native, b) = click(1024 * 1024 * 1024);
    assert_eq!((reduced, native), (34, 36));
    assert_eq!(a, b);
}

#[test]
fn a_screenshot_stays_at_the_panes_own_density() {
    let e = env();
    let mut v = viewer(&e, BIG, TERMINAL_BUDGET);
    load(&mut v, &e, BIG);
    v.gate.lock = Lock::Free;
    v.tiles.ready.extend(0..40);
    let fx = v.on_key(Key::Char('s'), 30.0, 30.0);
    let line = fx.iter().find_map(|x| match x {
        Effect::Eval(_, r @ Reply::ShotLine { .. }) => Some(r.clone()),
        _ => None,
    });
    let fx = v.replied(line.unwrap_or_else(|| panic!("{fx:?}")), Some("\"12\"".into()), 31.0);
    let [Effect::Measure(m @ Measure::Shot { .. })] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(BIG), 32.0);
    let probe = fx.iter().find_map(|x| match x {
        Effect::Eval(_, r @ Reply::ShotProbe { .. }) => Some(r.clone()),
        _ => None,
    });
    let fx = v.replied(probe.unwrap_or_else(|| panic!("{fx:?}")), Some("0".into()), 33.0);
    let sink = fx.iter().find_map(|x| match x {
        Effect::Snapshot { out, sink: Sink::Png(_), .. } => Some(*out),
        _ => None,
    });
    // the pane's width in CSS px at dpr 2 (6016 px / 2 = 3008 pt), as many device px as the pane has: native
    assert_eq!(sink.unwrap_or_else(|| panic!("{fx:?}")).0, 6016);
}

#[test]
fn a_native_pane_sends_what_it_always_sent() {
    // the incident's pane at 1x, 301 x 71 cells of 8 x 18 px: 96-row tiles, placed by the source rect alone, in the
    // form the placement had before there was a raster
    let g = Geometry { cols: 301, rows: 71, cell_w: 8, cell_h: 18 };
    let e = env();
    let vp = Viewport { g, dpr: 1.0, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let mut v = Viewer::new(vp, e.base.clone(), 500.0, false);
    let fx = load(&mut v, &e, g);
    assert_eq!(tile_out(&mut v, &fx, 4.0), (2408, 96 * 18));
    v.gate.lock = Lock::Free;
    v.tiles.ready.extend(0..3);
    let placed = placements(&v.draw(5.0, 5.0));
    // the view's 70 rows from the top, all in tile 0, from terminal row 2
    let old = "2;1H\x1b_Ga=p,i=32768,p=1,x=0,y=0,w=2408,h=1260,C=1,q=1\x1b\\";
    assert_eq!(placed.len(), 1, "{placed:?}");
    assert_eq!(placed[0], old.replace("i=32768", &format!("i={}", peek::base::geom::image_id(v.tiles.generation, 0))));
}

#[test]
fn growing_to_a_pane_that_does_not_fit_lowers_the_resolution_with_a_toast() {
    let e = env();
    let mut v = viewer(&e, SMALL, TERMINAL_BUDGET);
    load(&mut v, &e, SMALL);
    v.gate.lock = Lock::Free;
    assert!(v.last.toast.is_none());
    let generation = v.tiles.generation;
    let fx = resize_to(&mut v, BIG, 10.0);
    assert!(v.tiles.generation > generation, "a raster change is a new layout");
    let line = logged(&fx, "raster").expect("a raster line");
    assert_eq!((line["row_px"].as_u64(), line["tile_rows"].as_u64()), (Some(34), Some(5)));
    assert_eq!(v.last.toast.as_ref().map(|t| t.text.as_str()), Some(TOAST));
    assert_eq!(tile_out(&mut v, &fx, 15.0), (5682, 170));
}

#[test]
fn a_cell_size_change_from_native_to_reduced_shows_the_toast() {
    // the window moves from a 1x monitor (cells of 8 x 18 px, native) to a 2x one (16 x 36 px, the same 376 x 94 cells):
    // the raster is now below native, and the last one was native at its own cell height, not the new one's
    let e = env();
    let at_1x = Geometry { cell_w: 8, cell_h: 18, ..BIG };
    let vp = Viewport { g: at_1x, dpr: 1.0, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let mut v = Viewer::new(vp, e.base.clone(), 500.0, false);
    load(&mut v, &e, at_1x);
    v.gate.lock = Lock::Free;
    assert_eq!(v.vp.raster().row_px, 18, "native at 1x");
    assert!(v.last.toast.is_none());
    let fx = resize_to(&mut v, BIG, 10.0);
    assert_eq!(v.vp.dpr, 2.0, "the cells follow the monitor");
    assert_eq!(logged(&fx, "raster").expect("a raster line")["row_px"], 34);
    assert_eq!(v.last.toast.as_ref().map(|t| t.text.as_str()), Some(TOAST));
}

#[test]
fn a_raster_equal_to_the_last_one_but_reduced_now_still_shows_the_toast() {
    // 1x native (8 x 18 px cells, 18 px a row) and, on a 2x monitor, reduced to exactly 18 of 36: the same Raster
    // struct, but the first was the pane's own density and the second is not. A budget of 19 MiB gives both.
    let e = env();
    let budget = 19 * 1024 * 1024;
    let at_1x = Geometry { cell_w: 8, cell_h: 18, ..BIG };
    let vp = Viewport { g: at_1x, dpr: 1.0, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget };
    let mut v = Viewer::new(vp, e.base.clone(), 500.0, false);
    load(&mut v, &e, at_1x);
    v.gate.lock = Lock::Free;
    let before = v.vp.raster();
    assert_eq!(before.row_px, 18);
    assert!(v.last.toast.is_none());
    let fx = resize_to(&mut v, BIG, 10.0);
    assert_eq!(v.vp.raster(), before, "the same raster struct");
    assert!(logged(&fx, "raster").is_some(), "a layout at another density is logged");
    assert_eq!(v.last.toast.as_ref().map(|t| t.text.as_str()), Some(TOAST));
}
