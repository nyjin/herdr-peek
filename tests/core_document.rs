//! The document in core (`core::Viewer`): opening and loading a page, drawing and capturing its tiles, scrolling,
//! the relayout after a zoom or a resize, the screenshot, the colour query and the choice list, as
//! `src/mac/viewer.rs` did them at the base of Task 11. Each test feeds events (answers, timers, measures) and checks
//! the effects and the state, at page zoom 150 % in a 120 x 40 pane of 10 x 20 px cells at dpr 2.
mod common;

use common::Temp;
use peek::base::ansi;
use peek::base::geom::{self, Geometry, Viewport, TERMINAL_BUDGET};
use peek::base::input::{Key, Mouse, MouseKind};
use peek::base::model::{Action, Item, Mode, ViewState};
use peek::base::platform::{CopyError, LocalTime, Payload, Sink};
use peek::core::ext::jobs::NUDGE_JS;
use peek::core::lock::{Lock, RelayoutReq};
use peek::core::{AfterTile, Effect, Event, Fallback, Measure, OpenAsk, Reading, Relayout, Reply, Timer, Viewer};
use peek::services::renderers::{self, renderer, Kind};
use peek::services::{diagrams, page, script};
use serde_json::Value;
use std::path::{Path, PathBuf};

const G: Geometry = Geometry { cols: 120, rows: 40, cell_w: 10, cell_h: 20 };
const TIME: LocalTime = LocalTime { year: 2026, month: 11, day: 22, hour: 1, minute: 2, second: 3 };

/// A session folder (`pages/`, `screenshots/`) and a document, `doc.md`, in a temporary folder.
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

fn item_at(path: &Path) -> Item {
    Item { label: path.display().to_string(), path: Some(path.to_path_buf()), line: None }
}

/// Nothing shown yet.
fn viewer(e: &Env) -> Viewer {
    let vp = Viewport { g: G, dpr: 2.0, zoom: 150, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    Viewer::new(vp, e.base.clone(), 500.0, false)
}

/// `doc.md` shown (page load 1), 4000 CSS px tall (600 rows), at its top, with every tile captured.
fn shown(e: &Env) -> Viewer {
    let mut v = viewer(e);
    v.vp.doc_h = 4000.0;
    v.doc.item = Some(item_at(&e.doc));
    v.doc.title = "doc.md".into();
    peek::core::begin_page(&mut v.doc, &mut v.tiles);
    v.doc.loaded = true;
    v.tiles.ready.extend(0..5);
    v
}

fn reading(size: Geometry) -> Reading {
    Reading { size, pixels_known: true, time: TIME }
}

/// The viewer-log lines among `fx`.
fn logs(fx: &[Effect]) -> Vec<Value> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Log(line, _) => Some(line.clone()),
            _ => None,
        })
        .collect()
}

/// The log line for event `ev` among `fx`.
fn logged(fx: &[Effect], ev: &str) -> Option<Value> {
    logs(fx).into_iter().find(|l| l["ev"] == ev)
}

/// `fx` without the log lines.
fn quiet(fx: Vec<Effect>) -> Vec<Effect> {
    fx.into_iter().filter(|e| !matches!(e, Effect::Log(..))).collect()
}

/// The script among `fx` whose reply matches `want`, with that reply.
fn eval_for(fx: &[Effect], want: impl Fn(&Reply) -> bool) -> (String, Reply) {
    fx.iter()
        .find_map(|e| match e {
            Effect::Eval(js, r) if want(r) => Some((js.clone(), r.clone())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no such script in {fx:?}"))
}

/// The snapshot among `fx`: its rectangle, output size, sink and reply.
fn snapshot_in(fx: &[Effect]) -> ([f64; 4], (u32, u32), Sink, Reply) {
    fx.iter()
        .find_map(|e| match e {
            Effect::Snapshot { rect, out, sink, reply, .. } => Some((*rect, *out, sink.clone(), reply.clone())),
            _ => None,
        })
        .unwrap_or_else(|| panic!("no snapshot in {fx:?}"))
}

/// The choice list: `doc.md` and `/b.md`.
fn listed(e: &Env) -> ViewState {
    ViewState { seq: 1, items: vec![item_at(&e.doc), item_at(Path::new("/b.md"))], mode: Mode::Rendered, command: None }
}

/// The colour query `id` asked: the query written, the fonts read, its deadline in 300 ms.
fn asks(id: u64) -> Vec<Effect> {
    vec![Effect::Write(ansi::color_query()), Effect::ReadFonts(id), Effect::After(300, Timer::AskDeadline { id })]
}

/// Open `item` (a file) through the real path, answer the measure and the load at once: the effects of the ready
/// answer, which says the page is 4000 CSS px tall.
fn load(v: &mut Viewer, item: Item, keep_top: Option<u64>) -> Vec<Effect> {
    let fx = v.open(item, Mode::Rendered, keep_top);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(G), 1.0);
    let Some(Effect::Load { marker, .. }) = fx.last() else { panic!("{fx:?}") };
    let marker = *marker;
    assert_eq!(v.load_started(marker, Ok(()), 2.0), vec![Effect::Eval(script::ready(marker), Reply::Ready { marker })]);
    v.replied(Reply::Ready { marker }, Some("[true,4000,0]".into()), 3.0)
}

/// Answer the capture `fx` started: the scroll probe where it was sent, then the snapshot with pixels. The effects
/// of the snapshot's answer.
fn finish_capture(v: &mut Viewer, fx: &[Effect], now: f64) -> Vec<Effect> {
    let (_, probe) = eval_for(fx, |r| matches!(r, Reply::TileProbe { .. }));
    let Reply::TileProbe { top_css, .. } = probe else { unreachable!() };
    let fx = v.replied(probe, Some(top_css.to_string()), now);
    let (_, (w, h), _, tile) = snapshot_in(&fx);
    v.snapshotted(tile, Ok(Payload::Shm { name: "peek-shm".into(), w, h }), now)
}

#[test]
fn load_draws_captures_and_transmits() {
    let e = env();
    let mut v = viewer(&e);
    let doc = item_at(&e.doc);
    // the open waits for the pane's measure, then builds the page, writes its file and loads it
    let fx = v.open(doc.clone(), Mode::Rendered, None);
    let ask = OpenAsk { item: doc.clone(), mode: Mode::Rendered, keep_top: None, token: 1, tries: 0 };
    assert_eq!(fx, vec![Effect::Measure(Measure::Open(ask.clone()))]);
    let fx = v.measured(Measure::Open(ask), reading(G), 10.0);
    assert_eq!(fx[0], Effect::Watch(Some(e.doc.clone())), "the shown file is watched");
    assert!(fx.iter().any(|x| matches!(x, Effect::Write(s) if s.contains("Loading doc.md ..."))), "{fx:?}");
    let file = e.base.join("pages").join("1.html");
    assert_eq!(fx.last(), Some(&Effect::Load { url: page::page_url(&file, 1), marker: 1 }));
    assert!(std::fs::read_to_string(&file).unwrap().contains("some text"));
    assert!(!v.doc.loaded);
    // the web view took the load: the page is polled until it is ready, every 3 ms
    assert_eq!(v.load_started(1, Ok(()), 11.0), vec![Effect::Eval(script::ready(1), Reply::Ready { marker: 1 })]);
    assert_eq!(v.replied(Reply::Ready { marker: 1 }, Some("[false,0,0]".into()), 12.0), vec![Effect::After(
        3,
        Timer::Ready { marker: 1 }
    )]);
    let poll = Effect::Eval(script::ready(1), Reply::Ready { marker: 1 });
    assert_eq!(v.timer(Timer::Ready { marker: 1 }, 15.0), vec![poll]);
    // ready: the page is drawn, its first tile missing, so it is captured, holding the lock; late images are watched
    let fx = v.replied(Reply::Ready { marker: 1 }, Some("[true,4000,0]".into()), 20.0);
    assert!(v.doc.loaded);
    assert_eq!((v.vp.doc_h, v.vp.view_top), (4000.0, 0));
    assert_eq!(logged(&fx, "loaded").unwrap()["doc_h"], 4000.0);
    let (js, probe) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { .. }));
    assert_eq!(js, script::scroll_probe(0.0));
    let Reply::TileProbe { hold, generation, tile: 0, then: AfterTile::Draw(t), t0, .. } = probe.clone() else {
        panic!("{probe:?}")
    };
    assert_eq!((t, t0, v.gate.lock), (20.0, 20.0, Lock::Capture(0)));
    let images = Reply::Images { marker: 1, tries: 0, had_pending: false };
    assert_eq!(fx.last(), Some(&Effect::Eval(script::images_pending(), images)));
    // the probe's answer: a snapshot of the band, a tile tall, at the top of the view
    let fx = v.replied(probe, Some("0".into()), 25.0);
    let (w_pt, tile_h_pt) = v.vp.frame_pt();
    let (rect, out, sink, tile) = snapshot_in(&fx);
    assert_eq!(rect, [0.0, 0.0, w_pt, tile_h_pt]);
    assert_eq!(out, (1200, v.vp.tile_rows() * 20));
    assert_eq!(sink, Sink::Tile);
    // the snapshot is the capture's next step, under a hold of its own
    assert_ne!(v.gate.hold, hold);
    assert_eq!(tile, Reply::Tile { hold: v.gate.hold, generation, tile: 0, then: AfterTile::Draw(20.0), t0: 20.0 });
    // the pixels: transmitted under the tile's image id, the lock let go, and the view placed
    let payload = Payload::Shm { name: "peek-shm".into(), w: out.0, h: out.1 };
    let fx = v.snapshotted(tile, Ok(payload.clone()), 30.0);
    assert_eq!(fx[0], Effect::Transmit(geom::image_id(generation, 0), payload));
    assert_eq!(logged(&fx, "capture").unwrap()["tile"], 0);
    let draw = logged(&fx, "draw").unwrap();
    assert_eq!((draw["top"].as_u64(), draw["tiles"].as_u64()), (Some(0), Some(1)));
    assert_eq!(fx.last(), Some(&Effect::After(40, Timer::Prefetch)));
    assert!(v.tiles.ready.contains(&0));
    assert_eq!(v.gate.lock, Lock::Free);
}

