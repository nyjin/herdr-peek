//! The viewer's sub-states: each test pins a rule the viewer follows today (the formulas copied from
//! `src/mac/viewer.rs` at the base of this task) or one of the spec's behaviour decisions.
use peek::base::geom::{self, Geometry, Rect, Viewport, STRIP_RESERVE_BYTES, TERMINAL_BUDGET, TILE_BUDGET};
use peek::base::model::{Item, Mode, SelOp};
use peek::core::choices::{self, Choices};
use peek::core::document::Document;
use peek::core::history::{History, Place};
use peek::core::last_row::{LastRow, Owner};
use peek::core::lock::{Gate, Lock, Next, RelayoutReq};
use peek::core::pointer::{Job, Pointer};
use peek::core::selection::Selection;
use peek::core::theme_state::{AfterAsk, ThemeState};
use peek::core::tiles::Tiles;
use peek::core::FIRST_ROW;
use peek::services::overlay::{self, StripView};
use std::collections::HashSet;
use std::path::PathBuf;

const G: Geometry = Geometry { cols: 120, rows: 40, cell_w: 10, cell_h: 20 };

/// A 120 x 40 pane of 10 x 20 px cells at dpr 2 and 100 %, a document `doc_h` CSS px tall, the view at row `top`.
fn viewport(doc_h: f64, top: u64) -> Viewport {
    Viewport { g: G, dpr: 2.0, zoom: 100, doc_h, view_top: top, cell_h_pt: None, budget: TERMINAL_BUDGET }
}

#[test]
fn toast_ids_never_repeat_and_an_old_timer_ends_nothing() {
    let mut last = LastRow::default();
    let first = last.show_toast("Screenshot saved".into());
    let second = last.show_toast("Copied to clipboard".into());
    assert_ne!(first, second);
    // the first toast's timer runs out while the second stands: nothing ends
    assert!(!last.end_toast_if(first));
    assert_eq!(last.toast.as_ref().map(|t| t.text.as_str()), Some("Copied to clipboard"));
    assert!(last.end_toast_if(second));
    assert!(last.toast.is_none());
    // a later toast never takes an earlier id, so the second's timer, run again, ends nothing
    let third = last.show_toast("again".into());
    assert!(third != first && third != second);
    assert!(!last.end_toast_if(second));
    assert!(last.toast.is_some());
}

#[test]
fn last_row_owner_matches_todays_view_and_scroll_rows() {
    // the viewer's view_rows, scroll_rows and status_shown at this task's base, with FIRST_ROW 2
    let view_rows = |toast: bool, status: bool, held: bool, rows: u16| {
        let last = (toast || (status && !held)) as u16;
        rows.saturating_sub(2 - 1 + last).max(1) as u32
    };
    let scroll_rows = |toast: bool, rows: u16| rows.saturating_sub(2 - 1 + toast as u16).max(1) as u32;
    let status_shown = |toast: bool, status: bool, held: bool| status && !toast && !held;
    assert_eq!(FIRST_ROW, 2);
    for rows in [1u16, 2, 3, 40] {
        let g = Geometry { rows, ..G };
        for toast in [false, true] {
            for status in [false, true] {
                for held in [false, true] {
                    let mut last = LastRow::default();
                    if toast {
                        last.show_toast("toast".into());
                    }
                    if status {
                        last.status = Some("https://x/".into());
                    }
                    let case = format!("rows {rows} toast {toast} status {status} held {held}");
                    assert_eq!(last.view_rows(&g, held), view_rows(toast, status, held, rows), "{case}");
                    assert_eq!(last.scroll_rows(&g), scroll_rows(toast, rows), "{case}");
                    assert_eq!(last.owner(held) == Owner::Status, status_shown(toast, status, held), "{case}");
                    // draw's inline copy: the toast, else the status while the button is not held, else the page
                    let drawn = match (toast, status && !held) {
                        (true, _) => Owner::Toast,
                        (false, true) => Owner::Status,
                        (false, false) => Owner::Page,
                    };
                    assert_eq!(last.owner(held), drawn, "{case}");
                }
            }
        }
    }
}

#[test]
fn draw_plan_captures_the_first_missing_tile_then_places_all() {
    let mut tiles = Tiles::default();
    // 39 rows on screen from row 150, across tiles 0 and 1 (174 rows each)
    let vp = viewport(10_000.0, 150);
    let t = geom::tile_rows(&G, TILE_BUDGET) as u64;
    let rows = 39;
    let layout = geom::layout(150, rows, t as u32, FIRST_ROW, tiles.generation);
    let shown: Vec<u64> = layout.iter().map(|(tile, _)| *tile).collect();
    assert_eq!(shown, vec![0, 1]);
    // nothing ready: capture the first tile the view shows, place nothing yet
    let plan = tiles.plan(&vp, rows, FIRST_ROW);
    assert_eq!((plan.capture, plan.place.len(), plan.unplace.len()), (Some(shown[0]), 0, 0));
    // with the first ready, the next missing one
    tiles.ready.insert(shown[0]);
    assert_eq!(tiles.plan(&vp, rows, FIRST_ROW).capture, Some(shown[1]));
    // all ready: place every one, as the layout says
    tiles.ready.extend(shown.iter().copied());
    let plan = tiles.plan(&vp, rows, FIRST_ROW);
    assert_eq!(plan.capture, None);
    assert_eq!(plan.place, layout);
    // a new layout: its images replace the old ones, which are unplaced
    let old: Vec<u32> = layout.iter().map(|(_, p)| p.image).collect();
    tiles.invalidate();
    assert!(tiles.ready.is_empty());
    tiles.ready.extend(shown.iter().copied());
    let plan = tiles.plan(&vp, rows, FIRST_ROW);
    let mut gone = plan.unplace.clone();
    gone.sort();
    let mut want = old.clone();
    want.sort();
    assert_eq!(gone, want);
    assert!(plan.place.iter().all(|(_, p)| !old.contains(&p.image)));
    // a message over the page area deletes every image: nothing ready or placed, the same layout
    let generation = tiles.generation;
    tiles.forget();
    assert!(tiles.ready.is_empty() && tiles.placed.is_empty());
    assert_eq!(tiles.generation, generation);
    tiles.ready.extend(shown.iter().copied());
    // the view never reaches past the document: a short one shows its rows only
    let short = viewport(100.0, 0);
    let plan = tiles.plan(&short, rows, FIRST_ROW);
    assert_eq!(plan.place.iter().map(|(_, p)| p.rows).sum::<u32>(), short.doc_rows() as u32);
}