#[test]
fn a_scroll_that_stops_short_moves_the_band_down() {
    // tile 1's top is 1160 CSS px (174-row tiles of 20 px at 3 px a CSS px, 6.67 CSS px a row); the view stops a third
    // of a CSS px short: the band starts a third of a CSS px (half a point at 150 %) below the view's top, and the
    // slack keeps the rest of the tile in view
    let e = env();
    let mut v = shown(&e);
    v.tiles.ready.clear();
    v.vp.view_top = 200;
    let fx = v.draw(5.0, 5.0);
    let (js, probe) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { tile: 1, .. }));
    let top_css = v.vp.tile_top_css(1);
    assert_eq!(js, script::scroll_probe(top_css));
    let stopped = top_css - 1.0 / 3.0;
    let fx = v.replied(probe, Some(stopped.to_string()), 6.0);
    let (w_pt, tile_h_pt) = v.vp.frame_pt();
    let band = geom::band(top_css, stopped, 1.5, tile_h_pt + geom::slack(1.5), None);
    assert!((band.offset_pt - 0.5).abs() < 1e-9, "{band:?}");
    assert_eq!(snapshot_in(&fx).0, [0.0, band.offset_pt, w_pt, band.height_pt]);
    assert_eq!(band.height_pt, tile_h_pt);
}

#[test]
fn stale_tile_payload_is_discarded() {
    // a new page starts loading while a capture of the old one is in flight (Review Focus 1 and 2): its pixels are
    // freed, never transmitted, and the lock is let go
    let e = env();
    let mut v = viewer(&e);
    let fx = load(&mut v, item_at(&e.doc), None);
    let (_, probe) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { .. }));
    let fx = v.replied(probe, Some("0".into()), 4.0);
    let (_, (w, h), _, tile) = snapshot_in(&fx);
    std::fs::write(&e.doc, "# Doc\n\nchanged\n").unwrap();
    let fx = v.file_changed(&e.doc);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(G), 5.0);
    assert!(matches!(fx.last(), Some(Effect::Load { marker: 2, .. })), "{fx:?}");
    let payload = Payload::Shm { name: "peek-shm".into(), w, h };
    let fx = v.snapshotted(tile, Ok(payload.clone()), 6.0);
    assert_eq!(fx[0], Effect::Discard(payload));
    assert!(!fx.iter().any(|x| matches!(x, Effect::Transmit(..) | Effect::Write(_))), "{fx:?}");
    assert!(v.tiles.ready.is_empty());
    assert_eq!(v.gate.lock, Lock::Free);
    // the old page's ready poll and late-image watch are dropped too: nothing writes over the new page
    assert_eq!(v.replied(Reply::Ready { marker: 1 }, Some("[false,0,0]".into()), 40_000.0), vec![]);
    let images = Reply::Images { marker: 1, tries: 0, had_pending: true };
    assert_eq!(v.replied(images, Some("0".into()), 7.0), vec![]);
}

#[test]
fn failed_snapshot_releases_the_lock_and_queued_work_runs() {
    let e = env();
    let mut v = shown(&e);
    v.tiles.ready.clear();
    let fx = v.draw(1.0, 1.0);
    let (_, probe) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { .. }));
    // a probe that answers nothing: the band is taken where the view was asked to go
    let fx = v.replied(probe, None, 2.0);
    let (rect, _, _, tile) = snapshot_in(&fx);
    assert_eq!(rect[1], 0.0);
    // a resize and a screenshot wait in the lock meanwhile
    assert_eq!(v.resized(3.0), vec![]);
    assert_eq!(v.screenshot(1.0), vec![]);
    assert_eq!((v.gate.relayout, v.gate.shots), (Some(RelayoutReq { zoom: None, resize: true }), 1));
    // the snapshot fails: its cause is logged, the lock goes, and the relayout starts; the screenshot waits for it
    let fx = v.snapshotted(tile, Err("no image".into()), 4.0);
    let error = logged(&fx, "error").unwrap();
    assert_eq!((error["what"].as_str(), error["error"].as_str()), (Some("capture"), Some("no image")));
    let (js, anchor) = eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    assert_eq!(js, script::scroll_anchor(0.0));
    let Reply::ScrollAnchor(r) = anchor else { unreachable!() };
    assert_eq!((r.req, r.fallback), (RelayoutReq { zoom: None, resize: true }, Fallback::Scale { top: 0, rows: 600 }));
    assert_eq!(v.gate.lock, Lock::Relayout(RelayoutReq { zoom: None, resize: true }));
    assert_eq!(v.gate.shots, 1);
    assert!(v.tiles.ready.is_empty() && v.tiles.dirty, "the draw waits for the relayout");
}

#[test]
fn wheel_stops_at_the_last_row_owner() {
    // 600 rows, 39 below row 1: the last view top is 561; the status row does not count, a toast's row does
    let e = env();
    let mut v = shown(&e);
    let wheel = |v: &mut Viewer, n: usize| {
        for _ in 0..n {
            v.on_mouse(Mouse { kind: MouseKind::WheelDown, button: 65, col: 60, row: 20 }, 1.0, 1.0);
        }
    };
    wheel(&mut v, 300);
    assert_eq!(v.vp.view_top, 561);
    v.last.status = Some("https://example.com".into());
    wheel(&mut v, 1);
    assert_eq!(v.vp.view_top, 561);
    v.toast("\u{25cf} Copied to clipboard".into(), 2.0);
    wheel(&mut v, 1);
    assert_eq!(v.vp.view_top, 562);
    // and back up to the top, a notch at a time
    let fx = v.on_mouse(Mouse { kind: MouseKind::WheelUp, button: 64, col: 60, row: 20 }, 3.0, 3.0);
    assert_eq!(v.vp.view_top, 559);
    assert_eq!(logged(&fx, "draw").unwrap()["top"], 559);
}

#[test]
fn key_driven_work_counts_from_when_the_key_is_handled() {
    // as on base: a capture's and a relayout's start, and a find's, are the time the main loop handles the key (15);
    // only a draw's `key_to_written` counts from when the key was read (10)
    let e = env();
    let mut v = shown(&e);
    v.tiles.ready.clear();
    let fx = v.on_key(Key::Char('j'), 10.0, 15.0);
    let (_, probe) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { .. }));
    assert!(matches!(probe, Reply::TileProbe { t0: 15.0, then: AfterTile::Draw(10.0), .. }), "{probe:?}");
    let wheel = Mouse { kind: MouseKind::WheelDown, button: 65, col: 60, row: 20 };
    let mut v = shown(&e);
    v.tiles.ready.clear();
    let fx = v.on_mouse(wheel, 10.0, 15.0);
    let (_, probe) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { .. }));
    assert!(matches!(probe, Reply::TileProbe { t0: 15.0, then: AfterTile::Draw(10.0), .. }), "{probe:?}");
    let mut v = shown(&e);
    let fx = v.on_key(Key::Char('+'), 10.0, 15.0);
    let (_, anchor) = eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    assert!(matches!(anchor, Reply::ScrollAnchor(Relayout { t0: 15.0, .. })), "{anchor:?}");
    let mut v = shown(&e);
    v.on_key(Key::Char('/'), 10.0, 15.0);
    let fx = v.on_key(Key::Char('x'), 10.0, 15.0);
    let (_, find) = eval_for(&fx, |r| matches!(r, Reply::Find { .. }));
    assert!(matches!(find, Reply::Find { t0: 15.0, .. }), "{find:?}");
}

#[test]
fn zoom_keeps_the_anchor_and_merges_repeated_presses() {
    let e = env();
    let mut v = shown(&e);
    v.vp.view_top = 30;
    // the first press starts a relayout at once: the element at the top is read at the old zoom
    let fx = v.on_key(Key::Char('+'), 10.0, 10.0);
    assert_eq!(fx[0], Effect::SaveZoom(160));
    let (js, anchor) = eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    assert_eq!(js, script::scroll_anchor(v.vp.rows_to_css(30)));
    let Reply::ScrollAnchor(r) = anchor.clone() else { unreachable!() };
    assert_eq!((r.req, r.fallback, r.marker, r.anchor.clone()), (
        RelayoutReq { zoom: Some(160), resize: false },
        Fallback::Keep,
        1,
        None
    ));
    // two more presses while it runs step from the zoom asked for last and wait as one relayout, the latest zoom
    assert_eq!(v.on_key(Key::Char('+'), 11.0, 11.0), vec![Effect::SaveZoom(170)]);
    assert_eq!(v.on_key(Key::Char('+'), 12.0, 12.0), vec![Effect::SaveZoom(180)]);
    assert_eq!(v.gate.relayout, Some(RelayoutReq { zoom: Some(180), resize: false }));
    // the anchor: the zoom takes effect in the viewport and the web view together, then the page's width is polled
    let fx = v.replied(anchor, Some("[12,0.25]".into()), 20.0);
    assert_eq!(v.vp.zoom, 160);
    assert_eq!(fx[0], Effect::SetZoom(160));
    let (js, width) = eval_for(&fx, |r| matches!(r, Reply::Width { .. }));
    assert_eq!(js, script::width_probe());
    let Reply::Width { relayout, inner, since, last_h } = width.clone() else { unreachable!() };
    assert_eq!((inner, since, last_h, relayout.anchor.as_deref()), (375.0, 20.0, 4000.0, Some("[12,0.25]")));
    // not yet at the new width: again 1 ms later, with that answer's height, a script of its own (a new lock hold)
    let fx = v.replied(width, Some("[600,4100]".into()), 21.0);
    let again = Timer::Width { relayout: Relayout { hold: v.gate.hold, ..relayout }, inner, since, last_h: 4100.0 };
    assert_eq!(fx, vec![Effect::After(1, again.clone())]);
    let fx = v.timer(again, 22.0);
    let width = held(&v, &fx);
    assert_eq!(fx[0], Effect::Eval(script::width_probe(), width.clone()));
    // at the new width: the page's new height, and the anchored element back at the top
    let fx = v.replied(width, Some("[375,5000]".into()), 23.0);
    assert_eq!(v.vp.doc_h, 5000.0);
    let (js, restore) = eval_for(&fx, |r| matches!(r, Reply::Restore(_)));
    assert_eq!(js, script::restore("[12,0.25]"));
    let fx = v.replied(restore, Some("800".into()), 30.0);
    // 800 CSS px at 160 % and dpr 2 is row 128
    assert_eq!(v.vp.view_top, 128);
    assert!(logged(&fx, "relayout").is_some());
    // done with the view: the merged relayout starts, from the new place and zoom
    let (js, next) = eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    assert_eq!(js, script::scroll_anchor(v.vp.rows_to_css(128)));
    let Reply::ScrollAnchor(next) = next else { unreachable!() };
    assert_eq!(next.req, RelayoutReq { zoom: Some(180), resize: false });
    assert_eq!(v.gate.relayout, None);
    assert!(v.tiles.ready.is_empty() && v.tiles.dirty, "the tiles went; the draw waits for the next relayout");
}