#[test]
fn prefetch_evicts_far_tiles_and_takes_the_nearest_missing() {
    // 174-row tiles, the view's 39 rows from row 6960 (tile 40). Today's prefetch keeps a screen above and three
    // below (tiles 39..=40), evicts tiles more than two tiles beyond (below 37, above 42), and takes the first missing
    // tile from the view's down to the last kept, else the nearest missing above.
    assert_eq!(geom::tile_rows(&G, TILE_BUDGET), 174);
    let vp = viewport(1_000_000.0, 40 * 174);
    let mut tiles = Tiles::default();
    tiles.ready.extend([0, 36, 37, 39, 42, 43, 50]);
    let plan = tiles.prefetch(&vp, 39);
    let mut evicted = plan.evict.clone();
    evicted.sort();
    assert_eq!(evicted, vec![0, 36, 43, 50]);
    assert_eq!(tiles.ready, HashSet::from([37, 39, 42]), "evicted tiles are no longer ready");
    assert_eq!(plan.capture, Some(40));
    // the view's tile ready, the one above missing
    tiles.ready.insert(40);
    tiles.ready.remove(&39);
    assert_eq!(tiles.prefetch(&vp, 39).capture, Some(39));
    tiles.ready.insert(39);
    assert_eq!(tiles.prefetch(&vp, 39).capture, None);
}

/// Herdr's pane keeps 64 MiB of Kitty images (`KITTY_IMAGE_STORAGE_LIMIT_BYTES`, 0.9.0 to 0.9.5) and frees the
/// unplaced images first, then placed ones, the oldest first (`geom::TERMINAL_BUDGET`), silently, to take a new one:
/// tiles peek still counts as ready show as blank bands.
const HERDR_PANE_IMAGES: usize = 64 * 1024 * 1024;

/// The tiles ready after the draw and the idle prefetch at view row `top` have run to the end, as the viewer runs
/// them: every capture they ask for is taken, and what they free is no longer ready. Fails when, at any capture, the
/// tiles held and the other images (`reserved`) would not fit in herdr's pane. Returns the most tiles held.
fn settle(tiles: &mut Tiles, vp: &Viewport, rows: u32, tile_bytes: usize) -> usize {
    let fits = |tiles: &Tiles| tiles.ready.len() * tile_bytes + tiles.reserved <= HERDR_PANE_IMAGES;
    loop {
        let plan = tiles.plan(vp, rows, FIRST_ROW);
        let Some(tile) = plan.capture else { break };
        tiles.ready.insert(tile);
        assert!(fits(tiles), "draw at {}: {:?}", vp.view_top, tiles.ready);
    }
    let mut most = tiles.ready.len();
    while let Some(tile) = tiles.prefetch(vp, rows).capture {
        tiles.ready.insert(tile);
        assert!(fits(tiles), "prefetch at {}: {:?}", vp.view_top, tiles.ready);
        most = most.max(tiles.ready.len());
    }
    most
}

/// Scroll `vp` over `tops`, settling at each, with `reserved` bytes of strips held: the view's tiles are always all
/// held, within the budget. Returns the most tiles held beyond the view's own at any top.
fn scroll_over(vp: &mut Viewport, tops: impl Iterator<Item = u64>, reserved: usize) -> usize {
    let t = vp.tile_rows() as u64;
    let tile_bytes = vp.tile_bytes();
    let rows = vp.g.rows as u32 - 1;
    let mut tiles = Tiles::default();
    tiles.reserved = reserved;
    let mut spare = 0;
    for top in tops {
        vp.view_top = top;
        let most = settle(&mut tiles, vp, rows, tile_bytes);
        let shown = geom::layout(top, rows, t as u32, FIRST_ROW, tiles.generation);
        assert!(shown.iter().all(|(tile, _)| tiles.ready.contains(tile)), "view at {top}: {:?}", tiles.ready);
        spare = spare.max(most - shown.len());
    }
    spare
}

/// Down 15 tiles, up 8, down again, 3 rows a wheel notch.
fn wheel_path(t: u64) -> impl Iterator<Item = u64> {
    (0..=15 * t).step_by(3).chain((7 * t..15 * t).rev().step_by(3)).chain((7 * t..=19 * t).step_by(3))
}