#[test]
fn resize_restores_the_anchor_with_the_proportional_fallback() {
    let e = env();
    let mut v = shown(&e);
    v.vp.view_top = 60;
    let fx = v.resized(10.0);
    let (js, anchor) = eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    assert_eq!(js, script::scroll_anchor(v.vp.rows_to_css(60)));
    // the anchor read, the pane is measured again, and its size applied to the viewport and the web view's frame
    let fx = v.replied(anchor, Some("[3,0.5]".into()), 11.0);
    let [Effect::Measure(m @ Measure::Relayout(r))] = fx.as_slice() else { panic!("{fx:?}") };
    assert_eq!((r.anchor.as_deref(), r.fallback), (Some("[3,0.5]"), Fallback::Scale { top: 60, rows: 600 }));
    let wide = Geometry { cols: 140, rows: 50, cell_w: 10, cell_h: 20 };
    let fx = v.measured(m.clone(), reading(wide), 12.0);
    assert_eq!(v.vp.g, wide);
    let (w, h) = v.vp.frame_pt();
    assert_eq!(fx[0], Effect::SetFrame(w, h));
    assert_eq!(logged(&fx, "measure").unwrap()["cols"], 140);
    let (_, width) = eval_for(&fx, |r| matches!(r, Reply::Width { .. }));
    let Reply::Width { inner, .. } = width.clone() else { unreachable!() };
    assert_eq!(inner, v.vp.inner_width());
    // the page is 3500 CSS px at the new width (525 rows); the anchored element is gone: the same share of it
    let fx = v.replied(width, Some(format!("[{inner},3500]")), 13.0);
    let (_, restore) = eval_for(&fx, |r| matches!(r, Reply::Restore(_)));
    v.replied(restore, Some("null".into()), 14.0);
    assert_eq!(v.vp.view_top, 60 * 525 / 600);
    // the relayout let go of the lock, and the draw captures the new layout
    assert_eq!(v.gate.lock, Lock::Capture(v.vp.view_top / v.vp.tile_rows() as u64));
}

#[test]
fn a_height_only_resize_cuts_new_tiles_in_a_new_layout() {
    // At 2x on a full-width pane tiles follow the pane's height too (`geom::fit_tile_rows`): 71 rows give 18-row tiles,
    // 61 rows 21-row ones. A resize that changes only the height relays out: the web view gets the new tile's height
    // and the old layout's tiles are never placed again.
    let e = env();
    let mut v = shown(&e);
    let tall = Geometry { cols: 301, rows: 71, cell_w: 16, cell_h: 36 };
    let short = Geometry { rows: 61, ..tall };
    v.vp.g = tall;
    v.vp.dpr = 2.0;
    v.vp.cell_h_pt = Some(18.0);
    assert_eq!(v.vp.tile_rows(), 18);
    let generation = v.tiles.generation;
    let fx = v.resized(10.0);
    let (_, anchor) = eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    let fx = v.replied(anchor, Some("[3,0.5]".into()), 11.0);
    let [Effect::Measure(m @ Measure::Relayout(_))] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(short), 12.0);
    assert_eq!(v.vp.tile_rows(), 21);
    assert_eq!(fx[0], Effect::SetFrame(v.vp.css_w(), 21.0 * 36.0 / 2.0));
    let (_, width) = eval_for(&fx, |r| matches!(r, Reply::Width { .. }));
    let Reply::Width { inner, .. } = width.clone() else { unreachable!() };
    let fx = v.replied(width, Some(format!("[{inner},4000]")), 13.0);
    let (_, restore) = eval_for(&fx, |r| matches!(r, Reply::Restore(_)));
    v.replied(restore, Some("null".into()), 14.0);
    assert!(v.tiles.generation > generation, "a new layout");
    assert!(v.tiles.ready.is_empty(), "no old tile is ready: {:?}", v.tiles.ready);
}

#[test]
fn a_scale_change_relays_out_keeping_the_anchor() {
    // the window moves to a monitor with twice the scale: the pane keeps its rows and columns, each cell twice the
    // pixels. `dpr` doubles and the resize relayout runs as for any resize: the anchor read at the old scale, the size,
    // a `scale` log line, the width poll, the restore. The page keeps its CSS width, font and height in CSS px.
    let e = env();
    let mut v = shown(&e);
    v.vp.view_top = 60;
    // the first measurement with real pixels anchors the cell height in points: 20 px at dpr 2
    v.measured(Measure::Resize, reading(G), 1.0);
    assert_eq!(v.vp.cell_h_pt, Some(10.0));
    let (css_w, font, rows, generation) = (v.vp.css_w(), v.vp.font_px(), v.vp.doc_rows(), v.tiles.generation);
    let fx = v.resized(2.0);
    let (js, anchor) = eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    assert_eq!(js, script::scroll_anchor(400.0));
    let fx = v.replied(anchor, Some("[3,0.5]".into()), 3.0);
    let [Effect::Measure(m @ Measure::Relayout(_))] = fx.as_slice() else { panic!("{fx:?}") };
    let doubled = Geometry { cols: 120, rows: 40, cell_w: 20, cell_h: 40 };
    let fx = v.measured(m.clone(), reading(doubled), 4.0);
    let scale = logged(&fx, "scale").expect("a scale line");
    assert_eq!((scale["from"].as_f64(), scale["to"].as_f64()), (Some(2.0), Some(4.0)));
    assert_eq!((v.vp.dpr, v.vp.css_w(), v.vp.font_px(), v.vp.doc_rows()), (4.0, css_w, font, rows));
    let (w, h) = v.vp.frame_pt();
    assert_eq!((fx[0].clone(), w), (Effect::SetFrame(w, h), css_w));
    // the page's width did not change: the poll's first answer has it, with the same height
    let (_, width) = eval_for(&fx, |r| matches!(r, Reply::Width { .. }));
    let Reply::Width { inner, .. } = width.clone() else { unreachable!() };
    let fx = v.replied(width, Some(format!("[{inner},4000]")), 5.0);
    assert_eq!(v.vp.doc_h, 4000.0);
    let (_, restore) = eval_for(&fx, |r| matches!(r, Reply::Restore(_)));
    // the anchored element is where it was, 400 CSS px down: row 60 at the new scale too
    let fx = v.replied(restore, Some("400".into()), 6.0);
    assert_eq!(v.vp.view_top, 60);
    assert!(logged(&fx, "relayout").is_some());
    assert!(v.tiles.generation > generation, "the tiles are captured again");
}

#[test]
fn a_real_size_equal_to_the_fallback_still_anchors() {
    // a pane that starts without pixels holds peek's 8 x 18 fallback; on a 1x monitor the real cells can be just that,
    // so the open's measure brings no new geometry, and must still anchor the cell height for a later move
    let e = env();
    let fallback = Geometry { cols: 120, rows: 40, cell_w: 8, cell_h: 18 };
    let vp = Viewport { g: fallback, dpr: 1.0, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let mut v = Viewer::new(vp, e.base.clone(), 500.0, false);
    v.measured(Measure::Start, Reading { pixels_known: false, ..reading(fallback) }, 1.0);
    assert_eq!(v.vp.cell_h_pt, None);
    let fx = v.open(item_at(&e.doc), Mode::Rendered, None);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    v.measured(m.clone(), reading(fallback), 2.0);
    assert_eq!(v.vp.cell_h_pt, Some(18.0));
    // the window moves to the 2x monitor: 17 x 37 px cells
    let moved = Geometry { cols: 120, rows: 40, cell_w: 17, cell_h: 37 };
    let fx = v.measured(Measure::Resize, reading(moved), 3.0);
    let scale = logged(&fx, "scale").expect("a scale line");
    assert_eq!((scale["from"].as_f64(), scale["to"].as_f64()), (Some(1.0), Some(37.0 / 18.0)));
}

#[test]
fn a_relayout_that_finds_the_page_gone_applies_the_size_and_lets_go() {
    // a resize waits behind a capture; the list replaces the page meanwhile: when the capture ends, the relayout
    // only measures and applies the size (the next page is laid out with it), holding the lock until then
    let e = env();
    let mut v = shown(&e);
    v.tiles.ready.clear();
    let fx = v.draw(1.0, 1.0);
    let (_, probe) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { .. }));
    let fx = v.replied(probe, Some("0".into()), 2.0);
    let (_, _, _, tile) = snapshot_in(&fx);
    v.resized(3.0);
    let list = listed(&e);
    v.on_state(list, false, 1.0);
    let fx = v.snapshotted(tile, Ok(Payload::Rgb { w: 1, h: 1, bytes: vec![0; 3] }), 4.0);
    assert!(matches!(fx[0], Effect::Discard(_)), "{fx:?}");
    let measure = Measure::Unloaded(RelayoutReq { zoom: None, resize: true });
    assert!(fx.contains(&Effect::Measure(measure.clone())), "{fx:?}");
    // what follows the measure only marks the draw owed: nothing is drawn or run under the list
    let after: Vec<_> = fx.iter().skip_while(|x| **x != Effect::Measure(measure.clone())).skip(1).collect();
    assert!(after.iter().all(|x| matches!(x, Effect::Log(..))), "{after:?}");
    assert!(matches!(v.gate.lock, Lock::Relayout(_)), "the relayout holds the lock until it is measured");
    let wide = Geometry { cols: 140, rows: 50, cell_w: 10, cell_h: 20 };
    let fx = v.measured(measure, reading(wide), 5.0);
    assert_eq!(v.vp.g, wide);
    assert!(matches!(fx[0], Effect::SetFrame(..)), "{fx:?}");
    let bar = fx.iter().any(|x| matches!(x, Effect::Write(s) if s.contains("Choose a file")));
    assert!(bar, "the bar, at its new width: {fx:?}");
    assert_eq!(v.gate.lock, Lock::Free);
}