#[test]
fn tiles_held_in_the_terminal_fit_in_herdrs_pane() {
    // The blank band's run (2026-11-28): a 301 x 71 pane of 8 x 18 px cells at dpr 1, 96-row tiles of 12,483,072
    // bytes of RGB (5 fit in 64 MiB), a 3.2 million px document; down 15 tiles, up 8, down again, 3 rows a wheel notch.
    let g = Geometry { cols: 301, rows: 71, cell_w: 8, cell_h: 18 };
    let mut vp = Viewport { g, dpr: 1.0, zoom: 100, doc_h: 3_220_093.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let t = vp.tile_rows() as u64;
    assert_eq!(t, 96);
    assert_eq!(vp.tile_bytes(), 12_483_072);
    assert!(scroll_over(&mut vp, wheel_path(t), 0) > 0, "prefetch has room");
}

#[test]
fn strips_held_take_room_from_the_tiles() {
    // the same pane with 5 MiB of selection images held (a very large selection): one tile fewer fits, and the view
    // stays whole
    let g = Geometry { cols: 301, rows: 71, cell_w: 8, cell_h: 18 };
    let mut vp = Viewport { g, dpr: 1.0, zoom: 100, doc_h: 3_220_093.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let strips = 5 * 1024 * 1024;
    let mut tiles = Tiles::default();
    tiles.reserved = strips;
    assert_eq!(Tiles::default().capacity(&vp), 5);
    assert_eq!(tiles.capacity(&vp), 4);
    let t = vp.tile_rows() as u64;
    scroll_over(&mut vp, wheel_path(t), strips);
}

#[test]
fn a_full_prefetch_takes_the_missing_tile_nearest_the_view() {
    // 96-row tiles, 5 fit; the view's 70 rows from row 960 are tile 10. Tiles 8, 10, 11, 13 and 14 are held; 9 (just
    // above) and 12 (123 rows below) are missing: 9 is taken, for 14, the farthest.
    let g = Geometry { cols: 301, rows: 71, cell_w: 8, cell_h: 18 };
    let vp = Viewport { g, dpr: 1.0, zoom: 100, doc_h: 3_220_093.0, view_top: 960, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let mut tiles = Tiles::default();
    tiles.ready.extend([8, 10, 11, 13, 14]);
    let plan = tiles.prefetch(&vp, 70);
    assert_eq!((plan.capture, plan.evict), (Some(9), vec![14]));
}

#[test]
fn at_equal_distance_the_tile_above_is_freed_first() {
    // The prefetch captures below the view first at equal distance, so freeing the tile below first would undo it:
    // the tile above goes. The view sits inside tile 10 with as many rows above it in the tile as below, so tiles 9
    // and 11 are the same distance from it; the budget holds two tiles, both of them held, and the draw needs tile 10.
    let g = Geometry { cols: 301, rows: 71, cell_w: 8, cell_h: 18 };
    let mut vp = Viewport { g, dpr: 1.0, zoom: 100, doc_h: 3_220_093.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let (t, rows) = (vp.tile_rows() as u64, 70u32);
    assert!(t > rows as u64 && (t - rows as u64) % 2 == 0, "{t} rows a tile");
    vp.view_top = 10 * t + (t - rows as u64) / 2;
    let mut tiles = Tiles::default();
    tiles.reserved = TERMINAL_BUDGET - 2 * vp.tile_bytes();
    assert_eq!(tiles.capacity(&vp), 2);
    tiles.ready.extend([9, 11]);
    let plan = tiles.plan(&vp, rows, FIRST_ROW);
    assert_eq!((plan.capture, plan.evict), (Some(10), vec![9]));
    assert_eq!(tiles.ready, HashSet::from([11]));
}

#[test]
fn a_selection_coming_frees_tiles_even_when_nothing_is_captured() {
    // 2x full width, 18-row tiles: the view at row 100 (tiles 5..=9) and the 7 tiles the budget holds (4..=10) are
    // ready. A selection of 8 MiB comes into view: before its images are sent, the draw (which captures nothing)
    // frees one tile, the farthest from the view (4 and 10 are the same distance: the one above goes), so the tiles
    // and the selection fit; the prefetch then frees nothing more.
    let g = Geometry { cols: 301, rows: 71, cell_w: 16, cell_h: 36 };
    let vp = Viewport { g, dpr: 2.0, zoom: 100, doc_h: 3_220_093.0, view_top: 100, cell_h_pt: None, budget: TERMINAL_BUDGET };
    assert_eq!(vp.tile_rows(), 18);
    let mut tiles = Tiles::default();
    tiles.ready.extend(4..11);
    assert_eq!(tiles.ready.len(), Tiles::default().capacity(&vp));
    tiles.reserved = 8 * 1024 * 1024;
    let plan = tiles.plan(&vp, 70, FIRST_ROW);
    assert_eq!(plan.capture, None);
    assert_eq!(plan.evict, vec![4]);
    assert!(tiles.ready.len() * vp.tile_bytes() + tiles.reserved <= HERDR_PANE_IMAGES);
    assert!(tiles.prefetch(&vp, 70).evict.is_empty());
}

#[test]
fn a_2x_full_width_pane_holds_its_view_two_spare_tiles_and_the_reserve() {
    // The built-in screen: 301 x 71 cells of 16 x 36 device px. With 12 MiB tiles (24 rows of RGB) a view spans 5 of
    // them, 62.4 MB, and the selection's images would overflow herdr's 64 MiB. Tiles are cut so that the view's tiles,
    // two spare ones and the 1 MiB reserve fit; prefetch still has room with that reserve held.
    let g = Geometry { cols: 301, rows: 71, cell_w: 16, cell_h: 36 };
    let mut vp = Viewport { g, dpr: 2.0, zoom: 100, doc_h: 3_220_093.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let t = vp.tile_rows() as u64;
    assert_eq!(t, 18);
    let rows = g.rows as u64 - 1;
    let spans = rows.div_ceil(t) + 1;
    let reserve = STRIP_RESERVE_BYTES;
    assert!((spans + 2) as usize * vp.tile_bytes() + reserve <= HERDR_PANE_IMAGES, "{t} rows a tile");
    assert!(scroll_over(&mut vp, wheel_path(t), reserve) >= 2, "prefetch has room");
}

#[test]
fn selecting_the_whole_view_at_2x_keeps_every_view_tile_ready_within_the_budget() {
    // 70 full lines of the built-in screen's pane, each with an edge inside a cell at both ends: a few small images,
    // far under the reserve, however much of the view is selected
    let g = Geometry { cols: 301, rows: 71, cell_w: 16, cell_h: 36 };
    let mut vp = Viewport { g, dpr: 2.0, zoom: 100, doc_h: 3_220_093.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let rects: Vec<Rect> =
        (0..140).map(|i| Rect { x: 10.3, y: 17.3 + i as f64 * 34.2, w: 4816.0 - 31.7, h: 34.2 }).collect();
    let view = StripView { top: 0, rows: 70, first_screen_row: FIRST_ROW, width: 4816, cell_w: 16, cell_h: 36 };
    let held = overlay::image_bytes(&rects, view);
    assert!(held > 0 && held < STRIP_RESERVE_BYTES / 4, "{held} bytes");
    let t = vp.tile_rows() as u64;
    // the whole view stays ready, and tiles and selection stay within herdr's 64 MiB, along a scroll
    scroll_over(&mut vp, wheel_path(t), held);
}

#[test]
fn lock_queues_relayouts_merging_them_latest_zoom_wins() {
    let mut gate = Gate::default();
    assert!(gate.try_take(Lock::Capture(3)));
    assert_eq!(gate.lock, Lock::Capture(3));
    // while the capture holds the lock, nothing else takes it, and relayout requests merge (decision 5)
    assert!(!gate.try_take(Lock::Pointer) && !gate.try_take(Lock::Capture(4)));
    gate.request_relayout(RelayoutReq { zoom: Some(110), resize: false });
    gate.request_relayout(RelayoutReq { zoom: None, resize: true });
    gate.request_relayout(RelayoutReq { zoom: Some(120), resize: false });
    assert_eq!(gate.relayout, Some(RelayoutReq { zoom: Some(120), resize: true }));
    // the release starts the one merged relayout, which holds the lock in turn
    assert_eq!(gate.release(), Some(Next::Relayout(RelayoutReq { zoom: Some(120), resize: true })));
    assert_eq!((gate.lock, gate.relayout), (Lock::Relayout(RelayoutReq { zoom: Some(120), resize: true }), None));
    assert_eq!(gate.start(), None, "the relayout holds the lock");
    assert_eq!(gate.release(), None);
    assert_eq!(gate.lock, Lock::Free);
}

#[test]
fn released_lock_starts_relayout_before_shot() {
    let mut gate = Gate::default();
    assert!(gate.try_take(Lock::Pointer));
    gate.request_shot();
    gate.request_relayout(RelayoutReq { zoom: Some(90), resize: false });
    assert_eq!(gate.release(), Some(Next::Relayout(RelayoutReq { zoom: Some(90), resize: false })));
    assert_eq!(gate.release(), Some(Next::Shot));
    assert_eq!(gate.lock, Lock::Shot);
    assert_eq!(gate.release(), None);
    // captures and pointer jobs resume after
    assert!(gate.try_take(Lock::Capture(0)));
    assert_eq!(gate.release(), None);
    // with nothing held, a waiting shot goes before a capture or a pointer job; `start` starts it, once
    gate.request_shot();
    assert!(!gate.try_take(Lock::Capture(1)) && !gate.try_take(Lock::Pointer));
    assert!(!gate.try_take(Lock::Shot), "a shot is asked for and started, not taken");
    assert_eq!(gate.start(), Some(Next::Shot));
    assert_eq!((gate.lock, gate.shots), (Lock::Shot, 0));
    assert_eq!(gate.start(), None, "held");
    // captures and pointer scripts wait while the screenshot holds the lock
    assert!(!gate.try_take(Lock::Capture(1)) && !gate.try_take(Lock::Pointer));
    assert_eq!(gate.release(), None, "one request, one screenshot");
    assert_eq!(gate.lock, Lock::Free);
    // the same for a relayout asked for while nothing holds the lock
    gate.request_relayout(RelayoutReq { zoom: None, resize: true });
    assert!(!gate.try_take(Lock::Relayout(RelayoutReq { zoom: None, resize: true })));
    assert_eq!(gate.start(), Some(Next::Relayout(RelayoutReq { zoom: None, resize: true })));
    assert_eq!(gate.release(), None, "one request, one relayout");
    assert_eq!(gate.start(), None, "nothing waits");
}

#[test]
fn two_shots_requested_while_locked_both_run() {
    // a screenshot waits its turn (decision 5): two `s` presses during a capture take two screenshots, as today
    let mut gate = Gate::default();
    assert!(gate.try_take(Lock::Capture(0)));
    gate.request_shot();
    gate.request_shot();
    assert_eq!(gate.release(), Some(Next::Shot));
    assert_eq!(gate.release(), Some(Next::Shot));
    assert_eq!(gate.release(), None);
    assert_eq!((gate.lock, gate.shots), (Lock::Free, 0));
}

#[test]
fn jobs_coalesce_hover_and_extend() {
    let mut p = Pointer::new(500.0);
    p.push(Job::Hover { x: 1.0, y: 1.0 });
    p.push(Job::Sel(SelOp::Press { x: 1.0, y: 1.0 }));
    p.push(Job::Hover { x: 2.0, y: 2.0 });
    // a newer hover replaces the one still waiting, wherever it stood
    assert_eq!(p.jobs.iter().filter(|j| matches!(j, Job::Hover { .. })).count(), 1);
    assert_eq!(p.jobs.back(), Some(&Job::Hover { x: 2.0, y: 2.0 }));
    // a drag's newer point replaces one waiting at the back only
    p.push(Job::Sel(SelOp::Extend { x: 3.0, y: 3.0 }));
    p.push(Job::Sel(SelOp::Extend { x: 4.0, y: 4.0 }));
    assert_eq!(p.jobs.back(), Some(&Job::Sel(SelOp::Extend { x: 4.0, y: 4.0 })));
    assert_eq!(p.jobs.len(), 3);
    p.push(Job::Click { x: 5.0, y: 5.0 });
    p.push(Job::Sel(SelOp::Extend { x: 6.0, y: 6.0 }));
    assert_eq!(p.jobs.len(), 5, "an extend behind a click waits its turn");
    // first in, first out
    assert_eq!(p.next(), Some(Job::Sel(SelOp::Press { x: 1.0, y: 1.0 })));
    // the bar's tooltips take over from the status row: a waiting hover goes, the others keep their order
    let mut p = Pointer::new(500.0);
    p.push(Job::Click { x: 1.0, y: 1.0 });
    p.push(Job::Hover { x: 2.0, y: 2.0 });
    p.push(Job::Sel(SelOp::Text));
    p.drop_hover();
    assert_eq!(p.jobs, [Job::Click { x: 1.0, y: 1.0 }, Job::Sel(SelOp::Text)]);
}

#[test]
fn selection_survives_a_refresh() {
    let r = |y: f64| Rect { x: 0.0, y, w: 10.0, h: 20.0 };
    let mut sel = Selection::default();
    assert!(!sel.has && !sel.begin_refresh(), "no selection: nothing to ask for again");
    sel.set_rects(vec![r(0.0)]);
    assert!(sel.has);
    // a relayout: the rectangles are asked for again and not drawn meanwhile, but the selection is still there
    // (decision 6), so Esc or a click can clear it
    assert!(sel.begin_refresh());
    assert!(sel.rects.is_empty() && sel.has);
    sel.set_rects(vec![r(40.0)]);
    assert_eq!((sel.rects.len(), sel.has), (1, true));
    // cleared during a refresh
    assert!(sel.begin_refresh());
    sel.clear();
    assert!(!sel.has && sel.rects.is_empty());
    // a reply with no rectangles is no selection
    sel.set_rects(vec![r(0.0)]);
    sel.set_rects(Vec::new());
    assert!(!sel.has);
}

#[test]
fn history_push_pop_places() {
    let item = |p: &str| Item { label: p.into(), path: Some(PathBuf::from(p)), url: None, line: None };
    let mut h = History::default();
    assert!(h.is_empty() && h.pop().is_none());
    h.push(Place { item: item("/a.md"), mode: Mode::Rendered, top: 12 });
    h.push(Place { item: item("/b.rs"), mode: Mode::Source, top: 300 });
    assert!(!h.is_empty());
    assert_eq!(h.pop(), Some(Place { item: item("/b.rs"), mode: Mode::Source, top: 300 }));
    assert_eq!(h.pop(), Some(Place { item: item("/a.md"), mode: Mode::Rendered, top: 12 }));
    assert!(h.is_empty());
}

#[test]
fn begin_load_moves_the_marker_on() {
    let mut doc = Document::new(PathBuf::from("/tmp/session"));
    assert_eq!((doc.marker, doc.loaded, doc.title.as_str()), (0, false, "peek"));
    assert_eq!(doc.begin_load(), 1);
    assert_eq!(doc.begin_load(), 2);
    assert_eq!(doc.marker, 2);
}

#[test]
fn theme_waiters_run_once_the_query_is_done() {
    // today's ask_terminal and finish_asking: a query in flight takes later waiters along; all come back once, when
    // the theme is built
    let mut theme = ThemeState::new(true);
    let reload = |token: u64| AfterAsk::Reload { place: None, token: Some(token) };
    let id = theme.ask(Some(reload(1))).expect("a new query");
    assert_eq!(theme.ask(Some(reload(2))), None, "joins the one in flight");
    assert!(theme.finish(None).is_none(), "neither fonts nor colours yet");
    let built = theme.finish(Some(id)).expect("the deadline ends it");
    assert_eq!(built.answered, 0);
    assert_eq!(built.waiters, vec![reload(1), reload(2)]);
    assert!(theme.theme.dark, "no background answered: the system's appearance decides");
    // late fonts fold into the theme built without them
    theme.fonts(id, vec!["Jetendard".into()]);
    assert_eq!(theme.theme.code_fonts, vec!["Jetendard".to_string()]);
}

#[test]
fn choices_stand_while_they_hold_items() {
    let mut choices = Choices::default();
    assert!(!choices.standing());
    choices.items = vec![Item { label: "a".into(), path: None, url: None, line: None }];
    assert!(choices.standing());
    choices.items.clear();
    assert!(!choices.standing());
}

#[test]
fn esc_or_click_clears_a_selection_with_rectangles() {
    let mut sel = Selection::default();
    assert_eq!(sel.clear_job(), None, "no selection: nothing to clear");
    sel.set_rects(vec![Rect { x: 0.0, y: 0.0, w: 10.0, h: 20.0 }]);
    assert_eq!(sel.clear_job(), Some(Job::Sel(SelOp::Clear)));
}

#[test]
fn document_names_the_shown_file() {
    let mut doc = Document::new(PathBuf::from("/tmp/session"));
    assert_eq!(doc.file_name("page"), "page", "no item: the fallback");
    let path = Some(PathBuf::from("/home/me/notes/plan.md"));
    doc.item = Some(Item { label: "~/notes/plan.md".into(), path, url: None, line: None });
    assert_eq!(doc.file_name("page"), "plan.md");
    let url = "https://github.com/o/r/pull/7";
    doc.item = Some(Item { label: url.into(), path: None, url: Some(url.into()), line: None });
    assert_eq!(doc.file_name(""), "7", "a link: the last part of its address, as the screenshot names it today");
}

#[test]
fn place_current_is_the_reading_position() {
    let mut doc = Document::new(PathBuf::from("/tmp/session"));
    let vp = viewport(5000.0, 42);
    assert_eq!(Place::current(&doc, &vp), None, "nothing shown: no place");
    let item = Item { label: "/a.rs".into(), path: Some(PathBuf::from("/a.rs")), url: None, line: None };
    doc.item = Some(item.clone());
    doc.mode = Mode::Source;
    assert_eq!(Place::current(&doc, &vp), Some(Place { item, mode: Mode::Source, top: 42 }));
}

#[test]
fn a_page_moves_marker_and_generation_a_relayout_only_the_generation() {
    let mut doc = Document::new(PathBuf::from("/tmp/session"));
    let mut tiles = Tiles::default();
    tiles.ready.insert(3);
    assert_eq!(peek::core::begin_page(&mut doc, &mut tiles), 1);
    assert_eq!((doc.marker, tiles.generation), (1, 1));
    assert!(tiles.ready.is_empty(), "no tile of the old page is reused");
    tiles.ready.insert(0);
    tiles.invalidate();
    assert_eq!((doc.marker, tiles.generation), (1, 2), "a relayout keeps the load's marker");
    assert!(tiles.ready.is_empty());
}

#[test]
fn resize_during_capture_waits_for_the_lock() {
    // decision 5: a resize (or a zoom) takes the lock too; asked for while a capture holds it, it starts on release
    let mut gate = Gate::default();
    assert!(gate.try_take(Lock::Capture(2)));
    gate.request_relayout(RelayoutReq { zoom: None, resize: true });
    assert_eq!(gate.start(), None, "the capture holds the lock");
    assert_eq!(gate.lock, Lock::Capture(2));
    let req = RelayoutReq { zoom: None, resize: true };
    assert_eq!(gate.release(), Some(Next::Relayout(req)));
    assert_eq!(gate.lock, Lock::Relayout(req));
    // the relayout holds it from its scroll-and-anchor to its restore: captures and pointer scripts wait
    assert!(!gate.try_take(Lock::Capture(0)) && !gate.try_take(Lock::Pointer));
    assert_eq!(gate.release(), None);
}

#[test]
fn a_pointer_script_holds_the_lock_for_captures_and_screenshots() {
    // decision 5: a pointer script scrolls the web view for its eval, so a capture and a screenshot wait for it
    // (on main only a capture or a screenshot held the view)
    let mut gate = Gate::default();
    assert!(gate.try_take(Lock::Pointer));
    assert!(!gate.try_take(Lock::Capture(0)), "a capture waits for the pointer script");
    gate.request_shot();
    assert_eq!(gate.start(), None, "so does a screenshot");
    assert_eq!(gate.release(), Some(Next::Shot));
    assert_eq!(gate.release(), None);
    assert!(gate.try_take(Lock::Capture(0)));
}

#[test]
fn a_waiting_relayout_or_screenshot_goes_before_the_next_capture_or_pointer_script() {
    // decision 5: on main a polling screenshot could lose the race to a capture started from the previous capture's
    // callback; now what waits starts on the release, before the capture or pointer script tried next
    let mut gate = Gate::default();
    assert!(gate.try_take(Lock::Capture(0)));
    gate.request_shot();
    assert_eq!(gate.release(), Some(Next::Shot), "the release itself starts the screenshot");
    assert!(!gate.try_take(Lock::Capture(1)) && !gate.try_take(Lock::Pointer));
    assert_eq!(gate.release(), None);
    assert!(gate.try_take(Lock::Pointer));
    gate.request_relayout(RelayoutReq { zoom: Some(110), resize: false });
    assert_eq!(gate.release(), Some(Next::Relayout(RelayoutReq { zoom: Some(110), resize: false })));
    assert!(!gate.try_take(Lock::Capture(1)) && !gate.try_take(Lock::Pointer));
}

#[test]
fn zoom_presses_step_from_the_zoom_last_asked_for() {
    // `+` three times quickly: each press steps from the zoom asked for last (waiting, else running), not from the
    // viewport's, which changes only when the relayout applies it; the presses merge, the latest zoom wins
    let mut gate = Gate::default();
    assert_eq!(gate.zoom_asked(), None);
    gate.request_relayout(RelayoutReq { zoom: Some(110), resize: false });
    assert_eq!(gate.start(), Some(Next::Relayout(RelayoutReq { zoom: Some(110), resize: false })));
    assert_eq!(gate.zoom_asked(), Some(110), "the running relayout's");
    gate.request_relayout(RelayoutReq { zoom: Some(120), resize: false });
    assert_eq!(gate.zoom_asked(), Some(120), "the waiting one's");
    gate.request_relayout(RelayoutReq { zoom: Some(130), resize: false });
    gate.request_relayout(RelayoutReq { zoom: None, resize: true });
    assert_eq!(gate.zoom_asked(), Some(130), "a resize keeps the zoom asked for");
    assert_eq!(gate.release(), Some(Next::Relayout(RelayoutReq { zoom: Some(130), resize: true })));
    assert_eq!(gate.release(), None);
    assert_eq!(gate.zoom_asked(), None, "applied: the viewport's zoom is the one");
}

#[test]
fn zoom_and_its_scale_change_together() {
    // decision 3: the viewport's zoom changes only in the step that also gives the web view its zoom, when the
    // relayout applies it; until then every conversion uses the zoom the page still has
    let mut gate = Gate::default();
    let mut vp = viewport(5000.0, 10);
    let at_100 = vp.css_scale();
    gate.request_relayout(RelayoutReq { zoom: Some(150), resize: false });
    let Some(Next::Relayout(req)) = gate.start() else { panic!("the relayout starts on a free lock") };
    assert_eq!((vp.zoom, vp.css_scale()), (100, at_100), "asked for and started: the page is still at 100 %");
    assert_eq!(req.apply_zoom(&mut vp), Some(150), "the web view's zoom, from the same step");
    assert_eq!(vp.zoom, 150);
    assert_eq!(vp.css_scale(), Viewport { zoom: 150, ..viewport(5000.0, 10) }.css_scale());
    assert_ne!(vp.css_scale(), at_100);
    // a resize alone changes no zoom
    assert_eq!(RelayoutReq { zoom: None, resize: true }.apply_zoom(&mut vp), None);
    assert_eq!(vp.zoom, 150);
}

#[test]
fn esc_during_refresh_clears_the_selection() {
    // decision 6: while the rectangles are asked for again after a relayout, the selection is still there, so Esc or
    // a click clears it (on main the emptied list read as "no selection" and they did nothing)
    let mut sel = Selection::default();
    sel.set_rects(vec![Rect { x: 0.0, y: 0.0, w: 10.0, h: 20.0 }]);
    assert!(sel.begin_refresh(), "the rectangles are asked for again");
    assert_eq!(sel.clear_job(), Some(Job::Sel(SelOp::Clear)));
    // a second relayout before the answer asks again too
    assert!(sel.begin_refresh());
    // the clear's answer (no rectangles) ends the selection: nothing left to clear
    sel.set_rects(Vec::new());
    assert_eq!(sel.clear_job(), None);
}

#[test]
fn choice_list_clears_the_selection() {
    // decision 7: the list covers the page, so nothing the pointer did on it stands, the selection included (on main
    // the list dropped the pointer scripts and the status row but kept the selection)
    let mut choices = Choices::default();
    let mut doc = Document::new(PathBuf::from("/tmp/session"));
    let mut tiles = Tiles::default();
    let mut pointer = Pointer::new(500.0);
    let mut last = LastRow::default();
    let mut sel = Selection::default();
    doc.loaded = true;
    pointer.push(Job::Hover { x: 1.0, y: 1.0 });
    last.status = Some("#top".into());
    sel.set_rects(vec![Rect { x: 0.0, y: 0.0, w: 10.0, h: 20.0 }]);
    let item = |p: &str| Item { label: p.into(), path: Some(PathBuf::from(p)), url: None, line: None };
    let items = vec![item("/a.md"), item("/b.md")];
    choices::show(items, &mut choices, &mut doc, &mut tiles, &mut pointer, &mut last, &mut sel);
    assert!(choices.standing());
    assert_eq!((doc.loaded, doc.title.as_str()), (false, "Choose a file"), "the list takes the page's place");
    assert!(pointer.jobs.is_empty() && last.status.is_none());
    assert!(!sel.has && sel.rects.is_empty() && sel.clear_job().is_none());
}

#[test]
fn choice_list_moves_the_load_epoch_on() {
    // decision 8: showing the list starts a new page epoch (`core::begin_page`), so a load or a relayout begun for the
    // old page finds its marker stale and leaves the list alone; a fetch and a start-up retry carry the open token
    // (`Document.asked`) instead, which the list moves too (`a_later_open_or_the_list_makes_a_pending_open_stale`)
    let mut choices = Choices::default();
    let mut doc = Document::new(PathBuf::from("/tmp/session"));
    let mut tiles = Tiles::default();
    let mut pointer = Pointer::new(500.0);
    let mut last = LastRow::default();
    let mut sel = Selection::default();
    let in_flight = peek::core::begin_page(&mut doc, &mut tiles);
    tiles.ready.insert(0);
    let generation = tiles.generation;
    let item = |p: &str| Item { label: p.into(), path: Some(PathBuf::from(p)), url: None, line: None };
    let items = vec![item("/a.md"), item("/b.md")];
    choices::show(items, &mut choices, &mut doc, &mut tiles, &mut pointer, &mut last, &mut sel);
    assert_ne!(doc.marker, in_flight, "the load under way is stale");
    assert_ne!(tiles.generation, generation, "and so is any capture of the old page");
    assert!(tiles.ready.is_empty());
    assert!(choices.standing() && !doc.loaded);
}

#[test]
fn opening_any_page_clears_the_choice_list() {
    // decision 9: every way a page opens ends the list. On main `r` on a link page under the list fetched again without
    // `open_now`, so the list stayed: pointer scripts stayed blocked and the digits followed the old list
    let item = |p: &str| Item { label: p.into(), path: Some(PathBuf::from(p)), url: None, line: None };
    let mut choices = Choices { items: vec![item("/a.md"), item("/b.md")] };
    let mut doc = Document::new(PathBuf::from("/tmp/session"));
    choices::page_opens(&mut choices, &mut doc, Some(40));
    assert!(!choices.standing());
    assert_eq!(doc.keep_top, Some(40), "the view goes back there once the page is loaded");
    choices.items = vec![item("/a.md"), item("/b.md")];
    choices::page_opens(&mut choices, &mut doc, None);
    assert!(!choices.standing() && doc.keep_top.is_none());
}

#[test]
fn a_later_open_or_the_list_makes_a_pending_open_stale() {
    // decision 8 rests on this token, not on the load marker: two opens can be pending in one page epoch (each waiting
    // for the cell size, or each fetching a link). The one asked for last wins, whichever finishes first, and the list
    // ends both. The marker cannot do it: it moves when a load starts, so the first open to load would drop the later
    // one, and moving it at the request would stale the shown page's pointer replies during a link's reload.
    let mut doc = Document::new(PathBuf::from("/tmp/session"));
    let first = doc.begin_open();
    let second = doc.begin_open();
    assert_ne!(first, second);
    assert_eq!(doc.asked, second, "the earlier open is stale, the later one current");
    let marker = doc.marker;
    let mut tiles = Tiles::default();
    peek::core::begin_page(&mut doc, &mut tiles);
    assert_eq!(doc.asked, second, "a load starting does not stale the open asked for last");
    assert_ne!(doc.marker, marker);
    let (mut choices, mut pointer, mut last, mut sel) =
        (Choices::default(), Pointer::new(500.0), LastRow::default(), Selection::default());
    let item = |p: &str| Item { label: p.into(), path: Some(PathBuf::from(p)), url: None, line: None };
    let items = vec![item("/a.md"), item("/b.md")];
    choices::show(items, &mut choices, &mut doc, &mut tiles, &mut pointer, &mut last, &mut sel);
    assert_ne!(doc.asked, second, "the list ends the open still pending");
}

#[test]
fn a_zoom_under_the_list_merges_with_the_relayout_still_waiting() {
    // the gate's merge, which a relayout already waiting when the list shows relies on (decision 8's second rule): a
    // relayout to 110 % waits behind a capture; a second zoom request steps from the zoom asked for (120 %) and merges,
    // so the one relayout applies 120 %, the zoom the preference holds. (Since the final review, `+` under the list
    // itself does nothing, as on main: `a_zoom_under_the_list_does_nothing`.)
    let mut gate = Gate::default();
    let mut vp = viewport(5000.0, 10);
    assert!(gate.try_take(Lock::Capture(0)));
    gate.request_relayout(RelayoutReq { zoom: Some(110), resize: false });
    let under_the_list = gate.zoom_asked().unwrap_or(vp.zoom) + 10;
    assert_eq!(under_the_list, 120);
    gate.request_relayout(RelayoutReq { zoom: Some(under_the_list), resize: false });
    let Some(Next::Relayout(req)) = gate.release() else { panic!("the capture's release starts the relayout") };
    assert_eq!(req.apply_zoom(&mut vp), Some(120), "one relayout, the latest zoom");
    assert_eq!(vp.zoom, 120);
    assert_eq!(gate.release(), None);
}

#[test]
fn every_take_of_the_lock_is_a_new_hold() {
    let mut gate = Gate::default();
    assert!(gate.try_take(Lock::Pointer));
    let first = gate.hold;
    assert!(gate.holds(first));
    // a relayout waiting when the script lets go starts under a hold of its own
    let req = RelayoutReq { zoom: None, resize: true };
    gate.request_relayout(req);
    assert_eq!(gate.release(), Some(Next::Relayout(req)));
    let second = gate.hold;
    assert!(second != first && gate.holds(second) && !gate.holds(first));
    // released, no hold has it; a screenshot then takes a third
    assert_eq!(gate.release(), None);
    assert!(!gate.holds(second));
    gate.request_shot();
    assert_eq!(gate.start(), Some(Next::Shot));
    assert!(gate.hold != second && gate.holds(gate.hold));
}