#[test]
fn choice_list_blocks_draws_and_digits_open() {
    let e = env();
    let mut v = shown(&e);
    let other = item_at(Path::new("/elsewhere/b.md"));
    let list = ViewState { seq: 1, items: vec![item_at(&e.doc), other.clone()], mode: Mode::Rendered, command: None };
    let fx = v.on_state(list, false, 1.0);
    assert_eq!(fx[0], Effect::Watch(None), "the old file is not followed");
    assert!(matches!(&fx[1], Effect::Write(s) if s.contains("Choose a file")), "{fx:?}");
    let text = |s: &str| s.contains("Several files match") && s.contains("2  /elsewhere/b.md");
    assert!(matches!(&fx[2], Effect::Write(s) if text(s)), "{fx:?}");
    assert!(!v.doc.loaded && v.choices.standing());
    // the page under it is inert: no draw, no capture, no pointer script
    assert_eq!(v.draw(1.0, 1.0), vec![]);
    assert_eq!(v.on_key(Key::Char('j'), 2.0, 2.0), vec![]);
    assert_eq!(v.on_mouse(Mouse { kind: MouseKind::Move, button: 3, col: 30, row: 10 }, 3.0, 3.0), vec![]);
    assert!(v.pointer.jobs.is_empty());
    // a digit opens its file
    let fx = v.on_key(Key::Char('2'), 4.0, 4.0);
    let ask = OpenAsk { item: other, mode: Mode::Rendered, keep_top: None, token: v.doc.asked, tries: 0 };
    assert_eq!(fx, vec![Effect::Measure(Measure::Open(ask))]);
}

#[test]
fn a_zoom_under_the_list_does_nothing() {
    // as on main: the list stands in the page's place, and `+`, `=`, `-` and `0` change neither the zoom, its
    // preference, nor the lock
    let e = env();
    for key in ['+', '=', '-', '0'] {
        let mut v = shown(&e);
        v.vp.zoom = 120;
        v.on_state(listed(&e), false, 1.0);
        assert_eq!(v.on_key(Key::Char(key), 2.0, 2.0), vec![], "{key}");
        assert_eq!((v.vp.zoom, v.gate.lock, v.gate.relayout), (120, Lock::Free, None), "{key}");
    }
}

#[test]
fn reload_toggle_and_back_under_the_list_do_what_they_did() {
    // Review Focus 5: under the list `r` reloads the page it covers, `v` shows that page in the other view, `h`
    // goes back; each ends the list once its page opens
    let e = env();
    let list = |v: &mut Viewer| {
        let items = vec![item_at(&e.doc), item_at(Path::new("/b.md"))];
        v.on_state(ViewState { seq: 1, items, mode: Mode::Rendered, command: None }, false, 1.0);
    };
    let mut v = shown(&e);
    v.vp.view_top = 9;
    list(&mut v);
    let fx = v.on_key(Key::Char('r'), 1.0, 1.0);
    assert_eq!(fx, asks(1));
    let fx = v.timer(Timer::AskDeadline { id: 1 }, 301.0);
    let Some(Effect::Measure(Measure::Open(ask))) = fx.last() else { panic!("{fx:?}") };
    assert_eq!((ask.item.path.as_deref(), ask.mode, ask.keep_top), (Some(e.doc.as_path()), Mode::Rendered, Some(9)));
    let mut v = shown(&e);
    list(&mut v);
    let Some(Effect::Measure(Measure::Open(ask))) = v.on_key(Key::Char('v'), 1.0, 1.0).pop() else { panic!() };
    assert_eq!((ask.mode, ask.keep_top), (Mode::Source, None));
    let fx = v.measured(Measure::Open(ask), reading(G), 2.0);
    assert!(matches!(fx.last(), Some(Effect::Load { .. })), "{fx:?}");
    assert!(!v.choices.standing());
    let mut v = shown(&e);
    v.history.push(peek::core::history::Place { item: item_at(Path::new("/a.md")), mode: Mode::Rendered, top: 4 });
    list(&mut v);
    let Some(Effect::Measure(Measure::Open(ask))) = v.on_key(Key::Char('h'), 1.0, 1.0).pop() else { panic!() };
    assert_eq!((ask.item.label.as_str(), ask.keep_top), ("/a.md", Some(4)));
}

#[test]
fn a_state_item_without_a_path_shows_nothing_to_show() {
    // what an older `peek link` wrote for a PR address: a web address and no path
    let old = r#"{"label":"https://github.com/o/r/pull/1","path":null,"url":"https://github.com/o/r/pull/1","line":null}"#;
    let item: Item = serde_json::from_str(old).unwrap();
    let e = env();
    let mut v = viewer(&e);
    let fx = v.open(item, Mode::Rendered, None);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(G), 1.0);
    assert!(fx.iter().any(|f| matches!(f, Effect::Write(w) if w.contains("Nothing to show"))), "{fx:?}");
    assert!(!fx.iter().any(|f| matches!(f, Effect::Load { .. })), "{fx:?}");
}

#[test]
fn reload_queries_the_theme_then_reopens_at_the_same_place() {
    let e = env();
    let mut v = viewer(&e);
    let fx = load(&mut v, item_at(&e.doc), None);
    finish_capture(&mut v, &fx, 4.0);
    v.vp.view_top = 12;
    // r asks the terminal for its colours and reads the fonts
    let fx = v.on_key(Key::Char('r'), 10.0, 10.0);
    assert_eq!(fx, asks(1));
    // an open meanwhile waits for the answer
    let fx = v.open(item_at(&e.doc), Mode::Rendered, None);
    let [Effect::Measure(Measure::Open(ask))] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(Measure::Open(ask.clone()), reading(G), 11.0);
    assert_eq!(fx, vec![Effect::After(50, Timer::Open(OpenAsk { tries: 1, ..ask.clone() }))]);
    // the attributes say no colour comes; with the fonts read, the theme is built and the reload's open runs
    assert_eq!(v.on_attributes(), vec![]);
    let fx = v.fonts_read(1, vec!["Mono".into()], None, 3.0);
    assert_eq!(logged(&fx, "fonts").unwrap()["fonts"][0], "Mono");
    let theme = logged(&fx, "theme").unwrap();
    assert_eq!((theme["answered"].as_u64(), theme["fonts"][0].as_str()), (Some(0), Some("Mono")));
    assert_eq!(v.theme.theme.code_fonts, vec!["Mono".to_string()]);
    // the open asked for since made the reload's stale: only the later one goes on
    assert!(!fx.iter().any(|x| matches!(x, Effect::Measure(_))), "{fx:?}");
    let fx = v.timer(Timer::Open(OpenAsk { tries: 1, ..ask.clone() }), 60.0);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    assert!(matches!(v.measured(m.clone(), reading(G), 61.0).last(), Some(Effect::Load { .. })));
    // a reload alone reopens at the same place, without the loading message, once the theme is built
    let mut v = viewer(&e);
    let fx = load(&mut v, item_at(&e.doc), None);
    finish_capture(&mut v, &fx, 4.0);
    v.vp.view_top = 12;
    v.on_key(Key::Char('r'), 10.0, 10.0);
    v.on_attributes();
    let fx = v.fonts_read(1, vec![], None, 3.0);
    let Some(Effect::Measure(m @ Measure::Open(ask))) = fx.last() else { panic!("{fx:?}") };
    assert_eq!(ask.keep_top, Some(12));
    let fx = v.measured(m.clone(), reading(G), 20.0);
    assert!(!fx.iter().any(|x| matches!(x, Effect::Write(s) if s.contains("Loading"))), "{fx:?}");
    let Some(Effect::Load { marker, .. }) = fx.last() else { panic!("{fx:?}") };
    let marker = *marker;
    v.load_started(marker, Ok(()), 21.0);
    v.replied(Reply::Ready { marker }, Some("[true,4000,0]".into()), 22.0);
    assert_eq!(v.vp.view_top, 12);
}

#[test]
fn file_change_reloads_at_the_same_place() {
    let e = env();
    let mut v = shown(&e);
    v.vp.view_top = 7;
    let fx = v.file_changed(&e.doc);
    let [Effect::Measure(Measure::Open(ask))] = fx.as_slice() else { panic!("{fx:?}") };
    assert_eq!((ask.item.path.as_deref(), ask.mode, ask.keep_top), (Some(e.doc.as_path()), Mode::Rendered, Some(7)));
    // another file's change is not the shown one's
    assert_eq!(v.file_changed(Path::new("/elsewhere/doc.md")), vec![]);
    // a removed file keeps its last picture; the bar says so
    std::fs::remove_file(&e.doc).unwrap();
    let fx = v.file_changed(&e.doc);
    assert_eq!(v.doc.title, "File was removed");
    assert!(matches!(fx.as_slice(), [Effect::Write(s)] if s.contains("File was removed")), "{fx:?}");
}

#[test]
fn late_images_capture_the_tiles_again() {
    let e = env();
    let mut v = viewer(&e);
    let fx = load(&mut v, item_at(&e.doc), None);
    let fx = finish_capture(&mut v, &fx, 4.0);
    assert!(v.tiles.ready.contains(&0), "{fx:?}");
    let images = Reply::Images { marker: 1, tries: 0, had_pending: false };
    // one image still loading: asked again in 250 ms
    let again = Timer::Images { marker: 1, tries: 1, had_pending: true };
    assert_eq!(v.replied(images, Some("1".into()), 5.0), vec![Effect::After(250, again.clone())]);
    let next = Reply::Images { marker: 1, tries: 1, had_pending: true };
    assert_eq!(v.timer(again, 255.0), vec![Effect::Eval(script::images_pending(), next.clone())]);
    // done: the tiles are captured again
    let generation = v.tiles.generation;
    let fx = v.replied(next, Some("0".into()), 260.0);
    assert!(v.tiles.generation > generation);
    let (_, probe) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { tile: 0, .. }));
    assert!(matches!(probe, Reply::TileProbe { then: AfterTile::Draw(t), .. } if t == 260.0));
    // after 40 tries the watch gives up
    let late = Reply::Images { marker: 1, tries: 40, had_pending: true };
    let last = Timer::Images { marker: 1, tries: 41, had_pending: true };
    assert_eq!(v.replied(late, Some("1".into()), 300.0), vec![Effect::After(250, last.clone())]);
    assert_eq!(v.timer(last, 550.0), vec![]);
}

#[test]
fn screenshot_saves_copies_and_toasts() {
    let e = env();
    let mut v = shown(&e);
    let fx = v.on_key(Key::Char('s'), 1.0, 1.0);
    let (js, line) = eval_for(&fx, |r| matches!(r, Reply::ShotLine { .. }));
    assert_eq!(js, script::top_source_line(0.0));
    assert_eq!(v.gate.lock, Lock::Shot);
    // the source line names the file, with the local time
    let fx = v.replied(line, Some("\"12\"".into()), 2.0);
    let [Effect::Measure(m @ Measure::Shot { .. })] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(G), 3.0);
    let path = e.base.join("screenshots").join("20261122-010203-doc.md-L12.png");
    let (js, probe) = eval_for(&fx, |r| matches!(r, Reply::ShotProbe { .. }));
    assert_eq!(js, script::scroll_probe(0.0));
    // the band is the view's 39 rows: 260 CSS px, 390 points at 150 %
    let fx = v.replied(probe, Some("0".into()), 4.0);
    let (rect, out, sink, png) = snapshot_in(&fx);
    // the PNG is the band at the pane's density: 600 x 390 pt at dpr 2
    assert_eq!((rect, out, sink), ([0.0, 0.0, v.vp.frame_pt().0, 390.0], (1200, 780), Sink::Png(path.clone())));
    // saved: the lock goes, the file is copied, the toast says where
    let fx = v.snapshotted(png.clone(), Ok(Payload::Png(path.clone())), 5.0);
    assert_eq!(fx, vec![Effect::CopyPng(path.clone())]);
    assert_eq!(v.gate.lock, Lock::Free);
    let fx = v.png_copied(path.clone(), Ok(()), 6.0);
    let toast = &v.last.toast.as_ref().unwrap().text;
    assert!(toast.starts_with("\u{25cf} Screenshot saved to ") && toast.ends_with(" \u{b7} copied to clipboard"));
    assert!(logged(&fx, "screenshot").is_some());
    // a copy that fails leaves the clipboard out of the toast; a snapshot that fails says why
    v.png_copied(path.clone(), Err(CopyError::Failed("no".into())), 7.0);
    assert!(!v.last.toast.as_ref().unwrap().text.contains("clipboard"));
    let mut v = shown(&e);
    let fx = v.screenshot(1.0);
    let (_, line) = eval_for(&fx, |r| matches!(r, Reply::ShotLine { .. }));
    let fx = v.replied(line, Some("null".into()), 2.0);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(G), 3.0);
    let name = "20261122-010203-doc.md.png";
    let unnamed = |r: &Reply| matches!(r, Reply::ShotProbe { path, .. } if path.ends_with(name));
    let (_, probe) = eval_for(&fx, unnamed);
    let (_, _, _, png) = snapshot_in(&v.replied(probe, Some("0".into()), 4.0));
    v.snapshotted(png, Err("Permission denied".into()), 5.0);
    assert_eq!(v.last.toast.as_ref().unwrap().text, "\u{2715} Screenshot failed: Permission denied");
    assert_eq!(v.gate.lock, Lock::Free);
}

#[test]
fn selection_is_asked_for_again_after_a_relayout() {
    // Review Focus 3, through the relayout itself: 150 % to 160 %; the rectangles go with the old layout and come
    // back at 3.2 device px per CSS px
    let e = env();
    let mut v = shown(&e);
    v.sel.set_rects(vec![peek::base::geom::Rect { x: 3.0, y: 3.0, w: 30.0, h: 30.0 }]);
    let fx = v.act(Action::ZoomIn, 0.0);
    let (_, anchor) = eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    let fx = v.replied(anchor, Some("[1,0]".into()), 1.0);
    let (_, width) = eval_for(&fx, |r| matches!(r, Reply::Width { .. }));
    let fx = v.replied(width, Some("[375,4000]".into()), 2.0);
    let (_, restore) = eval_for(&fx, |r| matches!(r, Reply::Restore(_)));
    let fx = v.replied(restore, Some("0".into()), 3.0);
    assert!(v.sel.rects.is_empty() && v.sel.has);
    let (js, rects) = eval_for(&fx, |r| matches!(r, Reply::Sel { .. }));
    assert_eq!(js, script::selection(peek::base::model::SelOp::Rects));
    let fx = quiet(v.replied(rects, Some("[[1,1,10,10]]".into()), 4.0));
    assert_eq!(v.sel.rects, vec![peek::base::geom::Rect { x: 3.2, y: 3.2, w: 32.0, h: 32.0 }]);
    assert!(fx.contains(&Effect::PointerDone), "{fx:?}");
}

// Behaviour decision 11 for the other holders of the lock: a script a capture, a screenshot or a relayout waits on is
// nudged while its answer is held; a snapshot is not; 5 s of silence fails the step. Each step has its own lock
// hold, so the step before's late answer, nudges and watchdog change nothing.

/// What a nudge for lock hold `hold` sends: the no-op script, and the next nudge in 100 ms.
fn nudge(hold: u64) -> Vec<Effect> {
    vec![Effect::Eval(NUDGE_JS.into(), Reply::Nudge), Effect::After(100, Timer::Nudge { hold })]
}

/// `fx` is a script under lock hold `v.gate.hold`, and nothing else: its eval, its nudge in 100 ms, its watchdog in
/// 5 s. Its reply.
fn held(v: &Viewer, fx: &[Effect]) -> Reply {
    let [Effect::Eval(_, reply), Effect::After(100, Timer::Nudge { hold }), Effect::After(5000, Timer::Watchdog(w))] =
        fx
    else {
        panic!("{fx:?}")
    };
    assert_eq!((*hold, w), (v.gate.hold, reply));
    reply.clone()
}

/// `fx` is a snapshot under lock hold `v.gate.hold` and its watchdog in 5 s, no nudge. Its reply.
fn snapped(v: &Viewer, fx: &[Effect]) -> Reply {
    let [Effect::Snapshot { reply, .. }, Effect::After(5000, Timer::Watchdog(w))] = fx else { panic!("{fx:?}") };
    assert_eq!(w, reply);
    assert!(matches!(reply, Reply::Tile { hold, .. } | Reply::Png { hold, .. } if *hold == v.gate.hold));
    reply.clone()
}

#[test]
fn a_held_capture_probe_is_nudged_and_a_silent_snapshot_fails_at_5_s() {
    let e = env();
    let mut v = shown(&e);
    v.tiles.ready.clear();
    let fx = v.draw(1.0, 1.0);
    let probe = held(&v, &fx);
    let first = v.gate.hold;
    assert_eq!(v.timer(Timer::Nudge { hold: first }, 100.0), nudge(first));
    // the held answer comes out: the snapshot, a step of its own
    let fx = v.replied(probe.clone(), Some("0".into()), 105.0);
    let tile = snapped(&v, &fx);
    assert_ne!(v.gate.hold, first);
    assert_eq!(v.timer(Timer::Nudge { hold: first }, 200.0), vec![]);
    assert_eq!(v.timer(Timer::Watchdog(probe), 5000.0), vec![]);
    // a resize waits; the snapshot stays silent: the capture fails, logged, and the relayout starts
    assert_eq!(v.resized(300.0), vec![]);
    let fx = v.timer(Timer::Watchdog(tile.clone()), 5105.0);
    assert_eq!(logged(&fx, "error").unwrap()["error"], "no answer in 5 s");
    eval_for(&fx, |r| matches!(r, Reply::ScrollAnchor(_)));
    assert!(matches!(v.gate.lock, Lock::Relayout(_)));
    assert!(!v.tiles.ready.contains(&0));
    // its pixels, coming after that, are freed
    let payload = Payload::Shm { name: "late".into(), w: 1, h: 1 };
    assert_eq!(v.snapshotted(tile, Ok(payload.clone()), 6000.0), vec![Effect::Discard(payload)]);
}

#[test]
fn a_silent_capture_probe_gives_the_capture_up_and_the_draw_asks_again() {
    let e = env();
    let mut v = shown(&e);
    v.tiles.ready.clear();
    let fx = v.draw(1.0, 1.0);
    let probe = held(&v, &fx);
    let fx = v.timer(Timer::Watchdog(probe.clone()), 5001.0);
    assert_eq!(logged(&fx, "error").unwrap()["what"], "capture");
    // the lock went, and the draw the capture was for captures the tile again, under a new hold
    let (_, again) = eval_for(&fx, |r| matches!(r, Reply::TileProbe { tile: 0, .. }));
    assert_ne!(again, probe);
    // the first probe's late answer changes nothing
    assert_eq!(v.replied(probe, Some("0".into()), 5100.0), vec![]);
    assert_eq!(v.gate.lock, Lock::Capture(0));
}

#[test]
fn a_silent_screenshot_step_fails_with_a_toast() {
    let e = env();
    // the line probe never answers
    let mut v = shown(&e);
    let fx = v.screenshot(1.0);
    let line = held(&v, &fx);
    let first = v.gate.hold;
    assert_eq!(v.timer(Timer::Nudge { hold: first }, 100.0), nudge(first));
    v.timer(Timer::Watchdog(line.clone()), 5001.0);
    assert_eq!(v.last.toast.as_ref().unwrap().text, "\u{2715} Screenshot failed: no answer in 5 s");
    assert_eq!(v.gate.lock, Lock::Free);
    assert_eq!(v.replied(line, Some("\"3\"".into()), 5100.0), vec![]);
    // the scroll probe is a step of its own, nudged; the snapshot's silence fails the screenshot too
    let mut v = shown(&e);
    let fx = v.screenshot(1.0);
    let line = held(&v, &fx);
    let first = v.gate.hold;
    let fx = v.replied(line.clone(), Some("null".into()), 2.0);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(G), 3.0);
    let probe = held(&v, &fx);
    assert!(matches!(probe, Reply::ShotProbe { .. }));
    assert_eq!(v.timer(Timer::Nudge { hold: first }, 100.0), vec![]);
    assert_eq!(v.timer(Timer::Watchdog(line), 5000.0), vec![]);
    let fx = v.replied(probe.clone(), Some("0".into()), 4.0);
    let png = snapped(&v, &fx);
    assert_eq!(v.timer(Timer::Watchdog(probe), 5003.0), vec![]);
    v.timer(Timer::Watchdog(png.clone()), 5004.0);
    assert_eq!(v.last.toast.as_ref().unwrap().text, "\u{2715} Screenshot failed: no answer in 5 s");
    assert_eq!(v.gate.lock, Lock::Free);
    // the PNG written after that is not copied (the file stays where it was written)
    let Reply::Png { path, .. } = &png else { unreachable!() };
    assert_eq!(v.snapshotted(png.clone(), Ok(Payload::Png(path.clone())), 6000.0), vec![]);
}

#[test]
fn a_silent_relayout_step_goes_on_without_its_answer() {
    let e = env();
    let mut v = shown(&e);
    v.vp.view_top = 30;
    // the anchor never answers: at 5 s the relayout goes on without one, so the zoom still applies
    let fx = v.act(Action::ZoomIn, 1.0);
    assert_eq!(fx[0], Effect::SaveZoom(160));
    let anchor = held(&v, &fx[1..]);
    let first = v.gate.hold;
    assert_eq!(v.timer(Timer::Nudge { hold: first }, 100.0), nudge(first));
    let fx = v.timer(Timer::Watchdog(anchor.clone()), 5001.0);
    assert_eq!((fx[0].clone(), v.vp.zoom), (Effect::SetZoom(160), 160));
    let (_, width) = eval_for(&fx, |r| matches!(r, Reply::Width { relayout, .. } if relayout.anchor.is_none()));
    // the width poll is a step of its own: the anchor's nudges stop, and its late answer changes nothing
    assert_ne!(v.gate.hold, first);
    assert_eq!(v.timer(Timer::Nudge { hold: first }, 5100.0), vec![]);
    assert_eq!(v.replied(anchor, Some("[1,0]".into()), 5100.0), vec![]);
    // the restore never answers either: the view stays where it was (a zoom's fallback), and the relayout ends
    let fx = v.replied(width, Some("[375,4000]".into()), 5200.0);
    let restore = held(&v, &fx);
    let fx = v.timer(Timer::Watchdog(restore.clone()), 10_201.0);
    assert!(logged(&fx, "relayout").is_some());
    assert_eq!(v.vp.view_top, 30);
    assert_eq!(v.replied(restore, Some("900".into()), 10_300.0), vec![]);
    assert_eq!(v.vp.view_top, 30);
    // an anchor that did answer: its watchdog, firing during the restore, changes nothing
    let mut v = shown(&e);
    let fx = v.act(Action::ZoomIn, 1.0);
    let anchor = held(&v, &fx[1..]);
    let fx = v.replied(anchor.clone(), Some("[1,0]".into()), 2.0);
    let (_, width) = eval_for(&fx, |r| matches!(r, Reply::Width { .. }));
    let fx = v.replied(width, Some("[375,4000]".into()), 3.0);
    held(&v, &fx);
    let hold = v.gate.hold;
    assert_eq!(v.timer(Timer::Watchdog(anchor), 5001.0), vec![]);
    assert_eq!((v.gate.hold, matches!(v.gate.lock, Lock::Relayout(_))), (hold, true));
}

#[test]
fn a_silent_width_poll_goes_on_at_5_s_with_the_height_it_had() {
    // the width poll's timeout is checked only at an answer: a held one froze the relayout. Its script is nudged as
    // any step's, and 5 s of silence ends the poll as its timeout does, with the height the page had
    let e = env();
    let mut v = shown(&e);
    let fx = v.act(Action::ZoomIn, 1.0);
    let anchor = held(&v, &fx[1..]);
    let fx = v.replied(anchor, Some("[1,0]".into()), 2.0);
    assert_eq!(fx[0], Effect::SetZoom(160));
    let width = held(&v, &fx[1..]);
    let hold = v.gate.hold;
    assert_eq!(v.timer(Timer::Nudge { hold }, 102.0), nudge(hold));
    let fx = v.timer(Timer::Watchdog(width.clone()), 5002.0);
    assert_eq!(v.vp.doc_h, 4000.0);
    let restore = held(&v, &fx);
    assert!(matches!(restore, Reply::Restore(_)));
    // the poll's late answer and a poll still pending change nothing
    assert_eq!(v.replied(width.clone(), Some("[375,9000]".into()), 5100.0), vec![]);
    let Reply::Width { relayout, inner, since, last_h } = width else { unreachable!() };
    assert_eq!(v.timer(Timer::Width { relayout, inner, since, last_h }, 5101.0), vec![]);
    assert_eq!(v.vp.doc_h, 4000.0);
    // a poll that answered at the old width, then went silent, goes on with that answer's height: each script is a
    // step of its own, so the answered one's nudges stop and the silence counts from the script that got no answer
    let mut v = shown(&e);
    let fx = v.act(Action::ZoomIn, 1.0);
    let anchor = held(&v, &fx[1..]);
    let fx = v.replied(anchor, Some("[1,0]".into()), 2.0);
    let first = held(&v, &fx[1..]);
    let first_hold = v.gate.hold;
    let fx = v.replied(first.clone(), Some("[600,4100]".into()), 50.0);
    let [Effect::After(1, again)] = fx.as_slice() else { panic!("{fx:?}") };
    assert_eq!(v.timer(Timer::Nudge { hold: first_hold }, 102.0), vec![]);
    let fx = v.timer(again.clone(), 51.0);
    let second = held(&v, &fx);
    let hold = v.gate.hold;
    assert_eq!(v.timer(Timer::Nudge { hold }, 151.0), nudge(hold));
    assert_eq!(v.timer(Timer::Watchdog(first), 5002.0), vec![]);
    assert!(matches!(v.gate.lock, Lock::Relayout(_)));
    let fx = v.timer(Timer::Watchdog(second), 5051.0);
    assert!(matches!(held(&v, &fx), Reply::Restore(_)));
    assert_eq!(v.vp.doc_h, 4100.0);
    // an answer that gives no height (a failed eval) keeps the last one: answered at the old width (4100), then
    // failed, then silent, the poll goes on with 4100
    let mut v = shown(&e);
    let fx = v.act(Action::ZoomIn, 1.0);
    let anchor = held(&v, &fx[1..]);
    let fx = v.replied(anchor, Some("[1,0]".into()), 2.0);
    let first = held(&v, &fx[1..]);
    let fx = v.replied(first, Some("[600,4100]".into()), 50.0);
    let [Effect::After(1, again)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.timer(again.clone(), 51.0);
    let second = held(&v, &fx);
    let fx = v.replied(second, None, 60.0);
    let [Effect::After(1, again @ Timer::Width { last_h: 4100.0, .. })] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.timer(again.clone(), 61.0);
    let third = held(&v, &fx);
    let fx = v.timer(Timer::Watchdog(third), 5061.0);
    assert!(matches!(held(&v, &fx), Reply::Restore(_)));
    assert_eq!(v.vp.doc_h, 4100.0);
}

#[test]
fn a_relayout_measure_that_comes_after_its_step_changes_nothing() {
    // the driver answers a measure at once; one that came later (from a driver that posts it), after its relayout
    // went on without it, is dropped by its lock hold instead of starting a second width poll
    let e = env();
    let mut v = shown(&e);
    let fx = v.resized(1.0);
    let anchor = held(&v, &fx);
    let fx = v.replied(anchor.clone(), Some("[1,0]".into()), 2.0);
    let [Effect::Measure(late)] = fx.as_slice() else { panic!("{fx:?}") };
    let late = late.clone();
    // the anchor's watchdog fires before that measure is answered: it measures again, and that measure goes on
    let fx = v.timer(Timer::Watchdog(anchor), 5001.0);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(G), 5002.0);
    eval_for(&fx, |r| matches!(r, Reply::Width { .. }));
    let hold = v.gate.hold;
    assert_eq!(v.measured(late, reading(G), 5003.0), vec![]);
    assert_eq!(v.gate.hold, hold);
}

#[test]
fn a_relayout_overtaken_by_the_list_leaves_it_alone() {
    // decision 8: a relayout begun for the page finds the list in its place when its width poll or its restore
    // answers; it leaves the view, the screen and the list's text alone, lets go of the lock and owes the draw
    let e = env();
    for overtaken_at in ["width", "restore"] {
        let mut v = shown(&e);
        v.vp.view_top = 30;
        let fx = v.act(Action::ZoomIn, 1.0);
        let anchor = held(&v, &fx[1..]);
        let fx = v.replied(anchor, Some("[1,0]".into()), 2.0);
        let mut reply = held(&v, &fx[1..]);
        if overtaken_at == "restore" {
            let fx = v.replied(reply, Some("[375,5000]".into()), 3.0);
            reply = held(&v, &fx);
        }
        let doc_h = v.vp.doc_h;
        v.on_state(listed(&e), false, 4.0);
        let answer = if overtaken_at == "width" { "[375,9000]" } else { "800" };
        let fx = v.replied(reply, Some(answer.into()), 5.0);
        assert!(!fx.iter().any(|x| matches!(x, Effect::Write(_))), "{overtaken_at}: {fx:?}");
        assert_eq!(v.gate.lock, Lock::Free, "{overtaken_at}");
        assert_eq!((v.vp.doc_h, v.vp.view_top), (doc_h, 30), "{overtaken_at}");
        assert!(v.tiles.dirty, "{overtaken_at}");
    }
    // an open asked for before the list and measured after it does nothing
    let mut v = viewer(&e);
    let fx = v.open(item_at(&e.doc), Mode::Rendered, None);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    v.on_state(listed(&e), false, 1.0);
    assert_eq!(v.measured(m.clone(), reading(G), 2.0), vec![]);
}

#[test]
fn a_page_not_ready_in_30_s_says_so() {
    let e = env();
    let mut v = viewer(&e);
    let fx = v.open(item_at(&e.doc), Mode::Rendered, None);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    v.measured(m.clone(), reading(G), 10.0);
    v.load_started(1, Ok(()), 11.0);
    let not_yet = Some("[false,0,0]".to_string());
    assert_eq!(v.replied(Reply::Ready { marker: 1 }, not_yet.clone(), 30_010.0), vec![Effect::After(
        3,
        Timer::Ready { marker: 1 }
    )]);
    let fx = v.replied(Reply::Ready { marker: 1 }, not_yet, 30_011.0);
    assert!(matches!(fx.as_slice(), [Effect::Write(s)] if s.contains("the page did not finish loading in 30 s")));
    assert!(!v.doc.loaded);
}

#[test]
fn a_width_poll_at_the_wrong_width_goes_on_after_5_s_with_its_last_height() {
    // a poll that keeps answering at the old width ends by its own 5 s, counted from its start, with the last
    // answer's height, as on base; the watchdog armed with its first script, due first, does not end it, since that
    // script answered
    let e = env();
    let mut v = shown(&e);
    let fx = v.act(Action::ZoomIn, 1.0);
    let anchor = held(&v, &fx[1..]);
    let fx = v.replied(anchor, Some("[1,0]".into()), 2.0);
    let first = held(&v, &fx[1..]);
    let Reply::Width { since, .. } = first else { unreachable!() };
    // answered at the old width up to 5 s: asked again each time
    let mut width = first.clone();
    for (n, at) in [10.0, 2500.0, 4999.0, 5000.0].into_iter().enumerate() {
        let fx = v.replied(width, Some(format!("[600,{}]", 4100 + n)), since + at);
        let [Effect::After(1, again)] = fx.as_slice() else { panic!("{fx:?}") };
        let fx = v.timer(again.clone(), since + at + 1.0);
        width = held(&v, &fx);
    }
    // the first script's watchdog changes nothing
    assert_eq!(v.timer(Timer::Watchdog(first), since + 5000.0), vec![]);
    assert!(matches!(v.gate.lock, Lock::Relayout(_)));
    // past 5 s: the restore, with the last answer's height
    let fx = v.replied(width, Some("[600,4104]".into()), since + 5002.0);
    assert!(matches!(held(&v, &fx), Reply::Restore(_)));
    assert_eq!(v.vp.doc_h, 4104.0);
}

#[test]
fn the_start_density_is_the_panes_screens_not_the_frontmost_windows() {
    // 2026-11-28: peek started with another window in front on the 2x screen (dpr 2), while the pane's cells are the
    // 1x screen's 8 x 18 px. The font size (Ghostty's 14) tells which screen: the first real measure corrects dpr
    let e = env();
    let g = Geometry { cols: 301, rows: 71, cell_w: 8, cell_h: 18 };
    let vp = Viewport { g, dpr: 2.0, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let mut v = Viewer::new(vp, e.base.clone(), 500.0, false);
    v.density.scales = vec![1.0, 2.0];
    v.handle(Event::Start(None), 1.0);
    // the font size is still being read: the measure anchors nothing
    v.measured(Measure::Start, reading(g), 2.0);
    assert_eq!((v.vp.dpr, v.vp.cell_h_pt), (2.0, None));
    v.handle(Event::FontsRead { id: 1, fonts: vec![], font_pt: Some(14.0), ms: 5.0 }, 3.0);
    let fx = v.measured(Measure::Resize, reading(g), 4.0);
    let scale = logged(&fx, "scale").expect("a scale line");
    assert_eq!((scale["from"].as_f64(), scale["to"].as_f64()), (Some(2.0), Some(1.0)));
    assert_eq!((v.vp.dpr, v.vp.cell_h_pt), (1.0, Some(18.0)));
}

#[test]
fn a_first_2x_looking_measure_then_the_real_one_lands_on_1x() {
    // the 17 x 37 px then 8 x 18 px case of selftest-native.log: 0.973 before, 1.0 now
    let e = env();
    let big = Geometry { cols: 183, rows: 51, cell_w: 17, cell_h: 37 };
    let small = Geometry { cols: 301, rows: 71, cell_w: 8, cell_h: 18 };
    let vp = Viewport { g: big, dpr: 2.0, zoom: 100, doc_h: 0.0, view_top: 0, cell_h_pt: None, budget: TERMINAL_BUDGET };
    let mut v = Viewer::new(vp, e.base.clone(), 500.0, false);
    v.density = peek::base::geom::Density { scales: vec![1.0, 2.0], font_pt: Some(14.0), ..Default::default() };
    v.measured(Measure::Resize, reading(big), 1.0);
    assert_eq!(v.vp.dpr, 2.0);
    v.measured(Measure::Resize, reading(small), 2.0);
    assert_eq!(v.vp.dpr, 1.0);
}

// Diagrams (spec "Load"): a page whose build reports renderers to run has them drawn between `readyState` complete
// and the height read. Each test gives the viewer a renderer cache of its own with Mermaid ready (stand-in files).

/// A renderer cache with Mermaid ready, and `doc.md` holding a Mermaid block.
fn with_mermaid(e: &Env) -> Temp {
    let cache = Temp::new();
    let r = renderer(Kind::Mermaid);
    for f in r.files {
        common::write_file(&cache.root.join("mermaid").join(r.version), f.local, "/* stand-in */");
    }
    std::fs::write(&e.doc, "# Doc\n\n```mermaid\ngraph TD; A-->B\n```\n").unwrap();
    cache
}

/// The scripts among `fx`, in order.
fn scripts(fx: &[Effect]) -> Vec<String> {
    fx.iter()
        .filter_map(|e| match e {
            Effect::Eval(js, _) => Some(js.clone()),
            _ => None,
        })
        .collect()
}

/// Answer the drawing's progress poll with `answer` at `now`, and the effects.
fn progress_answered(v: &mut Viewer, answer: &str, now: f64) -> Vec<Effect> {
    v.replied(Reply::Diagrams { marker: v.doc.marker }, Some(answer.into()), now)
}

#[test]
fn a_page_without_draws_loads_as_before() {
    let e = env();
    let cache = with_mermaid(&e);
    std::fs::write(&e.doc, "# Doc\n\nno diagrams\n").unwrap();
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    let fx = load(&mut v, item_at(&e.doc), None);
    assert!(v.doc.loaded);
    assert!(!scripts(&fx).iter().any(|js| js == diagrams::shim()), "{fx:?}");
    assert!(logged(&fx, "loaded").is_some());
}

#[test]
fn draws_are_evaluated_before_the_height_is_read() {
    let e = env();
    let cache = with_mermaid(&e);
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    let fx = load(&mut v, item_at(&e.doc), None);
    assert!(!v.doc.loaded, "the height waits for the drawings");
    assert!(logged(&fx, "loaded").is_none());
    assert!(!fx.iter().any(|x| matches!(x, Effect::Snapshot { .. })), "{fx:?}");
    let lib = diagrams::library(&cache.root, Kind::Mermaid).unwrap().to_string();
    let run = diagrams::run(&[Kind::Mermaid], v.theme.theme.dark);
    assert_eq!(scripts(&fx), [diagrams::shim().to_string(), lib, run, diagrams::progress()]);
}

#[test]
fn the_height_waits_for_every_container() {
    let e = env();
    let cache = with_mermaid(&e);
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    load(&mut v, item_at(&e.doc), None);
    let marker = v.doc.marker;
    let fx = progress_answered(&mut v, "[2,0]", 10.0);
    assert_eq!(fx, vec![Effect::After(3, Timer::Diagrams { marker })]);
    let fx = v.timer(Timer::Diagrams { marker }, 13.0);
    assert_eq!(fx, vec![Effect::Eval(diagrams::progress(), Reply::Diagrams { marker })]);
    assert!(!v.doc.loaded);
    // every container drawn: the height is read again, and that answer shows the page
    let fx = quiet(progress_answered(&mut v, "[0,0]", 20.0));
    assert_eq!(fx, vec![Effect::Eval(script::ready(marker), Reply::Ready { marker })]);
    let fx = v.replied(Reply::Ready { marker }, Some("[true,5000,0]".into()), 21.0);
    assert!(v.doc.loaded);
    assert_eq!(v.vp.doc_h, 5000.0);
    // what was drawn on this load goes to the drawings cache
    assert!(fx.contains(&Effect::Eval(diagrams::drawn(), Reply::Drawn { marker })), "{fx:?}");
    // a progress answer about an older load is stale
    assert_eq!(v.replied(Reply::Diagrams { marker: marker - 1 }, Some("[0,0]".into()), 22.0), vec![]);
}

#[test]
fn the_time_limit_gives_up_and_shows_the_page() {
    let e = env();
    let cache = with_mermaid(&e);
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    load(&mut v, item_at(&e.doc), None);
    let marker = v.doc.marker;
    assert_eq!(progress_answered(&mut v, "[1,0]", 4_000.0), vec![Effect::After(3, Timer::Diagrams { marker })]);
    let fx = quiet(progress_answered(&mut v, "[1,0]", 5_010.0));
    assert_eq!(fx, vec![
        Effect::Eval(diagrams::give_up(), Reply::Drawing { marker }),
        Effect::Eval(script::ready(marker), Reply::Ready { marker }),
    ]);
    v.replied(Reply::Ready { marker }, Some("[true,4100,0]".into()), 5_020.0);
    assert!(v.doc.loaded);
    assert_eq!(v.vp.doc_h, 4100.0);
}

#[test]
fn drawn_svgs_go_to_the_cache() {
    let e = env();
    let cache = with_mermaid(&e);
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    load(&mut v, item_at(&e.doc), None);
    let marker = v.doc.marker;
    let key = renderers::svg_key(Kind::Mermaid, renderer(Kind::Mermaid).version, v.theme.theme.dark, "graph TD; A-->B\n");
    // a container the document's own HTML made up, with an issued key but other text, drew that text: it is not kept
    // under the key, nor is one under a key the page build never issued
    let forged = "0".repeat(64);
    let answer = serde_json::json!([[key, "graph TD; X-->Y\n", "<svg id=\"f\"/>"], [forged, "x", "<svg id=\"x\"/>"]]);
    v.replied(Reply::Drawn { marker }, Some(answer.to_string()), 30.0);
    assert!(!cache.root.join("svg").join(format!("{key}.svg")).exists());
    assert!(!cache.root.join("svg").join(format!("{forged}.svg")).exists());
    // the block's own drawing is
    let answer = serde_json::json!([[key, "graph TD; A-->B\n", "<svg/>"]]);
    v.replied(Reply::Drawn { marker }, Some(answer.to_string()), 31.0);
    assert_eq!(std::fs::read_to_string(cache.root.join("svg").join(format!("{key}.svg"))).unwrap(), "<svg/>");
}

#[test]
fn a_reload_keeps_the_place_with_diagrams() {
    let e = env();
    let cache = with_mermaid(&e);
    let mut v = shown(&e);
    v.renderers = Some(cache.root.clone());
    v.vp.view_top = 7;
    let fx = v.file_changed(&e.doc);
    let [Effect::Measure(m)] = fx.as_slice() else { panic!("{fx:?}") };
    let fx = v.measured(m.clone(), reading(G), 1.0);
    let Some(Effect::Load { marker, .. }) = fx.last() else { panic!("{fx:?}") };
    let marker = *marker;
    v.load_started(marker, Ok(()), 2.0);
    let fx = v.replied(Reply::Ready { marker }, Some("[true,4000,0]".into()), 3.0);
    assert!(scripts(&fx).contains(&diagrams::shim().to_string()));
    progress_answered(&mut v, "[0,0]", 10.0);
    v.replied(Reply::Ready { marker }, Some("[true,6000,0]".into()), 11.0);
    assert!(v.doc.loaded);
    assert_eq!((v.vp.doc_h, v.vp.view_top), (6000.0, 7));
}

#[test]
fn a_renderer_change_reopens_a_page_that_uses_it() {
    let e = env();
    let cache = Temp::new();
    std::fs::write(&e.doc, "# Doc\n\n```mermaid\ngraph TD; A-->B\n```\n").unwrap();
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    load(&mut v, item_at(&e.doc), None);
    assert!(v.doc.loaded, "Mermaid is off: the page shows its code at once");
    v.vp.view_top = 9;
    // Mermaid is installed meanwhile
    let r = renderer(Kind::Mermaid);
    for f in r.files {
        common::write_file(&cache.root.join("mermaid").join(r.version), f.local, "/* stand-in */");
    }
    let fx = v.handle(Event::RenderersChanged, 50.0);
    let [Effect::Measure(Measure::Open(ask))] = fx.as_slice() else { panic!("{fx:?}") };
    assert_eq!((ask.item.path.as_deref(), ask.mode, ask.keep_top), (Some(e.doc.as_path()), Mode::Rendered, Some(9)));
}

#[test]
fn a_change_elsewhere_leaves_the_page_alone() {
    let e = env();
    let cache = Temp::new();
    std::fs::write(&e.doc, "# Doc\n\n```mermaid\ngraph TD; A-->B\n```\n").unwrap();
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    load(&mut v, item_at(&e.doc), None);
    std::fs::create_dir_all(cache.root.join("graphviz/0.0.1")).unwrap();
    assert_eq!(v.handle(Event::RenderersChanged, 50.0), vec![]);
}

#[test]
fn the_time_limit_holds_when_the_page_answers_nothing() {
    // a renderer drawing on the page's thread (a huge Graphviz file) holds back every answer: the page shows at the
    // limit with the height it had before the drawings (Review Focus 1)
    let e = env();
    let cache = with_mermaid(&e);
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    let fx = load(&mut v, item_at(&e.doc), None);
    let marker = v.doc.marker;
    let limit = fx
        .iter()
        .find_map(|x| match x {
            Effect::After(ms, Timer::DiagramsLimit { marker: m }) if *m == marker => Some(*ms),
            _ => None,
        })
        .expect("the drawing's limit is set when it begins");
    assert!(limit >= 5_000, "{limit}");
    let fx = v.timer(Timer::DiagramsLimit { marker }, 3.0 + limit as f64);
    assert!(v.doc.loaded);
    assert_eq!(v.vp.doc_h, 4000.0);
    assert!(fx.contains(&Effect::Eval(diagrams::give_up(), Reply::Drawing { marker })), "{fx:?}");
    // the answers that come after it change nothing
    assert_eq!(quiet(progress_answered(&mut v, "[0,0]", 6_000.0)), vec![]);
    // a limit of a drawing that ended in time does nothing
    let mut w = viewer(&e);
    w.renderers = Some(cache.root.clone());
    load(&mut w, item_at(&e.doc), None);
    let m = w.doc.marker;
    progress_answered(&mut w, "[0,0]", 10.0);
    w.replied(Reply::Ready { marker: m }, Some("[true,5000,0]".into()), 11.0);
    assert_eq!(quiet(w.timer(Timer::DiagramsLimit { marker: m }, 6_000.0)), vec![]);
}

/// Whether `fx` asks for the `peek: diagrams` screen, and after the page was drawn.
fn offers_after_the_draw(fx: &[Effect]) -> bool {
    let offer = fx.iter().position(|x| *x == Effect::OfferDiagrams);
    let drawn = fx.iter().position(|x| matches!(x, Effect::Write(s) if s.contains("\x1b_Ga=p")));
    matches!((offer, drawn), (Some(o), Some(d)) if o > d)
}

#[test]
fn an_unticked_format_offers_the_screen_once_the_page_shows() {
    let e = env();
    let cache = Temp::new();
    std::fs::write(&e.doc, "# Doc\n\n```mermaid\ngraph TD; A-->B\n```\n").unwrap();
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    let fx = load(&mut v, item_at(&e.doc), None);
    // the page goes on screen first: nothing is asked while its first tile is captured
    assert!(!fx.contains(&Effect::OfferDiagrams), "{fx:?}");
    let fx = finish_capture(&mut v, &fx, 4.0);
    assert!(offers_after_the_draw(&fx), "{fx:?}");
    // once per viewer: the next page with an unticked format asks nothing
    let fx = load(&mut v, item_at(&e.doc), None);
    let fx = finish_capture(&mut v, &fx, 6.0);
    assert!(!fx.contains(&Effect::OfferDiagrams), "{fx:?}");
}

#[test]
fn ticked_formats_and_inline_math_offer_nothing() {
    let e = env();
    let cache = with_mermaid(&e);
    // Mermaid ready; Graphviz ticked but not ready (updating); inline math alone shows no hint
    std::fs::create_dir_all(cache.root.join("graphviz/0.0.1")).unwrap();
    std::fs::write(&e.doc, "# Doc\n\n```mermaid\ngraph TD; A-->B\n```\n\n```dot\ndigraph { a -> b }\n```\n\nSo $x^2$.\n")
        .unwrap();
    let mut v = viewer(&e);
    v.renderers = Some(cache.root.clone());
    load(&mut v, item_at(&e.doc), None);
    progress_answered(&mut v, "[0,0]", 10.0);
    let fx = v.replied(Reply::Ready { marker: v.doc.marker }, Some("[true,4000,0]".into()), 11.0);
    assert!(v.doc.loaded);
    let fx = finish_capture(&mut v, &fx, 12.0);
    assert!(fx.iter().any(|x| matches!(x, Effect::Write(s) if s.contains("\x1b_Ga=p"))), "the page was drawn: {fx:?}");
    assert!(!fx.contains(&Effect::OfferDiagrams), "{fx:?}");
}
